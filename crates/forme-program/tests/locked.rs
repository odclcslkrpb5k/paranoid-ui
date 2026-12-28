//! A forme as a host sees it: started, locked in, asked, and ended.

use std::io::{Read as _, Write as _};
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use paranoid_sandbox::memfd::{create_framebuffer, create_sealed};
use paranoid_sandbox::{lockdown, sys};
use paranoid_ui_forme::{
    Answers, Bytes, Done, Face, FontFamily, Granted, HEAD, Held, Key, List, Look, Moment, Place,
    READY, Request, Said, Side, Text, Times120, Turn, What, fonts_to_bytes,
};

/// The bytes for a picture: 300 by 200 pixels and some.
const PICTURE: usize = 320 * 200 * 4;
const PLAIN: Held = Held { shift: false, ctrl: false, alt: false, logo: false };

/// Pixels, which nobody wants to read in a failed test.
#[derive(PartialEq, Eq)]
struct Picture(Vec<u8>);

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Picture({} bytes)", self.0.len())
    }
}

struct Host {
    child: Child,
    line: UnixStream,
    pictures: std::fs::File,
    now: u64,
    took: u32,
    /// It said so in its last answer.
    is_working: bool,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "a test fails where it unwraps"
)]
impl Host {
    fn start() -> Self {
        let regular = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
        let face = Face {
            data: regular,
            index: 0,
            family: FontFamily::Interface,
            bold: false,
            italic: false,
        };
        let fonts = create_sealed(b"fonts\0", &fonts_to_bytes(&[face]).unwrap()).unwrap();
        let pictures = create_framebuffer(b"pictures\0", PICTURE).unwrap();
        let (line, theirs) = UnixStream::pair().unwrap();
        line.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_plain"));
        command.args(["--parent", &std::process::id().to_string(), "--arena-mib", "512"]);
        command.args(["--cpu-seconds", "60"]).env_clear().stdin(Stdio::from(fonts));
        command.stdout(Stdio::from(OwnedFd::from(theirs))).stderr(Stdio::piped());
        sys::give_descriptor(&mut command, pictures.as_fd(), 3);
        let child = command.spawn().unwrap();
        drop(command);
        let mut host = Self {
            child,
            line,
            pictures: pictures.into(),
            now: 1 << 40,
            took: 0,
            is_working: false,
        };
        let mut ready = [0; READY.len()];
        host.line.read_exact(&mut ready).unwrap();
        assert_eq!(ready, READY);
        assert!(lockdown::is_confined(host.child.id()));
        host.ask(&Request::Look {
            look: Look {
                colors: List::default(),
                text_size: 13 * 64,
                scale: Times120::new(120).unwrap(),
                language: Text::default(),
            },
        });
        host
    }

    fn ask(&mut self, request: &Request) -> (Vec<Said>, Done) {
        self.now += 20_000_000;
        let moment = Moment { now: self.now, refresh: 16_667, took: self.took };
        self.is_working = false;
        let begun = Instant::now();
        self.line.write_all(&request.to_bytes(moment)).unwrap();
        let mut answers = Answers::new();
        loop {
            let mut head = [0; HEAD];
            self.line.read_exact(&mut head).unwrap();
            let header = answers.header(head).unwrap();
            let mut body = vec![0; header.length()];
            self.line.read_exact(&mut body).unwrap();
            match answers.read(header, &body).unwrap() {
                Turn::More => {}
                Turn::Working { .. } => self.is_working = true,
                Turn::Done(said, done) => {
                    self.took = u32::try_from(begun.elapsed().as_micros()).unwrap();
                    return (said, done);
                }
            }
        }
    }

    fn room(&mut self, width: u32, height: u32) -> Done {
        let side = |side| Side::new(side).unwrap();
        self.ask(&Request::Room { width: side(width), height: side(height) }).1
    }

    fn open(&mut self, contents: &str, state: &str) -> (Vec<Said>, Done) {
        self.ask(&Request::File {
            name: Text::cut("a.txt"),
            media: Text::cut("text/plain"),
            place: paranoid_ui_forme::Address::default(),
            state: Bytes::new(state).unwrap(),
            contents: Bytes::new(contents).unwrap(),
        })
    }

    fn key(&mut self, key: Key, held: Held) -> (Vec<Said>, Done) {
        self.ask(&Request::Key { key, held, repeats: false })
    }

