//! A forme in a window of another program, as its user has it: `Chase` in a `Ui` without a screen, and real processes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use paranoid_ui::{
    Canvas, Event, Family, Fonts, GivenFont, Id, Key, Modifiers, MouseButton, Point, Rect, Size,
    TextSize, Ui,
};
use paranoid_ui_chase::{Chase, ChaseNews, Formes, Program, Shown, Told};

const ROOM: Size = Size::new(300, 200);
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
/// Long enough for a busy machine.
const LONG: Duration = Duration::from_secs(20);

#[derive(Clone, Debug)]
enum Message {
    Chase(ChaseNews),
    Told(Told),
}

/// Pixels, which nobody wants to read in a failed test.
#[derive(PartialEq, Eq)]
struct Picture(Vec<u8>);

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({} bytes)", self.0.len())
    }
}

struct Desk {
    ui: Ui<Message>,
    chase: Id<Chase<Message>>,
    news: Receiver<Message>,
    formes: Formes,
    program: Program,
    told: Vec<Told>,
}

fn font() -> GivenFont {
    let data = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf").as_slice();
    GivenFont { data: data.into(), index: 0, family: Family::Interface, bold: false, italic: false }
}

fn file(contents: &str) -> Shown {
    Shown {
        name: "a.txt".into(),
        media: "text/plain".into(),
        place: String::new(),
        state: Vec::new(),
        contents: Arc::new(contents.as_bytes().to_vec()),
    }
}

#[expect(clippy::unwrap_used, reason = "a test fails where it unwraps")]
impl Desk {
    fn new(path: impl AsRef<Path>) -> Self {
        let (sender, news) = channel();
        let sender = Mutex::new(sender);
        let send = move |message| sender.lock().unwrap().send(message).is_ok();
        let chase = Chase::new(Message::Chase, send).on_told(Message::Told);
        let fonts = Fonts::given(&[font()], Vec::new(), TextSize::pixels(13)).unwrap();
        let mut ui = Ui::new(fonts).unwrap();
        ui.set_margin(0);
        let chase = ui.add_view(ui.root(), chase, Size::new(10, 10)).unwrap();
        ui.focus(chase).unwrap();
        ui.layout(ROOM);
        let formes = Formes::new(&[font()], ROOM).unwrap();
        let program = Program::new("Plain", path.as_ref());
        Self { ui, chase, news, formes, program, told: Vec::new() }
    }

    fn plain() -> Self {
        Self::new(env!("CARGO_BIN_EXE_plain"))
    }

    fn open(&mut self, file: Shown) {
        let (formes, program) = (self.formes.clone(), self.program.clone());
        self.ui.update_view(self.chase, |chase| chase.open(&formes, &program, file)).unwrap();
    }

    /// Passes the news on until the application was told something of this kind, and returns all until then.
    fn until(&mut self, is_it: impl Fn(&Told) -> bool) -> Vec<Told> {
        let begun = Instant::now();
        loop {
            self.ui.layout(ROOM);
            for message in self.ui.take_messages() {
                match message {
                    Message::Told(told) => self.told.push(told),
                    Message::Chase(news) => self.hear(news),
                }
            }
            if let Some(place) = self.told.iter().position(&is_it) {
                return self.told.drain(..=place).collect();
            }
            assert!(begun.elapsed() < LONG, "never told; only {:?}", self.told);
            if let Ok(Message::Chase(news)) = self.news.recv_timeout(Duration::from_millis(20)) {
                self.hear(news);
            }
            let due = self.ui.next_due().unwrap_or_default().min(Duration::from_millis(20));
            self.ui.advance(due);
        }
    }

    fn hear(&mut self, news: ChaseNews) {
        self.ui.update_view(self.chase, |chase| chase.hear(news)).unwrap();
    }

