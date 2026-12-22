//! The dialog that asks for a file: to open one or several, or to save as.
//!
//! What it asks the file system it asks on threads, for a network folder may not answer for minutes.
//! It offers folders and regular files only: opening a pipe or a device can stop a program for good.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::Metadata;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use paranoid_ui_base::{Key, Modifiers, Size};

use crate::dialog::Dialog;
use crate::list::{List, ListRow};
use crate::program::{Program, Window, WindowId};
use crate::tree::{Id, UiError};
use crate::ui::Ui;
use crate::widget::{Button, Entry, Label, Row, Toggle};

/// The most files of one folder that are listed. No person looks through more, and memory is finite.
const MAX_ENTRIES: usize = 100_000;

/// The first size of the dialog, and the least of its list.
const SIZE: Size = Size::new(560, 420);
const LIST: Size = Size::new(320, 160);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    One,
    Several,
    Save,
}

/// What to ask for: see `FileDialog`.
#[derive(Clone, Debug)]
pub struct FileRequest {
    title: String,
    purpose: Purpose,
    folder: Option<PathBuf>,
    name: String,
    /// What the kind of files is called, and the ends of their names.
    only: Option<(String, Vec<String>)>,
    parent: Option<WindowId>,
}

impl FileRequest {
    fn new(title: &str, purpose: Purpose, name: String) -> Self {
        let title = title.to_owned();
        Self { title, purpose, folder: None, name, only: None, parent: None }
    }

    /// Asks for a file that is there.
    #[must_use]
    pub fn open() -> Self {
        Self::new("Open", Purpose::One, String::new())
    }

    /// Asks for one or more files of one folder.
    #[must_use]
    pub fn open_several() -> Self {
        Self::new("Open", Purpose::Several, String::new())
    }

    /// Asks for a name to save under, and suggests one. Whether to replace a file is asked too.
    #[must_use]
    pub fn save(name: impl Into<String>) -> Self {
        Self::new("Save As", Purpose::Save, name.into())
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// The folder shown first. Otherwise it is the one the program was started in.
    #[must_use]
    pub fn folder(mut self, folder: impl Into<PathBuf>) -> Self {
        self.folder = Some(folder.into());
        self
    }

    /// Lists only files whose names end in one of these, as in `.only("Markdown files", &["md"])`,
    /// until the user turns that off.
    #[must_use]
    pub fn only(mut self, kind: impl Into<String>, extensions: &[&str]) -> Self {
        let extensions = extensions.iter().map(|end| (*end).to_owned()).collect();
        self.only = Some((kind.into(), extensions));
        self
    }

    /// The window that asks. It takes no input until the dialog is closed.
    #[must_use]
    pub const fn follows(mut self, window: WindowId) -> Self {
        self.parent = Some(window);
        self
    }
}

/// Something that happened in a file dialog. The application hands it to `FileDialog::update`.
#[derive(Clone, Debug)]
pub struct FileEvent {
    /// The number of the dialog: one that is closed may still have some on their way.
    dialog: u64,
    step: Step,
}

#[derive(Clone, Debug)]
enum Step {
    Up,
    Home,
    /// The filters were turned on or off.
    Sift,
    /// The name was changed by the user.
    Typed,
    /// Another row is selected.
    Selected,
    /// A row was opened.
    Row(usize),
    Accept,
    /// A key that nothing had a use for.
    Letter(char),
    Move(isize),
    /// What a thread found out, when it was asked for this number.
    Read(u64, Arc<Listing>),
    Looked(u64, PathBuf, Found),
    Replace,
    Closed,
}

/// What became of a dialog after an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileAnswer {
    /// It is still open.
    Waiting,
    /// It is closed, and there is no file. Drop it.
    Cancelled,
    /// It is closed, and these files are to be opened. Drop it.
    Open(Vec<PathBuf>),
    /// It is closed, and this is where to save. `replaces` says that a file is there, which the user
    /// wants gone. If not, create it so that it fails if there is one after all (`create_new`): the
    /// look at the folder is over.
    Save { path: PathBuf, replaces: bool },
}

/// One entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Item {
    name: OsString,
    /// The name as text: what is no text in it, or would not show, is a sign for that.
    shown: String,
    is_folder: bool,
    size: u64,
}

