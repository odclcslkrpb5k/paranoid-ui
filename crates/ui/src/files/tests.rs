//! The file dialog on real folders, without a display.

use std::fs;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::net::UnixListener;
use std::sync::atomic::AtomicU32;
use std::time::{Duration, Instant};

use paranoid_ui_base::Event;
use paranoid_ui_text::TextSize;

use super::*;
use crate::fonts::{FontFiles, Fonts};
use crate::program::App;
use crate::theme::CLASSIC;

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
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn folder() -> Folder {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let name = format!("paranoid-ui-files-{}-{number}", std::process::id());
    let path = std::env::temp_dir().join(name);
    fs::create_dir(&path).unwrap();
    for name in ["sub", "Zoo", "sub/deep"] {
        fs::create_dir(path.join(name)).unwrap();
    }
    for name in ["b.md", "A.MD", "c.txt", ".hidden.md", "sub/inner.md"] {
        fs::write(path.join(name), name).unwrap();
    }
    Folder(path)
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
}

impl Desk {
    fn new(request: FileRequest) -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, CLASSIC).unwrap();
        let parent = program.open(Window::new("Parent"), |_| Ok(())).unwrap().unwrap().0;
        let dialog = request.follows(parent).start(&mut program, |event| event).unwrap();
        let mut desk = Self { program, app: Asking { dialog, answers: Vec::new() }, parent };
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
        self.program.window(top).unwrap().layout(Size::new(560, 420));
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
    desk.app.dialog = request.start(&mut desk.program, |event| event).unwrap();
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
