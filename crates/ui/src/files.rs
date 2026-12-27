//! The dialog that asks for a file: to open one or several, or to save as.
//!
//! What it asks the file system it asks on threads, for a network folder may not answer for minutes.
//! It offers folders and regular files only: opening a pipe or a device can stop a program for good.

use std::cmp::Reverse;
use std::ffi::{OsStr, OsString};
use std::fmt;
use std::fs::Metadata;
use std::io::Read as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use paranoid_ui_base::{Image, Key, Modifiers, Size};
use paranoid_ui_image::ImageFile;

use self::drives::{Drive, DriveNews};
use self::mounting::{Mounts, with_drives};
use self::records::{By, Habit, Place, Records};
use crate::dialog::Dialog;
use crate::drawings::DrawingFonts;
use crate::icons::Icon;
use crate::list::{List, ListRow};
use crate::path_bar::PathBar;
use crate::program::{KeepAlive, Program, Window, WindowId};
use crate::tree::{Id, UiError};
use crate::ui::Ui;
use crate::widget::{Button, Column, Entry, Label, Panel, Picture, Row, Toggle};

mod drives;
mod mounting;
mod records;

/// The most files of one folder that are listed. No person looks through more, and memory is finite.
const MAX_ENTRIES: usize = 100_000;

/// The first size of the dialog, the least of its lists, and the room for a preview.
const SIZE: Size = Size::new(760, 480);
const LIST: Size = Size::new(340, 160);
const PLACES: Size = Size::new(140, 160);
const PATH: Size = Size::new(100, 0);
const PREVIEW: Size = Size::new(180, 180);

/// A larger file gets no preview: it would only be read for that.
const MAX_PREVIEW: u64 = 32 << 20;
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "svg"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Purpose {
    One,
    Several,
    Save,
    Folder,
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
    leaves_traces: bool,
}

impl FileRequest {
    fn new(title: &str, purpose: Purpose, name: String) -> Self {
        let title = title.to_owned();
        Self { title, purpose, folder: None, name, only: None, parent: None, leaves_traces: true }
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

    /// Asks for a folder. The one gone to is the answer: `FileAnswer::Open` with it alone. A new one can
    /// be made on the way.
    #[must_use]
    pub fn choose_folder() -> Self {
        Self::new("Choose a Folder", Purpose::Folder, String::new())
    }

    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// The folder shown first. Otherwise it is that of the last answer this program got, or the one it was
    /// started in.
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

    /// Keeps neither the folder for the next time nor the files in the desktop's list of those used
    /// lately, which every program can read.
    #[must_use]
    pub const fn private(mut self) -> Self {
        self.leaves_traces = false;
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
    /// The filters were changed.
    Sift,
    /// Sort by the next thing.
    Sort,
    /// Something in the path was clicked.
    Path(Option<PathBuf>),
    /// A place was clicked.
    Go(usize),
    /// Add this folder to the bookmarks, or take it away.
    Bookmark,
    NewFolder,
    /// The name for it was given.
    Create,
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
    Begun(u64, Arc<Listing>, Arc<Vec<Place>>, Habit),
    Read(u64, Arc<Listing>),
    /// The bookmarks were changed, or could not be.
    Placed(Arc<Vec<Place>>, Option<String>),
    /// The places and the drives, after a change of these.
    Drives(Arc<Vec<Place>>, Arc<Vec<Drive>>),
    /// What became of a drive that is being mounted.
    Drive(DriveNews),
    /// The password for one was given, or the window for it closed.
    Unlock(u64),
    Locked(u64),
    /// What a picture looks like, and what there is to say about it.
    Seen(PathBuf, Option<Arc<Image>>, String),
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
    /// It is closed, and these files are to be opened, or this folder was chosen. Drop it.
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
    /// In seconds since 1970, and as text.
    changed: i64,
    date: String,
    /// The folder it is in, if that is not the one listed.
    of: Option<PathBuf>,
}

#[derive(Debug, Default)]
struct Listing {
    folder: PathBuf,
    items: Vec<Item>,
    is_cut: bool,
    /// These are the files used lately. `folder` is then the one that was shown before.
    is_recent: bool,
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
    path: Id<PathBar<Option<PathBuf>, M>>,
    list: Id<List<M>>,
    name: Id<Entry<M>>,
    hidden: Id<Toggle<M>>,
    only: Option<Id<Toggle<M>>>,
    status: Id<Label>,
    places: Id<List<M>>,
    bookmark: Id<Button<M>>,
    sort: Id<Button<M>>,
    preview: Id<Panel>,
    picture: Id<Picture>,
    about: Id<Label>,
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
    /// The deepest folder that was gone to on the way here: the path still leads there after a step up.
    deep: PathBuf,
    /// The items listed, by their numbers.
    rows: Vec<usize>,
    /// The number of the last thing asked of a thread. Older answers come too late.
    asked: u64,
    /// The file that the user is asked about.
    replacing: Option<PathBuf>,
    records: Arc<Records>,
    /// As they are listed, with the drives.
    places: Vec<Place>,
    mounts: Mounts<M>,
    habit: Habit,
    /// The number of the last habit that was to be written, and that of the last one written.
    habits: u64,
    written: Arc<Mutex<u64>>,
    leaves_traces: bool,
    /// The window that asks for the name of a new folder, and where it is typed.
    naming: Option<(WindowId, Id<Entry<M>>)>,
    /// The file whose preview is shown or is being made, and whether a thread is at it. There is only one:
    /// a picture can take seconds, and the arrow keys pass many.
    seen: Option<PathBuf>,
    is_looking: bool,
    fonts: Arc<DrawingFonts>,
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
        self.start_with(program, wrap, Records::of_user())
    }

    fn start_with<M: Clone + Send + 'static>(
        self,
        program: &mut Program<M>,
        wrap: impl Fn(FileEvent) -> M + Send + Sync + 'static,
        records: Records,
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
        let home = records.home.clone();
        let opened = program.open(window, |ui| self.build(ui, home, event))?;
        let Some((window, handles)) = opened else {
            return Ok(None);
        };
        let mut dialog = FileDialog {
            number,
            window,
            handles,
            wrap,
            purpose: self.purpose,
            only: self.only,
            listing: Arc::default(),
            deep: PathBuf::new(),
            rows: Vec::new(),
            asked: 0,
            replacing: None,
            records: Arc::new(records),
            places: Vec::new(),
            mounts: Mounts::default(),
            habit: Habit::default(),
            habits: 0,
            written: Arc::default(),
            leaves_traces: self.leaves_traces,
            naming: None,
            seen: None,
            is_looking: false,
            fonts: Arc::new(program.typefaces().for_drawings()),
        };
        dialog.begin(program, self.folder)?;
        Ok(Some(dialog))
    }

