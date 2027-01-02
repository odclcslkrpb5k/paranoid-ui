//! A window with all of a monitor, and a pointer that is not shown. The test is the window manager.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Event, Pointer, Size};
use paranoid_ui_x11::{Asked, Display, Incoming, Options, WindowId};
use x11rb::connection::Connection;
use x11rb::protocol::Event as X;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

/// The server, a program of ours, and the window manager.
struct Desk {
    server: Child,
    display: Display,
    manager: RustConnection,
    root: u32,
}

impl Drop for Desk {
    fn drop(&mut self) {
        drop(self.server.kill());
        drop(self.server.wait());
    }
}

#[expect(clippy::unwrap_used, clippy::expect_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "400x300x24", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        let name = format!(":{}", number.trim());
        let start = Instant::now();
        // It names its display a moment before it listens.
        let (manager, _) = loop {
            match RustConnection::connect(Some(&name)) {
                Ok(connection) => break connection,
                Err(why) => assert!(start.elapsed() < PATIENCE, "{why}"),
            }
            sleep(Duration::from_millis(5));
        };
        let root = manager.setup().roots.first().unwrap().root;
        // What is sent to the root for the manager. It does not redirect, so windows open by themselves.
        let look = ChangeWindowAttributesAux::new().event_mask(EventMask::SUBSTRUCTURE_NOTIFY);
        manager.change_window_attributes(root, &look).unwrap().check().unwrap();
        Self { server, display: Display::connect(Some(&name)).unwrap(), manager, root }
    }

    /// Opens a window as large as the screen.
    fn open(&mut self) -> WindowId {
        let size = Size::new(400, 300);
        let options = Options {
            title: "Film".into(),
            class: "test".into(),
            size,
            min_size: size,
            icon: None,
            resizable: true,
            parent: None,
            modal: false,
            popup: false,
            at_pointer: false,
            asked: Asked::Nobody,
        };
        let id = self.display.open(&options).unwrap();
        // It waits for an answer, so the server has done all of it.
        self.display.desktop().unwrap();
        id
    }

    fn atom(&self, name: &str) -> u32 {
        self.manager.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    /// The window that a request is about, and what it says.
    fn asked(&self, kind: &str) -> (u32, [u32; 5]) {
        let (kind, start) = (self.atom(kind), Instant::now());
        loop {
            match self.manager.poll_for_event().unwrap() {
                Some(X::ClientMessage(e)) if e.type_ == kind => {
                    return (e.window, e.data.as_data32());
                }
                Some(_) => {}
                None => sleep(Duration::from_millis(1)),
            }
            assert!(start.elapsed() < PATIENCE, "it was not asked");
        }
    }

    /// Writes the states of a window down, as a manager does.
    fn set_states(&self, window: u32, states: &[&str]) {
        let states: Vec<u32> = states.iter().map(|state| self.atom(state)).collect();
        let (name, replace) = (self.atom("_NET_WM_STATE"), PropMode::REPLACE);
        let kind = AtomEnum::ATOM;
        self.manager.change_property32(replace, window, name, kind, &states).unwrap();
        self.manager.sync().unwrap();
    }

    /// Every news of all of a monitor that there is by now.
    fn news(&mut self) -> Vec<bool> {
        self.display.desktop().unwrap();
        let mut news = Vec::new();
        while let Some(incoming) = self.display.next_incoming().unwrap() {
            if let Incoming::Window(_, Event::Fullscreen(is_full)) = incoming {
                news.push(is_full);
            }
        }
        news
    }

    /// Whether anything of the pointer shows.
    fn shows_pointer(&mut self) -> bool {
        // Whatever we asked for has been done.
        self.display.desktop().unwrap();
        let image = self.manager.xfixes_get_cursor_image().unwrap().reply().unwrap();
        image.cursor_image.iter().any(|&pixel| pixel != 0)
    }
}

#[test]
fn the_manager_is_asked_and_what_it_does_is_heard_once() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.news();
    let state = desk.atom("_NET_WM_STATE_FULLSCREEN");
    for wanted in [true, false] {
        desk.display.set_fullscreen(id, wanted).unwrap();
        desk.display.desktop().unwrap();
        let (_, data) = desk.asked("_NET_WM_STATE");
        // Add or remove, just this, asked for by an application.
        assert_eq!(data, [wanted.into(), state, 0, 1, 0]);
        assert_eq!(desk.news(), [], "the manager has not done it");
    }
    desk.display.set_fullscreen(id, true).unwrap();
    desk.display.desktop().unwrap();
    let (window, _) = desk.asked("_NET_WM_STATE");
    // The user made it so there, and other states come and go.
    desk.set_states(window, &["_NET_WM_STATE_ABOVE"]);
    assert_eq!(desk.news(), []);
    desk.set_states(window, &["_NET_WM_STATE_ABOVE", "_NET_WM_STATE_FULLSCREEN"]);
    assert_eq!(desk.news(), [true]);
    desk.set_states(window, &["_NET_WM_STATE_FULLSCREEN"]);
    assert_eq!(desk.news(), []);
    desk.set_states(window, &[]);
    assert_eq!(desk.news(), [false]);
}

#[test]
fn a_pointer_that_is_hidden_shows_nothing_and_comes_back() {
    let mut desk = Desk::new();
    let id = desk.open();
    let (root, none) = (desk.root, x11rb::NONE);
    desk.manager.warp_pointer(none, root, 0, 0, 0, 0, 100, 100).unwrap();
    desk.manager.xfixes_query_version(5, 0).unwrap().reply().unwrap();
    desk.display.set_pointer(id, Pointer::Text).unwrap();
    assert!(desk.shows_pointer());
    desk.display.set_pointer(id, Pointer::Hidden).unwrap();
    assert!(!desk.shows_pointer());
    desk.display.set_pointer(id, Pointer::Text).unwrap();
    assert!(desk.shows_pointer());
}
