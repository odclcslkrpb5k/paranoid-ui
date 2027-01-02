//! The gallery in a real window: Xvfb is the X server, and XTEST the mouse and keyboard.

#[path = "../../ui/src/input_method/fake.rs"]
mod fake;

use std::ffi::OsStr;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process};
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClientMessageEvent, ConnectionExt as _,
    CreateWindowAux, EventMask, ImageFormat, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT,
    KeyPressEvent, MOTION_NOTIFY_EVENT, WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes, on a loaded machine too.
const PATIENCE: Duration = Duration::from_secs(20);

/// The repository's own fonts: sizes then do not depend on the machine.
const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/fonts/fonts.conf");

/// What keys make together: not those of whoever runs the tests.
const RULES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/Compose");

const FACE: [u8; 3] = [0xa8, 0xb2, 0xc6];
const AMBER: [u8; 3] = [0x00, 0xcb, 0xfe];
/// Of what stays down.
const SLATE: [u8; 3] = [0x82, 0x6f, 0x68];

/// A folder for what the gallery remembers, removed at its end.
struct Cache(PathBuf);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl Cache {
    fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = format!("paranoid-ui-gallery-{name}-{}-{number}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        std::fs::create_dir(&folder).unwrap();
        Self(folder)
    }

    fn file(&self) -> PathBuf {
        self.0.join("paranoid-ui/fonts-2")
    }

    fn lists(&self) -> PathBuf {
        self.0.join("paranoid-ui/fallbacks-1")
    }
}

impl Drop for Cache {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

/// A screen without a window manager, and its name.
#[expect(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a test helper: a panic is the failure"
)]
fn server(extra: &[&str]) -> (Child, String) {
    let mut server = Command::new("Xvfb")
        .args(["-displayfd", "1", "-screen", "0", "700x800x24", "-nolisten", "tcp"])
        .args(extra)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("Xvfb is installed");
    let mut number = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
    let display = format!(":{}", number.trim());
    (server, display)
}

/// Set while the tests are run with an embedded gallery.
const EMBEDDED: &str = "PARANOID_UI_EMBEDDED";

