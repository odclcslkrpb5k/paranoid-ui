//! A popup window on a real X server: where it opens, and how it gets the keyboard from whoever has
//! it.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Event, Hotkey, Key, Modifiers, Point, Size};
use paranoid_ui_x11::{Asked, Display, Incoming, Options, WindowId};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, GrabMode, GrabStatus,
    KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT, PropMode,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);
const ASYNC: GrabMode = GrabMode::ASYNC;
/// The keycode of "a" on Xvfb's keyboard.
const A: u8 = 38;

/// The server, a program of ours, and another one.
struct Desk {
    server: Child,
    display: Display,
    other: RustConnection,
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
        let (other, _) = loop {
            match RustConnection::connect(Some(&name)) {
                Ok(connection) => break connection,
                Err(why) => assert!(start.elapsed() < PATIENCE, "{why}"),
            }
            sleep(Duration::from_millis(5));
        };
        let root = other.setup().roots.first().unwrap().root;
        Self { server, display: Display::connect(Some(&name)).unwrap(), other, root }
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.other.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
        self.other.sync().unwrap();
    }

    fn open(&mut self, size: Size) -> WindowId {
        let options = Options {
            title: "Popup".into(),
            class: "test".into(),
            size,
            min_size: size,
            icon: None,
            resizable: false,
            parent: None,
            modal: false,
            popup: true,
            at_pointer: false,
            asked: Asked::Nobody,
        };
        let id = self.display.open(&options).unwrap();
        // It waits for an answer, so the server has done all of it.
        self.display.desktop().unwrap();
        id
    }

    /// Where the only window is, and how large.
    fn place(&self) -> (i16, i16, u16, u16) {
        let windows = self.other.query_tree(self.root).unwrap().reply().unwrap().children;
        let shown = |&window: &u32| {
            let look = self.other.get_window_attributes(window).unwrap().reply().unwrap();
            look.map_state == x11rb::protocol::xproto::MapState::VIEWABLE
        };
        let window = windows.into_iter().find(shown).unwrap();
        let place = self.other.get_geometry(window).unwrap().reply().unwrap();
        (place.x, place.y, place.width, place.height)
    }

    /// The next event that `wanted` knows, as a program of ours would wait for it.
    fn await_event(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        let start = Instant::now();
        loop {
            if let Some(Incoming::Window(_, event)) = self.display.next_incoming().unwrap()
                && wanted(&event)
            {
                return event;
            }
            assert!(start.elapsed() < PATIENCE, "waited too long");
            sleep(Duration::from_millis(1));
        }
    }

    fn grab_keyboard(&self) -> GrabStatus {
        let grab = self.other.grab_keyboard(false, self.root, 0_u32, ASYNC, ASYNC).unwrap();
        grab.reply().unwrap().status
    }

    fn cardinals(&self, name: &str, values: &[u32]) {
        let name = self.other.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
        let (replace, kind) = (PropMode::REPLACE, AtomEnum::CARDINAL);
        self.other.change_property32(replace, self.root, name, kind, values).unwrap();
        self.other.sync().unwrap();
    }
}

#[test]
fn it_opens_at_the_pointer_where_no_panel_is() {
    let mut desk = Desk::new();
    desk.fake(MOTION_NOTIFY_EVENT, 0, 50, 60);
    let id = desk.open(Size::new(100, 80));
    assert_eq!(desk.place(), (50, 60, 100, 80));
    desk.display.close(id).unwrap();
    // The second desktop has a panel of 30 at the bottom, and it is the one shown.
    desk.cardinals("_NET_WORKAREA", &[0, 0, 400, 300, 0, 0, 400, 270]);
    desk.cardinals("_NET_CURRENT_DESKTOP", &[1]);
    desk.fake(MOTION_NOTIFY_EVENT, 0, 390, 290);
    let id = desk.open(Size::new(100, 80));
    assert_eq!(desk.place(), (300, 190, 100, 80));
    let size = Size::new(120, 200);
    desk.display.set_sizes(id, size, Some(size)).unwrap();
    desk.display.desktop().unwrap();
    assert_eq!(desk.place(), (280, 70, 120, 200), "it grew, and all of it can still be seen");
    // Nonsense from a window manager is not believed.
    desk.display.close(id).unwrap();
    desk.cardinals("_NET_WORKAREA", &[9, 9, 9, 9, 5000, 5000, u32::MAX, 0]);
    desk.open(Size::new(100, 80));
    assert_eq!(desk.place(), (300, 220, 100, 80));
}

#[test]
fn it_waits_for_the_keyboard_and_then_hears_every_key_and_press() {
    let mut desk = Desk::new();
    desk.fake(MOTION_NOTIFY_EVENT, 0, 50, 60);
    assert_eq!(desk.grab_keyboard(), GrabStatus::SUCCESS);
    let id = desk.open(Size::new(100, 80));
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(200) {
        assert!(!matches!(
            desk.display.next_incoming(),
            Ok(Some(Incoming::Window(_, Event::NoHold | Event::CloseRequested)))
        ));
        sleep(Duration::from_millis(5));
    }
    desk.other.ungrab_keyboard(0_u32).unwrap();
    desk.other.sync().unwrap();
    // As the hotkey's owner lets go, it takes hold.
    while desk.grab_keyboard() == GrabStatus::SUCCESS {
        desk.other.ungrab_keyboard(0_u32).unwrap();
        desk.other.sync().unwrap();
        desk.display.next_incoming().unwrap();
        sleep(Duration::from_millis(5));
        assert!(start.elapsed() < PATIENCE, "it never took the keyboard");
    }
    desk.fake(KEY_PRESS_EVENT, A, 0, 0);
    desk.fake(KEY_RELEASE_EVENT, A, 0, 0);
    let key = desk.await_event(|event| matches!(event, Event::Key(..)));
    assert!(matches!(key, Event::Key(Key::Char('a'), _)));
    desk.fake(MOTION_NOTIFY_EVENT, 0, 10, 20);
    desk.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    desk.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    let press = desk.await_event(|event| matches!(event, Event::Pressed(..)));
    assert!(matches!(press, Event::Pressed(at, ..) if at == Point::new(-40, -40)), "{press:?}");
    desk.display.close(id).unwrap();
    desk.display.desktop().unwrap();
    assert_eq!(desk.grab_keyboard(), GrabStatus::SUCCESS, "free again");
}

