//! The file dialog on real folders, without a display.

use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::UnixListener;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Button as MouseButton, Canvas, Event, Point};
use paranoid_ui_text::TextSize;

use super::*;
use crate::fonts::{FontFiles, Fonts};
use crate::program::App;
use crate::theme::CLASSIC;

mod drives;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SHIFT: Modifiers = Modifiers { shift: true, ..PLAIN };
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };

/// Far longer than a folder of the test's own takes to read.
const PATIENCE: Duration = Duration::from_secs(20);

/// A folder of the test's own, removed at its end.
pub(super) struct Folder(pub(super) PathBuf);

impl Folder {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        // A run that was stopped leaves its folders, and its number is given out again some day.
        let path = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let name = format!("paranoid-ui-files-{}-{number}", std::process::id());
            let path = std::env::temp_dir().join(name);
            match fs::create_dir(&path) {
                Ok(()) => break path,
                Err(why) => assert_eq!(why.kind(), std::io::ErrorKind::AlreadyExists),
            }
        };
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn folder() -> Folder {
    let folder = Folder::new();
    let path = &folder.0;
    for name in ["sub", "Zoo", "sub/deep"] {
        fs::create_dir(path.join(name)).unwrap();
    }
    for name in ["b.md", "A.MD", "c.txt", ".hidden.md", "sub/inner.md"] {
        fs::write(path.join(name), name).unwrap();
    }
    folder
}

/// An application that keeps one file dialog, and its answers.
#[derive(Default)]
struct Asking {
    dialog: Option<FileDialog<FileEvent>>,
    answers: Vec<FileAnswer>,
}

impl App for Asking {
    type Message = FileEvent;

    fn update(
        &mut self,
        program: &mut Program<FileEvent>,
        _from: Option<WindowId>,
        event: FileEvent,
    ) -> Result<(), UiError> {
        let Some(dialog) = &mut self.dialog else {
            return Ok(());
        };
        let answer = dialog.update(program, event)?;
        if answer != FileAnswer::Waiting {
            self.answers.push(answer);
            self.dialog = None;
        }
        Ok(())
    }
}

struct Desk {
    program: Program<FileEvent>,
    app: Asking,
    parent: WindowId,
    /// Where the user's own things are.
    user: Records,
    /// Removed once the desk is gone.
    home: Option<Folder>,
}

/// What is still being written would make the folder again after it was removed.
impl Drop for Desk {
    fn drop(&mut self) {
        for window in self.program.windows() {
            self.program.close(window);
        }
        let start = Instant::now();
        while self.program.is_held() && start.elapsed() < PATIENCE {
            std::thread::yield_now();
        }
    }
}

/// A user with a home and nothing in it.
fn user(home: &Folder) -> Records {
    let at = |name: &str| Some(home.0.join(name));
    Records {
        home: Some(home.0.clone()),
        config: at("config"),
        data: at("data"),
        state: at("state"),
        ..Records::default()
    }
}

impl Desk {
    fn new(request: FileRequest) -> Self {
        let home = Folder::new();
        let mut desk = Self::of(request, user(&home));
        desk.home = Some(home);
        desk
    }

