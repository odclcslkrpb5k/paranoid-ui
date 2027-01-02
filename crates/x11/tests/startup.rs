//! Starting programs and being started, as the desktop hears of it.

use std::cell::RefCell;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::Size;
use paranoid_ui_x11::{Asked, Display, Options, Starting};
use x11rb::connection::Connection;
use x11rb::protocol::Event as X;
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        drop(self.0.kill());
        drop(self.0.wait());
    }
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

/// An X server, and a desktop that listens.
struct Desktop {
    _server: Process,
    name: String,
    x: RustConnection,
    root: u32,
    /// A message that has not ended yet.
    part: RefCell<Vec<u8>>,
}

#[expect(clippy::unwrap_used, clippy::expect_used, reason = "test helpers: a panic is the failure")]
impl Desktop {
    fn new() -> Self {
        let mut process = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "400x200x24", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut number = String::new();
        BufReader::new(process.stdout.take().unwrap()).read_line(&mut number).unwrap();
        let name = format!(":{}", number.trim());
        let x = connect(&name);
        let root = x.setup().roots.first().unwrap().root;
        let look = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        x.change_window_attributes(root, &look).unwrap().check().unwrap();
        Self { _server: Process(process), name, x, root, part: RefCell::default() }
    }

    fn connect(&self) -> Display {
        Display::connect(Some(&self.name)).unwrap()
    }

    /// The messages since the last time, put together as the protocol says.
    fn heard(&self, display: &mut Display) -> Vec<String> {
        // It waits for an answer, so the server has read whatever was sent before.
        display.desktop().unwrap();
        let mut heard = Vec::new();
        self.x.sync().unwrap();
        let mut part = self.part.borrow_mut();
        while let Some(event) = self.x.poll_for_event().unwrap() {
            let X::ClientMessage(e) = event else {
                continue;
            };
            let kind = self.x.get_atom_name(e.type_).unwrap().reply().unwrap().name;
            if kind == b"_NET_STARTUP_INFO_BEGIN" {
                assert!(part.is_empty(), "the last one did not end");
            } else {
                assert!(kind == b"_NET_STARTUP_INFO" && !part.is_empty(), "no beginning");
            }
            assert_eq!(e.format, 8);
            let data = e.data.as_data8();
            let end = data.iter().position(|&byte| byte == 0);
            part.extend(data.iter().take(end.unwrap_or(data.len())));
            if end.is_some() {
                heard.push(String::from_utf8(std::mem::take(&mut part)).unwrap());
            }
        }
        heard
    }

