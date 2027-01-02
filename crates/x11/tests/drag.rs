//! Drag and drop on a real X server, driven by its mouse and keyboard: between two programs, inside
//! one, and with programs that lie, hang or go away.

use std::cell::Cell;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Action, Button, DragEnd, DragOver, Event, Got, Point, Size, TEXT, Want};
use paranoid_ui_x11::{Asked, Display, DragNews, Incoming, Options, WindowId};
use x11rb::connection::Connection;
use x11rb::protocol::Event as X;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClientMessageEvent,
    ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, PropMode, WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

/// Keycodes of Xvfb's keyboard.
const ESCAPE: u8 = 9;
const SHIFT: u8 = 50;

const OWN: &str = "application/x-own";

struct Server(Child, String);

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

/// A program of ours with one window, and what happened to it.
struct Side {
    display: Display,
    window: WindowId,
    /// What it says to anything dragged over it.
    verdict: Option<Action>,
    /// What it reads of a drop.
    want: Option<Want>,
    /// Whether it gives what is asked of it, or keeps the requests.
    gives: bool,
    over: Vec<DragOver>,
    left: usize,
    wanted: Vec<(u64, String, bool)>,
    got: Vec<Got>,
    ended: Vec<(u64, DragEnd)>,
    presses: usize,
    releases: usize,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Side {
    fn new(server: &Server) -> Self {
        let mut display = Display::connect(Some(&server.1)).unwrap();
        let size = Size::new(100, 100);
        let window = display.open(&Options {
            title: String::new(),
            class: String::new(),
            size,
            min_size: size,
            icon: None,
            resizable: true,
            parent: None,
            modal: false,
            popup: false,
            at_pointer: false,
            asked: Asked::Start,
        });
        Self {
            display,
            window: window.unwrap(),
            verdict: Some(Action::Copy),
            want: Some(Want::FirstOf(vec![OWN.into(), TEXT.into()])),
            gives: true,
            over: Vec::new(),
            left: 0,
            wanted: Vec::new(),
            got: Vec::new(),
            ended: Vec::new(),
            presses: 0,
            releases: 0,
        }
    }

    /// Does what the toolkit's loop does.
    fn work(&mut self) {
        while let Some(incoming) = self.display.next_incoming().unwrap() {
            match incoming {
                Incoming::Drag(DragNews::Over(window, over)) => {
                    assert_eq!(window, self.window);
                    self.over.push(over);
                    self.display.answer_drag(window, self.verdict).unwrap();
                }
                Incoming::Drag(DragNews::Left(_)) => self.left += 1,
                Incoming::Drag(DragNews::Dropped(..)) => {
                    self.display.take_drop(5, self.want.clone()).unwrap();
                }
                Incoming::Drag(DragNews::Wanted { request, format, dropped, .. }) => {
                    if self.gives {
                        self.display.give(request, Some(data(&format))).unwrap();
                    }
                    self.wanted.push((request, format, dropped));
                }
                Incoming::Drag(DragNews::Ended(number, end)) => self.ended.push((number, end)),
                Incoming::Read(token, got) => {
                    assert_eq!(token, 5);
                    self.got.push(got);
                }
                Incoming::Window(_, Event::Pressed(_, Button::Left, ..)) => self.presses += 1,
                Incoming::Window(_, Event::Released(..)) => self.releases += 1,
                Incoming::Window(..)
                | Incoming::Key(..)
                | Incoming::Desktop(_)
                | Incoming::Film(..) => {}
            }
        }
        // It waits for an answer, so the server has read whatever this side said.
        self.display.desktop().unwrap();
    }

    fn drag(&mut self, number: u64) {
        let actions = [Action::Copy, Action::Move, Action::Ask];
        let formats = [OWN, "text/uri-list", "image/png", TEXT].map(String::from);
        self.display.drag(number, self.window, &formats, &actions, Size::new(30, 20)).unwrap();
    }
}

/// Larger than what is sent in one piece, for our own format.
fn data(format: &str) -> Vec<u8> {
    if format == OWN { (0..=250).cycle().take(600_000).collect() } else { format.into() }
}

fn taken(format: &str) -> Got {
    Got::Data { format: format.into(), bytes: data(format) }
}

/// Connects, once the server listens: it names its display a moment before.
fn connect(name: &str) -> RustConnection {
    let start = Instant::now();
    loop {
        match RustConnection::connect(Some(name)) {
            Ok((x, _)) => return x,
            Err(why) => assert!(start.elapsed() < PATIENCE, "{why}"),
        }
        sleep(Duration::from_millis(5));
    }
}

/// Another program, by hand.
struct Raw {
    x: RustConnection,
    root: u32,
    now: Cell<u32>,
}

#[expect(clippy::unwrap_used, clippy::expect_used, reason = "test helpers: a panic is the failure")]
impl Raw {
    fn new(server: &Server) -> Self {
        let x = connect(&server.1);
        let root = x.setup().roots.first().unwrap().root;
        Self { x, root, now: Cell::new(0) }
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.x.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
        self.x.sync().unwrap();
    }