struct Screen {
    /// Its own, so that no test leaves anything with whoever runs it.
    cache: Cache,
    server: Child,
    gallery: Child,
    x: RustConnection,
    /// The server's name.
    display: String,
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
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Screen {
    fn start(extra: &[&str]) -> Self {
        Self::start_with(extra, &[])
    }

    fn start_with(extra: &[&str], variables: &[(&str, &OsStr)]) -> Self {
        let file = std::env::var_os(EMBEDDED).is_some().then_some(FONTS);
        Self::start_as(extra, variables, file)
    }

    /// With a file, the gallery is in the window of another program that shows it.
    fn start_as(extra: &[&str], variables: &[(&str, &OsStr)], file: Option<&str>) -> Self {
        let cache = Cache::new("own");
        let (server, display) = server(extra);
        let (x, screen) = wait_for("the server", || RustConnection::connect(Some(&display)).ok());
        let root = x.setup().roots[screen].root;
        let gallery = env!("CARGO_BIN_EXE_paranoid-ui-gallery");
        let mut command = if let Some(file) = file {
            let mut command = Command::new(env!("CARGO_BIN_EXE_embed"));
            command.args([file, gallery]);
            command
        } else {
            Command::new(gallery)
        };
        let gallery = command
            .env("DISPLAY", &display)
            .env("FONTCONFIG_FILE", FONTS)
            .env("XCOMPOSEFILE", RULES)
            .env("XDG_CACHE_HOME", &cache.0)
            .env("HOME", &cache.0)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_DATA_HOME")
            .env_remove("XDG_STATE_HOME")
            .env_remove("GTK_IM_MODULE")
            .env_remove("XMODIFIERS")
            .envs(variables.iter().copied())
            .env("DESKTOP_STARTUP_ID", "test_TIME1")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let window = wait_for("the window", || {
            let children = x.query_tree(root).unwrap().reply().unwrap().children;
            children.into_iter().find(|&w| !title(&x, w).is_empty())
        });
        let screen = Self { cache, server, gallery, x, display, root, window };
        // A host's window is there before its guest is, and grows once it knows how much room that needs. The button that stays down is far down.
        wait_for("the first frame", || {
            let is_there = title(&screen.x, window) == "Gallery" && screen.pixel(3, 3) == FACE;
            (is_there && screen.pixel(400, 305) == SLATE).then_some(())
        });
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
        let code = self.code(keysym);
        self.fake(KEY_PRESS_EVENT, code, 0, 0);
        self.fake(KEY_RELEASE_EVENT, code, 0, 0);
    }

    fn code(&self, keysym: u32) -> u8 {
        let setup = self.x.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let map = self.x.get_keyboard_mapping(first, last - first + 1).unwrap().reply().unwrap();
        let per_key = usize::from(map.keysyms_per_keycode);
        let at = map.keysyms.chunks(per_key).position(|row| row[0] == keysym).unwrap();
        first + u8::try_from(at).unwrap()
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

/// The program that makes Chinese of the keys sees them first, and is told where the caret is.
#[test]
fn an_input_method_has_the_first_claim_on_a_key() {
    let mut method = fake::Fake::new();
    method.start();
    let variables = [
        ("DBUS_SESSION_BUS_ADDRESS", OsStr::new(method.address_text())),
        ("GTK_IM_MODULE", OsStr::new("ibus")),
    ];
    let screen = Screen::start_with(&[], &variables);
    // Not before something is written in: a program that only asks for a password never does.
    assert!(!method.is_asked(Duration::from_millis(500)));
    screen.key(0xff09);
    method.asked("SetCapabilities");
    method.asked("FocusIn");
    // Two at once: the second waits for the first.
    screen.key(0x78);
    screen.key(0x79);
    let mut x = method.key();
    if x.symbol == 0xff09 {
        // Tab was pressed for nobody else, and let go in the entry.
        x.answer(false);
        x = method.key();
    }
    let before = method.place.clone();
    assert!(before[3] > 10, "as high as a line: {before:?}");
    assert_eq!((x.symbol, x.state), (0x78, 0));
    let is_lit = |screen: &Screen| screen.pixels().chunks(4).any(|p| p[..3] == AMBER);
    wait_for("an amber entry", || is_lit(&screen).then_some(()));
    let empty = screen.pixels();
    sleep(Duration::from_millis(200));
    assert!(screen.pixels() == empty, "it is not typed yet");
    let made = vec![fake::text("\u{e4}", None), 1_u32.into(), true.into()];
    method.say("UpdatePreeditText", made);
    x.answer(true);
    let mut up = method.key();
    assert_eq!((up.symbol, up.state >> 30), (0x78, 1));
    up.answer(false);
    let y = method.key();
    assert_eq!(y.symbol, 0x79);
    // It knows where the caret went to before it is asked about another key, and what was made is there to be seen.
    wait_for("what was made", || (screen.pixels() != empty).then_some(()));
    method.say("CommitText", vec![fake::text("\u{e4}\u{f6}", None)]);
    y.answer(true);
    up = method.key();
    up.answer(false);
    let after = method.place.clone();
    assert!(after[0] > before[0] + 5 && after[1] == before[1], "{before:?} {after:?}");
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

/// The popups on the screen, oldest first: windows the window manager is not to touch.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn popups(screen: &Screen) -> Vec<(u32, i16, i16, i16, i16)> {
    let children = screen.x.query_tree(screen.root).unwrap().reply().unwrap().children;
    let mut popups = Vec::new();
    for window in children {
        // One may close between the question and the answer.
        let look = screen.x.get_window_attributes(window).unwrap().reply();
        let place = screen.x.get_geometry(window).unwrap().reply();
        let (Ok(look), Ok(place)) = (look, place) else { continue };
        if look.override_redirect && look.map_state == x11rb::protocol::xproto::MapState::VIEWABLE {
            let (w, h) =
                (i16::try_from(place.width).unwrap(), i16::try_from(place.height).unwrap());
            popups.push((window, place.x, place.y, w, h));
        }
    }
    popups
}

/// The first popup, once it has the mouse. It is on the screen a moment before that, and a click in between would go elsewhere.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn open_menu(screen: &Screen) -> Option<(u32, i16, i16, i16, i16)> {
    let popup = popups(screen).first().copied()?;
    let (how, none) = (x11rb::protocol::xproto::GrabMode::ASYNC, 0_u32);
    let nothing = EventMask::NO_EVENT;
    // Nobody else is served meanwhile, or this might be what keeps the program from it.
    screen.x.grab_server().unwrap();
    let grab = screen.x.grab_pointer(false, screen.root, nothing, how, how, none, none, none);
    let status = grab.unwrap().reply().unwrap().status;
    let is_free = status == x11rb::protocol::xproto::GrabStatus::SUCCESS;
    if is_free {
        screen.x.ungrab_pointer(none).unwrap();
    }
    screen.x.ungrab_server().unwrap();
    screen.x.sync().unwrap();
    (!is_free).then_some(popup)
}

#[test]
fn menus_open_in_windows_of_their_own_and_hold_the_mouse() {
    let mut screen = Screen::start(&[]);
    let right_click = |x, y| {
        screen.fake(MOTION_NOTIFY_EVENT, 0, x, y);
        screen.fake(4, 3, 0, 0);
        screen.fake(5, 3, 0, 0);
    };
    right_click(80, 420);
    let menu = wait_for("a menu", || open_menu(&screen));
    assert_eq!((menu.1, menu.2), (81, 421));
    // "Sort By" is the sixth of thirteen items, after the first of two lines of 10 pixels; the menu's
    // edge is one more. How tall an item is depends on the font.
    let item = (menu.4 - 22) / 13;
    let sort = menu.2 + 1 + item * 5 + 10 + item / 2;
    // It opens another menu beside it, after a rest.
    screen.fake(MOTION_NOTIFY_EVENT, 0, 100, sort);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 110, sort);
    let beside = wait_for("a menu in the menu", || popups(&screen).get(1).copied());
    assert!(beside.1 >= menu.1 + menu.3 - 2, "{menu:?} {beside:?}");
    // A click outside every window of the program closes both, and the program hears no more.
    screen.fake(MOTION_NOTIFY_EVENT, 0, 690, 590);
    screen.fake(4, 1, 0, 0);
    screen.fake(5, 1, 0, 0);
    wait_for("the menus to close", || popups(&screen).is_empty().then_some(()));
    let grab = screen.x.grab_pointer(
        false,
        screen.root,
        EventMask::BUTTON_PRESS,
        x11rb::protocol::xproto::GrabMode::ASYNC,
        x11rb::protocol::xproto::GrabMode::ASYNC,
        0_u32,
        0_u32,
        0_u32,
    );
    let status = grab.unwrap().reply().unwrap().status;
    assert_eq!(status, x11rb::protocol::xproto::GrabStatus::SUCCESS, "the mouse is free again");
    screen.x.ungrab_pointer(0_u32).unwrap();
    // The last item quits, by the keyboard.
    right_click(80, 420);
    wait_for("a menu", || open_menu(&screen));
    screen.key(0xff52);
    screen.key(0xff0d);
    assert!(screen.ended().success());
}

/// The windows with this title.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn titled(x: &RustConnection, root: u32, name: &str) -> Vec<u32> {
    let children = x.query_tree(root).unwrap().reply().unwrap().children;
    children.into_iter().filter(|&window| title(x, window) == name).collect()
}

/// One of a window's properties, as numbers.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn numbers(x: &RustConnection, window: u32, name: &str) -> Vec<u32> {
    let name = x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom;
    let property = x.get_property(false, window, name, AtomEnum::ANY, 0, 99).unwrap();
    property.reply().unwrap().value32().map(Iterator::collect).unwrap_or_default()
}

#[test]
fn a_dialog_says_whose_it_is_and_closes_with_the_keyboard() {
    let screen = Screen::start(&[]);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 80, 420);
    screen.fake(4, 3, 0, 0);
    screen.fake(5, 3, 0, 0);
    wait_for("a menu", || open_menu(&screen));
    // "a" is the first letter of "About...".
    screen.key(0x61);
    screen.key(0xff0d);
    let dialog = wait_for("a dialog", || titled(&screen.x, screen.root, "About the Gallery").pop());
    assert_eq!(numbers(&screen.x, dialog, "WM_TRANSIENT_FOR"), [screen.window]);
    assert_eq!(numbers(&screen.x, dialog, "_NET_WM_STATE").len(), 1, "modal");
    assert_ne!(numbers(&screen.x, dialog, "_NET_WM_USER_TIME"), [0], "the user asked for it");
    let first = numbers(&screen.x, screen.window, "_NET_WM_USER_TIME");
    assert_ne!(first, [0], "nor may the first window be kept from the keyboard");
    let is_ours = numbers(&screen.x, dialog, "_NET_WM_PID") == [screen.gallery.id()];
    assert_eq!(is_ours, std::env::var_os(EMBEDDED).is_none(), "it is the gallery's own");
    let hints = numbers(&screen.x, dialog, "WM_NORMAL_HINTS");
    assert_eq!(hints.get(5..7), hints.get(7..9), "one size: {hints:?}");
    let size = screen.x.get_geometry(dialog).unwrap().reply().unwrap();
    assert_eq!(hints.get(5), Some(&u32::from(size.width)));
    // It is over the gallery window, and nothing gets through to that.
    screen.x.set_input_focus(InputFocus::PARENT, dialog, 0_u32).unwrap();
    screen.key(0xff1b);
    let gone = || titled(&screen.x, screen.root, "About the Gallery").is_empty().then_some(());
    wait_for("it to close", gone);
}