    /// Wakes it as long as it wants that soon, sees that it says it is working, and returns the last status and how often that was.
    fn work(&mut self) -> (String, usize) {
        let (mut status, mut rounds) = (String::new(), 0);
        loop {
            let (said, done) = self.ask(&Request::Wake {});
            rounds += 1;
            for said in said {
                if let Said::Status { text } = said {
                    text.as_str().clone_into(&mut status);
                }
            }
            let has_more = done.wake != 0 && done.wake <= self.now;
            assert_eq!(self.is_working, has_more);
            if !has_more {
                return (status, rounds);
            }
        }
    }

    /// The picture that is there.
    fn picture(&self, width: usize, height: usize) -> Picture {
        let mut bytes = vec![0; width * height * 4];
        self.pictures.read_exact_at(&mut bytes, 0).unwrap();
        Picture(bytes)
    }

    /// Hangs up, and returns how it ended.
    fn end(self) -> (Option<i32>, String) {
        drop(self.line);
        let ended = self.child.wait_with_output().unwrap();
        (ended.status.code(), String::from_utf8(ended.stderr).unwrap())
    }
}

fn lines(count: usize, line: impl Fn(usize) -> String) -> String {
    (0..count).map(line).collect()
}

#[test]
fn it_shows_a_file_and_goes_where_it_is_told() {
    let mut host = Host::start();
    let done = host.room(300, 200);
    assert!(done.frame.is_some());
    let empty = host.picture(300, 200);
    let text: String = lines(500, |line| format!("line {line}\n"));
    let (said, done) = host.open(&text, "");
    assert!(said.contains(&Said::Title { text: Text::cut("a.txt") }));
    assert!(done.frame.is_some());
    let first = host.picture(300, 200);
    assert_ne!(first, empty);
    assert_eq!(host.work().0, "1000 words, 501 different");
    // Page Down has a use, and says where the user is now.
    // The first one only takes the caret to the last line in sight.
    host.key(Key::PageDown, PLAIN);
    let (said, done) = host.key(Key::PageDown, PLAIN);
    assert!(done.used && done.frame.is_some());
    let (mut state, heard) = (Vec::new(), format!("{said:?}"));
    for said in said {
        if let Said::State { state: now, jumped: false } = said {
            state = now.into_vec();
        }
    }
    assert_ne!(state, [], "{heard}");
    assert_ne!(host.picture(300, 200), first);
    // The caret out of sight, as it will be in the other process.
    host.key(Key::Home, Held { ctrl: true, ..PLAIN });
    // A place looks the same whenever one goes there, in whichever memory it is drawn.
    let mut go = |state: &[u8]| {
        host.ask(&Request::Return { state: Bytes::new(state).unwrap() });
        host.picture(300, 200)
    };
    let (top, there) = (go(b"0"), go(&state));
    assert_ne!(top, there);
    assert_eq!((go(b"0"), go(&state)), (top, there));
    let there = go(&state);
    // Another process goes on at the same line.
    assert_eq!(host.end(), (Some(0), String::new()));
    let mut other = Host::start();
    other.room(300, 200);
    other.open(&text, str::from_utf8(&state).unwrap());
    assert_eq!(other.picture(300, 200), there);
    assert_eq!(other.end().0, Some(0));
}

/// Only what changed is copied, so nothing may be left out of it.
#[test]
fn small_changes_leave_the_same_picture_as_a_new_one() {
    let mut host = Host::start();
    host.room(300, 200);
    host.open(&lines(9, |line| format!("line {line}\n")), "");
    // The first key shows where the keyboard is.
    host.key(Key::Down, PLAIN);
    for _ in 0..6 {
        let frame = host.key(Key::Down, PLAIN).1.frame.unwrap();
        assert!(frame.changed.height < 100, "{frame:?}");
        let drawn = host.picture(300, 200);
        host.pictures.write_all_at(&vec![0; PICTURE], 0).unwrap();
        assert!(host.room(300, 200).frame.is_some());
        assert_eq!(drawn, host.picture(300, 200));
    }
}

#[test]
fn it_works_in_slices_and_answers_between_them() {
    let mut host = Host::start();
    host.room(300, 200);
    // Different words, so that its map grows and makes new ones after the lock.
    let text: String = lines(60_000, |line| format!("word{line} and more\n"));
    host.open(&text, "");
    let (_, done) = host.key(Key::Down, PLAIN);
    assert!(done.used, "a key is answered though there is work left");
    let (status, rounds) = host.work();
    assert_eq!(status, "180000 words, 60002 different");
    assert!(rounds > 2, "{rounds}");
}

