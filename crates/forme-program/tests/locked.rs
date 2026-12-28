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
    Answers, Bytes, Done, Face, FontFamily, Free, Granted, HEAD, Held, Key, List, Look, Moment,
    Place, READY, Request, Said, Side, Slot, Text, Times120, Turn, What, fonts_to_bytes,
};

/// The bytes of one place for a picture: 300 by 200 pixels and some.
const PLACE: usize = 320 * 200 * 4;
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
    slot: usize,
    now: u64,
    took: u32,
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
        let pictures = create_framebuffer(b"pictures\0", PLACE * 4).unwrap();
        let (line, theirs) = UnixStream::pair().unwrap();
        line.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_plain"));
        command.args(["--parent", &std::process::id().to_string(), "--arena-mib", "512"]);
        command.args(["--cpu-seconds", "60"]).env_clear().stdin(Stdio::from(fonts));
        command.stdout(Stdio::from(OwnedFd::from(theirs))).stderr(Stdio::piped());
        sys::give_descriptor(&mut command, pictures.as_fd(), 3);
        let child = command.spawn().unwrap();
        drop(command);
        let mut host =
            Self { child, line, pictures: pictures.into(), slot: 0, now: 1 << 40, took: 0 };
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
        self.ask_for(request, false)
    }

    /// Asks with the next place for a picture, which was emptied or not.
    fn ask_for(&mut self, request: &Request, emptied: bool) -> (Vec<Said>, Done) {
        self.slot = (self.slot + 1) % 4;
        self.now += 20_000_000;
        let slot = Slot::ALL.into_iter().find(|slot| slot.number() == self.slot).unwrap();
        let moment =
            Moment { now: self.now, slot, emptied, free: Free, refresh: 16_667, took: self.took };
        let begun = Instant::now();
        self.line.write_all(&request.to_bytes(moment)).unwrap();
        let mut answers = Answers::new();
        loop {
            let mut head = [0; HEAD];
            self.line.read_exact(&mut head).unwrap();
            let header = answers.header(head).unwrap();
            let mut body = vec![0; header.length()];
            self.line.read_exact(&mut body).unwrap();
            if let Turn::Done(said, done) = answers.read(header, &body).unwrap() {
                self.took = u32::try_from(begun.elapsed().as_micros()).unwrap();
                return (said, done);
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

    /// Wakes it as long as it wants that soon, and returns the last status and how often that was.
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
            if done.wake > self.now || done.wake == 0 {
                return (status, rounds);
            }
        }
    }

    /// The picture in the place that was named last.
    fn picture(&self, width: usize, height: usize) -> Picture {
        let mut bytes = vec![0; width * height * 4];
        let start = u64::try_from(self.slot * PLACE).unwrap();
        self.pictures.read_exact_at(&mut bytes, start).unwrap();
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

#[test]
fn an_emptied_place_is_drawn_whole() {
    let mut host = Host::start();
    host.room(200, 100);
    host.open("some text", "");
    let whole = host.picture(200, 100);
    host.pictures.write_all_at(&vec![0; PLACE * 4], 0).unwrap();
    // Nothing changes, but nothing is there.
    let done = host.ask_for(&Request::Leave {}, true).1;
    let side = |side| Side::new(side).unwrap();
    assert_eq!(done.frame.map(|frame| (frame.width, frame.height)), Some((side(200), side(100))));
    assert_eq!(host.picture(200, 100), whole);
}

/// Each place was written at another time, and small changes came between.
#[test]
fn every_place_has_all_that_changed_since_it_was_written() {
    let mut host = Host::start();
    host.room(300, 200);
    host.open(&lines(9, |line| format!("line {line}\n")), "");
    for _ in 0..7 {
        assert!(host.key(Key::Down, PLAIN).1.frame.is_some());
        let drawn = host.picture(300, 200);
        // The next place drawn whole, of the same moment.
        host.ask_for(&Request::Leave {}, true);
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
    let (said, done) = host.key(Key::Char('l'), ctrl);
    assert!(done.used);
    let Some(Said::Want { ask, what: What::File(name) }) = said.first() else { panic!("{said:?}") };
    assert_eq!(name.as_str(), "LICENSE");
    let (said, _) = host.ask(&Request::Answer { ask: *ask, bytes: Granted::None });
    assert!(said.contains(&Said::Notice { text: Text::cut("There is no licence.") }));
    assert!(!host.key(Key::F(5), PLAIN).1.used);
}

#[test]
fn nonsense_and_a_room_too_large_end_it() {
    let mut host = Host::start();
    host.line.write_all(&[9; 64]).unwrap();
    assert_eq!(host.end().0, Some(4));
    let mut host = Host::start();
    let side = |side| Side::new(side).unwrap();
    let room = Request::Room { width: side(1000), height: side(1000) };
    let moment =
        Moment { now: 1, slot: Slot::First, emptied: false, free: Free, refresh: 0, took: 0 };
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