/// Starts the program that has no window at first.
fn latecomer(screen: &Screen) -> Child {
    latecomer_with(screen, &[("XDG_CACHE_HOME", screen.cache.0.as_os_str())])
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn latecomer_with(screen: &Screen, variables: &[(&str, &OsStr)]) -> Child {
    let mut command = Command::new(env!("CARGO_BIN_EXE_latecomer"));
    let display = std::fs::read(format!("/proc/{}/environ", screen.gallery.id())).unwrap();
    let display = String::from_utf8_lossy(&display).into_owned();
    let display = display.split('\0').find_map(|entry| entry.strip_prefix("DISPLAY=")).unwrap();
    command
        .env("DISPLAY", display)
        .env("FONTCONFIG_FILE", FONTS)
        .envs(variables.iter().copied())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap()
}

#[test]
fn a_program_without_a_window_opens_one_for_a_worker_and_ends_with_it() {
    let screen = Screen::start(&[]);
    let mut program = latecomer(&screen);
    sleep(Duration::from_millis(400));
    assert!(program.try_wait().unwrap().is_none(), "it runs without a window");
    assert_eq!(titled(&screen.x, screen.root, "Late"), [0; 0]);
    let late = wait_for("its window", || titled(&screen.x, screen.root, "Late").pop());
    let time = numbers(&screen.x, late, "_NET_WM_USER_TIME");
    // 0 would keep it from the keyboard. Without any the window manager decides, as for one that opens at once.
    assert_eq!(time, [0_u32; 0], "the user has just started it, and waits for that window");
    // But one more, which nobody waits for, is not to take it.
    let later = wait_for("the other", || titled(&screen.x, screen.root, "Later").pop());
    assert_eq!(numbers(&screen.x, later, "_NET_WM_USER_TIME"), [0], "nobody asked for it");
    let atom = |name: &[u8]| screen.x.intern_atom(false, name).unwrap().reply().unwrap().atom;
    for window in [late, later] {
        assert!(program.try_wait().unwrap().is_none(), "it runs for as long as it has one");
        let data = [atom(b"WM_DELETE_WINDOW"), 0, 0, 0, 0];
        let message = ClientMessageEvent::new(32, window, atom(b"WM_PROTOCOLS"), data);
        screen.x.send_event(false, window, EventMask::NO_EVENT, message).unwrap();
        screen.x.sync().unwrap();
    }
    let status = wait_for("the end", || program.try_wait().unwrap());
    assert!(status.success());
}

#[test]
fn a_lost_server_ends_a_program_without_a_window_and_stops_it_properly() {
    let mut screen = Screen::start(&[]);
    let mut program = latecomer(&screen);
    let mut out = BufReader::new(program.stdout.take().unwrap());
    let mut said = String::new();
    out.read_line(&mut said).unwrap();
    assert_eq!(said, "started\n");
    screen.server.kill().unwrap();
    let status = wait_for("the end", || program.try_wait().unwrap());
    assert_eq!(status.code(), Some(3), "`run` returned, and its caller chose how to end");
    std::io::Read::read_to_string(&mut out, &mut said).unwrap();
    assert_eq!(said, "started\nstopped\n", "the application was dropped");
}

/// How many frames the program shares with the server now.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn shared_frames(screen: &Screen) -> usize {
    let files = std::fs::read_dir(format!("/proc/{}/fd", screen.gallery.id())).unwrap();
    let names = files.filter_map(|file| std::fs::read_link(file.ok()?.path()).ok());
    names.filter(|name| name.to_string_lossy().contains("memfd:paranoid-ui")).count()
}

#[test]
fn an_idle_window_gives_its_shared_frame_back_and_still_draws() {
    let screen = Screen::start(&[]);
    assert_eq!(shared_frames(&screen), 1);
    wait_for("the frame to go", || (shared_frames(&screen) == 0).then_some(()));
    let before = screen.pixels();
    screen.key(0xff09);
    wait_for("an amber entry", || (screen.pixels() != before).then_some(()));
    assert_eq!(shared_frames(&screen), 1);
}

/// The addresses that the gallery has, in kB: a large canvas takes 36 MiB of them, however little is
/// drawn on it.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn addresses(screen: &Screen) -> i32 {
    let all = std::fs::read_to_string(format!("/proc/{}/status", screen.gallery.id())).unwrap();
    let line = all.lines().find_map(|line| line.strip_prefix("VmSize:")).unwrap();
    line.split_whitespace().next().unwrap().parse().unwrap()
}

/// Each time, and not the first time only: the C library keeps the second block of a size.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn canvas_comes_and_goes(extra: &[&str]) {
    let screen = Screen::start(extra);
    let change = x11rb::protocol::xproto::ConfigureWindowAux::new().width(700).height(800);
    screen.x.configure_window(screen.window, &change).unwrap();
    wait_for("the new corner", || (screen.pixel(698, 798) == FACE).then_some(()));
    let with = addresses(&screen);
    let rests = || (addresses(&screen) < with.saturating_sub(36_000)).then_some(());
    wait_for("the canvas to go", rests);
    let unfocused = screen.pixels();
    screen.key(0xff09);
    wait_for("an amber entry", || (screen.pixels() != unfocused).then_some(()));
    wait_for("the canvas to go again", rests);
    let before = screen.pixels();
    screen.key(0xff09);
    wait_for("the next entry", || (screen.pixels() != before).then_some(()));
    wait_for("the canvas to go again", rests);
    // Back to the first: nothing around the two was lost.
    let shift = screen.code(0xffe1);
    screen.fake(KEY_PRESS_EVENT, shift, 0, 0);
    screen.key(0xff09);
    screen.fake(KEY_RELEASE_EVENT, shift, 0, 0);
    wait_for("the old look", || (screen.pixels() == before).then_some(()));
    wait_for("the canvas to go again", rests);
}

#[test]
fn an_idle_window_gives_its_canvas_back_and_still_looks_the_same() {
    canvas_comes_and_goes(&[]);
}

#[test]
fn an_idle_window_gives_its_canvas_back_without_shared_memory_too() {
    canvas_comes_and_goes(&["-extension", "MIT-SHM"]);
}