    fn of(request: FileRequest, user: Records) -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, CLASSIC).unwrap();
        let parent = program.open(Window::new("Parent"), |_| Ok(())).unwrap().unwrap().0;
        let request = request.follows(parent);
        let dialog = request.start_with(&mut program, |event| event, user.clone()).unwrap();
        let mut desk =
            Self { program, app: Asking { dialog, answers: Vec::new() }, parent, user, home: None };
        desk.wait_for(|desk| {
            !desk.app.dialog.as_ref().unwrap().listing.folder.as_os_str().is_empty()
        });
        desk
    }

    /// The window opened last.
    fn top(&self) -> WindowId {
        *self.program.windows().last().unwrap()
    }

    /// Lets threads answer until something is so.
    fn wait_for(&mut self, is_so: impl Fn(&mut Self) -> bool) {
        let start = Instant::now();
        while !is_so(self) {
            assert!(start.elapsed() < PATIENCE, "it never came: {}", self.see());
            self.program.take_inbox(&mut self.app).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn key(&mut self, key: Key, held: Modifiers) {
        let top = self.top();
        self.program.window(top).unwrap().layout(SIZE);
        self.program.event(&mut self.app, top, Event::Key(key, held), None).unwrap();
    }

    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            self.key(if c == '\n' { Key::Enter } else { Key::Char(c) }, PLAIN);
        }
    }

    /// What the dialog shows: the folder, the rows with a star at those selected, the name and what it
    /// says below.
    fn see(&mut self) -> String {
        let Some(dialog) = &self.app.dialog else {
            return String::from("closed");
        };
        let handles = &dialog.handles;
        let ui = self.program.window(dialog.window).unwrap();
        let chosen = ui.view(handles.list).unwrap().chosen();
        let row = |row: usize| {
            let item = dialog.item(row).unwrap();
            let end = if item.is_folder { "/" } else { "" };
            format!("{}{end}{}", item.shown, if chosen.contains(&row) { "*" } else { "" })
        };
        let rows: Vec<String> = (0..dialog.rows.len()).map(row).collect();
        let folder = dialog.listing.folder.file_name().unwrap_or_default().to_string_lossy();
        let name = ui.get(handles.name).unwrap().text().to_owned();
        let status = ui.get(handles.status).unwrap().text.clone();
        format!("{folder}|{}|{name}|{status}", rows.join(" "))
    }

    /// The same without the folder, whose name is another for each test.
    fn rows(&mut self) -> String {
        self.see().split_once('|').unwrap().1.to_owned()
    }

    fn wait_to_see(&mut self, what: &str) {
        self.wait_for(|desk| desk.rows() == what);
    }

    fn answer(&mut self) -> FileAnswer {
        self.wait_for(|desk| !desk.app.answers.is_empty());
        assert_eq!(self.program.windows(), [self.parent], "the dialog is gone");
        self.app.answers.pop().unwrap()
    }
}

fn opening(folder: &Folder) -> FileRequest {
    FileRequest::open().folder(&folder.0).only("Markdown files", &["md"])
}

#[test]
fn it_lists_folders_first_and_one_kind_of_file_until_told_otherwise() {
    let folder = folder();
    let mut desk = Desk::new(opening(&folder));
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md||");
    desk.key(Key::Char('o'), ALT);
    // The letter is nobody's: only `i` is.
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md||");
    desk.key(Key::Char('i'), ALT);
    assert_eq!(desk.rows(), "sub/* Zoo/ .hidden.md A.MD b.md||");
    let dialog = desk.app.dialog.as_mut().unwrap();
    let ui = desk.program.window(dialog.window).unwrap();
    ui.set_on(dialog.handles.only.unwrap(), false).unwrap();
    dialog.sift(ui).unwrap();
    assert_eq!(desk.rows(), "sub/* Zoo/ .hidden.md A.MD b.md c.txt||");
}

#[test]
fn the_keyboard_goes_through_folders_and_opens_a_file() {
    let folder = folder();
    let mut desk = Desk::new(opening(&folder));
    desk.keys("\n");
    desk.wait_to_see("deep/* inner.md||");
    desk.key(Key::Backspace, PLAIN);
    desk.wait_to_see("sub/* Zoo/ A.MD b.md||");
    // Letters go to the name, and select what starts with them, whatever their case.
    desk.keys("a");
    assert_eq!(desk.rows(), "sub/ Zoo/ A.MD* b.md|a|");
    desk.key(Key::Down, PLAIN);
    assert_eq!(desk.rows(), "sub/ Zoo/ A.MD b.md*|a|");
    desk.key(Key::Up, PLAIN);
    desk.keys("\n");
    assert_eq!(desk.answer(), FileAnswer::Open(vec![folder.0.join("A.MD")]));
}