#[derive(Debug, Default)]
struct Listing {
    folder: PathBuf,
    items: Vec<Item>,
    is_cut: bool,
    trouble: Option<String>,
}

/// What is at a path.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    Folder,
    File,
    /// Something else: a pipe, a device.
    Other,
    /// Nothing, but there is a folder to put it in.
    Free,
    /// Nothing, and no folder either.
    Nowhere,
    Trouble(String),
}

struct Handles<M> {
    place: Id<Label>,
    list: Id<List<M>>,
    name: Id<Entry<M>>,
    hidden: Id<Toggle<M>>,
    only: Option<Id<Toggle<M>>>,
    status: Id<Label>,
}

/// A dialog that asks for a file. The application keeps it, and passes it its events:
///
/// ```ignore
/// self.files = FileRequest::open().follows(window).start(program, Message::Files)?;
/// // In `update`:
/// Message::Files(event) => {
///     let Some(dialog) = &mut self.files else { return Ok(()) };
///     match dialog.update(program, event)? {
///         FileAnswer::Waiting => return Ok(()),
///         FileAnswer::Open(paths) => self.open(paths),
///         FileAnswer::Cancelled | FileAnswer::Save { .. } => {}
///     }
///     self.files = None;
/// }
/// ```
pub struct FileDialog<M> {
    number: u64,
    window: WindowId,
    handles: Handles<M>,
    wrap: Arc<dyn Fn(FileEvent) -> M + Send + Sync>,
    purpose: Purpose,
    only: Option<(String, Vec<String>)>,
    listing: Arc<Listing>,
    /// The items listed, by their numbers.
    rows: Vec<usize>,
    /// The number of the last thing asked of a thread. Older answers come too late.
    asked: u64,
    /// The file that the user is asked about.
    replacing: Option<PathBuf>,
}

impl<M> fmt::Debug for FileDialog<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FileDialog").field("folder", &self.listing.folder).finish_non_exhaustive()
    }
}

impl FileRequest {
    /// Opens the dialog. `wrap` makes a message of its events. `None` when the window it follows has
    /// closed.
    ///
    /// # Errors
    /// Never in practice: there is room for its widgets.
    pub fn start<M: Clone + Send + 'static>(
        self,
        program: &mut Program<M>,
        wrap: impl Fn(FileEvent) -> M + Send + Sync + 'static,
    ) -> Result<Option<FileDialog<M>>, UiError> {
        /// The number of the next dialog.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let wrap: Arc<dyn Fn(FileEvent) -> M + Send + Sync> = Arc::new(wrap);
        let event = {
            let wrap = Arc::clone(&wrap);
            move |step| wrap(FileEvent { dialog: number, step })
        };
        let mut window = Window::new(&*self.title).size(SIZE).on_closed(event(Step::Closed));
        if let Some(parent) = self.parent {
            window = window.follows(parent).modal();
        }
        let Some((window, handles)) = program.open(window, |ui| self.build(ui, event))? else {
            return Ok(None);
        };
        let folder = self.folder.or_else(|| std::env::current_dir().ok()).or_else(home);
        let mut dialog = FileDialog {
            number,
            window,
            handles,
            wrap,
            purpose: self.purpose,
            only: self.only,
            listing: Arc::default(),
            rows: Vec::new(),
            asked: 0,
            replacing: None,
        };
        dialog.read(program, folder.unwrap_or_else(|| PathBuf::from("/")))?;
        Ok(Some(dialog))
    }

    fn build<M: Clone + 'static>(
        &self,
        ui: &mut Ui<M>,
        event: impl Fn(Step) -> M + Clone + 'static,
    ) -> Result<Handles<M>, UiError> {
        let root = ui.root();
        let row = ui.add(root, Row::new())?;
        ui.add(row, Label::new("Folder:"))?;
        let place = ui.add_expanding(row, Label::new("").shortened(200))?;
        ui.add(row, Button::new("Up", event(Step::Up)).letter('u'))?;
        if home().is_some() {
            ui.add(row, Button::new("Home", event(Step::Home)).letter('h'))?;
        }
        let (selected, opened) = (event.clone(), event.clone());
        let list = List::new()
            .on_select(move |_| selected(Step::Selected))
            .on_activate(move |row| opened(Step::Row(row)));
        let list = if self.purpose == Purpose::Several { list.several() } else { list };
        let list = ui.add_view(root, list, LIST)?;
        let row = ui.add(root, Row::new())?;
        let label = ui.add(row, Label::new("Name:").letter('n'))?;
        let typed = event.clone();
        let name = Entry::new().value(&self.name).on_change(move |_| typed(Step::Typed));
        let name = ui.add_expanding(row, name)?;
        ui.set_label_for(label, name)?;
        let row = ui.add(root, Row::new())?;
        let sift = event.clone();
        let hidden = Toggle::check("Hidden files").letter('i').on_change(move |_| sift(Step::Sift));
        let hidden = ui.add(row, hidden)?;
        let only = match &self.only {
            Some((kind, _)) => {
                let sift = event.clone();
                let only = Toggle::check(format!("Only {kind}")).on(true);
                Some(ui.add(row, only.on_change(move |_| sift(Step::Sift)))?)
            }
            None => None,
        };
        let row = ui.add(root, Row::new())?;
        let status = ui.add_expanding(row, Label::new("").shortened(200))?;
        // Closing sends `Closed`, whoever does it: this message says nothing more.
        ui.add(row, Button::new("Cancel", event(Step::Move(0))).closes())?;
        let accept = if self.purpose == Purpose::Save { "Save" } else { "Open" };
        let accept = ui.add(row, Button::new(accept, event(Step::Accept)))?;
        ui.set_default(accept)?;
        if self.purpose == Purpose::Save {
            // All but the extension.
            ui.select(name, 0..self.name.rfind('.').unwrap_or(self.name.len()))?;
            ui.focus(name)?;
        } else {
            ui.focus(list)?;
        }
        ui.on_key(move |key, held| key_step(key, held).map(&event));
        Ok(Handles { place, list, name, hidden, only, status })
    }
}