/// The loop once slept over an event that came just before: about 1 menu in 25 was never shown when
/// the machine was busy (2026-12-22).
#[test]
fn every_right_click_brings_a_menu() {
    let screen = Screen::start(&[]);
    for click in 0..60 {
        screen.fake(MOTION_NOTIFY_EVENT, 0, 80 + click, 420);
        screen.fake(4, 3, 0, 0);
        screen.fake(5, 3, 0, 0);
        wait_for("a menu", || open_menu(&screen));
        screen.fake(MOTION_NOTIFY_EVENT, 0, 690, 590);
        screen.fake(4, 1, 0, 0);
        screen.fake(5, 1, 0, 0);
        wait_for("it to close", || popups(&screen).is_empty().then_some(()));
    }
}

#[test]
fn a_menu_stays_on_the_screen() {
    let screen = Screen::start(&[]);
    let change = x11rb::protocol::xproto::ConfigureWindowAux::new().x(500).y(250);
    screen.x.configure_window(screen.window, &change).unwrap();
    screen.fake(MOTION_NOTIFY_EVENT, 0, 690, 700);
    screen.fake(4, 3, 0, 0);
    let (_, x, y, w, h) = wait_for("a menu", || open_menu(&screen));
    assert!(x + w <= 700 && y + h <= 700, "{x} {y} {w} {h}");
}

/// As the button of a window manager does.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn close(screen: &Screen) {
    let atom = |name: &[u8]| screen.x.intern_atom(false, name).unwrap().reply().unwrap().atom;
    let data = [atom(b"WM_DELETE_WINDOW"), 0, 0, 0, 0];
    let message = ClientMessageEvent::new(32, screen.window, atom(b"WM_PROTOCOLS"), data);
    screen.x.send_event(false, screen.window, EventMask::NO_EVENT, message).unwrap();
    screen.x.sync().unwrap();
}

#[test]
fn the_window_managers_close_ends_the_program() {
    let mut screen = Screen::start(&[]);
    close(&screen);
    assert!(screen.ended().success());
}

#[test]
fn a_lost_server_ends_the_program_with_a_reason() {
    let mut screen = Screen::start(&[]);
    screen.server.kill().unwrap();
    assert_eq!(screen.ended().code(), Some(1));
}

#[test]
fn the_first_window_names_what_the_program_was_started_with() {
    let screen = Screen::start(&[]);
    let name = screen.x.intern_atom(false, b"_NET_STARTUP_ID").unwrap().reply().unwrap().atom;
    let id = screen.x.get_property(false, screen.window, name, AtomEnum::ANY, 0, 99).unwrap();
    assert_eq!(id.reply().unwrap().value, b"test_TIME1");
}

/// Rests on "Greet", which stands before "Quit" in the corner.
#[test]
fn a_tip_shows_and_lets_the_pointer_through() {
    let screen = Screen::start(&[]);
    let size = screen.x.get_geometry(screen.window).unwrap().reply().unwrap();
    let (right, bottom) = (i16::try_from(size.width).unwrap(), i16::try_from(size.height).unwrap());
    screen.fake(MOTION_NOTIFY_EVENT, 0, right - 75, bottom - 25);
    let (tip, x, y, w, h) = wait_for("a tip", || popups(&screen).first().copied());
    assert_eq!(y, bottom - 10, "right below the button");
    let (x, y) = (x + w / 2, y + h / 2);
    let there = screen.x.translate_coordinates(screen.root, screen.root, x, y).unwrap();
    assert_ne!(there.reply().unwrap().child, tip, "it would take the pointer");
    // The mouse is still ours to click with, and takes the tip away.
    screen.fake(4, 1, 0, 0);
    wait_for("no tip", || popups(&screen).is_empty().then_some(()));
    let amber = |s: &Screen| s.pixels().chunks(4).any(|p| p[..3] == AMBER);
    wait_for("an amber button", || amber(&screen).then_some(()));
}

/// "Popup Window" is the third item from the end of the list's menu.
#[test]
fn a_popup_window_is_typed_in_and_closes_at_a_press_elsewhere() {
    let mut screen = Screen::start(&[]);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 80, 420);
    screen.fake(4, 3, 0, 0);
    screen.fake(5, 3, 0, 0);
    let menu = wait_for("a menu", || open_menu(&screen));
    for _ in 0..3 {
        screen.key(0xff52);
    }
    screen.key(0xff0d);
    let is_other = |popup: &(u32, i16, i16, i16, i16)| popup.0 != menu.0;
    let popup = wait_for("the popup window", || popups(&screen).into_iter().find(is_other));
    assert_eq!((popup.1, popup.2), (80, 420), "at the pointer");
    assert_eq!(title(&screen.x, popup.0), "Colours");
    let look = || {
        let format = ImageFormat::Z_PIXMAP;
        let (w, h) = (u16::try_from(popup.3).unwrap(), u16::try_from(popup.4).unwrap());
        screen.x.get_image(format, popup.0, 0, 0, w, h, !0).unwrap().reply().unwrap().data
    };
    // The search field has the keyboard, though no window manager gave it to the window.
    wait_for("an amber field", || look().chunks(4).any(|p| p[..3] == AMBER).then_some(()));
    let before = look();
    screen.key(0x67);
    wait_for("fewer colours", || (look() != before).then_some(()));
    screen.fake(MOTION_NOTIFY_EVENT, 0, 5, 5);
    screen.fake(4, 1, 0, 0);
    screen.fake(5, 1, 0, 0);
    wait_for("it to close", || popups(&screen).is_empty().then_some(()));
    assert!(screen.gallery.try_wait().unwrap().is_none(), "the window is still there");
}

/// The second tab's page needs more room than the first.
#[test]
fn a_window_grows_when_its_widgets_need_more_room() {
    let screen = Screen::start(&[]);
    let height = || screen.x.get_geometry(screen.window).unwrap().reply().unwrap().height;
    let (before, bar) = (height(), 383);
    // Where the bar is depends on the font: somewhere above the list.
    for y in (330..=bar).step_by(8) {
        screen.fake(MOTION_NOTIFY_EVENT, 0, 105, y);
        screen.fake(4, 1, 0, 0);
        screen.fake(5, 1, 0, 0);
    }
    wait_for("a higher window", || (height() > before).then_some(()));
}

/// What the middle button would paste.
fn selected(screen: &Screen) -> String {
    offered(screen, AtomEnum::PRIMARY.into())
}