#[test]
fn a_path_may_be_typed_and_one_that_is_not_there_is_said_so() {
    let folder = folder();
    let mut desk = Desk::new(opening(&folder));
    desk.keys("sub/none\n");
    desk.wait_to_see("sub/* Zoo/ A.MD b.md|sub/none|There is no none.");
    let dialog = desk.app.dialog.as_ref().unwrap();
    let (window, name) = (dialog.window, dialog.handles.name);
    desk.program.window(window).unwrap().set_text(name, "").unwrap();
    desk.keys("sub/../sub/\n");
    desk.wait_to_see("deep/* inner.md||");
    assert_eq!(desk.app.dialog.as_ref().unwrap().listing.folder, folder.0.join("sub"));
    // What the filter hides can still be named.
    desk.keys("../c.txt\n");
    assert_eq!(desk.answer(), FileAnswer::Open(vec![folder.0.join("c.txt")]));
}

#[test]
fn several_files_are_opened_together_and_folders_among_them_left_out() {
    let folder = folder();
    let mut desk = Desk::new(FileRequest::open_several().folder(&folder.0));
    desk.key(Key::Char('a'), CTRL);
    assert_eq!(desk.rows(), "sub/* Zoo/* A.MD* b.md* c.txt*||");
    desk.key(Key::End, PLAIN);
    desk.key(Key::Up, SHIFT);
    assert_eq!(desk.rows(), "sub/ Zoo/ A.MD b.md* c.txt*||");
    desk.key(Key::Home, SHIFT);
    let accept = Step::Accept;
    let dialog = desk.app.dialog.as_ref().unwrap().number;
    desk.program.proxy().send(FileEvent { dialog, step: accept }).unwrap();
    let files = ["A.MD", "b.md", "c.txt"].map(|name| folder.0.join(name));
    assert_eq!(desk.answer(), FileAnswer::Open(files.to_vec()));
}

#[test]
fn only_what_can_be_read_like_a_file_is_offered() {
    let folder = folder();
    let socket = folder.0.join("socket");
    let _listener = UnixListener::bind(&socket).unwrap();
    std::os::unix::fs::symlink("/dev/null", folder.0.join("null")).unwrap();
    std::os::unix::fs::symlink("b.md", folder.0.join("link")).unwrap();
    std::os::unix::fs::symlink("nowhere", folder.0.join("broken")).unwrap();
    let mut desk = Desk::new(FileRequest::open().folder(&folder.0));
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md c.txt link||");
    desk.keys("socket\n");
    desk.wait_for(|desk| desk.see().ends_with("|socket is no file that can be used."));
}

#[test]
fn a_name_that_is_no_text_is_opened_as_it_is() {
    let folder = folder();
    let odd = folder.0.join(OsStr::from_bytes(b"\xff\n.md"));
    fs::write(&odd, "").unwrap();
    let mut desk = Desk::new(opening(&folder));
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md \u{fffd}\u{fffd}.md||");
    desk.key(Key::End, PLAIN);
    desk.keys("\n");
    assert_eq!(desk.answer(), FileAnswer::Open(vec![odd]));
}

#[test]
fn a_folder_that_cannot_be_read_is_said_so_and_the_old_one_stays() {
    let folder = folder();
    let mut desk = Desk::new(opening(&folder));
    let gone = folder.0.join("sub");
    fs::remove_dir_all(&gone).unwrap();
    desk.keys("\n");
    desk.wait_for(|desk| desk.see().contains("No such file"));
    assert!(desk.rows().starts_with("sub/* Zoo/ A.MD b.md||"));
}