    fn build<M: Clone + 'static>(
        &self,
        ui: &mut Ui<M>,
        home: Option<PathBuf>,
        event: impl Fn(Step) -> M + Clone + 'static,
    ) -> Result<Handles<M>, UiError> {
        let root = ui.root();
        let row = ui.add(root, Row::new())?;
        let did = event.clone();
        let path = ui.add_view(
            row,
            PathBar::new()
                .on_choose(move |to| did(Step::Path(Option::clone(to))))
                .icons(move |place| (*place == home && home.is_some()).then_some(Icon::Home)),
            PATH,
        )?;
        if matches!(self.purpose, Purpose::Save | Purpose::Folder) {
            ui.add(row, Button::new("New Folder", event(Step::NewFolder)).letter('w'))?;
        }

        let bookmark = ui.add(row, Button::new(ADD, event(Step::Bookmark)).letter('b'))?;

        let middle = ui.add_expanding(root, Row::new())?;
        let side = ui.add(middle, Column::new())?;
        let go = event.clone();
        let places = List::new().at_one_click().on_activate(move |row| go(Step::Go(row)));
        let places = ui.add_view(side, places, PLACES)?;
        let files = ui.add_expanding(middle, Column::new())?;
        let (selected, opened) = (event.clone(), event.clone());
        let list = List::new()
            .empty_text("Nothing here.")
            .on_select(move |_| selected(Step::Selected))
            .on_activate(move |row| opened(Step::Row(row)));
        let list = if self.purpose == Purpose::Several { list.several() } else { list };
        let list = ui.add_view(files, list, LIST)?;

        let preview = ui.add(middle, Panel::sunken())?;
        let picture = ui.add(preview, Picture::new(framed(None)))?;
        let about = ui.add(preview, Label::new("").shortened(180))?;
        ui.set_visible(preview, false)?;

        let row = ui.add(root, Row::new())?;
        let label = ui.add(row, Label::new("Name:").letter('n'))?;
        let typed = event.clone();
        let name = Entry::new().value(&self.name).on_change(move |_| typed(Step::Typed));
        let name = ui.add_expanding(row, name)?;
        ui.set_label_for(label, name)?;
        let row = ui.add(root, Row::new())?;
        let toggle = |toggle: Toggle<M>| {
            let sift = event.clone();
            toggle.on_change(move |_| sift(Step::Sift))
        };
        let hidden = ui.add(row, toggle(Toggle::check("Hidden files").letter('i')))?;
        let only = match &self.only {
            Some((kind, _)) if self.purpose != Purpose::Folder => {
                Some(ui.add(row, toggle(Toggle::check(format!("Only {kind}")).on(true)))?)
            }
            _ => None,
        };
        ui.add_expanding(row, Label::default())?;
        let (label, tip) = sort_texts(By::Name);
        let sort = ui.add(row, Button::new(label, event(Step::Sort)))?;
        ui.set_tip(sort, tip)?;
        let row = ui.add(root, Row::new())?;
        let status = ui.add_expanding(row, Label::new("").shortened(200))?;
        // Closing sends `Closed`, whoever does it: this message says nothing more.
        ui.add(row, Button::new("Cancel", event(Step::Move(0))).closes())?;
        let accept = match self.purpose {
            Purpose::One | Purpose::Several => "Open",
            Purpose::Save => "Save",
            Purpose::Folder => "Choose This Folder",
        };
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
        Ok(Handles {
            path,
            list,
            name,
            hidden,
            only,
            status,
            places,
            bookmark,
            sort,
            preview,
            picture,
            about,
        })
    }
}