/// What there is to paste from this selection.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn offered(screen: &Screen, selection: u32) -> String {
    let owner = || screen.x.get_selection_owner(selection).unwrap().reply().unwrap().owner;
    wait_for("an offer", || (owner() != 0).then_some(()));
    let atom = |name: &[u8]| screen.x.intern_atom(false, name).unwrap().reply().unwrap().atom;
    let (text, place) = (atom(b"UTF8_STRING"), atom(b"HERE"));
    let mine = screen.x.generate_id().unwrap();
    let class = WindowClass::INPUT_ONLY;
    screen
        .x
        .create_window(0, mine, screen.root, 0, 0, 1, 1, 0, class, 0, &CreateWindowAux::new())
        .unwrap();
    screen.x.convert_selection(mine, selection, text, place, 0_u32).unwrap();
    let got = wait_for("the text", || {
        let value = screen.x.get_property(false, mine, place, AtomEnum::ANY, 0, 999).unwrap();
        Some(value.reply().unwrap().value).filter(|value| !value.is_empty())
    });
    String::from_utf8(got).unwrap()
}

/// The third tab has a document. What is dragged over is for the middle button to paste elsewhere.
#[test]
fn text_dragged_over_is_offered_and_the_mouse_shows_that_it_can_be() {
    let screen = Screen::start(&[]);
    screen.x.xfixes_query_version(5, 0).unwrap().reply().unwrap();
    let shape = || {
        let image = screen.x.xfixes_get_cursor_image().unwrap().reply().unwrap();
        (image.width, image.height, image.xhot, image.yhot)
    };
    // Beside every widget, then over the tab, then over its text.
    screen.fake(MOTION_NOTIFY_EVENT, 0, 3, 3);
    let arrow = shape();
    screen.fake(MOTION_NOTIFY_EVENT, 0, 230, 382);
    screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    assert_eq!(shape(), arrow);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 25, 425);
    wait_for("the mouse over text", || (shape() != arrow).then_some(()));
    // All of the title, from before its start to past its end.
    screen.fake(MOTION_NOTIFY_EVENT, 0, 14, 422);
    screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 430, 422);
    screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    assert_eq!(selected(&screen), "Text of mixed styles");
}

/// Found by fontconfig, among the fonts of the repository: the document's end has a face.
#[test]
fn emoji_are_shown_in_colour() {
    let screen = Screen::start(&[]);
    // The yellow of Noto's faces, which is nowhere else in the window.
    let yellow = || {
        let pixels = screen.pixels();
        let is_yellow = |p: &&[u8]| p[2] > 240 && p[1] > 180 && p[0] < 90;
        pixels.chunks(4).filter(is_yellow).count()
    };
    assert_eq!(yellow(), 0);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 230, 382);
    screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
    screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 200, 500);
    screen.fake(BUTTON_PRESS_EVENT, 5, 0, 0);
    screen.fake(BUTTON_RELEASE_EVENT, 5, 0, 0);
    wait_for("a yellow face", || (yellow() > 20).then_some(()));
}

/// With a keyboard that has a dead key, the Compose key and a Greek letter on three keys.
#[test]
fn accents_and_old_layouts_are_typed() {
    let screen = Screen::start(&[]);
    let (dead, compose, greek) = (0xfe51, 0xff20, 0x7e1);
    let first = screen.x.setup().max_keycode - 2;
    screen.x.change_keyboard_mapping(3, first, 1, &[dead, compose, greek]).unwrap();
    screen.x.sync().unwrap();
    // The name's field, at the end of its text.
    screen.key(0xff09);
    for keysym in [dead, 0x65, dead, 0x78, compose, 0x6f, 0x63, greek] {
        screen.key(keysym);
    }
    let control = screen.code(0xffe3);
    screen.fake(KEY_PRESS_EVENT, control, 0, 0);
    screen.key(0x61);
    screen.fake(KEY_RELEASE_EVENT, control, 0, 0);
    assert_eq!(selected(&screen), "Ada\u{e9}'x\u{a9}\u{3b1}");
}

/// From the window to the clipboard, and back into it.
#[test]
fn what_is_copied_can_be_pasted() {
    let screen = Screen::start(&[]);
    let control = screen.code(0xffe3);
    let with_control = |keysym| {
        screen.fake(KEY_PRESS_EVENT, control, 0, 0);
        screen.key(keysym);
        screen.fake(KEY_RELEASE_EVENT, control, 0, 0);
    };
    // The name's field: all of it, copied.
    screen.key(0xff09);
    with_control(0x61);
    with_control(0x63);
    let clipboard = screen.x.intern_atom(false, b"CLIPBOARD").unwrap().reply().unwrap().atom;
    assert_eq!(offered(&screen, clipboard), "Ada");
    // Twice behind it.
    screen.key(0xff57);
    with_control(0x76);
    with_control(0x76);
    let begun = std::time::Instant::now();
    while selected(&screen) != "AdaAdaAda" {
        assert!(begun.elapsed() < Duration::from_secs(20), "{}", selected(&screen));
        with_control(0x61);
    }
}

/// Fontconfig is not asked before the first window if its last answers are known.
#[test]
fn a_program_starts_with_the_fonts_it_had_last_time() {
    let cache = Cache::new("known");
    drop(Screen::start_with(&[], &[("XDG_CACHE_HOME", cache.0.as_os_str())]));
    assert!(!cache.file().exists(), "it is written after the first second");
    let screen = Screen::start_with(&[], &[("XDG_CACHE_HOME", cache.0.as_os_str())]);
    let right = screen.pixels();
    wait_for("what is remembered", || cache.file().exists().then_some(()));
    drop(screen);
    let known = std::fs::read_to_string(cache.file()).unwrap();
    assert_eq!(known.lines().count(), 6, "one for each style, and for emoji: {known}");
    // Without fontconfig nothing would start.
    let nowhere = [("XDG_CACHE_HOME", cache.0.as_os_str()), ("PATH", "/nowhere".as_ref())];
    let screen = Screen::start_with(&[], &nowhere);
    assert!(screen.pixels() == right, "the Chinese is there too");
}

/// Starts with an answer that is wrong in one place, and expects the right one soon.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn puts_right(file: fn(&Cache) -> PathBuf, spoil: impl Fn(&str) -> String) {
    let cache = Cache::new("stale");
    let env = [("XDG_CACHE_HOME", cache.0.as_os_str())];
    let screen = Screen::start_with(&[], &env);
    let right = screen.pixels();
    wait_for("what is remembered", || cache.file().exists().then_some(()));
    drop(screen);
    let known = std::fs::read_to_string(file(&cache)).unwrap();
    let stale = spoil(&known);
    assert_ne!(stale, known);
    std::fs::write(file(&cache), stale).unwrap();
    let screen = Screen::start_with(&[], &env);
    wait_for("the right font", || (screen.pixels() == right).then_some(()));
    let now = || std::fs::read_to_string(file(&cache)).unwrap();
    wait_for("the right answer", || (now() == known).then_some(()));
}

#[test]
fn a_font_that_is_another_now_is_put_right() {
    // As wide as the right one: a window that has grown stays as it is.
    puts_right(Cache::file, |known| {
        known.replace("LiberationSans-Regular", "LiberationSans-Italic")
    });
}