    fn go(&self, x: i16, y: i16) {
        self.fake(MOTION_NOTIFY_EVENT, 0, x, y);
    }

    fn atom(&self, name: &str) -> Atom {
        self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    /// A window that says it takes drops, at a place.
    fn window(&self, x: i16) -> u32 {
        let window = self.x.generate_id().unwrap();
        let class = WindowClass::INPUT_OUTPUT;
        let look = CreateWindowAux::new().override_redirect(1);
        self.x.create_window(0, window, self.root, x, 0, 90, 90, 0, class, 0, &look).unwrap();
        self.set(window, "XdndAware", AtomEnum::ATOM.into(), &[5]);
        self.x.map_window(window).unwrap();
        self.x.sync().unwrap();
        window
    }

    fn set(&self, window: u32, name: &str, kind: Atom, values: &[u32]) {
        let name = self.atom(name);
        self.x.change_property32(PropMode::REPLACE, window, name, kind, values).unwrap();
        self.x.sync().unwrap();
    }

    fn send(&self, to: u32, kind: &str, data: [u32; 5]) {
        let message = ClientMessageEvent::new(32, to, self.atom(kind), data);
        self.x.send_event(false, to, EventMask::NO_EVENT, message).unwrap();
        self.x.sync().unwrap();
    }

    /// The messages that have come since the last time, by name.
    fn heard(&self) -> Vec<(String, [u32; 5])> {
        let mut heard = Vec::new();
        self.x.sync().unwrap();
        while let Some(event) = self.x.poll_for_event().unwrap() {
            if let X::ClientMessage(e) = event {
                let name = self.x.get_atom_name(e.type_).unwrap().reply().unwrap().name;
                let data = e.data.as_data32();
                if let [_, _, _, time, _] = data
                    && name == b"XdndPosition"
                {
                    self.now.set(time);
                }
                heard.push((String::from_utf8(name).expect("ASCII"), data));
            }
        }
        heard
    }

    /// The window of ours, found as another program would.
    fn id(&self, x: i16) -> u32 {
        let there = self.x.translate_coordinates(self.root, self.root, x, 5);
        there.unwrap().reply().unwrap().child
    }
}

#[expect(clippy::unwrap_used, clippy::expect_used, reason = "a panic is the failure")]
fn start() -> Server {
    let mut process = Command::new("Xvfb")
        .args(["-displayfd", "1", "-screen", "0", "400x200x24", "-nolisten", "tcp"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("Xvfb is installed");
    let mut number = String::new();
    BufReader::new(process.stdout.take().unwrap()).read_line(&mut number).unwrap();
    Server(process, format!(":{}", number.trim()))
}

/// Lets everyone work until `done`.
fn until(what: &str, sides: &mut [&mut Side], done: impl Fn(&[&mut Side]) -> bool) {
    let start = Instant::now();
    while !done(sides) {
        for side in &mut *sides {
            side.work();
        }
        assert!(start.elapsed() < PATIENCE, "waited too long for {what}");
        sleep(Duration::from_millis(1));
    }
}

/// The window in the corner, once it is not `before`.
fn await_window(raw: &Raw, before: u32) -> u32 {
    let start = Instant::now();
    loop {
        let window = raw.id(5);
        if window != 0 && window != before {
            return window;
        }
        assert!(start.elapsed() < PATIENCE, "waited too long for a window");
        sleep(Duration::from_millis(1));
    }
}

/// The first side at 0, the second at 200, and the button down on the first.
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a panic is the failure")]
fn two() -> (Server, Raw, Side, Side) {
    let server = start();
    let raw = Raw::new(&server);
    let mut a = Side::new(&server);
    // Another connection may be ahead of theirs.
    let first = await_window(&raw, 0);
    let mut b = Side::new(&server);
    let second = await_window(&raw, first);
    raw.x.configure_window(second, &ConfigureWindowAux::new().x(200)).unwrap();
    raw.go(50, 50);
    raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    until("the press", &mut [&mut a, &mut b], |sides| sides[0].presses == 1);
    (server, raw, a, b)
}

#[test]
fn one_program_drags_to_another() {
    let (_server, raw, mut a, mut b) = two();
    a.drag(1);
    raw.go(230, 40);
    until("the drag", &mut [&mut a, &mut b], |sides| !sides[1].over.is_empty());
    let over = b.over[0].clone();
    assert_eq!(over.at, Point::new(30, 40));
    // The old name of text is not a second format.
    assert_eq!(over.formats, [OWN, "text/uri-list", "image/png", TEXT]);
    assert_eq!(over.actions, [Action::Copy, Action::Move, Action::Ask]);
    assert_eq!(over.asked, Action::Copy);
    // Shift alone, without a movement, asks to move.
    raw.fake(KEY_PRESS_EVENT, SHIFT, 0, 0);
    let asked = |side: &Side| side.over.last().map(|over| over.asked);
    until("Shift", &mut [&mut a, &mut b], |s| asked(s[1]) == Some(Action::Move));
    raw.fake(KEY_RELEASE_EVENT, SHIFT, 0, 0);
    until("no Shift", &mut [&mut a, &mut b], |s| asked(s[1]) == Some(Action::Copy));
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    until("the end", &mut [&mut a, &mut b], |s| !s[0].ended.is_empty() && !s[1].got.is_empty());
    assert_eq!(b.got, [taken(OWN)]);
    assert_eq!(a.ended, [(1, DragEnd::Dropped(Action::Copy))]);
    assert_eq!(a.wanted.iter().map(|w| (&*w.1, w.2)).collect::<Vec<_>>(), [(OWN, true)]);
    assert_eq!(a.releases, 0, "the press belongs to the drag");
    // The mouse is free again.
    raw.go(50, 50);
    raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    until("a press", &mut [&mut a, &mut b], |sides| sides[0].presses == 2);
}

#[test]
fn a_program_drags_to_itself() {
    let (_server, raw, mut a, _) = two();
    a.drag(1);
    raw.go(20, 20);
    until("the drag", &mut [&mut a], |sides| !sides[0].over.is_empty());
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    until("the end", &mut [&mut a], |s| !s[0].ended.is_empty() && !s[0].got.is_empty());
    assert_eq!(a.got, [taken(OWN)]);
    assert_eq!(a.ended, [(1, DragEnd::Dropped(Action::Copy))]);
}

#[test]
fn a_flick_drops_though_the_button_is_up_before_the_drag_begins() {
    let (_server, raw, mut a, mut b) = two();
    raw.go(230, 40);
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    a.drag(1);
    until("the end", &mut [&mut a, &mut b], |s| !s[0].ended.is_empty() && !s[1].got.is_empty());
    assert_eq!(a.ended, [(1, DragEnd::Dropped(Action::Copy))]);
}

#[test]
fn a_no_an_escape_and_a_closed_window_end_it() {
    let (_server, raw, mut a, mut b) = two();
    b.verdict = None;
    a.drag(1);
    raw.go(230, 40);
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    until("no", &mut [&mut a, &mut b], |s| s[0].ended.len() == 1 && s[1].left == 1);
    b.verdict = Some(Action::Copy);
    raw.go(50, 50);
    raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    a.drag(2);
    raw.go(230, 40);
    until("the drag", &mut [&mut a, &mut b], |sides| sides[1].over.len() > 1);
    raw.fake(KEY_PRESS_EVENT, ESCAPE, 0, 0);
    raw.fake(KEY_RELEASE_EVENT, ESCAPE, 0, 0);
    until("Escape", &mut [&mut a, &mut b], |s| s[0].ended.len() == 2 && s[1].left == 2);
    a.drag(3);
    let before = b.over.len();
    until("the drag", &mut [&mut a, &mut b], |sides| sides[1].over.len() > before);
    a.display.close(a.window).expect("the server is there");
    until("closing", &mut [&mut a, &mut b], |s| s[0].ended.len() == 3 && s[1].left == 3);
    let ends = [DragEnd::Nowhere, DragEnd::Cancelled, DragEnd::Cancelled];
    assert_eq!(a.ended, [1, 2, 3].into_iter().zip(ends).collect::<Vec<_>>());
    assert_eq!((a.wanted.len(), b.got.len()), (0, 0));
}

#[test]
fn data_may_come_late_and_a_new_drag_begin_meanwhile() {
    let (_server, raw, mut a, mut b) = two();
    a.gives = false;
    a.drag(1);
    raw.go(230, 40);
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    until("the question", &mut [&mut a, &mut b], |sides| sides[0].wanted.len() == 1);
    raw.go(50, 50);
    raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    a.drag(2);
    raw.go(230, 60);
    let before = b.over.len();
    until("a second drag", &mut [&mut a, &mut b], |sides| sides[1].over.len() > before);
    assert_eq!((a.ended.len(), b.got.len()), (0, 0));
    a.display.give(a.wanted[0].0, Some(data(OWN))).expect("the server is there");
    until("the first", &mut [&mut a, &mut b], |s| s[0].ended.len() == 1 && s[1].got.len() == 1);
    assert_eq!(a.ended, [(1, DragEnd::Dropped(Action::Copy))]);
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    until("the question", &mut [&mut a, &mut b], |sides| sides[0].wanted.len() == 2);
    a.display.give(a.wanted[1].0, None).expect("the server is there");
    until("the second", &mut [&mut a, &mut b], |s| s[0].ended.len() == 2 && s[1].got.len() == 2);
    assert_eq!(b.got, [taken(OWN), Got::Nothing]);
    assert_eq!(a.ended[1], (2, DragEnd::Refused));
}

#[test]
fn a_program_that_hangs_or_vanishes_ends_the_drag_and_not_ours() {
    let (_server, raw, mut a, _) = two();
    let hangs = raw.window(100);
    a.drag(1);
    raw.go(120, 20);
    // It hears one position, however far the pointer goes.
    for x in 121..160 {
        raw.go(x, 20);
        a.work();
    }
    let names: Vec<String> = raw.heard().into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, ["XdndEnter", "XdndPosition"]);
    raw.x.destroy_window(hangs).expect("it is there");
    raw.x.sync().expect("the server is there");
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    until("the end", &mut [&mut a], |sides| !sides[0].ended.is_empty());
    assert_eq!(a.ended, [(1, DragEnd::Nowhere)]);

    // One that takes a drop, and then goes without a word.
    let goes = raw.window(100);
    raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    a.drag(2);
    a.work();
    let (_, [source, ..]) = raw.heard().pop().expect("a position");
    raw.send(source, "XdndStatus", [goes, 1, 0, 0, raw.atom("XdndActionCopy")]);
    a.work();
    raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    a.work();
    assert_eq!(raw.heard().pop().map(|(name, _)| name).as_deref(), Some("XdndDrop"));
    raw.x.destroy_window(goes).expect("it is there");
    raw.x.sync().expect("the server is there");
    until("the end", &mut [&mut a], |sides| sides[0].ended.len() == 2);
    assert_eq!(a.ended[1], (2, DragEnd::Lost { given: false }));
}

#[test]
fn a_request_to_delete_the_original_is_refused() {
    let (_server, raw, mut a, _) = two();
    let window = raw.window(100);
    a.drag(1);
    raw.go(120, 20);
    a.work();
    raw.heard();
    let (selection, target) = (raw.atom("XdndSelection"), raw.atom("DELETE"));
    raw.x.convert_selection(window, selection, target, target, raw.now.get()).expect("sent");
    raw.x.sync().expect("the server is there");
    a.work();
    raw.x.sync().expect("the server is there");
    let mut answers = std::iter::from_fn(|| raw.x.poll_for_event().expect("the server is there"));
    let refused = answers.any(|e| matches!(e, X::SelectionNotify(e) if e.property == 0));
    assert!(refused && a.wanted.is_empty());
}

#[test]
fn whoever_has_not_entered_is_not_heard_and_a_drop_without_a_yes_is_refused() {
    let (_server, raw, mut a, _) = two();
    let (source, other) = (raw.window(100), raw.window(100));
    let target = raw.id(5);
    let copy = raw.atom("XdndActionCopy");
    let types = [raw.atom("text/uri-list"), 0, 0];
    let position = |from: u32| raw.send(target, "XdndPosition", [from, 0, 5 << 16 | 6, 1, copy]);
    let enter = |from: u32| {
        raw.send(target, "XdndEnter", [from, 5 << 24, types[0], types[1], types[2]]);
    };
    // Nobody entered.
    position(source);
    raw.send(target, "XdndDrop", [source, 0, 1, 0, 0]);
    raw.send(target, "XdndLeave", [source, 0, 0, 0, 0]);
    raw.send(target, "XdndFinished", [source, 1, copy, 0, 0]);
    raw.send(target, "XdndStatus", [source, 1, 0, 0, copy]);
    // A version from before 3, and none at all.
    raw.send(target, "XdndEnter", [source, 2 << 24, types[0], 0, 0]);
    position(source);
    enter(0);
    position(0);
    a.work();
    assert_eq!((a.over.len(), a.left, a.got.len()), (0, 0, 0));
    enter(source);
    position(other);
    a.work();
    assert_eq!(a.over.len(), 0, "another than the one that entered");
    a.verdict = None;
    position(source);
    raw.send(target, "XdndDrop", [other, 0, 1, 0, 0]);
    a.work();
    assert_eq!((a.over.len(), a.left), (1, 0));
    raw.heard();
    raw.send(target, "XdndDrop", [source, 0, 1, 0, 0]);
    a.work();
    assert_eq!(raw.heard(), [("XdndFinished".into(), [target, 0, 0, 0, 0])]);
    assert_eq!((a.left, a.got.len()), (1, 0));
    // One that ends while it is over us.
    enter(source);
    position(source);
    a.work();
    raw.x.destroy_window(source).expect("it is there");
    raw.x.sync().expect("the server is there");
    a.work();
    assert_eq!((a.over.len(), a.left), (2, 2));
}

#[test]
fn a_drop_whose_data_never_comes_is_told_so() {
    let (_server, raw, mut a, _) = two();
    let source = raw.window(100);
    let target = raw.id(5);
    let copy = raw.atom("XdndActionCopy");
    a.want = Some(Want::FirstOf(vec!["text/uri-list".into()]));
    raw.send(target, "XdndEnter", [source, 5 << 24, raw.atom("text/uri-list"), 0, 0]);
    raw.send(target, "XdndPosition", [source, 0, 5 << 16 | 6, 1, copy]);
    a.work();
    raw.heard();
    raw.send(target, "XdndDrop", [source, 0, 1, 0, 0]);
    // Nobody owns the selection, so the server itself refuses it.
    until("the answer", &mut [&mut a], |sides| !sides[0].got.is_empty());
    assert_eq!(a.got, [Got::Nothing]);
    assert_eq!(raw.heard(), [("XdndFinished".into(), [target, 0, 0, 0, 0])]);
}

/// Another toolkit's window, and what it says.
struct Partner(Child, std::sync::mpsc::Receiver<String>);

impl Drop for Partner {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Partner {
    fn new(server: &Server, raw: &Raw, args: &[&str]) -> Self {
        // The image's own Python has GTK's bindings; another machine names its own.
        let python = std::env::var("GTK_PYTHON").unwrap_or_else(|_| String::from("python3"));
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/drag_partner.py");
        let before = await_window(raw, 0);
        let mut process = Command::new(python)
            .arg(script)
            .args(args)
            .env("DISPLAY", &server.1)
            .env("GDK_BACKEND", "x11")
            .env("QT_QPA_PLATFORM", "xcb")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (told, says) = std::sync::mpsc::channel();
        let out = BufReader::new(process.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                if told.send(line).is_err() {
                    return;
                }
            }
        });
        let partner = Self(process, says);
        assert_eq!(partner.1.recv_timeout(PATIENCE).unwrap(), "ready");
        // Without a window manager, GTK 4 cannot say where its window goes.
        let there = raw.id(5);
        if there != before {
            raw.x.configure_window(there, &ConfigureWindowAux::new().x(200)).unwrap();
            raw.x.sync().unwrap();
        }
        partner
    }

    /// The next line, while the side works.
    fn says(&self, side: &mut Side) -> String {
        let start = Instant::now();
        loop {
            side.work();
            if let Ok(line) = self.1.recv_timeout(Duration::from_millis(2)) {
                return line;
            }
            assert!(start.elapsed() < PATIENCE, "waited too long for the partner");
        }
    }
}

/// Drags from us to another toolkit and back.
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a panic is the failure")]
fn with_partner(toolkit: &str) {
    for (answer, action) in [("copy", Action::Copy), ("ask", Action::Ask)] {
        let server = start();
        let raw = Raw::new(&server);
        let mut a = Side::new(&server);
        let partner = Partner::new(&server, &raw, &[toolkit, answer]);
        raw.go(50, 50);
        raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        until("the press", &mut [&mut a], |sides| sides[0].presses == 1);
        a.drag(1);
        for x in (100..250).step_by(25) {
            raw.go(x, 50);
            a.work();
        }
        raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        assert_eq!(partner.says(&mut a), "got b'text/uri-list'", "{toolkit}");
        until("the end", &mut [&mut a], |sides| !sides[0].ended.is_empty());
        // GTK 3 says that it asked, though it reports only whether it took it.
        assert!(matches!(a.ended[..], [(1, DragEnd::Dropped(_))]), "{toolkit}: {:?}", a.ended);

        // It passed over our own window first.
        a.over.clear();
        a.verdict = Some(action);
        a.want = Some(Want::FirstOf(vec!["text/uri-list".into()]));
        raw.go(230, 50);
        sleep(Duration::from_millis(50));
        raw.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        for x in (50..230).rev().step_by(20) {
            raw.go(x, 50);
            sleep(Duration::from_millis(20));
            a.work();
        }
        until("the drag", &mut [&mut a], |sides| !sides[0].over.is_empty());
        // Qt adds others of its own.
        let formats = &a.over.last().unwrap().formats;
        assert_eq!(formats.first().unwrap(), "text/uri-list", "{toolkit}");
        assert!(a.over.last().unwrap().actions.contains(&Action::Copy), "{toolkit}");
        raw.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        until("the data", &mut [&mut a], |sides| !sides[0].got.is_empty());
        let bytes = b"file:///from-the-partner\r\n".to_vec();
        assert_eq!(a.got, [Got::Data { format: "text/uri-list".into(), bytes }], "{toolkit}");
        let end = partner.says(&mut a);
        assert!(end.starts_with("end") && !end.contains("delete"), "{toolkit}: {end}");
    }
}

#[test]
fn gtk_3_and_we_drag_to_each_other() {
    with_partner("gtk3");
}

#[test]
#[ignore = "for a person: GTK 4 and Qt are not in the image"]
fn gtk_4_and_we_drag_to_each_other() {
    with_partner("gtk4");
}

#[test]
#[ignore = "for a person: GTK 4 and Qt are not in the image"]
fn qt_and_we_drag_to_each_other() {
    with_partner("qt");
}

/// Chromium offers text only by its old name.
#[test]
fn text_is_asked_for_by_the_name_it_was_offered_under() {
    let (_server, raw, mut a, _) = two();
    let source = raw.window(100);
    let target = raw.id(5);
    let (selection, text) = (raw.atom("XdndSelection"), raw.atom("UTF8_STRING"));
    raw.x.set_selection_owner(source, selection, 0_u32).expect("sent");
    raw.send(target, "XdndEnter", [source, 5 << 24, text, 0, 0]);
    let copy = raw.atom("XdndActionCopy");
    raw.send(target, "XdndPosition", [source, 0, 5 << 16 | 6, 1, copy]);
    a.work();
    assert_eq!(a.over.last().map(|over| over.formats.clone()), Some(vec![TEXT.into()]));
    raw.heard();
    raw.send(target, "XdndDrop", [source, 0, 0, 0, 0]);
    a.work();
    raw.x.sync().expect("the server is there");
    let mut asked = std::iter::from_fn(|| raw.x.poll_for_event().expect("the server is there"));
    assert!(asked.any(|e| matches!(e, X::SelectionRequest(e) if e.target == text)));
}
