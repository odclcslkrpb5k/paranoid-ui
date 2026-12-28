//! What other programs on a real X server tell us. The clipboard, with ourselves, `xclip` and a GTK 3
//! program on the other side, and with programs that stop half way; and the desktop's settings.

use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Got, Offer, Selection, TEXT, Want};
use paranoid_ui_x11::{Display, Incoming};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateWindowAux, EventMask, PropMode,
    SELECTION_NOTIFY_EVENT, SelectionNotifyEvent, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

/// Far longer than anything here takes, on a loaded machine too.
const PATIENCE: Duration = Duration::from_secs(30);

/// Past every limit on what is sent in one piece.
const LARGE: usize = 3_000_000;

const CLIPBOARD: Selection = Selection::Clipboard;

struct Server {
    process: Child,
    name: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        drop(self.process.kill());
        drop(self.process.wait());
    }
}

#[expect(clippy::unwrap_used, clippy::expect_used, reason = "a panic is the failure")]
impl Server {
    fn start() -> Self {
        let mut process = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "100x100x24", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut number = String::new();
        BufReader::new(process.stdout.take().unwrap()).read_line(&mut number).unwrap();
        Self { process, name: format!(":{}", number.trim()) }
    }

    fn connect(&self) -> Display {
        let start = Instant::now();
        loop {
            match Display::connect(Some(&self.name)) {
                Ok(display) => return display,
                Err(why) => assert!(start.elapsed() < PATIENCE, "{why}"),
            }
            sleep(Duration::from_millis(10));
        }
    }

    fn command(&self, program: &str, args: &[&str]) -> Command {
        let mut command = Command::new(program);
        command.args(args).env("DISPLAY", &self.name).stdin(Stdio::piped()).stdout(Stdio::piped());
        command
    }

    /// The GTK program. The image's own Python has GTK's bindings; another machine names its own.
    fn gtk(&self, args: &[&str]) -> Child {
        let python = std::env::var("GTK_PYTHON").unwrap_or_else(|_| String::from("python3"));
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gtk_clipboard.py");
        self.command(&python, &[&[script], args].concat()).spawn().unwrap()
    }
}

/// Lets every display do its work until `done` says so.
#[expect(clippy::unwrap_used, reason = "a panic is the failure")]
fn pump<T>(
    displays: &mut [&mut Display],
    mut done: impl FnMut(Option<(u64, Got)>) -> Option<T>,
) -> T {
    let start = Instant::now();
    loop {
        for display in &mut *displays {
            loop {
                let incoming = display.next_incoming().unwrap();
                let is_over = incoming.is_none();
                let read = match incoming {
                    Some(Incoming::Read(token, got)) => Some((token, got)),
                    Some(
                        Incoming::Window(..)
                        | Incoming::Film(..)
                        | Incoming::Key(..)
                        | Incoming::Desktop(_)
                        | Incoming::Drag(_),
                    )
                    | None => None,
                };
                if let Some(value) = done(read) {
                    return value;
                }
                if is_over {
                    break;
                }
            }
        }
        assert!(start.elapsed() < PATIENCE, "waited too long");
        sleep(Duration::from_millis(1));
    }
}

/// What the first display reads while the others answer.
#[expect(clippy::unwrap_used, reason = "a panic is the failure")]
fn read(displays: &mut [&mut Display], want: Want) -> Got {
    displays.first_mut().unwrap().read(7, CLIPBOARD, want).unwrap();
    pump(displays, |read| {
        read.map(|(token, got)| {
            assert_eq!(token, 7);
            got
        })
    })
}

/// Text in which every place can be told from its neighbours.
fn large() -> String {
    ('a'..='z').cycle().take(LARGE).collect()
}

/// Compares without printing megabytes.
fn assert_text(got: &Got, wanted: &str) {
    let got = got.text().unwrap_or_default();
    assert_eq!(got.len(), wanted.len());
    assert!(got.bytes().eq(wanted.bytes()), "the same length, but not the same text");
}