#[test]
fn a_font_for_a_missing_character_is_put_right() {
    puts_right(Cache::lists, |known| known.replace("cjk-subset.otf", "LiberationSans-Bold.ttf"));
}

/// What was shown may be private, or cleared since. The gallery shows Chinese, Russian and Greek, and the other
/// program two English words: nobody can tell from what is remembered.
#[test]
fn what_is_remembered_does_not_tell_what_was_shown() {
    let (one, other) = (Cache::new("much"), Cache::new("little"));
    let is_there = |cache: &Cache| {
        let known = std::fs::read_to_string(cache.file()).unwrap_or_default();
        known.starts_with("paranoid-ui fonts 2\n").then_some(())
    };
    // What an earlier version wrote is gone after the first start.
    std::fs::create_dir(one.0.join("paranoid-ui")).unwrap();
    let old = one.0.join("paranoid-ui/fonts");
    std::fs::write(&old, "paranoid-ui fonts 1\nSans:charset=5bc6;\t0\t/secret\n").unwrap();
    let screen = Screen::start_with(&[], &[("XDG_CACHE_HOME", one.0.as_os_str())]);
    wait_for("the first", || is_there(&one));
    assert!(!old.exists());
    let mut plain = latecomer_with(&screen, &[("XDG_CACHE_HOME", other.0.as_os_str())]);
    wait_for("the second", || is_there(&other));
    plain.kill().unwrap();
    plain.wait().unwrap();
    for file in [Cache::file, Cache::lists] {
        let read = |cache| std::fs::read_to_string(file(cache)).unwrap();
        assert_eq!(read(&one), read(&other));
    }
}

/// What `frames` prints. It ends by itself, if the loop does not sleep over what is still to be drawn.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn frames(extra: &[&str], arguments: &[&str]) -> Vec<String> {
    let (mut server, display) = server(extra);
    let cache = Cache::new("frames");
    let mut frames = Command::new(env!("CARGO_BIN_EXE_frames"))
        .args(arguments)
        .env("DISPLAY", &display)
        .env("FONTCONFIG_FILE", FONTS)
        .env("XDG_CACHE_HOME", &cache.0)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let begun = Instant::now();
    let ended = loop {
        if let Some(status) = frames.try_wait().unwrap() {
            break status.success();
        }
        if begun.elapsed() > Duration::from_secs(8) {
            frames.kill().unwrap();
            break false;
        }
        sleep(Duration::from_millis(10));
    };
    server.kill().unwrap();
    server.wait().unwrap();
    let output = frames.wait_with_output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(ended, "it slept: {said}");
    said.lines().map(|line| line.split(' ').next().unwrap().to_owned()).collect()
}

#[test]
fn a_program_hears_of_each_frame_and_draws_what_it_answers() {
    let heard = frames(&[], &["--read"]);
    assert_eq!(heard, ["sent", "read"].repeat(20), "in turn");
    let heard = frames(&[], &[]);
    assert_eq!(heard.iter().filter(|news| *news == "sent").count(), 20);
    let heard = frames(&["-extension", "MIT-SHM"], &[]);
    assert_eq!(heard, ["sent"].repeat(20), "a server elsewhere does not say what it has read");
}

/// A player as a whole: a thread draws pictures into shared memory, and the X server shows each at a refresh of the
/// screen, 60 a second on Xvfb. How steadily they come depends on what else the machine does.
#[test]
fn a_film_goes_on_picture_by_picture() {
    let (mut server, display) = server(&[]);
    let cache = Cache::new("film");
    let output = Command::new(env!("CARGO_BIN_EXE_film"))
        .arg("2")
        .env("DISPLAY", &display)
        .env("FONTCONFIG_FILE", FONTS)
        .env("XDG_CACHE_HOME", &cache.0)
        .output()
        .unwrap();
    drop(server.kill());
    drop(server.wait());
    let said = String::from_utf8(output.stdout).unwrap();
    let shown: usize = said.split(' ').next().unwrap().parse().unwrap_or(0);
    assert!(output.status.success() && said.contains(" 0 refused"), "{said}");
    assert!((30..=125).contains(&shown), "{said}");
}

/// Without shared memory, as on a remote display, it says so and goes on.
#[test]
fn a_film_is_refused_where_no_memory_is_shared() {
    let (mut server, display) = server(&["-extension", "MIT-SHM"]);
    let cache = Cache::new("film");
    let output = Command::new(env!("CARGO_BIN_EXE_film"))
        .arg("1")
        .env("DISPLAY", &display)
        .env("FONTCONFIG_FILE", FONTS)
        .env("XDG_CACHE_HOME", &cache.0)
        .output()
        .unwrap();
    drop(server.kill());
    drop(server.wait());
    let said = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success() && said.starts_with("0 shown, "), "{said}");
    assert!(!said.contains(" 0 refused"), "{said}");
}

/// What an application counts on in a window of its own, it can count on in another program's: the same tests, where all of the window is an
/// embedded gallery.
#[test]
fn the_gallery_works_in_another_programs_window_too() {
    let tests = [
        "keys_reach_the_widget_with_the_keyboard",
        "the_window_follows_a_resize_without_shared_memory_too",
        "the_mouse_clicks_and_quit_ends_the_program",
        "menus_open_in_windows_of_their_own_and_hold_the_mouse",
        "a_dialog_says_whose_it_is_and_closes_with_the_keyboard",
        "every_right_click_brings_a_menu",
        "a_menu_stays_on_the_screen",
        "the_window_managers_close_ends_the_program",
        "a_lost_server_ends_the_program_with_a_reason",
        "a_tip_shows_and_lets_the_pointer_through",
        "a_window_grows_when_its_widgets_need_more_room",
        "text_dragged_over_is_offered_and_the_mouse_shows_that_it_can_be",
        "emoji_are_shown_in_colour",
        "accents_and_old_layouts_are_typed",
        "an_input_method_has_the_first_claim_on_a_key",
        "what_is_copied_can_be_pasted",
    ];
    let mut command = Command::new(std::env::current_exe().unwrap());
    let output =
        command.arg("--exact").args(tests).arg("--test-threads=1").env(EMBEDDED, "1").output();
    let output = output.unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(said.contains(&format!("{} passed", tests.len())), "{said}");
}

/// The gallery that a host has started.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn guest_of(host: u32) -> Pid {
    let children = std::fs::read_to_string(format!("/proc/{host}/task/{host}/children")).unwrap();
    let child = children.split_whitespace().next().unwrap().parse().unwrap();
    Pid::from_raw(child).unwrap()
}

fn is_running(process: Pid) -> bool {
    let stat = std::fs::read_to_string(format!("/proc/{}/stat", process.as_raw_nonzero()));
    stat.is_ok_and(|stat| !stat.contains(") Z "))
}