/// What a key does that neither the list nor the name has a use for.
fn key_step(key: Key, held: Modifiers) -> Option<Step> {
    if held.alt && key == Key::Up || held.types() && key == Key::Backspace {
        return Some(Step::Up);
    }
    if !held.types() {
        return None;
    }
    if let Key::Char(c) = key {
        return Some(Step::Letter(c));
    }
    let by = isize::from(key == Key::Down).saturating_sub(isize::from(key == Key::Up));
    (by != 0).then_some(Step::Move(by))
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

impl<M: Clone + Send + 'static> FileDialog<M> {
    /// Takes one event of the dialog, and says what became of it.
    ///
    /// # Errors
    /// Never in practice.
    pub fn update(
        &mut self,
        program: &mut Program<M>,
        event: FileEvent,
    ) -> Result<FileAnswer, UiError> {
        if event.dialog != self.number {
            return Ok(FileAnswer::Waiting);
        }
        if matches!(event.step, Step::Closed) {
            return Ok(FileAnswer::Cancelled);
        }
        let Some(ui) = program.window(self.window) else {
            // Its end is on the way.
            return Ok(FileAnswer::Waiting);
        };
        match event.step {
            Step::Up => {
                if let Some(folder) = self.listing.folder.parent().map(Path::to_owned) {
                    self.read(program, folder)?;
                }
            }
            Step::Home => {
                if let Some(folder) = home() {
                    self.read(program, folder)?;
                }
            }
            Step::Sift => self.sift(ui)?,
            Step::Typed => self.typed(ui)?,
            Step::Selected => self.selected(ui)?,
            Step::Row(row) => return self.row(program, row),
            Step::Accept => return self.accept(program),
            Step::Letter(c) => {
                let name = self.handles.name;
                let text = format!("{}{c}", ui.get(name)?.text());
                ui.set_text(name, &text)?;
                ui.focus(name)?;
                ui.select(name, text.len()..text.len())?;
                self.typed(ui)?;
            }
            Step::Move(by) => ui.update_view(self.handles.list, |list| list.step(by))?,
            Step::Read(asked, listing) if asked == self.asked => self.show(ui, listing)?,
            Step::Looked(asked, path, found) if asked == self.asked => {
                return self.found(program, path, found);
            }
            Step::Replace => {
                if let Some(path) = self.replacing.take() {
                    return Ok(self.save(program, path, true));
                }
            }
            Step::Read(..) | Step::Looked(..) | Step::Closed => {}
        }
        Ok(FileAnswer::Waiting)
    }

    /// Has a thread do something, and send what comes of it. Only the last thing asked counts.
    fn ask(
        &mut self,
        program: &mut Program<M>,
        work: impl FnOnce(u64) -> Step + Send + 'static,
    ) -> Result<(), UiError> {
        self.asked = self.asked.saturating_add(1);
        let (asked, dialog) = (self.asked, self.number);
        let (proxy, wrap) = (program.proxy(), Arc::clone(&self.wrap));
        let thread = std::thread::Builder::new().name(String::from("files"));
        let started = thread.spawn(move || {
            // If the program has ended, nobody wants to know.
            drop(proxy.send(wrap(FileEvent { dialog, step: work(asked) })));
        });
        if let (Err(why), Some(ui)) = (started, program.window(self.window)) {
            ui.set_text(self.handles.status, &format!("Cannot look: {why}"))?;
        }
        Ok(())
    }

    /// Goes to a folder. What is shown stays until the new one has been read.
    fn read(&mut self, program: &mut Program<M>, folder: PathBuf) -> Result<(), UiError> {
        if let Some(ui) = program.window(self.window) {
            let status = format!("Reading {} ...", text_of(folder.as_os_str()));
            ui.set_text(self.handles.status, &status)?;
        }
        self.ask(program, move |asked| Step::Read(asked, Arc::new(list(folder))))
    }

    fn show(&mut self, ui: &mut Ui<M>, listing: Arc<Listing>) -> Result<(), UiError> {
        if let Some(trouble) = &listing.trouble {
            return ui.set_text(self.handles.status, trouble);
        }
        let cut = format!("Only {MAX_ENTRIES} of its files are listed.");
        ui.set_text(self.handles.status, if listing.is_cut { &cut } else { "" })?;
        ui.set_text(self.handles.place, &text_of(listing.folder.as_os_str()))?;
        self.listing = listing;
        self.sift(ui)?;
        ui.update_view(self.handles.list, |list| list.select(0))
    }

    /// Lists what the filters let through.
    fn sift(&mut self, ui: &mut Ui<M>) -> Result<(), UiError> {
        let hidden = ui.get(self.handles.hidden)?.is_on();
        let only = match self.handles.only {
            Some(only) if ui.get(only)?.is_on() => self.only.as_ref(),
            _ => None,
        };
        let passes = |item: &Item| {
            let is_kind = only.is_none_or(|(_, ends)| item.is_folder || ends_in(&item.name, ends));
            is_kind && (hidden || !item.shown.starts_with('.'))
        };
        let items = self.listing.items.iter().enumerate().filter(|(_, item)| passes(item));
        self.rows = items.map(|(number, _)| number).collect();
        let rows = self.rows.iter().filter_map(|&number| self.listing.items.get(number));
        let rows = rows.map(|item| {
            if item.is_folder {
                ListRow::new(format!("{}/", item.shown)).bold()
            } else {
                ListRow::new(&*item.shown).detail(size_text(item.size))
            }
        });
        let rows = rows.collect();
        ui.update_view(self.handles.list, |list| list.set_rows(rows))
    }

    fn item(&self, row: usize) -> Option<&Item> {
        self.rows.get(row).and_then(|&number| self.listing.items.get(number))
    }

    /// The row that a name typed means: that name, or the first that starts so.
    fn row_of(&self, text: &str) -> Option<usize> {
        let names = || (0..self.rows.len()).filter_map(|row| Some((row, &*self.item(row)?.shown)));
        let exact = names().find(|(_, name)| *name == text);
        let start = text.to_lowercase();
        let first = || names().find(|(_, name)| name.to_lowercase().starts_with(&start));
        exact.or_else(first).filter(|_| !text.is_empty()).map(|(row, _)| row)
    }

    fn typed(&mut self, ui: &mut Ui<M>) -> Result<(), UiError> {
        ui.set_text(self.handles.status, "")?;
        match self.row_of(ui.get(self.handles.name)?.text()) {
            Some(row) if self.purpose != Purpose::Save => {
                ui.update_view(self.handles.list, |list| list.select(row))
            }
            _ => Ok(()),
        }
    }

    /// The user went to another row: that is what counts now, and not what was typed before.
    fn selected(&self, ui: &mut Ui<M>) -> Result<(), UiError> {
        if self.purpose != Purpose::Save {
            return ui.set_text(self.handles.name, "");
        }
        let row = ui.view(self.handles.list)?.selected();
        match row.and_then(|row| self.item(row)) {
            // Another name would be saved than is shown, if this one is no text.
            Some(item) if !item.is_folder && item.name.to_str() == Some(&item.shown) => {
                ui.set_text(self.handles.name, &item.shown)
            }
            _ => Ok(()),
        }
    }

    /// Opens a row: a folder is gone to, and a file is the answer.
    fn row(&mut self, program: &mut Program<M>, row: usize) -> Result<FileAnswer, UiError> {
        let Some(item) = self.item(row) else {
            return Ok(FileAnswer::Waiting);
        };
        let path = self.listing.folder.join(&item.name);
        if item.is_folder {
            if self.purpose != Purpose::Save
                && let Some(ui) = program.window(self.window)
            {
                ui.set_text(self.handles.name, "")?;
            }
            self.read(program, path)?;
        } else if self.purpose == Purpose::Save {
            self.look(program, path)?;
        } else {
            return Ok(self.open(program, vec![path]));
        }
        Ok(FileAnswer::Waiting)
    }

    fn accept(&mut self, program: &mut Program<M>) -> Result<FileAnswer, UiError> {
        let Some(ui) = program.window(self.window) else {
            return Ok(FileAnswer::Waiting);
        };
        let text = ui.get(self.handles.name)?.text().to_owned();
        let is_name = !text.contains('/') && !matches!(&*text, "." | ".." | "~");
        if self.purpose == Purpose::Save {
            if text.is_empty() {
                ui.set_text(self.handles.status, "It needs a name.")?;
                return Ok(FileAnswer::Waiting);
            }
        } else if text.is_empty() {
            let rows = ui.view(self.handles.list)?.chosen();
            if let [row] = rows[..] {
                return self.row(program, row);
            }
            let files = rows.iter().filter_map(|&row| self.item(row));
            let files = files.filter(|item| !item.is_folder);
            let paths: Vec<_> = files.map(|item| self.listing.folder.join(&item.name)).collect();
            if paths.is_empty() {
                return Ok(FileAnswer::Waiting);
            }
            return Ok(self.open(program, paths));
        } else if let Some(row) = self.row_of(&text).filter(|_| is_name) {
            return self.row(program, row);
        }
        let path = resolve(&self.listing.folder, &text, home().as_deref());
        self.look(program, path)?;
        Ok(FileAnswer::Waiting)
    }

    fn look(&mut self, program: &mut Program<M>, path: PathBuf) -> Result<(), UiError> {
        self.ask(program, move |asked| {
            let (path, found) = look(path);
            Step::Looked(asked, path, found)
        })
    }

    /// A path that was typed, or is to be saved to, has been looked at.
    fn found(
        &mut self,
        program: &mut Program<M>,
        path: PathBuf,
        found: Found,
    ) -> Result<FileAnswer, UiError> {
        let Some(ui) = program.window(self.window) else {
            return Ok(FileAnswer::Waiting);
        };
        let is_save = self.purpose == Purpose::Save;
        let shown = text_of(path.file_name().unwrap_or(path.as_os_str()));
        let trouble = match found {
            Found::Folder => {
                ui.set_text(self.handles.name, "")?;
                self.read(program, path)?;
                return Ok(FileAnswer::Waiting);
            }
            Found::File if is_save => {
                self.replacing = Some(path);
                self.ask_to_replace(program, &shown)?;
                return Ok(FileAnswer::Waiting);
            }
            Found::File => return Ok(self.open(program, vec![path])),
            Found::Free if is_save => return Ok(self.save(program, path, false)),
            Found::Free | Found::Nowhere if !is_save => format!("There is no {shown}."),
            Found::Free | Found::Nowhere => format!("There is no folder for {shown}."),
            Found::Other => format!("{shown} is no file that can be used."),
            Found::Trouble(why) => why,
        };
        ui.set_text(self.handles.status, &trouble)?;
        Ok(FileAnswer::Waiting)
    }

    fn ask_to_replace(&self, program: &mut Program<M>, name: &str) -> Result<(), UiError> {
        let event = |step| (self.wrap)(FileEvent { dialog: self.number, step });
        let window = Window::new("Replace").follows(self.window).modal();
        let text = "What is in it now will be lost.";
        // Enter does what loses nothing.
        Dialog::new(window, format!("Replace \u{201c}{name}\u{201d}?"), text)
            .button("Replace", event(Step::Replace))
            .letter('r')
            .default_button("Cancel", event(Step::Move(0)))
            .open(program)?;
        Ok(())
    }

    fn open(&self, program: &mut Program<M>, paths: Vec<PathBuf>) -> FileAnswer {
        program.close(self.window);
        FileAnswer::Open(paths)
    }

    fn save(&self, program: &mut Program<M>, path: PathBuf, replaces: bool) -> FileAnswer {
        program.close(self.window);
        FileAnswer::Save { path, replaces }
    }
}