fn text(text: &str) -> Got {
    Got::Data { format: TEXT.into(), bytes: text.into() }
}

#[test]
fn two_of_us_give_each_other_any_format() {
    let server = Server::start();
    let (mut a, mut b) = (server.connect(), server.connect());
    assert_eq!(read(&mut [&mut a, &mut b], Want::text()), Got::Nothing, "nobody owns it");
    let bytes: Vec<u8> = (0..=255).collect();
    let given = bytes.clone();
    let offer = Offer::new().format("application/x-own", move || given.clone()).text("héllo");
    b.offer(CLIPBOARD, offer).unwrap();
    let formats = Got::Formats(vec!["application/x-own".into(), TEXT.into()]);
    assert_eq!(read(&mut [&mut a, &mut b], Want::Formats), formats);
    assert_eq!(read(&mut [&mut a, &mut b], Want::text()), text("héllo"));
    let own = Want::FirstOf(vec!["image/png".into(), "application/x-own".into(), TEXT.into()]);
    let data = Got::Data { format: "application/x-own".into(), bytes };
    assert_eq!(read(&mut [&mut a, &mut b], own), data);
    assert_eq!(read(&mut [&mut a, &mut b], Want::FirstOf(vec!["image/png".into()])), Got::Nothing);
    // Taken over, and given up.
    a.offer(CLIPBOARD, Offer::new().text("mine")).unwrap();
    assert_eq!(read(&mut [&mut b, &mut a], Want::text()), text("mine"));
    assert_eq!(read(&mut [&mut a, &mut b], Want::text()), text("mine"), "from ourselves");
    a.offer(CLIPBOARD, Offer::new()).unwrap();
    assert_eq!(read(&mut [&mut b, &mut a], Want::text()), Got::Nothing);
}

#[test]
fn large_data_goes_in_pieces_again_and_again() {
    let server = Server::start();
    let (mut a, mut b) = (server.connect(), server.connect());
    let large = large();
    b.offer(CLIPBOARD, Offer::new().text(large.clone())).unwrap();
    for token in 0..4 {
        a.read(token, CLIPBOARD, Want::text()).unwrap();
    }
    let mut next = 0;
    pump(&mut [&mut a, &mut b], |read| {
        let (token, got) = read?;
        assert_eq!(token, next, "answers come in the order of the questions");
        assert_text(&got, &large);
        next += 1;
        (next == 4).then_some(())
    });
    assert_text(&read(&mut [&mut b], Want::text()), &large);
}

#[test]
fn xclip_reads_and_is_read() {
    let server = Server::start();
    let mut ours = server.connect();
    for sent in [String::from("héllo\nworld"), large()] {
        ours.offer(CLIPBOARD, Offer::new().text(sent.clone())).unwrap();
        let args = ["-o", "-selection", "clipboard", "-t", "UTF8_STRING"];
        let mut xclip = server.command("xclip", &args).spawn().unwrap();
        let mut output = xclip.stdout.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut read = String::new();
            output.read_to_string(&mut read).map(|_| read)
        });
        pump(&mut [&mut ours], |_| reader.is_finished().then_some(()));
        assert_text(&text(&reader.join().unwrap().unwrap()), &sent);
        assert!(xclip.wait().unwrap().success());

        let args = ["-i", "-selection", "clipboard", "-t", "UTF8_STRING", "-quiet"];
        let mut xclip = server.command("xclip", &args).stderr(Stdio::null()).spawn().unwrap();
        xclip.stdin.take().unwrap().write_all(sent.as_bytes()).unwrap();
        sleep(Duration::from_millis(300));
        let got = read(&mut [&mut ours], Want::text());
        xclip.kill().unwrap();
        xclip.wait().unwrap();
        assert_text(&got, &sent);
    }
}