#[test]
fn a_host_lives_on_when_its_guest_dies() {
    let mut screen = Screen::start_as(&[], &[], Some(FONTS));
    kill_process(guest_of(screen.gallery.id()), Signal::KILL).unwrap();
    wait_for("the host to say so", || {
        (title(&screen.x, screen.window) == "It has ended").then_some(())
    });
    assert!(screen.gallery.try_wait().unwrap().is_none());
    // It can still be closed.
    close(&screen);
    assert!(screen.ended().success());
}

/// Types a letter with Ctrl and Shift.
fn with_ctrl_and_shift(screen: &Screen, keysym: u32) {
    let held = [screen.code(0xffe3), screen.code(0xffe1)];
    for code in held {
        screen.fake(KEY_PRESS_EVENT, code, 0, 0);
    }
    screen.key(keysym);
    for code in held {
        screen.fake(KEY_RELEASE_EVENT, code, 0, 0);
    }
}

/// The one window that shows the gallery now, which is another one than before. What was typed is there, and more can be.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn goes_on_in_another_window(screen: &mut Screen, expected: &str) {
    let old = screen.window;
    screen.window = wait_for("the other window", || {
        let all = titled(&screen.x, screen.root, "Gallery");
        all.first().copied().filter(|&one| all.len() == 1 && one != old)
    });
    screen.x.set_input_focus(InputFocus::PARENT, screen.window, 0_u32).unwrap();
    screen.x.sync().unwrap();
    wait_for("its picture", || (screen.pixel(400, 305) == SLATE).then_some(()));
    screen.key(0x79);
    let control = screen.code(0xffe3);
    wait_for("the text", || {
        screen.fake(KEY_PRESS_EVENT, control, 0, 0);
        screen.key(0x61);
        screen.fake(KEY_RELEASE_EVENT, control, 0, 0);
        (selected(screen) == expected).then_some(())
    });
    screen.key(0xff57);
}

/// Into a new window of its host, and then into one of another program. The first host has nothing left, and ends.
#[test]
fn a_view_goes_to_other_windows_with_all_that_it_has() {
    let mut screen = Screen::start_as(&[], &[], Some(FONTS));
    let guest = guest_of(screen.gallery.id());
    screen.key(0xff09);
    screen.key(0x78);
    with_ctrl_and_shift(&screen, 0x6e);
    goes_on_in_another_window(&mut screen, "Adaxy");

    // Another number than the right one opens nothing.
    let other = |ticket: &str| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_embed"));
        command.args([FONTS, "/nothing/there"]).env("PARANOID_UI_TICKET", ticket);
        command.env("DISPLAY", &screen.display).env("HOME", &screen.cache.0).spawn().unwrap()
    };
    let mut wrong = other(&"0".repeat(64));
    wait_for("a word about it", || titled(&screen.x, screen.root, "It has ended").pop());
    wrong.kill().unwrap();
    wrong.wait().unwrap();
    with_ctrl_and_shift(&screen, 0x74);
    let mut ticket = String::new();
    BufReader::new(screen.gallery.stdout.as_mut().unwrap()).read_line(&mut ticket).unwrap();
    let host = other(ticket.trim());
    let mut first = std::mem::replace(&mut screen.gallery, host);
    goes_on_in_another_window(&mut screen, "Adaxyy");
    let ended = wait_for("the end of the first", || first.try_wait().unwrap());
    assert!(ended.success() && is_running(guest));
    // It closes as ever.
    close(&screen);
    assert!(screen.ended().success());
    wait_for("the end of the gallery", || (!is_running(guest)).then_some(()));
}

/// The user has taken it out of its host's window. It has something unsaved, and nobody asks about that.
#[test]
fn a_view_becomes_a_window_of_its_own_where_the_pointer_is() {
    let mut screen = Screen::start_as(&[], &[], Some("unsaved"));
    let guest = guest_of(screen.gallery.id());
    let old = screen.x.get_geometry(screen.window).unwrap().reply().unwrap();
    screen.key(0xff09);
    screen.key(0x78);
    screen.fake(MOTION_NOTIFY_EVENT, 0, 100, 42);
    with_ctrl_and_shift(&screen, 0x77);
    goes_on_in_another_window(&mut screen, "Adaxy");
    // Its host has nothing left, and ends.
    assert!(screen.ended().success());
    let new = screen.x.get_geometry(screen.window).unwrap().reply().unwrap();
    assert_eq!((new.width, new.height), (old.width, old.height));
    assert_eq!((new.x, new.y), (40, 30));
    let hints = numbers(&screen.x, screen.window, "WM_NORMAL_HINTS");
    // The user's own place, and the least size (ICCCM 4.1.2.3).
    assert_eq!(hints[0] & 0b1_0101, 0b1_0001, "{hints:?}");
    let pid = u32::try_from(guest.as_raw_nonzero().get()).unwrap();
    assert_eq!(numbers(&screen.x, screen.window, "_NET_WM_PID"), [pid]);
    assert_ne!(numbers(&screen.x, screen.window, "_NET_WM_USER_TIME"), [0], "in front");
    assert_eq!(titled(&screen.x, screen.root, "Unsaved"), [0_u32; 0]);
    // It closes as any window of its own.
    close(&screen);
    answer(&screen, &[0xff09, 0xff0d]);
    wait_for("the end of the gallery", || (!is_running(guest)).then_some(()));
}

/// It was above the host's window, which may be gone soon.
#[test]
fn a_dialog_stays_above_its_window_when_that_leaves_the_host() {
    let screen = Screen::start_as(&[], &[], Some(FONTS));
    screen.fake(MOTION_NOTIFY_EVENT, 0, 80, 420);
    screen.fake(4, 3, 0, 0);
    screen.fake(5, 3, 0, 0);
    wait_for("a menu", || open_menu(&screen));
    screen.key(0x61);
    screen.key(0xff0d);
    let dialog = wait_for("a dialog", || titled(&screen.x, screen.root, "About the Gallery").pop());
    let guest = guest_of(screen.gallery.id());
    let above = || numbers(&screen.x, dialog, "WM_TRANSIENT_FOR");
    assert_eq!(above(), [screen.window]);
    with_ctrl_and_shift(&screen, 0x77);
    wait_for("the window under it", || {
        let all = titled(&screen.x, screen.root, "Gallery");
        let new = all.into_iter().find(|&window| window != screen.window)?;
        (above() == [new]).then_some(())
    });
    kill_process(guest, Signal::KILL).unwrap();
}