/// A name as text to show. Line ends and the like would not show, and could hide the rest.
fn text_of(name: &OsStr) -> String {
    let hides = |c: char| {
        // The last ones turn the direction of what follows, so that `gpj.exe` reads `exe.jpg`.
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    name.to_string_lossy().replace(hides, "\u{fffd}")
}

fn ends_in(name: &OsStr, ends: &[String]) -> bool {
    let end = Path::new(name).extension();
    end.is_some_and(|end| ends.iter().any(|wanted| end.eq_ignore_ascii_case(wanted)))
}

fn size_text(bytes: u64) -> String {
    let mut size = bytes;
    let mut tenths = 0;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if size < 1024 {
            return if unit == "B" || size >= 10 {
                format!("{size} {unit}")
            } else {
                format!("{size}.{tenths} {unit}")
            };
        }
        tenths = (size % 1024).saturating_mul(10) / 1024;
        size /= 1024;
    }
    format!("{size}.{tenths} TiB")
}

/// The path that a text means in a folder: `~` starts at home.
fn resolve(folder: &Path, text: &str, home: Option<&Path>) -> PathBuf {
    match (text.strip_prefix('~'), home) {
        (Some(""), Some(home)) => home.to_owned(),
        (Some(rest), Some(home)) if rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => folder.join(text),
    }
}