#[test]
fn saving_asks_before_it_replaces_a_file() {
    let folder = folder();
    let request = || FileRequest::save("new.md").folder(&folder.0);
    let mut desk = Desk::new(request());
    // The name is selected up to its extension, so typing replaces that.
    desk.keys("b");
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md c.txt|b.md|");
    desk.keys("\n");
    desk.wait_for(|desk| desk.program.windows().len() == 3);
    // Enter is no.
    desk.keys("\n");
    assert_eq!(desk.program.windows().len(), 2);
    desk.keys("\n");
    desk.wait_for(|desk| desk.program.windows().len() == 3);
    desk.key(Key::Char('r'), ALT);
    let path = folder.0.join("b.md");
    assert_eq!(desk.answer(), FileAnswer::Save { path, replaces: true });
    assert_eq!(fs::read(folder.0.join("b.md")).unwrap(), b"b.md", "it touches nothing itself");
    let mut desk = Desk::new(request());
    desk.keys("\n");
    let path = folder.0.join("new.md");
    assert_eq!(desk.answer(), FileAnswer::Save { path, replaces: false });
}

#[test]
fn saving_needs_a_name_and_a_folder_for_it() {
    let folder = folder();
    let mut desk = Desk::new(FileRequest::save("").folder(&folder.0));
    desk.keys("\n");
    assert!(desk.rows().ends_with("||It needs a name."));
    desk.keys("none/x\n");
    desk.wait_for(|desk| desk.see().ends_with("|There is no folder for x."));
    let dialog = desk.app.dialog.as_ref().unwrap();
    let (window, name) = (dialog.window, dialog.handles.name);
    desk.program.window(window).unwrap().set_text(name, "").unwrap();
    // A folder is gone to.
    desk.keys("sub\n");
    desk.wait_to_see("deep/* inner.md||");
}

#[test]
fn closing_it_is_no_answer_and_what_comes_late_is_not_heard() {
    let folder = folder();
    let mut desk = Desk::new(opening(&folder));
    let old = desk.app.dialog.as_ref().unwrap().number;
    desk.key(Key::Escape, PLAIN);
    assert_eq!(desk.answer(), FileAnswer::Cancelled);
    let request = opening(&folder).follows(desk.parent);
    let user = desk.user.clone();
    desk.app.dialog = request.start_with(&mut desk.program, |event| event, user).unwrap();
    desk.wait_to_see("sub/* Zoo/ A.MD b.md||");
    // Of the one before, and of this one before its last question.
    desk.program.proxy().send(FileEvent { dialog: old, step: Step::Closed }).unwrap();
    let late = Listing { folder: PathBuf::from("/late"), ..Listing::default() };
    let dialog = desk.app.dialog.as_ref().unwrap().number;
    let step = Step::Read(0, Arc::new(late));
    desk.program.proxy().send(FileEvent { dialog, step }).unwrap();
    desk.program.take_inbox(&mut desk.app).unwrap();
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md||");
    assert_eq!(desk.app.answers, Vec::new());
}

#[test]
fn sizes_are_short() {
    let shown = [0, 1023, 1024, 1536, 10_239, 10_240, 5 << 20, 3 << 40].map(size_text);
    let wanted = ["0 B", "1023 B", "1.0 KiB", "1.5 KiB", "9.9 KiB", "10 KiB", "5.0 MiB"];
    assert_eq!(shown[..7], wanted);
    assert_eq!(shown[7], "3.0 TiB");
}

#[test]
fn what_is_typed_is_a_path_from_the_folder_or_home() {
    let path = |text| resolve(Path::new("/a"), text, Some(Path::new("/home/x")));
    assert_eq!(path("b c"), Path::new("/a/b c"));
    assert_eq!(path("/etc"), Path::new("/etc"));
    assert_eq!(path("~"), Path::new("/home/x"));
    assert_eq!(path("~//b"), Path::new("/home/x/b"));
    assert_eq!(path("~b"), Path::new("/a/~b"));
    assert_eq!(resolve(Path::new("/a"), "~/b", None), Path::new("/a/~/b"));
    assert_eq!(plain(PathBuf::from("/a//b/./c/")), Path::new("/a/b/c"));
}