#[test]
fn a_gtk_program_reads_and_is_read_four_times_in_a_row() {
    let server = Server::start();
    let mut ours = server.connect();
    let large = large();
    let mut gtk = server.gtk(&["own", &LARGE.to_string()]);
    let mut lines = BufReader::new(gtk.stdout.take().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "ready");
    for _ in 0..4 {
        assert_text(&read(&mut [&mut ours], Want::text()), &large);
    }
    gtk.kill().unwrap();
    gtk.wait().unwrap();

    ours.offer(CLIPBOARD, Offer::new().text(large)).unwrap();
    let mut gtk = server.gtk(&["read", "4"]);
    let mut output = gtk.stdout.take().unwrap();
    let reader = std::thread::spawn(move || {
        let mut read = String::new();
        output.read_to_string(&mut read).map(|_| read)
    });
    pump(&mut [&mut ours], |_| reader.is_finished().then_some(()));
    assert_eq!(reader.join().unwrap().unwrap(), "3000000 abc\n".repeat(4));
    gtk.wait().unwrap();
}

/// A program written badly on purpose.
struct Raw {
    x: RustConnection,
    window: u32,
}

#[expect(clippy::unwrap_used, reason = "a panic is the failure")]
impl Raw {
    fn new(server: &Server) -> Self {
        let (x, screen) = RustConnection::connect(Some(&server.name)).unwrap();
        let root = x.setup().roots.get(screen).unwrap().root;
        let window = x.generate_id().unwrap();
        let look = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        x.create_window(0, window, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &look).unwrap();
        x.sync().unwrap();
        Self { x, window }
    }

    fn atom(&self, name: &str) -> u32 {
        self.x.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }
}

#[test]
fn an_owner_that_stops_half_way_is_given_up_and_the_next_read_works() {
    let server = Server::start();
    let mut ours = server.connect();
    let bad = Raw::new(&server);
    bad.x.set_selection_owner(bad.window, bad.atom("CLIPBOARD"), 0_u32).unwrap();
    bad.x.sync().unwrap();
    let start = Instant::now();
    ours.read(1, CLIPBOARD, Want::text()).unwrap();
    let utf8 = bad.atom("UTF8_STRING");
    let (targets, incr) = (bad.atom("TARGETS"), bad.atom("INCR"));
    let replace = PropMode::REPLACE;
    let got = pump(&mut [&mut ours], |read| {
        while let Some(event) = bad.x.poll_for_event().unwrap() {
            let Event::SelectionRequest(e) = event else { continue };
            // It offers text, begins to send it, and never goes on.
            let (kind, value) =
                if e.target == targets { (AtomEnum::ATOM.into(), utf8) } else { (incr, 9_999_999) };
            bad.x.change_property32(replace, e.requestor, e.property, kind, &[value]).unwrap();
            let answer = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: e.time,
                requestor: e.requestor,
                selection: e.selection,
                target: e.target,
                property: e.property,
            };
            bad.x.send_event(false, e.requestor, EventMask::NO_EVENT, answer).unwrap();
            bad.x.flush().unwrap();
        }
        read
    });
    assert_eq!(got, (1, Got::Nothing));
    assert!((5..10).contains(&start.elapsed().as_secs()));
    let mut other = server.connect();
    other.offer(CLIPBOARD, Offer::new().text("fine")).unwrap();
    assert_eq!(read(&mut [&mut ours, &mut other], Want::text()), text("fine"));
}

#[test]
fn a_reader_that_dies_half_way_does_us_no_harm() {
    let server = Server::start();
    let mut ours = server.connect();
    ours.offer(CLIPBOARD, Offer::new().text(large())).unwrap();
    for _ in 0..3 {
        let bad = Raw::new(&server);
        let (clipboard, utf8) = (bad.atom("CLIPBOARD"), bad.atom("UTF8_STRING"));
        bad.x.convert_selection(bad.window, clipboard, utf8, utf8, 0_u32).unwrap();
        bad.x.sync().unwrap();
        pump(&mut [&mut ours], |_| {
            matches!(bad.x.poll_for_event().unwrap(), Some(Event::SelectionNotify(_))).then_some(())
        });
        // It takes the first piece, and is gone before the next.
        bad.x.delete_property(bad.window, utf8).unwrap();
        bad.x.destroy_window(bad.window).unwrap();
        bad.x.sync().unwrap();
    }
    let mut other = server.connect();
    assert_text(&read(&mut [&mut other, &mut ours], Want::text()), &large());
}