    /// Lets it do what it has to, for a while.
    fn rest(&mut self, time: Duration) {
        let end = Instant::now().checked_add(time).unwrap();
        while Instant::now() < end {
            self.ui.layout(ROOM);
            if let Ok(Message::Chase(news)) = self.news.recv_timeout(Duration::from_millis(5)) {
                self.hear(news);
            }
            for message in self.ui.take_messages() {
                if let Message::Told(told) = message {
                    self.told.push(told);
                }
            }
        }
    }

    /// Presses a key that a forme has no use for. From then on it shows where the keyboard is.
    fn press_nothing(&mut self) {
        self.ui.event(Event::Key(Key::F(5), PLAIN));
        self.until(|told| matches!(told, Told::Unused(..)));
    }

    fn picture(&mut self) -> Picture {
        self.ui.layout(ROOM);
        self.ui.event(Event::Exposed(Rect::of(ROOM)));
        let mut canvas = Canvas::new(ROOM).unwrap();
        self.ui.paint(&mut canvas);
        Picture(canvas.rows(Rect::of(ROOM)).to_vec())
    }
}

fn is_status(told: &Told) -> bool {
    matches!(told, Told::Status(status) if status.ends_with("different"))
}

/// The processes of this one that run this program.
fn children(program: &Path) -> Vec<u32> {
    let own = std::process::id().to_string();
    let is_one = |id: &u32| {
        let read = |name| std::fs::read(format!("/proc/{id}/{name}")).unwrap_or_default();
        let line = String::from_utf8_lossy(&read("cmdline")).into_owned();
        let mut words = line.split('\0');
        words.next() == program.to_str() && words.any(|word| word == own)
    };
    let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let numbers = all.filter_map(|entry| entry.file_name().to_str()?.parse().ok());
    numbers.filter(is_one).collect()
}

fn kill(id: u32) {
    let id = rustix::process::Pid::from_raw(i32::try_from(id).unwrap_or(0));
    if let Some(id) = id {
        rustix::process::kill_process(id, rustix::process::Signal::KILL).unwrap_or_default();
    }
}

#[test]
fn a_file_is_shown_and_answers_the_user() {
    let mut desk = Desk::plain();
    let empty = desk.picture();
    let text: String = (0..300).fold(String::new(), |all, line| format!("{all}line {line}\n"));
    desk.open(file(&text));
    let told = desk.until(is_status);
    assert!(told.contains(&Told::Title("a.txt".into())), "{told:?}");
    let first = desk.picture();
    assert_ne!(first, empty);
    for _ in 0..3 {
        desk.ui.event(Event::Key(Key::PageDown, PLAIN));
    }
    let told = desk.until(|told| matches!(told, Told::State { .. }));
    let Some(Told::State { state, jumped: false }) = told.last() else { panic!("{told:?}") };
    assert_ne!(state.as_slice(), b"0");
    assert_ne!(desk.picture(), first);
    // A key that it has no use for comes back, and one of the host's never went there.
    desk.ui.event(Event::Key(Key::F(5), PLAIN));
    desk.ui.event(Event::Key(Key::Char('w'), CTRL));
    desk.until(|told| *told == Told::Unused(Key::F(5), PLAIN));
    desk.rest(Duration::from_millis(100));
    assert!(!desk.told.iter().any(|told| matches!(told, Told::Unused(..))), "{:?}", desk.told);
}

#[test]
fn what_it_wants_is_asked_for_and_answered() {
    let mut desk = Desk::plain();
    desk.open(file("text"));
    desk.until(is_status);
    desk.ui.event(Event::Key(Key::Char('b'), CTRL));
    let told = desk.until(|told| matches!(told, Told::WantFile { .. }));
    let Some(Told::WantFile { ask, name }) = told.last() else { panic!("{told:?}") };
    assert_eq!(name, "LICENSE");
    let ask = *ask;
    let answer = |desk: &mut Desk, ask, bytes| {
        desk.ui
            .update_view(desk.chase, |chase| {
                chase.answer(ask, bytes);
                paranoid_ui::Response::none()
            })
            .unwrap();
    };
    // Nobody asked for the first, and the second is answered once.
    answer(&mut desk, 77, Some(vec![1]));
    answer(&mut desk, ask, Some(vec![1; 9]));
    answer(&mut desk, ask, None);
    desk.until(|told| *told == Told::Notice("The licence has 9 bytes.".into()));
    desk.rest(Duration::from_millis(100));
    assert!(desk.told.iter().all(|told| !matches!(told, Told::Notice(_))), "{:?}", desk.told);
}