#[test]
fn a_name_cannot_hide_what_it_is() {
    assert_eq!(text_of(OsStr::new("a\u{202e}gpj.exe\n")), "a\u{fffd}gpj.exe\u{fffd}");
}

/// Presses a button or toggle by its middle.
fn click<W>(desk: &mut Desk, id: impl Fn(&Handles<FileEvent>) -> Id<W>) {
    let dialog = desk.app.dialog.as_ref().unwrap();
    let (window, id) = (dialog.window, id(&dialog.handles));
    let ui = desk.program.window(window).unwrap();
    ui.layout(SIZE);
    let rect = ui.rect(id).unwrap();
    let at = Point::new(rect.center(0), rect.middle(0));
    for event in
        [Event::Pressed(at, MouseButton::Left, PLAIN, 0), Event::Released(at, MouseButton::Left)]
    {
        desk.program.event(&mut desk.app, window, event, None).unwrap();
    }
}

fn send(desk: &Desk, step: Step) {
    let dialog = desk.app.dialog.as_ref().unwrap().number;
    desk.program.proxy().send(FileEvent { dialog, step }).unwrap();
}

/// Lays the dialog out as wide as this, and says what its path shows.
fn path(desk: &mut Desk, width: i32) -> String {
    let dialog = desk.app.dialog.as_ref().unwrap();
    let ui = desk.program.window(dialog.window).unwrap();
    ui.layout(Size::new(width, SIZE.h()));
    ui.view(dialog.handles.path).unwrap().labels().join(" ")
}

/// Clicks a button of the path, as it was laid out last.
fn click_path(desk: &mut Desk, label: &str) {
    let dialog = desk.app.dialog.as_ref().unwrap();
    let window = dialog.window;
    let ui = desk.program.window(window).unwrap();
    let bar = ui.rect(dialog.handles.path).unwrap();
    let part = ui.view(dialog.handles.path).unwrap().place_of(label).unwrap();
    let part = part.moved(bar.x(), bar.y());
    assert!(part.h() > 15, "as high as the buttons beside it");
    let at = Point::new(part.center(0), part.middle(0));
    for event in
        [Event::Pressed(at, MouseButton::Left, PLAIN, 0), Event::Released(at, MouseButton::Left)]
    {
        desk.program.event(&mut desk.app, window, event, None).unwrap();
    }
}

#[test]
fn the_path_starts_at_home_or_at_the_root() {
    let labels = |deep: &str, home: &str| {
        let crumbs = crumbs(Path::new(deep), Some(Path::new(home)));
        crumbs.into_iter().map(|(label, _)| label).collect::<Vec<_>>().join("|")
    };
    assert_eq!(labels("/home/me/a/b", "/home/me"), "me|a|b");
    assert_eq!(labels("/home/me", "/home/me"), "me");
    assert_eq!(labels("/home/me2/a", "/home/me"), "File System|home|me2|a");
    assert_eq!(labels("/home/me", "/"), "File System|home|me");
    assert_eq!(labels("/", "/home/me"), "File System");
}

#[test]
fn the_path_goes_up_and_down_again() {
    let home = folder();
    let name = home.0.file_name().unwrap().to_str().unwrap().to_owned();
    let deep = home.0.join("sub/deep");
    let mut desk = Desk::of(FileRequest::open().folder(&deep), user(&home));
    assert_eq!(path(&mut desk, 900), format!("{name} sub [deep]"));
    click_path(&mut desk, "sub");
    desk.wait_to_see("deep/* inner.md||");
    assert_eq!(path(&mut desk, 900), format!("{name} [sub] deep"), "the way back stays");
    click_path(&mut desk, "deep");
    desk.wait_to_see("||");
    // Elsewhere it is another path.
    click_path(&mut desk, &name);
    desk.wait_to_see("sub/* Zoo/ A.MD b.md c.txt||");
    desk.key(Key::Down, PLAIN);
    desk.keys("\n");
    desk.wait_to_see("||");
    assert_eq!(path(&mut desk, 900), format!("{name} [Zoo]"));
    // The files used lately are in no folder.
    go(&desk, 0);
    desk.wait_for(|desk| desk.app.dialog.as_ref().unwrap().listing.is_recent);
    assert_eq!(path(&mut desk, 900), "[Recent Files]");
    click_path(&mut desk, "Recent Files");
    assert_eq!(path(&mut desk, 900), "[Recent Files]");
}