/// The settings a daemon has: a font, in the bytes of the XSETTINGS specification.
#[expect(clippy::unwrap_used, reason = "a panic is the failure")]
fn settings(font: &str) -> Vec<u8> {
    let long = |n: usize| u32::try_from(n).unwrap().to_le_bytes();
    // Least byte first; the first version, of one setting; text, with a name of 12 bytes.
    let mut bytes = [[0; 4], long(1), long(1), [1, 0, 12, 0]].concat();
    bytes.extend(b"Gtk/FontName");
    bytes.extend([long(1), long(font.len())].concat());
    bytes.extend(font.as_bytes());
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

#[test]
fn the_desktops_settings_are_followed_while_their_daemon_comes_changes_and_goes() {
    let server = Server::start();
    let mut ours = server.connect();
    assert_eq!(ours.desktop().unwrap().font, None);
    let next = |ours: &mut Display| {
        let start = Instant::now();
        loop {
            if let Some(Incoming::Desktop(desktop)) = ours.next_incoming().unwrap() {
                return desktop.font;
            }
            assert!(start.elapsed() < PATIENCE, "waited too long");
            sleep(Duration::from_millis(1));
        }
    };
    let daemon = Raw::new(&server);
    let (selection, kind) = (daemon.atom("_XSETTINGS_S0"), daemon.atom("_XSETTINGS_SETTINGS"));
    let write = |font| {
        let (x, window, replace) = (&daemon.x, daemon.window, PropMode::REPLACE);
        x.change_property8(replace, window, kind, kind, &settings(font)).unwrap();
        x.sync().unwrap();
    };
    write("Inclusive Sans 10");
    daemon.x.set_selection_owner(daemon.window, selection, 0_u32).unwrap();
    let root = daemon.x.setup().roots.first().unwrap().root;
    let data = [0, selection, daemon.window, 0, 0];
    let news = ClientMessageEvent::new(32, root, daemon.atom("MANAGER"), data);
    daemon.x.send_event(false, root, EventMask::STRUCTURE_NOTIFY, news).unwrap();
    daemon.x.sync().unwrap();
    assert_eq!(next(&mut ours).as_deref(), Some("Inclusive Sans 10"));
    write("Sans 12");
    assert_eq!(next(&mut ours).as_deref(), Some("Sans 12"));
    // It ends, and nothing of ours does.
    daemon.x.destroy_window(daemon.window).unwrap();
    daemon.x.sync().unwrap();
    assert!(ours.next_incoming().unwrap().is_none());
    assert_eq!(ours.desktop().unwrap().font, None);
}

#[test]
fn several_formats_can_be_asked_for_at_once() {
    let server = Server::start();
    let mut ours = server.connect();
    ours.offer(CLIPBOARD, Offer::new().text("one")).unwrap();
    let other = Raw::new(&server);
    let (list, a, b) = (other.atom("LIST"), other.atom("A"), other.atom("B"));
    let (pair, multiple) = (other.atom("ATOM_PAIR"), other.atom("MULTIPLE"));
    let asked = [other.atom("UTF8_STRING"), a, other.atom("image/png"), b];
    let window = other.window;
    other.x.change_property32(PropMode::REPLACE, window, list, pair, &asked).unwrap();
    other.x.convert_selection(window, other.atom("CLIPBOARD"), multiple, list, 0_u32).unwrap();
    other.x.sync().unwrap();
    pump(&mut [&mut ours], |_| {
        matches!(other.x.poll_for_event().unwrap(), Some(Event::SelectionNotify(e)) if e.property == list)
            .then_some(())
    });
    let property = |name| {
        let any = AtomEnum::ANY;
        other.x.get_property(false, window, name, any, 0, 99).unwrap().reply().unwrap()
    };
    assert_eq!(property(a).value, b"one");
    assert_eq!(property(list).value32().unwrap().nth(3), Some(0), "refused");
}
