//! What scrolls: a wheel, or fingers on a touchpad. The server's own test pointer plays both.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Event, Size};
use paranoid_ui_x11::{Asked, Display, Incoming, Options, WindowId};
use x11rb::connection::Connection as _;
use x11rb::protocol::xinput::{ConnectionExt as _, Device, XIChangePropertyAux};
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, MOTION_NOTIFY_EVENT, PropMode,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

struct Desk {
    server: Child,
    name: String,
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
        Self { server, name, other, root }
    }

    /// Says of the test pointer what a driver says of its device.
    fn give(&self, property: &str) {
        self.other.xinput_xi_query_version(2, 1).unwrap().reply().unwrap();
        let property = self.other.intern_atom(false, property.as_bytes()).unwrap().reply().unwrap();
        let integer = self.other.intern_atom(false, b"INTEGER").unwrap().reply().unwrap();
        let devices = self.other.xinput_xi_query_device(Device::ALL).unwrap().reply().unwrap();
        let is_it = |name: &[u8]| String::from_utf8_lossy(name).contains("XTEST pointer");
        let device = devices.infos.iter().find(|device| is_it(&device.name)).unwrap();
        let value = XIChangePropertyAux::Data8(vec![0]);
        let (id, mode) = (device.deviceid, PropMode::REPLACE);
        let (property, kind) = (property.atom, integer.atom);
        let request = self.other.xinput_xi_change_property(id, mode, property, kind, 1, &value);
        request.unwrap().check().unwrap();
    }

    /// Opens a window as large as the screen.
    fn open(&self) -> (Display, WindowId) {
        let mut display = Display::connect(Some(&self.name)).unwrap();
        let size = Size::new(400, 300);
        let options = Options {
            title: "Wheel".into(),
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
        let id = display.open(&options).unwrap();
        // It waits for an answer, so the server has done all of it.
        display.desktop().unwrap();
        (display, id)
    }

    /// Turns the wheel by a step, down or up.
    fn turn(&self, button: u8) {
        for (kind, detail) in
            [(MOTION_NOTIFY_EVENT, 0), (BUTTON_PRESS_EVENT, button), (BUTTON_RELEASE_EVENT, button)]
        {
            self.other.xtest_fake_input(kind, detail, 0, self.root, 50, 50, 0).unwrap();
        }
        self.other.sync().unwrap();
    }
}

/// The next so many things that a window hears of scrolling: 0 for fingers, 1 for a wheel, and else how far.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn heard(display: &mut Display, count: usize) -> Vec<i32> {
    let start = Instant::now();
    let mut heard = Vec::new();
    while heard.len() < count {
        assert!(start.elapsed() < PATIENCE, "only {heard:?}");
        match display.next_incoming().unwrap() {
            Some(Incoming::Window(_, Event::Fingers(is_so))) => heard.push(i32::from(!is_so)),
            Some(Incoming::Window(_, Event::Wheel(_, by, _))) => heard.push(by),
            Some(_) => {}
            None => sleep(Duration::from_millis(1)),
        }
    }
    heard
}

#[test]
fn a_touchpad_is_told_from_a_wheel_by_what_its_driver_says() {
    for (property, sign) in [
        (None, 1),
        (Some("libinput Tapping Enabled"), 0),
        (Some("Synaptics Off"), 0),
        (Some("Other"), 1),
    ] {
        let desk = Desk::new();
        if let Some(property) = property {
            desk.give(property);
        }
        let (mut display, _id) = desk.open();
        desk.turn(5);
        desk.turn(4);
        // Once is enough, and before the first.
        assert_eq!(heard(&mut display, 3), [sign, 120, -120], "{property:?}");
    }
}