#[test]
fn folders_that_the_path_has_no_room_for_are_in_a_menu() {
    let home = folder();
    let deep = home.0.join("sub/deep");
    let mut desk = Desk::of(FileRequest::open().folder(&deep), user(&home));
    let widths = (300..900).rev().step_by(10);
    let mut paths = widths.map(|width| path(&mut desk, width));
    let cut = paths.find(|path| path.starts_with('\u{2026}')).unwrap();
    assert!(cut.ends_with("[deep]"), "{cut}");
    click_path(&mut desk, "\u{2026}");
    // The first in it is home.
    desk.key(Key::Down, PLAIN);
    desk.keys("\n");
    desk.wait_to_see("sub/* Zoo/ A.MD b.md c.txt||");
}

#[test]
fn a_place_that_is_there_anyway_needs_no_bookmark() {
    let home = folder();
    let can = |desk: &mut Desk| {
        let dialog = desk.app.dialog.as_ref().unwrap();
        let ui = desk.program.window(dialog.window).unwrap();
        ui.tree.get(dialog.handles.bookmark.raw).unwrap().enabled
    };
    let mut desk = Desk::of(FileRequest::open().folder(&home.0), user(&home));
    assert!(!can(&mut desk), "home");
    desk.keys("\n");
    desk.wait_to_see("deep/* inner.md||");
    assert!(can(&mut desk));
}

#[test]
fn a_place_is_lit_only_while_it_is_the_one_shown() {
    let home = folder();
    let mut desk = Desk::of(FileRequest::choose_folder().folder(&home.0), user(&home));
    let is_lit = |desk: &mut Desk| {
        let places = desk.app.dialog.as_ref().unwrap().handles.places;
        let top = desk.top();
        let ui = desk.program.window(top).unwrap();
        ui.layout(SIZE);
        let first = ui.rect(places).unwrap();
        let mut canvas = Canvas::new(SIZE).unwrap();
        ui.paint(&mut canvas);
        let color = canvas.pixel(first.right() - 8, first.y() + 8).unwrap();
        assert!([CLASSIC.view, CLASSIC.selected_inactive].contains(&color), "{color:?}");
        color == CLASSIC.selected_inactive
    };
    assert!(is_lit(&mut desk), "home");
    desk.keys("\n");
    desk.wait_to_see("deep/*||");
    assert!(!is_lit(&mut desk));
    desk.key(Key::Backspace, PLAIN);
    desk.wait_to_see("sub/* Zoo/||");
    assert!(is_lit(&mut desk));
}

/// Goes to a place by its number, as a click does.
fn go(desk: &Desk, place: usize) {
    send(desk, Step::Go(place));
}