/// What the button for bookmarks says.
const ADD: &str = "Add Bookmark";
const REMOVE: &str = "Remove Bookmark";

/// What the button for the order says, and what it says about itself.
const fn sort_texts(by: By) -> (&'static str, &'static str) {
    match by {
        By::Name => ("\u{2191}Name", "Sorted by name. Click to sort by date modified."),
        By::Changed => {
            ("\u{2193}Modified", "Sorted by date modified, newest first. Click to sort by size.")
        }
        By::Size => ("\u{2193}Size", "Sorted by size, largest first. Click to sort by name."),
    }
}

/// What a key does that neither the list nor the name has a use for.
fn key_step(key: Key, held: Modifiers) -> Option<Step> {
    if held.alt && key == Key::Up || held.types() && key == Key::Backspace {
        return Some(Step::Up);
    }
    if held.alt && key == Key::Home {
        return Some(Step::Home);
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
        if program.window(self.window).is_none() {
            // Its end is on the way.
            return Ok(FileAnswer::Waiting);
        }
        let answer = self.step(program, event.step)?;
        if answer == FileAnswer::Waiting {
            self.preview(program)?;
        }
        Ok(answer)
    }

    fn step(&mut self, program: &mut Program<M>, step: Step) -> Result<FileAnswer, UiError> {
        let Some(ui) = program.window(self.window) else {
            return Ok(FileAnswer::Waiting);
        };
        match step {
            Step::Up => {
                let folder = &self.listing.folder;
                let above = if self.listing.is_recent { Some(&**folder) } else { folder.parent() };
                if let Some(folder) = above.map(Path::to_owned) {
                    self.read(program, folder)?;
                }
            }
            Step::Home => {
                if let Some(folder) = self.records.home.clone() {
                    self.read(program, folder)?;
                }
            }
            Step::Sift => self.sift(ui)?,
            Step::Sort => {
                self.habit.by = self.habit.by.next();
                self.show_order(ui)?;
                self.sift(ui)?;
                self.keep_habit(program, None);
            }
            Step::Path(Some(folder)) => {
                // The next Enter is for a file, and not for this button again.
                ui.focus(self.handles.list)?;
                self.read(program, folder)?;
            }
            Step::Go(place) => self.go(program, place)?,
            Step::Bookmark => self.bookmark(program)?,
            Step::NewFolder => self.ask_for_name(program)?,
            Step::Create => self.create(program)?,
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
            Step::Begun(asked, listing, places, habit) => {
                self.habit = habit;
                self.show_order(ui)?;
                self.show_places(ui, &places)?;
                if asked == self.asked {
                    self.show(ui, listing)?;
                } else {
                    self.sift(ui)?;
                }
                self.watch_drives(program, self.lists_recent());
            }
            Step::Read(asked, listing) if asked == self.asked => self.show(ui, listing)?,
            Step::Placed(places, trouble) => {
                self.show_places(ui, &places)?;
                ui.set_text(self.handles.status, &trouble.unwrap_or_default())?;
            }
            Step::Drives(places, drives) => {
                self.set_drives(drives);
                self.show_places(ui, &places)?;
            }
            Step::Drive(news) => self.drive_news(program, news)?,
            Step::Unlock(mounting) => self.unlock(program, mounting)?,
            Step::Locked(mounting) => self.locked(mounting),
            Step::Seen(path, image, about) => {
                self.is_looking = false;
                if self.seen.as_ref() == Some(&path) {
                    ui.set_image(self.handles.picture, framed(image.as_deref()))?;
                    ui.set_text(self.handles.about, &about)?;
                }
            }
            Step::Looked(asked, path, found) if asked == self.asked => {
                return self.found(program, path, found);
            }
            Step::Replace => {
                if let Some(path) = self.replacing.take() {
                    return Ok(self.save(program, path, true));
                }
            }
            // The files used lately are in no folder.
            Step::Path(None) | Step::Read(..) | Step::Looked(..) | Step::Closed => {}
        }
        Ok(FileAnswer::Waiting)
    }

    fn show_order(&self, ui: &mut Ui<M>) -> Result<(), UiError> {
        let (label, tip) = sort_texts(self.habit.by);
        ui.set_text(self.handles.sort, label)?;
        ui.set_tip(self.handles.sort, tip)
    }

    /// The path to the folder shown, and on to where the user was.
    fn show_path(&mut self, ui: &mut Ui<M>) -> Result<(), UiError> {
        let folder = &self.listing.folder;
        if !self.deep.starts_with(folder) {
            self.deep.clone_from(folder);
        }
        let shown = if self.listing.is_recent {
            vec![(RECENT.to_owned(), None)]
        } else {
            crumbs(&self.deep, self.records.home.as_deref())
        };
        let is_it = |(_, path): &(String, Option<PathBuf>)| path.as_ref() == Some(folder);
        let current = shown.iter().position(is_it).unwrap_or(0);
        ui.update_view(self.handles.path, |path| path.show(shown, current))
    }

    /// Has a thread do something, and send what comes of it. Only the last thing asked counts.
    fn ask(
        &mut self,
        program: &mut Program<M>,
        work: impl FnOnce(u64) -> Step + Send + 'static,
    ) -> Result<(), UiError> {
        self.asked = self.asked.saturating_add(1);
        let asked = self.asked;
        self.aside(program, move || work(asked))
    }

    /// The same, for what counts whatever is asked after it.
    fn aside(
        &self,
        program: &mut Program<M>,
        work: impl FnOnce() -> Step + Send + 'static,
    ) -> Result<(), UiError> {
        let dialog = self.number;
        let (proxy, wrap) = (program.proxy(), Arc::clone(&self.wrap));
        let thread = std::thread::Builder::new().name(String::from("files"));
        let started = thread.spawn(move || {
            // If the program has ended, nobody wants to know.
            drop(proxy.send(wrap(FileEvent { dialog, step: work() })));
        });
        if let (Err(why), Some(ui)) = (started, program.window(self.window)) {
            ui.set_text(self.handles.status, &format!("Cannot look: {why}"))?;
        }
        Ok(())
    }

    const fn lists_recent(&self) -> bool {
        matches!(self.purpose, Purpose::One | Purpose::Several)
    }

    /// Finds out where to start, and what else there is to go to.
    fn begin(&mut self, program: &mut Program<M>, folder: Option<PathBuf>) -> Result<(), UiError> {
        let records = Arc::clone(&self.records);
        let with_recent = self.lists_recent();
        self.ask(program, move |asked| {
            let habit = records.habit();
            let places = Arc::new(records.places(with_recent));
            // What was remembered may be gone, or on a stick that is not here.
            let folders =
                [folder, habit.folder.clone(), std::env::current_dir().ok(), records.home.clone()];
            let mut listings = folders.into_iter().flatten().map(list);
            let listing = listings.find(|listing| listing.trouble.is_none());
            let listing = listing.unwrap_or_else(|| list(PathBuf::from("/")));
            Step::Begun(asked, Arc::new(listing), places, habit)
        })
    }

    /// Remembers the order, and the folder if there was an answer. Whether that works is no matter.
    fn keep_habit(&mut self, program: &Program<M>, folder: Option<&Path>) {
        let folder = folder.map(Path::to_owned).or_else(|| self.habit.folder.clone());
        let habit = Habit { folder, ..self.habit.clone() };
        let records = Arc::clone(&self.records);
        if !self.leaves_traces {
            return;
        }
        self.habits = self.habits.saturating_add(1);
        let (number, written) = (self.habits, Arc::clone(&self.written));
        in_background(program.keep_alive(), move || {
            // Threads need not come here in the order they were started in.
            let mut written = written.lock().unwrap_or_else(PoisonError::into_inner);
            if *written < number {
                *written = number;
                drop(records.keep_habit(&habit));
            }
        });
    }

    fn show_places(&mut self, ui: &mut Ui<M>, folders: &[Place]) -> Result<(), UiError> {
        let places = with_drives(folders, self.known_drives());
        let row = |place: &Place| match place {
            Place::Recent => ListRow::new(RECENT),
            Place::Folder { label, .. } | Place::Drive { label, .. } => ListRow::new(&**label),
        };
        let rows = places.iter().map(row).collect();
        self.places = places;
        ui.update_view(self.handles.places, |list| list.set_rows(rows))?;
        self.show_place(ui)
    }

    /// Whether the folder shown is a bookmark, and which place it is.
    fn show_place(&self, ui: &mut Ui<M>) -> Result<(), UiError> {
        let here = |place: &Place| match place {
            Place::Recent => self.listing.is_recent,
            Place::Folder { path, .. } => !self.listing.is_recent && *path == self.listing.folder,
            Place::Drive { .. } => false,
        };
        let place = self.places.iter().position(here);
        ui.update_view(self.handles.places, |list| list.stand_for(place))?;
        let is_bookmark = self.is_bookmark();
        ui.set_text(self.handles.bookmark, if is_bookmark { REMOVE } else { ADD })?;
        // One that is among the places anyway needs none.
        ui.set_enabled(self.handles.bookmark, is_bookmark || place.is_none())
    }

    fn is_bookmark(&self) -> bool {
        let is_here = |place: &Place| matches!(place, Place::Folder { path, is_bookmark: true, .. } if *path == self.listing.folder);
        !self.listing.is_recent && self.places.iter().any(is_here)
    }

    fn go(&mut self, program: &mut Program<M>, place: usize) -> Result<(), UiError> {
        match self.places.get(place).cloned() {
            Some(Place::Folder { path, .. }) => self.read(program, path),
            Some(Place::Drive { label, volume }) => self.mount(program, volume, label),
            Some(Place::Recent) => {
                let (records, folder) = (Arc::clone(&self.records), self.listing.folder.clone());
                self.leave(program, "Looking for them ...")?;
                self.ask(program, move |asked| {
                    Step::Read(asked, Arc::new(list_recent(records.recent_files(), folder)))
                })
            }
            None => Ok(()),
        }
    }

    fn bookmark(&self, program: &mut Program<M>) -> Result<(), UiError> {
        let (records, folder, add) =
            (Arc::clone(&self.records), self.listing.folder.clone(), !self.is_bookmark());
        let with_recent = self.lists_recent();
        self.aside(program, move || {
            let trouble = records.bookmark(&folder, add).err();
            let trouble = trouble.map(|why| format!("Cannot change the bookmarks: {why}"));
            Step::Placed(Arc::new(records.places(with_recent)), trouble)
        })
    }

    fn ask_for_name(&mut self, program: &mut Program<M>) -> Result<(), UiError> {
        let event = |step| (self.wrap)(FileEvent { dialog: self.number, step });
        let window = Window::new("New Folder").follows(self.window).modal().fixed();
        let opened = program.open(window, |ui| {
            let row = ui.add(ui.root(), Row::new())?;
            ui.add(row, Label::new("Name:"))?;
            let name = ui.add_expanding(row, Entry::new())?;
            let row = ui.add(ui.root(), Row::new())?;
            ui.add_expanding(row, Label::default())?;
            ui.add(row, Button::new("Cancel", event(Step::Move(0))).closes())?;
            let create = ui.add(row, Button::new("Create", event(Step::Create)).closes())?;
            ui.set_default(create)?;
            ui.focus(name)?;
            Ok(name)
        })?;
        self.naming = opened;
        Ok(())
    }

    fn create(&mut self, program: &mut Program<M>) -> Result<(), UiError> {
        let Some((window, entry)) = self.naming.take() else {
            return Ok(());
        };
        // It closes only after this.
        let Some(name) =
            program.window(window).map(|ui| ui.get(entry).map(|entry| entry.text().to_owned()))
        else {
            return Ok(());
        };
        let name = name?;
        if name.is_empty() || name.contains('/') || matches!(&*name, "." | "..") {
            let Some(ui) = program.window(self.window) else {
                return Ok(());
            };
            return ui.set_text(self.handles.status, "A folder cannot have that name.");
        }
        let folder = self.listing.folder.join(name);
        self.leave(program, "")?;
        self.ask(program, move |asked| {
            let listing = match std::fs::create_dir(&folder) {
                Ok(()) => list(folder),
                Err(why) => {
                    let trouble = Some(format!("{}: {why}", text_of(folder.as_os_str())));
                    Listing { folder, trouble, ..Listing::default() }
                }
            };
            Step::Read(asked, Arc::new(listing))
        })
    }

    /// Has a thread look at the selected file if it is a picture, unless one is still at another.
    fn preview(&mut self, program: &mut Program<M>) -> Result<(), UiError> {
        let Some(ui) = program.window(self.window) else {
            return Ok(());
        };
        let row = ui.view(self.handles.list)?.selected();
        let opens = matches!(self.purpose, Purpose::One | Purpose::Several);
        let is_shown = |item: &&Item| opens && is_picture(item);
        let item = row.and_then(|row| self.item(row)).filter(is_shown);
        let path = item.map(|item| self.path_of(item));
        if path == self.seen || self.is_looking {
            return Ok(());
        }
        self.seen.clone_from(&path);
        ui.set_image(self.handles.picture, framed(None))?;
        ui.set_text(self.handles.about, "")?;
        let Some(path) = path else {
            return Ok(());
        };
        self.is_looking = true;
        let fonts = Arc::clone(&self.fonts);
        self.aside(program, move || {
            let (image, about) = match see(&path, &fonts) {
                Ok((image, about)) => (Some(image), about),
                Err(why) => (None, why),
            };
            Step::Seen(path, image, about)
        })
    }

    /// Before going elsewhere: a name typed was meant here. One to save under goes along.
    fn leave(&self, program: &mut Program<M>, status: &str) -> Result<(), UiError> {
        let Some(ui) = program.window(self.window) else {
            return Ok(());
        };
        if self.purpose != Purpose::Save {
            ui.set_text(self.handles.name, "")?;
        }
        ui.set_text(self.handles.status, status)
    }

    /// Goes to a folder. What is shown stays until the new one has been read.
    fn read(&mut self, program: &mut Program<M>, folder: PathBuf) -> Result<(), UiError> {
        let status = format!("Reading {} ...", text_of(folder.as_os_str()));
        self.leave(program, &status)?;
        self.ask(program, move |asked| Step::Read(asked, Arc::new(list(folder))))
    }

    fn show(&mut self, ui: &mut Ui<M>, listing: Arc<Listing>) -> Result<(), UiError> {
        if let Some(trouble) = &listing.trouble {
            return ui.set_text(self.handles.status, trouble);
        }
        let cut = format!("Only {MAX_ENTRIES} of its files are listed.");
        ui.set_text(self.handles.status, if listing.is_cut { &cut } else { "" })?;
        // Those used lately are in the order of use.
        ui.set_enabled(self.handles.sort, !listing.is_recent)?;
        self.listing = listing;
        self.show_path(ui)?;
        self.show_place(ui)?;
        self.sift(ui)?;
        ui.update_view(self.handles.list, |list| list.select(0))
    }

    /// Lists what the filters let through, in the order wanted.
    fn sift(&mut self, ui: &mut Ui<M>) -> Result<(), UiError> {
        let hidden = ui.get(self.handles.hidden)?.is_on();
        let only = match self.handles.only {
            Some(only) if ui.get(only)?.is_on() => self.only.as_ref(),
            _ => None,
        };
        let before =
            ui.view(self.handles.list)?.selected().and_then(|row| self.rows.get(row)).copied();
        let wants_files = self.purpose != Purpose::Folder;
        let passes = |item: &Item| {
            let is_kind = only.is_none_or(|(_, ends)| item.is_folder || ends_in(&item.name, ends));
            is_kind && (wants_files || item.is_folder) && (hidden || !item.shown.starts_with('.'))
        };
        let items = &self.listing.items;
        let of = |number: &usize| items.get(*number);
        let numbers = (0..items.len()).filter(|number| of(number).is_some_and(passes));
        let mut rows: Vec<usize> = numbers.collect();
        if !self.listing.is_recent {
            // By name they are already, and stay so where they are the same in what counts more.
            match self.habit.by {
                By::Name => {}
                By::Size => rows.sort_by_key(|number| {
                    of(number).map(|item| Reverse(if item.is_folder { 0 } else { item.size }))
                }),
                By::Changed => {
                    rows.sort_by_key(|number| of(number).map(|item| Reverse(item.changed)));
                }
            }
            rows.sort_by_key(|number| of(number).is_some_and(|item| !item.is_folder));
        }
        let shown = rows.iter().filter_map(of).map(row_of).collect();
        let opens = matches!(self.purpose, Purpose::One | Purpose::Several);
        let has_pictures = opens && rows.iter().filter_map(of).any(is_picture);
        let now = before.and_then(|before| rows.iter().position(|&number| number == before));
        self.rows = rows;
        ui.set_visible(self.handles.preview, has_pictures)?;
        ui.update_view(self.handles.list, |list| {
            let response = list.set_rows(shown);
            if let Some(row) = now {
                drop(list.select(row));
            }
            response
        })
    }

    /// Where an item is.
    fn path_of(&self, item: &Item) -> PathBuf {
        item.of.as_ref().unwrap_or(&self.listing.folder).join(&item.name)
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
        let path = self.path_of(item);
        if item.is_folder {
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
        } else if self.purpose == Purpose::Folder && text.is_empty() {
            let folder = self.listing.folder.clone();
            // Until the first one is read there is none.
            if folder.as_os_str().is_empty() {
                return Ok(FileAnswer::Waiting);
            }
            return Ok(self.open(program, vec![folder]));
        } else if text.is_empty() {
            let rows = ui.view(self.handles.list)?.chosen();
            if let [row] = rows[..] {
                return self.row(program, row);
            }
            let files = rows.iter().filter_map(|&row| self.item(row));
            let files = files.filter(|item| !item.is_folder);
            let paths: Vec<_> = files.map(|item| self.path_of(item)).collect();
            if paths.is_empty() {
                return Ok(FileAnswer::Waiting);
            }
            return Ok(self.open(program, paths));
        } else if let Some(row) = self.row_of(&text).filter(|_| is_name) {
            return self.row(program, row);
        }
        let path = resolve(&self.listing.folder, &text, self.records.home.as_deref());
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
            Found::File if self.purpose == Purpose::Folder => format!("{shown} is no folder."),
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

    /// Remembers what was answered.
    fn answered(&mut self, program: &Program<M>, paths: &[PathBuf]) {
        if self.purpose == Purpose::Folder {
            self.keep_habit(program, paths.first().map(|path| &**path));
            return;
        }
        self.keep_habit(program, paths.first().and_then(|path| path.parent()));
        let (records, paths) = (Arc::clone(&self.records), paths.to_vec());
        if self.leaves_traces {
            in_background(program.keep_alive(), move || drop(records.use_files(&paths)));
        }
    }

    fn open(&mut self, program: &mut Program<M>, paths: Vec<PathBuf>) -> FileAnswer {
        self.answered(program, &paths);
        program.close(self.window);
        FileAnswer::Open(paths)
    }

    fn save(&mut self, program: &mut Program<M>, path: PathBuf, replaces: bool) -> FileAnswer {
        self.answered(program, std::slice::from_ref(&path));
        program.close(self.window);
        FileAnswer::Save { path, replaces }
    }
}

/// What the root is called, in the path and among the places.
const ROOT: &str = "File System";

/// The folders down to `deep`: from home if it is in there, else from the root.
fn crumbs(deep: &Path, home: Option<&Path>) -> Vec<(String, Option<PathBuf>)> {
    let home = home.filter(|home| home.parent().is_some() && deep.starts_with(home));
    let mut crumbs = Vec::new();
    for path in deep.ancestors() {
        let label = path.file_name().map_or_else(|| ROOT.to_owned(), text_of);
        crumbs.push((label, Some(path.to_owned())));
        if Some(path) == home {
            break;
        }
    }
    crumbs.reverse();
    crumbs
}

/// What the files used lately are called.
const RECENT: &str = "Recent Files";

/// Does something that nobody waits for. Many a program ends with the answer: not before this is done.
fn in_background(alive: KeepAlive, work: impl FnOnce() + Send + 'static) {
    let work = move || {
        work();
        drop(alive);
    };
    // Without a thread it is not done, as it would not be without a disk.
    drop(std::thread::Builder::new().name(String::from("files")).spawn(work));
}

fn row_of(item: &Item) -> ListRow {
    let row = if item.is_folder {
        ListRow::new(format!("{}/", item.shown)).bold()
    } else if let Some(of) = &item.of {
        ListRow::new(&*item.shown).detail(text_of(of.as_os_str()))
    } else {
        ListRow::new(&*item.shown).detail(size_text(item.size))
    };
    row.last_detail(&*item.date)
}

fn is_picture(item: &Item) -> bool {
    let is = |end: &OsStr| PICTURES.iter().any(|picture| end.eq_ignore_ascii_case(picture));
    !item.is_folder && item.size <= MAX_PREVIEW && Path::new(&item.name).extension().is_some_and(is)
}

/// Reads a picture as large as the room for it, and says how large it is. On a thread.
fn see(path: &Path, fonts: &DrawingFonts) -> Result<(Arc<Image>, String), String> {
    let read = || {
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path)?;
        file.take(MAX_PREVIEW).read_to_end(&mut bytes).map(|_| bytes)
    };
    // It was a regular file when it was listed.
    let bytes = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => read().map_err(|why| why.to_string())?,
        _ => return Err(String::from("It is gone.")),
    };
    let file = ImageFile::new(&bytes).map_err(|why| why.to_string())?;
    let size = file.size();
    let image = file.read(PREVIEW, fonts).map_err(|why| why.to_string())?.image;
    Ok((Arc::new(image), format!("{} \u{d7} {}", size.w(), size.h())))
}