#[test]
fn what_is_unsaved_gets_a_window_of_its_own_when_the_host_dies() {
    let mut screen = Screen::start_as(&[], &[], Some("unsaved"));
    let guest = guest_of(screen.gallery.id());
    screen.gallery.kill().unwrap();
    screen.gallery.wait().unwrap();
    screen.window = wait_for("its own window", || titled(&screen.x, screen.root, "Gallery").pop());
    assert_ne!(numbers(&screen.x, screen.window, "_NET_WM_PID"), [screen.gallery.id()]);
    wait_for("its picture", || (screen.pixel(400, 305) == SLATE).then_some(()));
    // The gallery is asked as if the user closed it, and asks the user. Enter is "Keep".
    answer(&screen, &[0xff0d]);
    // It goes on as if nothing had been.
    screen.fake(MOTION_NOTIFY_EVENT, 0, 80, 420);
    screen.fake(4, 3, 0, 0);
    screen.fake(5, 3, 0, 0);
    wait_for("a menu", || open_menu(&screen));
    kill_process(guest, Signal::KILL).unwrap();
}

/// Presses these keys in the dialog that asks whether changes may be thrown away, and waits until it is gone.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn answer(screen: &Screen, keys: &[u32]) {
    let dialog = wait_for("a question", || titled(&screen.x, screen.root, "Unsaved").pop());
    assert_eq!(numbers(&screen.x, dialog, "WM_TRANSIENT_FOR"), [screen.window]);
    screen.x.set_input_focus(InputFocus::PARENT, dialog, 0_u32).unwrap();
    screen.x.sync().unwrap();
    for &key in keys {
        screen.key(key);
    }
    let gone = || titled(&screen.x, screen.root, "Unsaved").is_empty().then_some(());
    wait_for("the question to go", gone);
}

#[test]
fn a_guest_with_nothing_unsaved_ends_with_its_host() {
    let mut screen = Screen::start_as(&[], &[], Some(FONTS));
    let guest = guest_of(screen.gallery.id());
    screen.gallery.kill().unwrap();
    screen.gallery.wait().unwrap();
    wait_for("the guest to end", || (!is_running(guest)).then_some(()));
    assert_eq!(titled(&screen.x, screen.root, "Gallery"), [0_u32; 0]);
}

/// The application asks the user, in a dialog of its own over the host's window.
#[test]
fn a_view_with_something_unsaved_is_closed_when_the_user_says_so() {
    let mut screen = Screen::start_as(&[], &[], Some("unsaved"));
    close(&screen);
    answer(&screen, &[0xff0d]);
    sleep(Duration::from_millis(100));
    assert!(screen.gallery.try_wait().unwrap().is_none(), "it was to be kept");
    close(&screen);
    // The other button, by Tab and Enter.
    answer(&screen, &[0xff09, 0xff0d]);
    assert!(screen.ended().success());
    assert_eq!(titled(&screen.x, screen.root, "Gallery"), [0_u32; 0], "nothing is left of it");
}

/// The host says so, and goes on when the guest does. It ends nobody by itself.
#[test]
fn a_host_says_that_its_guest_hangs() {
    let screen = Screen::start_as(&[], &[], Some(FONTS));
    let guest = guest_of(screen.gallery.id());
    kill_process(guest, Signal::STOP).unwrap();
    screen.key(0xff09);
    let says = |what: &str| (title(&screen.x, screen.window) == what).then_some(());
    wait_for("the host to say so", || says("It does not answer"));
    kill_process(guest, Signal::CONT).unwrap();
    wait_for("the guest to go on", || says("Gallery"));
}

/// Each pixel, after what changes a part of the window, and after it has rested so long that it has given its canvas back.
#[test]
fn a_view_looks_as_a_window_of_its_own_does() {
    type Step<'a> = (&'a str, &'a dyn Fn(&Screen));
    let screens = [None, Some(FONTS)].map(|file| Screen::start_as(&[], &[], file));
    let click = |screen: &Screen, x, y| {
        screen.fake(MOTION_NOTIFY_EVENT, 0, x, y);
        screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    };
    let steps: [Step<'_>; 5] = [
        ("at first", &|_| {}),
        ("a tab", &|screen| click(screen, 230, 382)),
        ("text in an entry", &|screen| {
            click(screen, 200, 50);
            screen.key(0x61);
        }),
        ("a check box", &|screen| click(screen, 32, 215)),
        ("a row after a rest", &|screen| {
            sleep(Duration::from_millis(1200));
            click(screen, 40, 372);
            click(screen, 60, 450);
        }),
    ];
    for (what, step) in steps {
        screens.iter().for_each(step);
        // The fourth byte of each pixel means nothing, and is what it happens to be.
        let colors = |screen: &Screen| -> Vec<[u8; 3]> {
            screen.pixels().chunks(4).map(|pixel| [pixel[0], pixel[1], pixel[2]]).collect()
        };
        let is_same = || (colors(&screens[0]) == colors(&screens[1])).then_some(());
        wait_for(what, is_same);
        // What lay over the window has gone, and all of it is drawn again.
        for screen in &screens {
            screen.x.clear_area(true, screen.window, 0, 0, 0, 0).unwrap();
            screen.x.sync().unwrap();
        }
        sleep(Duration::from_millis(50));
        wait_for(what, is_same);
    }
}

/// Not a test, but a measure: from a key until the screen has changed, in a window of the gallery's own and in a view.
///
///     cargo test --release -p paranoid-ui-gallery --test window -- --ignored --nocapture how_long_a_key_takes
#[test]
#[ignore = "a measure, which means something only on a machine that is at nothing else"]
#[expect(clippy::print_stdout, reason = "that is what it is for")]
fn how_long_a_key_takes() {
    let screens = [None, Some(FONTS)].map(|file| Screen::start_as(&[], &[], file));
    let mut took = [Vec::new(), Vec::new()];
    for screen in &screens {
        screen.fake(MOTION_NOTIFY_EVENT, 0, 200, 50);
        screen.fake(BUTTON_PRESS_EVENT, 1, 0, 0);
        screen.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
        sleep(Duration::from_millis(300));
    }
    // In turns, so that what else the machine does counts for both.
    for round in 0..200 {
        for (screen, took) in screens.iter().zip(&mut took) {
            let field = || {
                let image =
                    screen.x.get_image(ImageFormat::Z_PIXMAP, screen.window, 65, 40, 350, 24, !0);
                image.unwrap().reply().unwrap().data
            };
            let before = field();
            let begun = Instant::now();
            screen.key(if round % 2 == 0 { 0x61 } else { 0xff08 });
            while field() == before {}
            took.push(begun.elapsed());
            sleep(Duration::from_millis(5));
        }
    }
    for (name, mut took) in ["its own window", "a view"].into_iter().zip(took) {
        took.sort();
        println!("{name}: median {:?}, 90 of 100 under {:?}", took[100], took[180]);
    }
}