/// Without `..` in it: only the file system knows where that leads.
fn plain(path: PathBuf) -> PathBuf {
    let goes_back = path.components().any(|part| matches!(part, Component::ParentDir));
    if goes_back { path.canonicalize().unwrap_or(path) } else { path.components().collect() }
}

/// Finds out what is at a path. On a thread.
fn look(path: PathBuf) -> (PathBuf, Found) {
    let path = plain(path);
    let found = match std::fs::metadata(&path) {
        Ok(meta) if meta.is_dir() => Found::Folder,
        Ok(meta) if meta.is_file() => Found::File,
        Ok(_) => Found::Other,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => {
            let is_folder = |folder: &Path| folder.metadata().is_ok_and(|meta| meta.is_dir());
            if path.parent().is_some_and(is_folder) { Found::Free } else { Found::Nowhere }
        }
        Err(why) => Found::Trouble(format!("{}: {why}", text_of(path.as_os_str()))),
    };
    (path, found)
}

/// Reads a folder. On a thread.
fn list(folder: PathBuf) -> Listing {
    let folder = plain(folder);
    let entries = match std::fs::read_dir(&folder) {
        Ok(entries) => entries,
        Err(why) => {
            let trouble = Some(format!("{}: {why}", text_of(folder.as_os_str())));
            return Listing { folder, trouble, ..Listing::default() };
        }
    };
    let mut items = Vec::new();
    let mut is_cut = false;
    for entry in entries.flatten() {
        if items.len() >= MAX_ENTRIES {
            is_cut = true;
            break;
        }
        // Of a link, what it leads to counts.
        let meta = std::fs::metadata(entry.path());
        items.extend(meta.ok().and_then(|meta| item(entry.file_name(), &meta)));
    }
    items
        .sort_by_cached_key(|item| (!item.is_folder, item.shown.to_lowercase(), item.name.clone()));
    Listing { folder, items, is_cut, trouble: None }
}

fn item(name: OsString, meta: &Metadata) -> Option<Item> {
    let shown = text_of(&name);
    let is_folder = meta.is_dir();
    (is_folder || meta.is_file()).then_some(Item { name, shown, is_folder, size: meta.len() })
}

#[cfg(test)]
mod tests;