/// A picture in the middle of the room for one, so that nothing moves when another comes.
fn framed(image: Option<&Image>) -> Image {
    /// Shows what is behind it.
    const CLEAR: [u8; 4] = [0; 4];
    let side = |side: i32| usize::try_from(side).unwrap_or(0);
    let (width, height) = (side(PREVIEW.w()), side(PREVIEW.h()));
    let clear = |count: usize| std::iter::repeat_n(CLEAR, count);
    let mut pixels: Vec<[u8; 4]> = Vec::with_capacity(width.saturating_mul(height));
    if let Some(image) = image.map(|image| image.fitted(PREVIEW)) {
        let (w, h) = (side(image.size().w()), side(image.size().h()));
        let left = width.saturating_sub(w) / 2;
        pixels.extend(clear((height.saturating_sub(h) / 2).saturating_mul(width)));
        for row in image.pixels().chunks(w.max(1)) {
            pixels.extend(clear(left).chain(row.iter().copied()));
            pixels.extend(clear(width.saturating_sub(w).saturating_sub(left)));
        }
    }
    let missing = width.saturating_mul(height).saturating_sub(pixels.len());
    pixels.extend(clear(missing));
    Image::new(PREVIEW, pixels).unwrap_or_default()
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
    date(&mut items);
    items
        .sort_by_cached_key(|item| (!item.is_folder, item.shown.to_lowercase(), item.name.clone()));
    Listing { folder, items, is_cut, ..Listing::default() }
}

/// Puts the times into words.
fn date(items: &mut [Item]) {
    let times: Vec<i64> = items.iter().map(|item| item.changed).collect();
    for (item, date) in items.iter_mut().zip(records::dates(&times, false)) {
        item.date = date;
    }
}

/// Finds the files used lately that are still there. On a thread.
fn list_recent(files: Vec<PathBuf>, folder: PathBuf) -> Listing {
    let found = files.into_iter().filter_map(|path| {
        let item = item(path.file_name()?.to_owned(), &std::fs::metadata(&path).ok()?)?;
        let item = Item { of: path.parent().map(Path::to_owned), ..item };
        (!item.is_folder).then_some(item)
    });
    let mut items: Vec<_> = found.collect();
    date(&mut items);
    Listing { folder, items, is_recent: true, ..Listing::default() }
}

fn item(name: OsString, meta: &Metadata) -> Option<Item> {
    let shown = text_of(&name);
    let is_folder = meta.is_dir();
    let (size, changed) = (meta.len(), meta.mtime());
    let item = Item { name, shown, is_folder, size, changed, date: String::new(), of: None };
    (is_folder || meta.is_file()).then_some(item)
}

#[cfg(test)]
mod tests;