    /// The text or number of a property on the only window there is.
    fn property(&self, name: &str) -> Vec<u8> {
        let windows = self.x.query_tree(self.root).unwrap().reply().unwrap().children;
        let shown = |&window: &u32| {
            let look = self.x.get_window_attributes(window).unwrap().reply().unwrap();
            look.map_state == x11rb::protocol::xproto::MapState::VIEWABLE
        };
        let window = windows.into_iter().rfind(shown).unwrap();
        let name = self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
        self.x
            .get_property(false, window, name, AtomEnum::ANY, 0, 999)
            .unwrap()
            .reply()
            .unwrap()
            .value
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn open(display: &mut Display) {
    let size = Size::new(50, 50);
    let options = Options {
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
    };
    display.open(&options).unwrap();
}

/// The desktop hears of a GTK program that we start, and it says itself that it is there.
#[test]
fn a_gtk_program_started_with_our_token_says_that_it_appeared() {
    let desktop = Desktop::new();
    let mut display = desktop.connect();
    let starting = Starting {
        name: "A \"quoted\" name".into(),
        desktop_file: Some("a.desktop".into()),
        ..Starting::default()
    };
    let id = display.launch(Some(&starting), Some(77)).unwrap();
    assert!(id.ends_with("_TIME77"));
    let new = format!(
        r#"new: ID="{id}" NAME="A \"quoted\" name" SCREEN="0" TIMESTAMP="77" DESKTOP="a.desktop""#
    );
    assert_eq!(desktop.heard(&mut display), [new]);
    let python = std::env::var("GTK_PYTHON").unwrap_or_else(|_| String::from("python3"));
    let _gtk = Process(
        Command::new(python)
            .args(["-c", "import gi; gi.require_version('Gtk', '3.0')\nfrom gi.repository import Gtk\nGtk.Window().show()\nGtk.main()"])
            .env("DISPLAY", &desktop.name)
            .env("DESKTOP_STARTUP_ID", &id)
            .spawn()
            .unwrap(),
    );
    let start = Instant::now();
    let heard = loop {
        let heard = desktop.heard(&mut display);
        if !heard.is_empty() {
            break heard;
        }
        assert!(start.elapsed() < PATIENCE, "it said nothing");
        sleep(Duration::from_millis(5));
    };
    // GTK has its own way with quotes.
    assert_eq!(heard.concat().replace('"', ""), format!("remove: ID={id}"));
}

#[test]
fn we_say_once_that_we_appeared_and_when_we_were_asked_for() {
    let desktop = Desktop::new();
    let mut display = desktop.connect();
    display.started_with("launcher-1_TIME4242");
    assert_eq!(desktop.heard(&mut display), Vec::<String>::new());
    open(&mut display);
    assert_eq!(desktop.heard(&mut display), [r#"remove: ID="launcher-1_TIME4242""#]);
    assert_eq!(desktop.property("_NET_STARTUP_ID"), b"launcher-1_TIME4242");
    assert_eq!(desktop.property("_NET_WM_USER_TIME"), 4242_u32.to_le_bytes());
    open(&mut display);
    display.started().unwrap();
    assert_eq!(desktop.heard(&mut display), Vec::<String>::new());
}

#[test]
fn a_window_that_comes_late_still_says_when_the_program_was_asked_for() {
    let desktop = Desktop::new();
    let mut display = desktop.connect();
    display.started_with("launcher-1_TIME4242");
    // There was none at once, so nobody waits any more.
    display.started().unwrap();
    open(&mut display);
    assert_eq!(desktop.heard(&mut display), [r#"remove: ID="launcher-1_TIME4242""#]);
    assert_eq!(desktop.property("_NET_WM_USER_TIME"), 4242_u32.to_le_bytes());
}

#[test]
fn a_program_with_no_window_and_one_that_did_not_start_are_not_waited_for() {
    let desktop = Desktop::new();
    let mut display = desktop.connect();
    display.started_with("bad\nid");
    display.started().unwrap();
    assert_eq!(desktop.heard(&mut display), Vec::<String>::new());
    display.started_with("x");
    display.started().unwrap();
    display.next_incoming().unwrap();
    assert_eq!(desktop.heard(&mut display), [r#"remove: ID="x""#]);

    let quiet = display.launch(None, None).unwrap();
    assert!(quiet.ends_with("_TIME0"));
    display.not_launched(&quiet).unwrap();
    display.next_incoming().unwrap();
    assert!(desktop.heard(&mut display).is_empty(), "nobody was told that it starts");

    let id = display.launch(Some(&Starting::default()), Some(5)).unwrap();
    assert_ne!(id, display.launch(None, Some(5)).unwrap());
    desktop.heard(&mut display);
    for _ in 0..2 {
        display.not_launched(&id).unwrap();
    }
    display.next_incoming().unwrap();
    assert_eq!(desktop.heard(&mut display), [format!(r#"remove: ID="{id}""#)]);
}

/// A command that the user started hands over to this program, which has windows already.
#[test]
fn what_another_process_was_started_for_is_done_here() {
    let desktop = Desktop::new();
    let mut display = desktop.connect();
    for bad in ["bad\nid", ""] {
        display.appeared(bad).unwrap();
    }
    display.appeared("launcher-1_TIME4242").unwrap();
    display.next_incoming().unwrap();
    assert_eq!(desktop.heard(&mut display), [r#"remove: ID="launcher-1_TIME4242""#]);
    // The clock is the server's own, and goes on.
    let first = display.now().unwrap();
    sleep(Duration::from_millis(30));
    let passed = display.now().unwrap().wrapping_sub(first);
    assert!((20..10_000).contains(&passed), "{passed} ms");
}