#[test]
fn files_are_sorted_as_wished_and_folders_stay_first() {
    let folder = folder();
    for (name, size, days) in [("b.md", 5, 3), ("A.MD", 9, 1), ("c.txt", 1, 2)] {
        fs::write(folder.0.join(name), vec![b'x'; size]).unwrap();
        let time = std::time::UNIX_EPOCH + Duration::from_secs(days * 86_400);
        fs::File::options()
            .append(true)
            .open(folder.0.join(name))
            .unwrap()
            .set_modified(time)
            .unwrap();
    }
    let home = Folder::new();
    let request = || FileRequest::open().folder(&folder.0);
    let mut desk = Desk::of(request(), user(&home));
    desk.key(Key::End, PLAIN);
    assert_eq!(desk.rows(), "sub/ Zoo/ A.MD b.md c.txt*||");
    click(&mut desk, |handles| handles.sort);
    assert!(desk.rows().ends_with("b.md c.txt* A.MD||"), "the newest first, and the same selected");
    let date = |desk: &Desk| {
        let dialog = desk.app.dialog.as_ref().unwrap();
        dialog.item(4).unwrap().date.clone()
    };
    assert!(date(&desk).starts_with("1970-01-0"), "{}", date(&desk));
    click(&mut desk, |handles| handles.sort);
    assert_eq!(desk.rows(), "sub/ Zoo/ A.MD b.md c.txt*||", "the largest first");
    let label = |desk: &mut Desk| {
        let dialog = desk.app.dialog.as_ref().unwrap();
        let ui = desk.program.window(dialog.window).unwrap();
        ui.get(dialog.handles.sort).unwrap().text.clone()
    };
    assert_eq!(label(&mut desk), "\u{2193}Size");
    // The next dialog of this program is as this one was left.
    let user = desk.user.clone();
    desk.wait_for(|_| user.habit().by == By::Size);
    let mut desk = Desk::of(request(), user);
    assert_eq!(label(&mut desk), "\u{2193}Size");
    click(&mut desk, |handles| handles.sort);
    assert_eq!(label(&mut desk), "\u{2191}Name");
}

#[test]
fn it_starts_where_the_last_answer_was_unless_that_is_gone() {
    let folder = folder();
    let home = Folder::new();
    let user = user(&home);
    let mut desk = Desk::of(opening(&folder), user.clone());
    desk.keys("sub/inner.md\n");
    let inner = folder.0.join("sub/inner.md");
    assert_eq!(desk.answer(), FileAnswer::Open(vec![inner.clone()]));
    desk.wait_for(|_| user.habit().folder.is_some() && !user.recent_files().is_empty());
    assert_eq!(user.recent_files(), [inner]);
    let mut desk = Desk::of(FileRequest::open(), user.clone());
    assert_eq!(desk.see(), "sub|deep/* inner.md||");
    // The program that asks knows better.
    let mut desk = Desk::of(opening(&folder), user.clone());
    assert_eq!(desk.rows(), "sub/* Zoo/ A.MD b.md||");
    // Files used lately, wherever they are. `Up` goes back to the folder.
    go(&desk, 0);
    desk.wait_to_see("inner.md*||");
    desk.key(Key::Backspace, PLAIN);
    desk.wait_to_see("sub/* Zoo/ A.MD b.md||");
    go(&desk, 0);
    desk.wait_to_see("inner.md*||");
    desk.keys("\n");
    assert_eq!(desk.answer(), FileAnswer::Open(vec![folder.0.join("sub/inner.md")]));
    fs::remove_dir_all(folder.0.join("sub")).unwrap();
    let desk = Desk::of(FileRequest::open(), user);
    let here = std::env::current_dir().unwrap();
    assert_eq!(desk.app.dialog.as_ref().unwrap().listing.folder, here);
}

#[test]
fn a_private_request_leaves_nothing_behind() {
    let folder = folder();
    let home = Folder::new();
    let mut desk = Desk::of(opening(&folder).private(), user(&home));
    click(&mut desk, |handles| handles.sort);
    desk.keys("b.md\n");
    assert_eq!(desk.answer(), FileAnswer::Open(vec![folder.0.join("b.md")]));
    // Far longer than writing takes.
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(fs::read_dir(&home.0).unwrap().count(), 0);
}