/// Each press is told as a possible hotkey, and then as what it types.
#[test]
fn keys_that_type_nothing_can_be_hotkeys() {
    let mut desk = Desk::new();
    desk.open(Size::new(100, 80));
    let map = desk.other.get_keyboard_mapping(8, 248).unwrap().reply().unwrap();
    let per_key = usize::from(map.keysyms_per_keycode);
    let code = |symbol: u32| {
        let is_it = |row: &[u32]| row.first() == Some(&symbol);
        u8::try_from(map.keysyms.chunks(per_key).position(is_it).unwrap()).unwrap() + 8
    };
    let (ctrl, shift, alt, logo) = (code(0xffe3), code(0xffe1), code(0xffe9), code(0xffeb));
    let mut tell = |held: &[u8], key: u8| {
        for &code in held.iter().chain([&key]) {
            desk.fake(KEY_PRESS_EVENT, code, 0, 0);
        }
        for &code in held.iter().chain([&key]) {
            desk.fake(KEY_RELEASE_EVENT, code, 0, 0);
        }
        let is_key = |event: &Event| matches!(event, Event::Key(..) | Event::KeyDown(_));
        for _ in held {
            assert_eq!(desk.await_event(is_key), Event::KeyDown(None), "it is only held");
        }
        let Event::KeyDown(key) = desk.await_event(is_key) else {
            panic!("it types before it is down");
        };
        let name = key.as_ref().map(Hotkey::to_string).unwrap_or_default();
        // The next would be told of this one otherwise.
        let start = Instant::now();
        let mut typed = false;
        while start.elapsed() < Duration::from_millis(100) {
            let event = desk.display.next_incoming().unwrap();
            typed |= matches!(event, Some(Incoming::Window(_, Event::Key(..))));
        }
        (name, typed)
    };
    assert_eq!(tell(&[ctrl, alt], A), (String::from("<Primary><Alt>a"), true));
    assert_eq!(tell(&[logo], A), (String::from("<Super>a"), true));
    assert_eq!(tell(&[ctrl, shift], code(0xff09)), (String::from("<Primary><Shift>Tab"), true));
    assert_eq!(tell(&[ctrl], code(0xff61)), (String::from("<Primary>Print"), false));
}

#[test]
fn a_window_too_large_for_its_monitor_gets_smaller_in_its_shape() {
    let desk = Desk::new();
    // A panel takes the lower 52 of 300. With 48 for a frame that leaves 384 by 200.
    desk.cardinals("_NET_CURRENT_DESKTOP", &[0]);
    desk.cardinals("_NET_WORKAREA", &[0, 0, 400, 248]);
    for (wanted, got) in [
        ((384, 200), (384, 200)),
        ((3840, 2160), (355, 200)),
        ((3840, 1000), (384, 100)),
        ((100, 4000), (5, 200)),
        ((1, 100_000), (1, 200)),
    ] {
        let size = desk.display.fitting(Size::new(wanted.0, wanted.1)).unwrap();
        assert_eq!((size.w(), size.h()), got, "{wanted:?}");
    }
}

/// The server itself repeats a key that is held.
#[test]
fn a_key_that_is_held_says_that_it_repeats() {
    let mut desk = Desk::new();
    desk.open(Size::new(100, 80));
    let is_key =
        |event: &Event| matches!(event, Event::Key(..) | Event::KeyDown(_) | Event::KeyRepeats);
    let a = Event::Key(Key::Char('a'), Modifiers::default());
    desk.fake(KEY_PRESS_EVENT, A, 0, 0);
    assert!(matches!(desk.await_event(is_key), Event::KeyDown(Some(_))));
    assert_eq!(desk.await_event(is_key), a);
    for _ in 0..3 {
        assert_eq!(desk.await_event(is_key), Event::KeyRepeats);
        assert_eq!(desk.await_event(is_key), a);
    }
    desk.fake(KEY_RELEASE_EVENT, A, 0, 0);
    // Whatever was on its way.
    desk.display.desktop().unwrap();
    while desk.display.next_incoming().unwrap().is_some() {}
    // Pressed again, it is a new one.
    sleep(Duration::from_millis(5));
    desk.fake(KEY_PRESS_EVENT, A, 0, 0);
    assert!(matches!(desk.await_event(is_key), Event::KeyDown(Some(_))));
    desk.fake(KEY_RELEASE_EVENT, A, 0, 0);
}

#[test]
fn it_gives_up_when_nobody_lets_go_of_the_keyboard() {
    let mut desk = Desk::new();
    assert_eq!(desk.grab_keyboard(), GrabStatus::SUCCESS);
    desk.open(Size::new(100, 80));
    let start = Instant::now();
    desk.await_event(|event| matches!(event, Event::NoHold));
    assert!(start.elapsed() > Duration::from_millis(900));
}