#[test]
fn one_that_ends_is_started_again_where_the_user_was_and_not_for_ever() {
    // A path of its own, to find its processes by.
    let folder = std::env::temp_dir().join(format!("paranoid-shown-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("plain");
    std::fs::copy(env!("CARGO_BIN_EXE_plain"), &path).unwrap();
    let mut desk = Desk::new(&path);
    let text: String = (0..300).fold(String::new(), |all, line| format!("{all}line {line}\n"));
    desk.open(file(&text));
    desk.until(is_status);
    for _ in 0..3 {
        desk.ui.event(Event::Key(Key::PageDown, PLAIN));
    }
    desk.rest(Duration::from_millis(200));
    // The caret does not come back, so that it is no part of this.
    desk.ui.event(Event::Key(Key::Home, CTRL));
    let mut state = None;
    for told in &desk.told {
        if let Told::State { state: last, .. } = told {
            state = Some(last.clone());
        }
    }
    let state = state.unwrap();
    desk.ui
        .update_view(desk.chase, |chase| {
            chase.go(&state);
            paranoid_ui::Response::none()
        })
        .unwrap();
    desk.rest(Duration::from_millis(200));
    let there = desk.picture();
    let mut ends = 0;
    loop {
        let running = children(&path);
        assert_eq!(running.len(), 1, "one at a time");
        running.into_iter().for_each(kill);
        // It is noticed when something is asked.
        desk.ui.event(Event::Key(Key::F(5), PLAIN));
        let is_end = |told: &Told| matches!(told, Told::Restarted { .. } | Told::GivenUp { .. });
        let told = desk.until(is_end);
        ends += 1;
        if matches!(told.last(), Some(Told::GivenUp { .. })) {
            break;
        }
        desk.until(is_status);
        desk.press_nothing();
        assert_eq!(desk.picture(), there, "at the same line, after {ends}");
    }
    assert_eq!(ends, 6);
    assert_eq!(children(&path), [0; 0]);
    let given_up = desk.picture();
    assert_ne!(given_up, there, "it says so");
    // A click tries again.
    let at = Point::new(50, 50);
    desk.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
    desk.ui.event(Event::Released(at, MouseButton::Left));
    desk.until(is_status);
    desk.press_nothing();
    assert_eq!(desk.picture(), there);
    // And with the widget its process goes.
    drop(desk);
    let begun = Instant::now();
    while !children(&path).is_empty() {
        assert!(begun.elapsed() < LONG);
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn each_file_has_a_process_of_its_own() {
    let folder = std::env::temp_dir().join(format!("paranoid-own-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("plain");
    std::fs::copy(env!("CARGO_BIN_EXE_plain"), &path).unwrap();
    let mut desk = Desk::new(&path);
    let (formes, program) = (desk.formes.clone(), desk.program.clone());
    desk.ui
        .update_view(desk.chase, |chase| {
            chase.prepare(&formes, &program);
            paranoid_ui::Response::none()
        })
        .unwrap();
    desk.rest(Duration::from_millis(200));
    let ready = children(&path);
    desk.open(file("one"));
    desk.until(is_status);
    assert_eq!(children(&path), ready, "one that has seen nothing is used");
    // Another text of the same file goes there too.
    desk.ui.update_view(desk.chase, |chase| chase.renew(Arc::new(b"one two".to_vec()))).unwrap();
    desk.until(|told| *told == Told::Status("2 words, 2 different".into()));
    assert_eq!(children(&path), ready);
    desk.open(file("three"));
    desk.until(is_status);
    let other = children(&path);
    assert!(other.iter().all(|id| !ready.contains(id)), "{other:?} {ready:?}");
    drop(desk);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// A program for each way to be no forme.
fn script(name: &str, text: &str) -> (PathBuf, PathBuf) {
    use std::os::unix::fs::PermissionsExt as _;
    let folder = std::env::temp_dir().join(format!("paranoid-bad-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap_or_default();
    let path = folder.join("bad");
    std::fs::write(&path, format!("#!/bin/sh\n{text}\n")).unwrap_or_default();
    let may_run = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(&path, may_run).unwrap_or_default();
    (folder, path)
}

#[test]
fn what_is_no_forme_is_shown_nothing() {
    for (name, text, says) in [
        ("open", "printf 'forme 1\\n'; read x", "it was not locked in"),
        ("other", "printf 'forme 2\\n'; read x", "it said what makes no sense"),
        ("ends", "echo no >&2; exit 3", "it stopped (exit status: 3)"),
        // It leaves another behind, which has its log open.
        ("child", "sleep 9 >&2 & echo no >&2; exit 3", "it stopped (exit status: 3)"),
        // This one writes there for ever.
        ("noise", "yes no >&2 & exit 3", "it stopped (exit status: 3)"),
    ] {
        let (folder, path) = script(name, text);
        let mut desk = Desk::new(&path);
        let begun = Instant::now();
        desk.open(file("a secret"));
        let told = desk.until(|told| matches!(told, Told::GivenUp { .. }));
        let Some(Told::GivenUp { why, log }) = told.last() else { panic!("{told:?}") };
        assert_eq!(why, says);
        let has_said = text.contains(">&2");
        assert_eq!(log.starts_with("no\n"), has_said, "{log}");
        assert!(log.len() <= 4096 && (has_said || log.is_empty()));
        assert!(begun.elapsed() < Duration::from_secs(5), "{name}: nobody waits for that");
        std::fs::remove_dir_all(&folder).unwrap();
    }
    let mut desk = Desk::new("/no/such/program");
    desk.open(file("text"));
    let told = desk.until(|told| matches!(told, Told::GivenUp { .. }));
    assert_eq!(told.len(), 1, "it is not tried again: {told:?}");
}

/// Its process has nothing to say yet, and could take seconds.
#[test]
fn a_view_that_is_closed_ends_its_process_at_once() {
    // A number that no other process has.
    let time = format!("30.{}", std::process::id());
    let (folder, path) = script("slow", &format!("exec sleep {time}"));
    let mut desk = Desk::new(&path);
    desk.open(file("text"));
    desk.rest(Duration::from_millis(300));
    let is_there = || {
        let all = std::fs::read_dir("/proc").into_iter().flatten().flatten();
        all.filter_map(|entry| std::fs::read(entry.path().join("cmdline")).ok())
            .any(|line| line == format!("sleep\0{time}\0").into_bytes())
    };
    assert!(is_there());
    let begun = Instant::now();
    drop(desk);
    while is_there() {
        assert!(begun.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Installed ones are started by a descriptor, and `10` in a list of processes tells nobody what it is.
#[test]
fn it_has_its_own_name_in_a_list_of_processes() {
    use std::os::unix::process::CommandExt as _;
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_plain"));
    // Without all that a host gives it ends at once, and what is left of it keeps the name until somebody asks how it ended.
    let null = std::process::Stdio::null;
    command.arg0("/some/where/viewer").stdin(null()).stdout(null()).stderr(null());
    let mut child = command.spawn().unwrap();
    let read = |name| std::fs::read_to_string(format!("/proc/{}/{name}", child.id())).unwrap();
    let begun = Instant::now();
    while !read("stat").contains(") Z ") {
        assert!(begun.elapsed() < Duration::from_secs(20), "it waits");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(read("comm"), "viewer\n");
    assert!(!child.wait().unwrap().success());
}
