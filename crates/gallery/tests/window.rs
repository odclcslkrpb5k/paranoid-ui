//! The gallery in a real window: Xvfb is the X server, and XTEST the mouse and keyboard.

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, EventMask, ImageFormat, InputFocus,
    KEY_PRESS_EVENT, KEY_RELEASE_EVENT, KeyPressEvent, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes, on a loaded machine too.
const PATIENCE: Duration = Duration::from_secs(20);

const FACE: [u8; 3] = [0xa8, 0xb2, 0xc6];
const AMBER: [u8; 3] = [0x00, 0xcb, 0xfe];

struct Screen {
    server: Child,
    gallery: Child,
    x: RustConnection,
    root: u32,
    window: u32,
}

impl Drop for Screen {
    fn drop(&mut self) {
        for child in [&mut self.gallery, &mut self.server] {
            // Either may have ended by itself, which is what some tests are about.
            drop(child.kill());
            drop(child.wait());
        }
    }
}

fn wait_for<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(value) = ready() {
            return value;
        }
        assert!(start.elapsed() < PATIENCE, "waited too long for {what}");
        sleep(Duration::from_millis(10));
    }
}

#[expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Screen {
    fn start(extra: &[&str]) -> Self {
        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "700x600x24", "-nolisten", "tcp"])
            .args(extra)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        let display = format!(":{}", number.trim());
        let (x, screen) = wait_for("the server", || RustConnection::connect(Some(&display)).ok());
        let root = x.setup().roots[screen].root;
        let gallery = Command::new(env!("CARGO_BIN_EXE_paranoid-ui-gallery"))
            .env("DISPLAY", &display)
            .spawn()
            .unwrap();
        let window = wait_for("the window", || {
            let children = x.query_tree(root).unwrap().reply().unwrap().children;
            children.into_iter().find(|&w| !title(&x, w).is_empty())
        });
        let screen = Self { server, gallery, x, root, window };
        wait_for("the first frame", || (screen.pixel(3, 3) == FACE).then_some(()));
        // No window manager runs here to do it.
        screen.x.set_input_focus(InputFocus::PARENT, window, 0_u32).unwrap();
        screen.x.sync().unwrap();
        screen
    }

    /// Blue, green, red.
    fn pixels(&self) -> Vec<u8> {
        let size = self.x.get_geometry(self.window).unwrap().reply().unwrap();
        let format = ImageFormat::Z_PIXMAP;
        let image = self.x.get_image(format, self.window, 0, 0, size.width, size.height, !0);
        image.unwrap().reply().unwrap().data
    }

    fn pixel(&self, x: i16, y: i16) -> [u8; 3] {
        let image = self.x.get_image(ImageFormat::Z_PIXMAP, self.window, x, y, 1, 1, !0);
        image.unwrap().reply().unwrap().data[..3].try_into().unwrap()
    }

    fn fake(&self, kind: u8, detail: u8, x: i16, y: i16) {
        self.x.xtest_fake_input(kind, detail, 0, self.root, x, y, 0).unwrap();
        self.x.sync().unwrap();
    }

    fn key(&self, keysym: u32) {
        let setup = self.x.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = self.x.get_keyboard_mapping(first, last - first + 1).unwrap().reply().unwrap();
        let per_key = usize::from(map.keysyms_per_keycode);
        let at = map.keysyms.chunks(per_key).position(|row| row[0] == keysym).unwrap();
        let code = first + u8::try_from(at).unwrap();
        self.fake(KEY_PRESS_EVENT, code, 0, 0);
        self.fake(KEY_RELEASE_EVENT, code, 0, 0);
    }

    fn ended(&mut self) -> ExitStatus {
        wait_for("the end", || self.gallery.try_wait().unwrap())
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn title(x: &RustConnection, window: u32) -> String {
    let name = x.get_property(false, window, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 99).unwrap();
    name.reply().map_or_else(|_| String::new(), |p| String::from_utf8(p.value).unwrap())
}

/// Escape goes nowhere, Tab to the first entry, and what is typed shows.
#[test]
fn keys_reach_the_widget_with_the_keyboard() {
    let screen = Screen::start(&[]);
    assert_eq!(title(&screen.x, screen.window), "Gallery");
    let amber = |s: &Screen| s.pixels().chunks(4).filter(|p| p[..3] == AMBER).count();
    assert_eq!(amber(&screen), 0);
    screen.key(0xff09);
    wait_for("an amber entry", || (amber(&screen) > 1000).then_some(()));
    let before = screen.pixels();
    screen.key(0x78);
    wait_for("the letter", || (screen.pixels() != before).then_some(()));
}

#[test]
fn a_made_up_key_press_is_not_believed() {
    let screen = Screen::start(&[]);
    screen.key(0xff09);
    wait_for("an amber entry", || screen.pixels().chunks(4).any(|p| p[..3] == AMBER).then_some(()));
    let before = screen.pixels();
    // Another program sends "x" to the window: xdotool's `--window` does just this.
    let x_key = 53;
    let mut event = KeyPressEvent {
        response_type: KEY_PRESS_EVENT,
        detail: x_key,
        sequence: 0,
        time: 0,
        root: screen.root,
        event: screen.window,
        child: 0,
        root_x: 0,
        root_y: 0,
        event_x: 0,
        event_y: 0,
        state: 0_u16.into(),
        same_screen: true,
    };
    for _ in 0..3 {
        screen.x.send_event(false, screen.window, EventMask::KEY_PRESS, event).unwrap();
        event.sequence = 0;
    }
    screen.x.sync().unwrap();
    sleep(Duration::from_millis(300));
    assert!(screen.pixels() == before, "it typed");
}

#[test]
fn the_window_follows_a_resize_without_shared_memory_too() {
    for extra in [&[][..], &["-extension", "MIT-SHM"]] {
        let screen = Screen::start(extra);
        let change = x11rb::protocol::xproto::ConfigureWindowAux::new().width(650).height(580);
        screen.x.configure_window(screen.window, &change).unwrap();
        wait_for("the new corner", || (screen.pixel(648, 578) == FACE).then_some(()));
    }
}

#[test]
fn the_mouse_clicks_and_quit_ends_the_program() {
    let mut screen = Screen::start(&[]);
    let size = screen.x.get_geometry(screen.window).unwrap().reply().unwrap();
    let (x, y) =
        (i16::try_from(size.width).unwrap() - 25, i16::try_from(size.height).unwrap() - 25);
    screen.fake(MOTION_NOTIFY_EVENT, 0, x, y);
    screen.fake(4, 1, 0, 0);
    wait_for("an amber button", || {
        screen.pixels().chunks(4).any(|p| p[..3] == AMBER).then_some(())
    });
    assert!(screen.gallery.try_wait().unwrap().is_none());
    screen.fake(5, 1, 0, 0);
    assert!(screen.ended().success());
}

#[test]
fn the_window_managers_close_ends_the_program() {
    let mut screen = Screen::start(&[]);
    let atom = |name: &[u8]| screen.x.intern_atom(false, name).unwrap().reply().unwrap().atom;
    let data = [atom(b"WM_DELETE_WINDOW"), 0, 0, 0, 0];
    let message = ClientMessageEvent::new(32, screen.window, atom(b"WM_PROTOCOLS"), data);
    screen.x.send_event(false, screen.window, EventMask::NO_EVENT, message).unwrap();
    screen.x.sync().unwrap();
    assert!(screen.ended().success());
}

#[test]
fn a_lost_server_ends_the_program_with_a_reason() {
    let mut screen = Screen::start(&[]);
    screen.server.kill().unwrap();
    assert_eq!(screen.ended().code(), Some(1));
}