#[test]
fn a_folder_is_chosen_by_going_there_and_may_be_new() {
    let folder = folder();
    let mut desk = Desk::new(FileRequest::choose_folder().folder(&folder.0));
    assert_eq!(desk.rows(), "sub/* Zoo/||", "no files");
    desk.keys("b.md\n");
    desk.wait_to_see("sub/* Zoo/|b.md|b.md is no folder.");
    for name in ["a/b", "..", "sub", "new"] {
        desk.key(Key::Char('w'), ALT);
        desk.keys(name);
        desk.keys("\n");
        assert_eq!(desk.program.windows().len(), 2, "it has closed");
        match name {
            "new" => desk.wait_for(|desk| desk.see().starts_with("new||")),
            "sub" => desk.wait_for(|desk| desk.see().contains("exists")),
            _ => assert!(desk.see().ends_with("A folder cannot have that name.")),
        }
    }
    send(&desk, Step::Accept);
    assert_eq!(desk.answer(), FileAnswer::Open(vec![folder.0.join("new")]));
}

#[test]
fn the_button_adds_this_folder_to_the_bookmarks_and_takes_it_away() {
    let folder = folder();
    let mut desk = Desk::new(opening(&folder));
    let count = |desk: &Desk| desk.app.dialog.as_ref().unwrap().places.len();
    let before = count(&desk);
    click(&mut desk, |handles| handles.bookmark);
    desk.wait_for(|desk| count(desk) == before + 1);
    send(&desk, Step::Row(0));
    desk.wait_to_see("deep/* inner.md||");
    go(&desk, before);
    desk.wait_to_see("sub/* Zoo/ A.MD b.md||");
    click(&mut desk, |handles| handles.bookmark);
    desk.wait_for(|desk| count(desk) == before);
}

#[test]
fn a_picture_is_shown_before_it_is_opened() {
    let folder = folder();
    let picture = include_bytes!("../../../../fixtures/images/wide.png");
    fs::write(folder.0.join("p.PNG"), picture).unwrap();
    fs::write(folder.0.join("q.png"), "no picture").unwrap();
    let mut desk = Desk::new(FileRequest::open().folder(&folder.0));
    let about = |desk: &mut Desk| {
        let dialog = desk.app.dialog.as_ref().unwrap();
        let ui = desk.program.window(dialog.window).unwrap();
        ui.get(dialog.handles.about).unwrap().text.clone()
    };
    desk.key(Key::End, PLAIN);
    desk.wait_for(|desk| !about(desk).is_empty());
    assert!(!about(&mut desk).contains('\u{d7}'));
    desk.key(Key::Up, PLAIN);
    let size = ImageFile::new(picture).unwrap().size();
    desk.wait_for(|desk| about(desk) == format!("{} \u{d7} {}", size.w(), size.h()));
    desk.key(Key::Up, PLAIN);
    assert_eq!(about(&mut desk), "");
}

#[test]
fn a_preview_is_in_the_middle_of_its_room() {
    let red = [255, 0, 0, 255];
    let framed = framed(Image::new(Size::new(1, 3), vec![red; 3]).as_ref());
    let width = usize::try_from(PREVIEW.w()).unwrap();
    let is_red = framed.pixels().iter().enumerate().filter(|(_, pixel)| **pixel == red);
    let places: Vec<_> = is_red.map(|(at, _)| (at % width, at / width)).collect();
    assert_eq!(places, [(89, 88), (89, 89), (89, 90)]);
}

/// The last window closes with the answer, and the threads would end with the program.
#[test]
fn a_program_that_ends_with_the_answer_ends_after_it_is_remembered() {
    let folder = folder();
    let home = Folder::new();
    let user = user(&home);
    for name in ["b.md", "A.MD"] {
        let mut desk = Desk::of(opening(&folder), user.clone());
        desk.keys(name);
        desk.keys("\n");
        desk.program.close(desk.parent);
        while desk.program.is_held() {
            std::thread::yield_now();
        }
        assert_eq!(user.recent_files()[0], folder.0.join(name));
        assert_eq!(user.habit().folder.as_ref(), Some(&folder.0));
    }
}