#[test]
fn what_it_does_not_have_it_asks_for() {
    let mut host = Host::start();
    host.room(300, 200);
    let (said, _) = host.open("\u{4e2d}\u{6587}", "");
    let mut asked = None;
    for said in said {
        if let Said::Want { ask, what: What::Font(text) } = said {
            assert!(text.as_str().contains('\u{4e2d}'));
            asked = Some(ask);
        }
    }
    let without = host.picture(300, 200);
    let font = include_bytes!("../../../fixtures/fonts/cjk-subset.otf");
    let bytes = Granted::Here(Bytes::new(font.as_slice()).unwrap());
    let (_, done) = host.ask(&Request::Answer { ask: asked.unwrap(), bytes });
    assert!(done.frame.is_some());
    assert_ne!(host.picture(300, 200), without);
    // A key of its own, and one that it has no use for.
    let ctrl = Held { ctrl: true, ..PLAIN };
    let (said, done) = host.key(Key::Char('b'), ctrl);
    assert!(done.used);
    let Some(Said::Want { ask, what: What::File(name) }) = said.first() else { panic!("{said:?}") };
    assert_eq!(name.as_str(), "LICENSE");
    let (said, _) = host.ask(&Request::Answer { ask: *ask, bytes: Granted::None });
    assert!(said.contains(&Said::Notice { text: Text::cut("There is no licence.") }));
    assert!(!host.key(Key::F(5), PLAIN).1.used);
}

/// Each save brings the same pictures again.
#[test]
fn asking_begins_anew_with_each_text() {
    let mut host = Host::start();
    host.room(300, 200);
    let ctrl = Held { ctrl: true, ..PLAIN };
    let mut last = 0;
    for _ in 0..3 {
        host.open("text", "");
        for _ in 0..600 {
            let (said, _) = host.key(Key::Char('b'), ctrl);
            let Some(Said::Want { ask, .. }) = said.first() else { panic!("{said:?}") };
            assert!(*ask > last, "no number comes twice");
            last = *ask;
            host.ask(&Request::Answer { ask: last, bytes: Granted::None });
        }
    }
    // For one text there is an end to it.
    for _ in 0..400 {
        host.key(Key::Char('b'), ctrl);
        last += 1;
        host.ask(&Request::Answer { ask: last, bytes: Granted::None });
    }
    assert_eq!(host.key(Key::Char('b'), ctrl).0, []);
}

/// A font with thousands of characters comes once, not once for each 64 of them.
#[test]
fn one_font_is_asked_for_at_a_time() {
    let mut host = Host::start();
    host.room(300, 200);
    let text: String = ('\u{4e00}'..'\u{4f00}').collect();
    let fonts = |said: &[Said]| {
        let is_font = |said: &&Said| matches!(said, Said::Want { what: What::Font(_), .. });
        said.iter().filter(is_font).count()
    };
    assert_eq!(fonts(&host.open(&text, "").0), 1);
    assert_eq!(fonts(&host.key(Key::PageDown, PLAIN).0), 0, "the first is on its way");
    let (said, _) = host.ask(&Request::Answer { ask: 1, bytes: Granted::None });
    assert_eq!(fonts(&said), 1, "and then for the next");
}

#[test]
fn nonsense_and_a_room_too_large_end_it() {
    let mut host = Host::start();
    host.line.write_all(&[9; 64]).unwrap();
    assert_eq!(host.end().0, Some(4));
    let mut host = Host::start();
    let side = |side| Side::new(side).unwrap();
    let room = Request::Room { width: side(1000), height: side(1000) };
    let moment = Moment { now: 1, refresh: 0, took: 0 };
    host.line.write_all(&room.to_bytes(moment)).unwrap();
    assert_eq!(host.end().0, Some(4));
}

#[test]
fn a_link_is_told_when_it_is_another() {
    // `Place` is all that a move has; without a page of links here, that it is answered at all.
    let mut host = Host::start();
    host.room(300, 200);
    host.open("text", "");
    let (said, _) = host.ask(&Request::Move { place: Place { x: 20, y: 10 } });
    assert!(said.contains(&Said::Pointer { shape: paranoid_ui_forme::Shape::Text }));
    let (said, _) = host.ask(&Request::Move { place: Place { x: 21, y: 10 } });
    assert_eq!(said, []);
}
