//! Both ends of the line, with real sockets, and what a stranger can do at either.

use std::io::{self, IoSlice};
use std::mem::MaybeUninit;
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use paranoid_ui_guest::memory::{Drawn, NotGood, seal, unseal};
use paranoid_ui_guest::{
    Address, Answer, Asked, Busy, Button, Bytes, Color, Guest, Heard, Held, Host, KNOWS, Key,
    NotSaid, Place, Question, Rectangle, Said, Shape, Side, Spot, Text, Why, limits, take_line,
};
use proptest::prelude::*;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketAddrUnix, sendmsg};

/// What begins each line.
const FIRST: &[u8] = b"paranoid-guest\x01\x00";

/// What the pictures of a guest may have here.
const MOST: u64 = 1 << 20;

/// Two ends that know each other.
fn both() -> io::Result<(Host, Guest)> {
    let (mut host, line) = Host::new(MOST)?;
    let mut guest = Guest::new(line);
    let (there, nothing) = (host.hear(), guest.hear());
    let good = matches!(there, Heard::There) && nothing == Asked::Nothing;
    if good { Ok((host, guest)) } else { Err(io::ErrorKind::Other.into()) }
}

/// Two bare ends.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn pair() -> (OwnedFd, OwnedFd) {
    let (family, kind) = (rustix::net::AddressFamily::UNIX, rustix::net::SocketType::SEQPACKET);
    rustix::net::socketpair(family, kind, rustix::net::SocketFlags::CLOEXEC, None).unwrap()
}

/// The next message on a bare end, which is there already.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn receive(line: &OwnedFd) -> Vec<u8> {
    let mut bytes = vec![0; 100];
    let flags = rustix::net::RecvFlags::DONTWAIT;
    let (length, _) = rustix::net::recv(line, &mut bytes[..], flags).unwrap();
    bytes.truncate(length);
    bytes
}

/// A host, and the bare line of a guest that says what it likes.
fn stranger() -> io::Result<(Host, OwnedFd)> {
    let (mut host, line) = Host::new(MOST)?;
    send(&line, FIRST, &[])?;
    if matches!(host.hear(), Heard::There) {
        Ok((host, line))
    } else {
        Err(io::ErrorKind::Other.into())
    }
}

fn send(line: &OwnedFd, bytes: &[u8], handed: &[BorrowedFd<'_>]) -> io::Result<()> {
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(40))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !handed.is_empty() && !control.push(SendAncillaryMessage::ScmRights(handed)) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    sendmsg(line, &[IoSlice::new(bytes)], &mut control, SendFlags::NOSIGNAL)?;
    Ok(())
}

/// Waits until there is something to read.
fn wait(socket: BorrowedFd<'_>, seconds: i64) -> bool {
    let mut wait = [PollFd::from_borrowed_fd(socket, PollFlags::IN)];
    poll(&mut wait, Some(&Timespec { tv_sec: seconds, tv_nsec: 0 })) == Ok(1)
}

const fn is_nonsense(heard: &Heard) -> bool {
    matches!(heard, Heard::End(Why::Nonsense))
}

fn side() -> impl Strategy<Value = Side> {
    (1..=16_384_u32).prop_filter_map("a side", Side::new)
}

fn text<const MOST: usize>() -> impl Strategy<Value = Text<MOST>> {
    any::<String>().prop_map(|text| Text::cut(&text))
}

fn path() -> impl Strategy<Value = Bytes<4096>> {
    any::<Vec<u8>>().prop_map(|path| Bytes::new(path).unwrap_or_default())
}

fn place() -> impl Strategy<Value = Place> {
    any::<(i32, i32)>().prop_map(|(x, y)| Place { x, y })
}

fn held() -> impl Strategy<Value = Held> {
    any::<[bool; 4]>().prop_map(|[shift, ctrl, alt, logo]| Held { shift, ctrl, alt, logo })
}

fn spot() -> impl Strategy<Value = Spot> {
    prop_oneof![
        Just(Spot::Anywhere),
        ".{0,40}".prop_map(|heading| Spot::Heading(Address::new(heading).unwrap_or_default())),
        any::<(u32, u32)>().prop_map(|(line, column)| Spot::Line { line, column }),
    ]
}

fn question() -> impl Strategy<Value = Question> {
    prop_oneof![
        (text(), text(), side()).prop_map(|(host, above, most)| Question::Hello {
            host,
            above,
            most
        }),
        (path(), text(), spot(), text(), side(), side()).prop_map(
            |(path, media, spot, token, width, height)| Question::Open {
                path,
                media,
                spot,
                token,
                width,
                height
            }
        ),
        (side(), side()).prop_map(|(width, height)| Question::Room { width, height }),
        any::<bool>().prop_map(|is_seen| Question::Seen { is_seen }),
        (any::<char>(), held(), any::<bool>()).prop_map(|(key, held, repeats)| Question::Key {
            key: if key.is_control() { Key::Enter } else { Key::Char(key) },
            held,
            repeats
        }),
        (any::<u32>(), place(), held(), any::<u32>()).prop_map(|(on, place, held, time)| {
            Question::Press { on, place, button: Button::Forward, held, time }
        }),
        (any::<u32>(), place()).prop_map(|(on, place)| Question::Release {
            on,
            place,
            button: Button::Left
        }),
        (any::<u32>(), place()).prop_map(|(on, place)| Question::Move { on, place }),
        (any::<(u32, i32, i32, bool)>(), place(), held()).prop_map(
            |((on, across, down, fingers), place, held)| Question::Wheel {
                on,
                place,
                across,
                down,
                held,
                fingers
            }
        ),
        any::<(bool, bool)>().prop_map(|(has_keyboard, is_window_active)| Question::Focus {
            has_keyboard,
            is_window_active
        }),
        (any::<u32>(), side(), side()).prop_map(|(number, width, height)| Question::Popup {
            number,
            width,
            height
        }),
        (any::<u32>(), text()).prop_map(|(ask, token)| Question::Token { ask, token }),
        any::<(u32, bool)>().prop_map(|(ask, is_open)| Question::Opened { ask, is_open }),
        any::<u32>().prop_map(|number| Question::PopupGone { number }),
        any::<u32>().prop_map(|on| Question::Leave { on }),
        Just(Question::Speak {}),
        any::<u32>().prop_map(|ask| Question::MayClose { ask }),
        (any::<([u32; 4], bool)>(), text()).prop_map(
            |(([field, caret, lit_from, lit_to], is_kept), text)| Question::Composing {
                field,
                text,
                caret,
                lit_from,
                lit_to,
                is_kept
            }
        ),
        (any::<u32>(), text()).prop_map(|(field, text)| Question::Written { field, text }),
        Just(Question::GoOn {}),
        Just(Question::Close {}),
    ]
}

fn said() -> impl Strategy<Value = Said> {
    let words = prop_oneof![
        Just(Said::Here {}),
        Just(Said::Elsewhere {}),
        Just(Said::CloseMe {}),
        Just(Said::WritesNot {}),
    ];
    let numbers = prop_oneof![
        any::<(u64, u64)>().prop_map(|(done, of)| Said::Progress { done, of }),
        any::<(u32, u32)>().prop_map(|(all, unsaved)| Said::Others { all, unsaved }),
        any::<bool>().prop_map(|is_unsaved| Said::Unsaved { is_unsaved }),
        any::<u32>().prop_map(|number| Said::ClosePopup { number }),
        any::<([u32; 2], [i32; 4])>().prop_map(|([on, field], [x, y, width, height])| {
            Said::Writes { on, field, caret: Rectangle { x, y, width, height } }
        }),
        any::<u32>().prop_map(|ask| Said::Ready { ask }),
        any::<u32>().prop_map(|ask| Said::Stays { ask }),
        any::<u32>().prop_map(|ask| Said::Asking { ask }),
        any::<u32>().prop_map(|ask| Said::WantToken { ask }),
        any::<(bool, [u8; 4])>().prop_map(|(is_centred, [red, green, blue, opacity])| {
            Said::Around { is_centred, color: Color { red, green, blue, opacity } }
        }),
    ];
    prop_oneof![
        words,
        numbers,
        text().prop_map(|why| Said::Refused { why }),
        text().prop_map(|title| Said::Title { title }),
        text().prop_map(|status| Said::Status { status }),
        text().prop_map(|token| Said::BringForward { token }),
        path().prop_map(|path| Said::File { path }),
        Just(Said::Pointer { shape: Shape::UpAndDown }),
        (side(), side()).prop_map(|(width, height)| Said::Least { width, height }),
        (any::<u32>(), path(), spot()).prop_map(|(ask, path, spot)| Said::OpenOther {
            ask,
            path,
            spot
        }),
    ]
}

proptest! {
    #[test]
    fn what_is_asked_and_answered_arrives_as_it_was(
        asked in question(),
        all in proptest::collection::vec(said(), 0..8),
        used in any::<bool>(),
    ) {
        let (mut host, mut guest) = both().unwrap();
        host.ask(&asked).unwrap();
        prop_assert!(!host.can_ask());
        prop_assert_eq!(guest.hear(), Asked::Question(asked));
        for one in &all {
            prop_assert!(guest.say(one, None).is_ok());
        }
        prop_assert!(matches!(host.hear(), Heard::Nothing), "it counts only at its end");
        guest.done(used);
        let Heard::Answer(answer) = host.hear() else { panic!("no answer") };
        prop_assert_eq!((&answer.said, answer.used), (&all, used));
        prop_assert!(host.can_ask());
    }

    #[test]
    fn whatever_a_stranger_says_is_read_or_refused(
        kind in any::<u8>(),
        rest in proptest::collection::vec(any::<u8>(), 0..60),
    ) {
        let message = [&[kind], &rest[..]].concat();
        let (mut host, line) = stranger().unwrap();
        host.ask(&Question::Speak {}).unwrap();
        send(&line, &message, &[]).unwrap();
        let heard = host.hear();
        prop_assert!(matches!(heard, Heard::Nothing | Heard::Answer(_)) || is_nonsense(&heard));
        // And what a host says, to a guest.
        let (ours, theirs) = Host::new(MOST).unwrap();
        drop(ours);
        drop(theirs);
        let (strange, line) = rustix::net::socketpair(
            rustix::net::AddressFamily::UNIX,
            rustix::net::SocketType::SEQPACKET,
            rustix::net::SocketFlags::CLOEXEC,
            None,
        ).unwrap();
        let mut guest = Guest::new(line);
        send(&strange, FIRST, &[]).unwrap();
        send(&strange, &message, &[]).unwrap();
        let asked = guest.hear();
        prop_assert!(matches!(asked, Asked::Question(_) | Asked::End(Why::Nonsense)));
    }
}

/// A question with something behind it is another question, of a version that we do not know.
#[test]
fn nothing_may_follow_what_is_said() {
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    send(&line, &[1, 0], &[]).unwrap();
    assert!(is_nonsense(&host.hear()));
}

#[test]
fn another_version_is_told_apart_from_nonsense() {
    for (bytes, version) in [(&b"paranoid-guest\x02\x01"[..], Some(258)), (b"something", None)] {
        let (mut host, line) = Host::new(MOST).unwrap();
        send(&line, bytes, &[]).unwrap();
        match (host.hear(), version) {
            (Heard::End(Why::OtherVersion(found)), Some(version)) => assert_eq!(found, version),
            (heard, None) => assert!(is_nonsense(&heard)),
            (heard, Some(_)) => panic!("{heard:?}"),
        }
        assert!(!host.can_ask());
    }
}

/// The kernel gives an error first, as our question was never read.
#[test]
fn the_last_word_of_a_guest_that_ends_is_heard() {
    let (mut host, mut guest) = both().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
    assert!(guest.say(&Said::CloseMe {}, None).is_ok());
    guest.done(false);
    assert_eq!(host.ask(&Question::MayClose { ask: 1 }), Err(Busy));
    // It is asked again before its answer was read, as by a host that is a stranger.
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    send(&line, &[40], &[]).unwrap();
    send(&line, &[254, 0], &[]).unwrap();
    drop(line);
    let Heard::Answer(answer) = host.hear() else { panic!("the last word is lost") };
    assert_eq!(answer.said, [Said::CloseMe {}]);
    assert!(matches!(host.hear(), Heard::End(Why::Closed)));
    assert!(!host.can_ask());
    assert!(matches!(host.hear(), Heard::End(Why::Closed)));
}

/// To the kernel an empty message and a closed line are the same.
#[test]
fn an_empty_message_is_the_end() {
    let (mut host, line) = stranger().unwrap();
    send(&line, &[], &[]).unwrap();
    assert!(matches!(host.hear(), Heard::End(Why::Closed)));
}

#[test]
fn what_is_longer_than_a_message_is_refused_and_not_cut() {
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    let mut long = vec![4, 1, 0, 0, 0, b'x'];
    long.resize(limits::MESSAGE + 7, 0);
    send(&line, &long, &[]).unwrap();
    assert!(is_nonsense(&host.hear()));
}

#[test]
fn a_knock_is_heard_once_and_an_answer_is_for_a_question() {
    let (mut host, mut guest) = both().unwrap();
    guest.knock();
    guest.knock();
    assert!(guest.say(&Said::CloseMe {}, None).is_err(), "nobody asked");
    assert!(matches!(host.hear(), Heard::Knock));
    assert!(matches!(host.hear(), Heard::Nothing));
    // One that crosses with a question is answered by it, and the next counts anew.
    for _ in 0..2 {
        host.ask(&Question::Speak {}).unwrap();
        assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
        guest.knock();
        guest.done(false);
        guest.knock();
        assert!(matches!(host.hear(), Heard::Answer(_)));
        assert!(matches!(host.hear(), Heard::Knock));
    }
    // Strangers that knock twice, and that answer nobody.
    let (mut host, line) = stranger().unwrap();
    send(&line, &[255], &[]).unwrap();
    send(&line, &[255], &[]).unwrap();
    assert!(matches!(host.hear(), Heard::Knock));
    assert!(is_nonsense(&host.hear()));
    for word in [&[1][..], &[254, 0]] {
        let (mut host, line) = stranger().unwrap();
        send(&line, word, &[]).unwrap();
        assert!(is_nonsense(&host.hear()));
    }
}

#[test]
fn a_guest_cannot_talk_for_ever_and_an_honest_one_does_not() {
    let (mut host, mut guest) = both().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
    let said = (0..1000).filter(|_| guest.say(&Said::CloseMe {}, None).is_ok()).count();
    assert_eq!(said, limits::MESSAGES - 1, "one is left for the end");
    guest.done(false);
    let Heard::Answer(answer) = hear_all(&mut host, &mut guest) else { panic!("no answer") };
    assert_eq!(answer.said.len(), said);
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    let is_refused = (0..1000).any(|_| {
        send(&line, &[40], &[]).unwrap();
        is_nonsense(&host.hear())
    });
    assert!(is_refused);
}

/// Reads until something comes, while the other end gets rid of what it still has.
fn hear_all(host: &mut Host, guest: &mut Guest) -> Heard {
    for _ in 0..1000 {
        guest.flush();
        let heard = host.hear();
        if !matches!(heard, Heard::Nothing) {
            return heard;
        }
    }
    Heard::Nothing
}

/// A host that stands still must not hold up the other windows of its guest.
#[test]
fn nobody_waits_for_an_end_that_does_not_read() {
    let (mut host, mut guest) = both().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
    let status = Said::Status { status: Text::cut(&"…".repeat(200)) };
    let said = (0..limits::MESSAGES).filter(|_| guest.say(&status, None).is_ok()).count();
    let path = Said::File { path: Bytes::new(vec![b'x'; 4096]).unwrap() };
    assert!(guest.say(&path, None).is_err());
    guest.done(true);
    let Heard::Answer(answer) = hear_all(&mut host, &mut guest) else { panic!("no answer") };
    assert_eq!((answer.said.len(), answer.used), (said, true));
    assert!(!guest.has_unsent());
}

/// What a guest says to one question: whether the host takes it.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn takes(host: &mut Host, guest: &mut Guest, said: Vec<(Said, Option<OwnedFd>)>) -> bool {
    host.ask(&Question::Speak {}).unwrap();
    assert!(matches!(guest.hear(), Asked::Question(_)));
    for (one, handed) in said {
        assert!(guest.say(&one, handed).is_ok());
    }
    guest.done(false);
    let heard = host.hear();
    assert!(matches!(heard, Heard::Answer(_)) || is_nonsense(&heard));
    matches!(heard, Heard::Answer(_))
}

/// The bytes of what an honest guest would not say.
#[expect(
    clippy::panic,
    clippy::wildcard_enum_match_arm,
    reason = "a test helper, for what the tests here say"
)]
fn raw(said: &Said) -> Vec<u8> {
    let (kind, numbers, rest): (u8, Vec<u32>, Vec<u8>) = match said {
        Said::Memory { number, bytes } => (20, vec![*number], bytes.to_le_bytes().to_vec()),
        Said::Forget { number } => (21, vec![*number], Vec::new()),
        Said::Picture { on, memory, width, height, .. } => {
            (22, vec![*on, *memory, width.pixels(), height.pixels(), 0, 0, 0, 0], Vec::new())
        }
        Said::Popup { number, on, .. } => {
            (30, vec![*number, *on, 0, 0, 0, 0], [&[0, 0][..], &[1, 0, 0, 0, 1, 0, 0, 0]].concat())
        }
        Said::ClosePopup { number } => (31, vec![*number], Vec::new()),
        Said::WantToken { ask } => (43, vec![*ask], Vec::new()),
        other => panic!("{other:?}"),
    };
    let numbers: Vec<u8> = numbers.into_iter().flat_map(u32::to_le_bytes).collect();
    [&[kind], &numbers[..], &rest].concat()
}

/// Says each list to one question, with an honest guest and as a stranger does. An honest one leaves the last thing unsaid if it makes no sense, and a
/// host ends a stranger for it. Gives whether it made sense, for both.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn make_sense(lists: Vec<Vec<(Said, Option<OwnedFd>)>>) -> bool {
    let (mut host, mut guest) = both().unwrap();
    let (mut other, line) = stranger().unwrap();
    let count = lists.iter().map(Vec::len).sum::<usize>();
    let (mut at, mut is_honest, mut is_taken) = (0_usize, true, true);
    for list in lists {
        host.ask(&Question::Speak {}).unwrap();
        assert!(matches!(guest.hear(), Asked::Question(_)));
        other.ask(&Question::Speak {}).unwrap();
        for (one, handed) in list {
            at = at.saturating_add(1);
            let fds: Vec<_> = handed.iter().map(OwnedFd::as_fd).collect();
            send(&line, &raw(&one), &fds).unwrap();
            let again = handed.as_ref().map(|fd| fd.try_clone().unwrap());
            let said = guest.say(&one, again);
            assert!(said.is_ok() || at == count, "{one:?} comes too early");
            is_honest = said.is_ok();
        }
        guest.done(false);
        assert!(matches!(host.hear(), Heard::Answer(_)), "an honest guest is never ended");
        send(&line, &[254, 0], &[]).unwrap();
        is_taken = !is_nonsense(&other.hear());
    }
    assert_eq!(is_honest, is_taken, "both sides keep the same account");
    is_taken
}

fn picture(on: u32, memory: u32, width: Side) -> (Said, Option<OwnedFd>) {
    (Said::Picture { on, memory, width, height: Side::ONE, changed: Rectangle::default() }, None)
}

fn handed(number: u32, drawn: &Drawn) -> (Said, Option<OwnedFd>) {
    (Said::Memory { number, bytes: drawn.bytes() }, drawn.to_hand().ok())
}

#[test]
fn a_picture_goes_over_once_and_then_by_its_number() {
    let (mut host, mut guest) = both().unwrap();
    let drawn = Drawn::new(64).unwrap();
    let wide = Side::new(16).unwrap();
    assert!(guest.say(&handed(7, &drawn).0, None).is_err(), "without the memory it means nothing");
    assert!(takes(&mut host, &mut guest, vec![handed(7, &drawn), picture(0, 7, wide)]));
    for word in [*b"one", *b"two"] {
        drawn.write(61, &word).unwrap();
        assert!(takes(&mut host, &mut guest, vec![picture(0, 7, wide)]));
        let mut seen = [0; 3];
        host.read(7, 61, &mut seen).unwrap();
        assert_eq!(seen, word);
    }
    assert!(drawn.write(62, b"end").is_err() && host.read(7, 62, &mut [0; 3]).is_err());
    assert!(host.memory(7).is_some() && host.memory(8).is_none());
    // It is given back, and the next may have its number.
    assert!(takes(
        &mut host,
        &mut guest,
        vec![(Said::Forget { number: 7 }, None), handed(7, &drawn)]
    ));
}

#[test]
fn a_picture_is_in_a_memory_that_is_there_and_large_enough() {
    let small = || Drawn::new(64).unwrap();
    let wide = Side::new(17).unwrap();
    let forget = || (Said::Forget { number: 1 }, None);
    for bad in [
        vec![picture(0, 1, Side::ONE)],
        vec![handed(1, &small()), picture(0, 2, Side::ONE)],
        vec![handed(1, &small()), picture(0, 1, wide)],
        vec![handed(1, &small()), picture(3, 1, Side::ONE)],
        vec![handed(1, &small()), handed(1, &small())],
        vec![handed(1, &small()), picture(0, 1, Side::ONE), forget()],
        vec![forget()],
    ] {
        assert!(!make_sense(vec![bad]));
    }
    // All together have a limit, which only the host of this test sets so low.
    let (mut host, mut guest) = both().unwrap();
    let (half, more) = (Drawn::new(MOST / 2).unwrap(), Drawn::new(MOST / 2 + 1).unwrap());
    assert!(!takes(&mut host, &mut guest, vec![handed(1, &half), handed(2, &more)]));
    // So many, and no more. What was given back does not count.
    let (mut host, mut guest) = both().unwrap();
    for number in 0..60 {
        assert!(takes(
            &mut host,
            &mut guest,
            vec![
                handed(1, &small()),
                forget(),
                handed(number + 9, &small()),
                (Said::Forget { number: number + 9 }, None)
            ]
        ));
    }
    let most = u32::try_from(limits::MEMORIES).unwrap();
    let all = |count| (0..count).map(|number| vec![handed(number, &small())]).collect();
    assert!(make_sense(all(most)) && !make_sense(all(most + 1)));
}

/// To copy a large one takes the host as long as a picture of the screen's lasts, and 250 of them fit into an answer.
#[test]
fn an_answer_has_one_picture_of_each() {
    let one = || vec![handed(1, &Drawn::new(64).unwrap()), popup(1, 0), picture(0, 1, Side::ONE)];
    let and = |more| one().into_iter().chain([more]).collect::<Vec<_>>();
    assert!(make_sense(vec![and(picture(1, 1, Side::ONE)), vec![picture(0, 1, Side::ONE)]]));
    assert!(!make_sense(vec![and(picture(0, 1, Side::ONE))]));
}

/// What waits for an answer takes room with the host, and the keys of the user wait behind it.
#[test]
fn a_guest_has_so_many_requests_and_no_more() {
    let want = |ask| (Said::WantToken { ask }, None);
    let all = u32::try_from(limits::ASKS).unwrap();
    assert!(make_sense((0..all).map(|ask| vec![want(ask)]).collect()));
    assert!(!make_sense((0..=all).map(|ask| vec![want(ask)]).collect()));
    assert!(!make_sense(vec![vec![want(1), want(1)]]));
    // One that was answered leaves room for another.
    let (mut host, mut guest) = both().unwrap();
    for ask in 0..all * 3 {
        assert!(takes(&mut host, &mut guest, vec![want(ask)]));
        host.ask(&Question::Token { ask, token: Text::default() }).unwrap();
        assert!(matches!(guest.hear(), Asked::Question(Question::Token { .. })));
        guest.done(true);
        assert!(matches!(host.hear(), Heard::Answer(_)));
    }
}

fn popup(number: u32, on: u32) -> (Said, Option<OwnedFd>) {
    let (is_beside, is_tip, width, height) = (false, false, Side::ONE, Side::ONE);
    let at = Rectangle::default();
    (Said::Popup { number, on, at, is_beside, is_tip, width, height }, None)
}

#[test]
fn a_popup_is_on_what_is_open_and_closes_with_it() {
    let small = Drawn::new(64).unwrap();
    let open = || {
        let popups = [popup(3, 0), popup(4, 3), popup(9, 4)];
        let mut all = vec![handed(1, &small)];
        all.extend(popups);
        all.push(picture(9, 1, Side::ONE));
        all
    };
    let close = || (Said::ClosePopup { number: 3 }, None);
    for (good, said) in [
        (true, vec![popup(10, 0), picture(4, 1, Side::ONE)]),
        (false, vec![popup(9, 0)]),
        (false, vec![popup(8, 0)]),
        (false, vec![popup(10, 5)]),
        (false, vec![close(), picture(9, 1, Side::ONE)]),
        (false, vec![close(), popup(10, 4)]),
        (true, vec![close(), popup(10, 0), close()]),
        (false, (10..16).map(|number| popup(number, 0)).collect()),
    ] {
        assert_eq!(make_sense(vec![open(), said]), good);
    }
}

/// The host has closed a menu, and what the guest had drawn for it, or for one that was on it, is not worth a view.
#[test]
fn a_picture_for_a_menu_that_has_closed_is_not_said() {
    let small = Drawn::new(64).unwrap();
    let (mut host, mut guest) = both().unwrap();
    assert!(takes(&mut host, &mut guest, vec![handed(1, &small), popup(3, 0), popup(4, 3)]));
    host.ask(&Question::PopupGone { number: 3 }).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::PopupGone { number: 3 }));
    for on in [3, 4] {
        assert!(matches!(guest.say(&picture(on, 1, Side::ONE).0, None), Err(NotSaid::NoSense)));
    }
    assert!(guest.say(&picture(0, 1, Side::ONE).0, None).is_ok());
    guest.done(false);
    assert!(matches!(host.hear(), Heard::Answer(_)));
}

/// A save ends while the guest answers a question, and the view rests: nobody would ask it again.
#[test]
fn a_knock_in_the_middle_of_an_answer_is_heard_behind_it() {
    let (mut host, mut guest) = both().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
    guest.knock();
    guest.done(false);
    assert!(matches!(host.hear(), Heard::Answer(_)));
    assert!(matches!(host.hear(), Heard::Knock));
    assert!(matches!(host.hear(), Heard::Nothing));
}

/// However the line ends, the guest is told of it in the one place where it gives what is unsaved a window.
#[test]
fn every_end_is_told_in_one_place() {
    let strange = |message: &[u8]| {
        let (ours, line) = rustix::net::socketpair(
            rustix::net::AddressFamily::UNIX,
            rustix::net::SocketType::SEQPACKET,
            rustix::net::SocketFlags::CLOEXEC,
            None,
        )
        .unwrap();
        send(&ours, FIRST, &[]).unwrap();
        send(&ours, message, &[]).unwrap();
        (ours, Guest::new(line))
    };
    let (_host, mut guest) = strange(&[99]);
    assert_eq!(guest.hear(), Asked::End(Why::Nonsense));
    guest.knock();
    assert!(guest.say(&Said::CloseMe {}, None).is_err());
    assert_eq!(guest.hear(), Asked::End(Why::Nonsense), "and it stays so");
    // The host goes in the middle of an answer.
    let (host, mut guest) = strange(&[5]);
    assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
    drop(host);
    assert!(guest.say(&Said::CloseMe {}, None).is_ok());
    guest.done(false);
    guest.knock();
    assert_eq!(guest.hear(), Asked::End(Why::Closed));
    // What is no line at all.
    let mut guest = Guest::new(std::fs::File::open("/dev/null").unwrap().into());
    assert!(matches!(guest.hear(), Asked::End(Why::Failed(_))));
}

/// Whoever closes a memory last gives it back to the system, which takes its time, and a guest can see to it that it is the host.
#[test]
fn a_large_memory_does_not_hold_up_the_host() {
    const LARGE: u64 = limits::PICTURES;
    let filled = || {
        let drawn = Drawn::new(LARGE).unwrap();
        let some = vec![1; 1 << 24];
        for at in (0..LARGE).step_by(1 << 24) {
            drawn.write(at, &some).unwrap();
        }
        drawn
    };
    let took = |what: &mut dyn FnMut()| {
        let begun = Instant::now();
        what();
        begun.elapsed()
    };
    // Given back here and now, to compare with.
    let usual = {
        let drawn = filled();
        took(&mut || drop(drawn.to_hand().map(drop).map(|()| &drawn))) + {
            let mut drawn = Some(drawn);
            took(&mut || drop(drawn.take()))
        }
    };
    let drawn = filled();
    let mut sent = Some(drawn.to_hand().unwrap());
    drop(drawn);
    let refused = took(&mut || assert!(unseal(sent.take().unwrap(), 9).is_err()));
    let (mut host, line) = Host::new(LARGE).unwrap();
    let mut guest = Guest::new(line);
    assert!(matches!(host.hear(), Heard::There) && guest.hear() == Asked::Nothing);
    let drawn = filled();
    let here = handed(1, &drawn);
    drop(drawn);
    assert!(takes(&mut host, &mut guest, vec![here]));
    let mut host = Some(host);
    let dropped = took(&mut || drop(host.take()));
    assert!(refused < usual / 2 && dropped < usual / 2, "{usual:?} {refused:?} {dropped:?}");
}

#[test]
fn what_is_copied_cannot_be_changed_any_more() {
    let sealed = seal(b"ls").unwrap();
    let again = sealed.try_clone().unwrap();
    assert!(rustix::io::pwrite(&again, b"rm", 0).is_err());
    assert_eq!(unseal(sealed, 2).unwrap(), b"ls");
    assert_eq!(unseal(again, 1), Err(NotGood::Length));
    // A picture's memory can be written to, and so is no such thing.
    assert_eq!(unseal(Drawn::new(2).unwrap().to_hand().unwrap(), 2), Err(NotGood::Unsealed));
    // And the other way round: what it says of its length has to be so.
    for (bytes, is_good) in [(64, true), (65, false), (63, false)] {
        let (mut host, mut guest) = both().unwrap();
        let hand = Drawn::new(64).unwrap().to_hand().unwrap();
        let said = vec![(Said::Memory { number: 1, bytes }, Some(hand))];
        assert_eq!(takes(&mut host, &mut guest, said), is_good, "{bytes}");
    }
    let (mut host, mut guest) = both().unwrap();
    let file = std::fs::File::open("/dev/null").unwrap().into();
    assert!(!takes(
        &mut host,
        &mut guest,
        vec![(Said::Memory { number: 1, bytes: 0 }, Some(file))]
    ));
}

/// A socket whose closing waits four seconds for somebody who never reads.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn lingering() -> (TcpStream, TcpStream) {
    let server = TcpListener::bind("127.0.0.1:0").unwrap();
    rustix::net::sockopt::set_socket_recv_buffer_size(&server, 4096).unwrap();
    let client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
    let (other, _) = server.accept().unwrap();
    rustix::net::sockopt::set_socket_linger(&client, Some(Duration::from_secs(4))).unwrap();
    client.set_nonblocking(true).unwrap();
    while io::Write::write(&mut &client, &[0; 1 << 12]).is_ok() {}
    client.set_nonblocking(false).unwrap();
    (client, other)
}

#[test]
fn nothing_that_a_stranger_sends_holds_up_the_host() {
    let took = |what: &dyn Fn(Host, OwnedFd)| {
        let (host, line) = stranger().unwrap();
        let (client, _other) = lingering();
        send(&line, &[1], &[client.as_fd()]).unwrap();
        send(&line, &[1], &[client.as_fd()]).unwrap();
        drop(client);
        let start = Instant::now();
        what(host, line);
        start.elapsed()
    };
    let limit = Duration::from_secs(2);
    // Read, with a message that brings none; and never read.
    assert!(took(&|mut host, _line| assert!(is_nonsense(&host.hear()))) < limit);
    assert!(took(&|host, _line| drop(host)) < limit);
    // In the place of a picture.
    let memory = [&[20, 1, 0, 0, 0][..], &64_u64.to_le_bytes()].concat();
    let hand = |line: &OwnedFd| {
        let (client, other) = lingering();
        send(line, &memory, &[client.as_fd()]).unwrap();
        other
    };
    for is_ended in [true, false] {
        let (mut host, line) = stranger().unwrap();
        host.ask(&Question::Speak {}).unwrap();
        let _others = (hand(&line), hand(&line));
        if is_ended {
            send(&line, &[254, 0], &[]).unwrap();
        }
        let start = Instant::now();
        assert_eq!(is_nonsense(&host.hear()), is_ended);
        drop(host);
        assert!(start.elapsed() < limit, "{is_ended}");
    }
}

#[test]
fn a_stranger_may_give_its_end_any_name() {
    let id = std::process::id().to_le_bytes();
    let folder = std::env::temp_dir().join(format!("paranoid-name-{}", std::process::id()));
    let names = [
        SocketAddrUnix::new_abstract_name(&id),
        SocketAddrUnix::new_abstract_name(&[&id[..], &[0; 103]].concat()),
        SocketAddrUnix::new(&folder),
    ];
    for name in names {
        let (mut host, line) = stranger().unwrap();
        rustix::net::bind(&line, &name.unwrap()).unwrap();
        host.ask(&Question::Speak {}).unwrap();
        send(&line, &[254, 1], &[]).unwrap();
        assert!(matches!(host.hear(), Heard::Answer(Answer { used: true, .. })));
    }
    std::fs::remove_file(folder).unwrap();
}

#[test]
fn descriptors_come_only_where_they_mean_something() {
    let file = std::fs::File::open("/dev/null").unwrap();
    let memory = [&[20, 1, 0, 0, 0][..], &64_u64.to_le_bytes()].concat();
    let refused = |bytes: &[u8], count: usize| {
        let (mut host, line) = stranger().unwrap();
        host.ask(&Question::Speak {}).unwrap();
        send(&line, bytes, &vec![file.as_fd(); count]).unwrap();
        is_nonsense(&host.hear())
    };
    assert!(!refused(&memory, 1) && refused(&memory, 0) && refused(&memory, 2));
    assert!(!refused(&[40], 0) && refused(&[40], 1) && refused(&[40], 40));
    // And only so many in one answer.
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    for _ in 0..limits::HANDED {
        send(&line, &memory, &[file.as_fd()]).unwrap();
        assert!(matches!(host.hear(), Heard::Nothing));
    }
    send(&line, &memory, &[file.as_fd()]).unwrap();
    assert!(is_nonsense(&host.hear()));
}

/// Not a test: what the tests below start, as a program of its own.
#[test]
#[ignore = "started by other tests"]
fn a_guest_of_its_own() {
    let Ok(role) = std::env::var("PARANOID_GUEST_ROLE") else { return };
    let line = take_line().unwrap().unwrap();
    assert!(take_line().unwrap().is_none(), "it is no longer there");
    if role == "lies" {
        // It says who it is before it was asked that, with a number that it made up.
        send(&line, FIRST, &[]).unwrap();
        assert!(wait(line.as_fd(), 20));
        send(&line, &[&[54][..], &[7; 16]].concat(), &[]).unwrap();
        send(&line, &[254, 0], &[]).unwrap();
        std::thread::sleep(Duration::from_secs(20));
        return;
    }
    if role == "knocks" {
        send(&line, &[255], &[]).unwrap();
        return;
    }
    if role == "lets another knock" {
        send(&line, FIRST, &[]).unwrap();
        this_program("knocks", line).spawn().unwrap().wait().unwrap();
        return;
    }
    let mut guest = Guest::new(line);
    if role == "leaves a child" {
        drop(Command::new("sleep").arg("5").spawn().unwrap());
        return;
    }
    while wait(guest.socket().unwrap(), 20) {
        match guest.hear() {
            Asked::Nothing => {}
            Asked::Question(question) => {
                if let Question::Who { number } = question {
                    assert!(guest.say(&Said::Me { number }, None).is_ok());
                }
                guest.done(false);
            }
            Asked::End(_) => return,
        }
    }
}

/// Starts this very program as a guest.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn start(role: &str) -> (Host, std::process::Child) {
    let (host, line) = Host::new(MOST).unwrap();
    (host, this_program(role, line).spawn().unwrap())
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn this_program(role: &str, line: OwnedFd) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", "a_guest_of_its_own", "--ignored"]);
    command.env("PARANOID_GUEST_ROLE", role).stdin(line);
    command.stdout(Stdio::null()).stderr(Stdio::null()).process_group(0);
    command
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn next(host: &mut Host) -> Heard {
    loop {
        let heard = host.hear();
        if !matches!(heard, Heard::Nothing) {
            return heard;
        }
        assert!(wait(host.socket().unwrap(), 20), "nothing came");
    }
}

/// Otherwise the browser that it started would still hold the line, and could speak on it.
#[test]
fn a_program_that_the_guest_starts_does_not_have_the_line() {
    let (mut host, mut child) = start("leaves a child");
    assert!(matches!(next(&mut host), Heard::There));
    child.wait().unwrap();
    assert!(wait(host.socket().unwrap(), 2), "its child still has the line");
    assert!(matches!(host.hear(), Heard::End(Why::Closed)));
}

#[test]
fn the_guests_program_is_found_out_and_ended() {
    let (mut host, mut child) = start("serves");
    assert!(matches!(next(&mut host), Heard::There));
    assert!(!host.knows_program() && !host.end_program());
    assert!(host.ask_who().unwrap());
    assert!(!host.knows_program(), "it has not answered");
    assert!(matches!(next(&mut host), Heard::Answer(Answer { .. })));
    assert!(host.knows_program());
    assert!(host.end_program());
    assert!(!child.wait().unwrap().success());
    assert!(matches!(next(&mut host), Heard::End(Why::Closed)));
    assert!(!host.end_program(), "it has ended");
}

/// The number of the process could be another's by now, and only an answer that was made since then shows that it is not.
#[test]
fn an_answer_that_was_made_up_does_not_say_who_it_is() {
    let (mut host, mut child) = start("lies");
    assert!(matches!(next(&mut host), Heard::There));
    assert!(host.ask_who().unwrap());
    assert!(matches!(next(&mut host), Heard::Answer(_)));
    assert!(!host.knows_program() && !host.end_program());
    child.kill().unwrap();
    child.wait().unwrap();
}

#[test]
fn a_line_that_two_processes_speak_on_names_neither() {
    let (mut host, mut child) = start("lets another knock");
    assert!(matches!(next(&mut host), Heard::There));
    assert!(matches!(next(&mut host), Heard::Knock));
    assert!(!host.ask_who().unwrap());
    child.wait().unwrap();
}

/// A guest in the same process is ourselves.
#[test]
fn what_cannot_be_told_for_certain_is_not_ended() {
    let (mut host, _guest) = both().unwrap();
    assert!(!host.ask_who().unwrap());
    assert!(!host.knows_program() && !host.end_program());
}

/// A host of the first days speaks first, in 16 bytes, and ends the line at any word that came later. It hears none.
#[test]
fn a_host_of_before_hears_only_what_it_knows() {
    let (host, line) = pair();
    send(&host, FIRST, &[]).unwrap();
    let mut guest = Guest::new(line);
    assert_eq!(receive(&host), FIRST, "it would not take a longer one");
    assert_eq!(guest.hear(), Asked::Nothing);
    send(&host, &[5], &[]).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::Speak {}));
    assert!(matches!(guest.say(&Said::WritesNot {}, None), Err(NotSaid::NoSense)));
    assert!(matches!(guest.say(&Said::Moved {}, None), Err(NotSaid::NoSense)));
    assert!(guest.say(&Said::Here {}, None).is_ok());
    guest.done(true);
    assert_eq!((receive(&host), receive(&host)), (vec![1], vec![254, 1]));
}

/// And a guest of then speaks without having heard anything, and takes only such an answer.
#[test]
fn a_guest_of_before_is_asked_only_what_it_knows() {
    let (mut host, line) = Host::new(MOST).unwrap();
    send(&line, FIRST, &[]).unwrap();
    assert!(matches!(host.hear(), Heard::There));
    assert_eq!(receive(&line), FIRST);
    assert!(!host.can_move() && !host.can_go_home());
    let home = Question::GoHome { token: Text::cut("") };
    assert_eq!(host.ask(&home), Err(Busy));
    assert_eq!(host.move_to(pair().0), Err(Busy));
    let written = Question::Written { field: 1, text: Text::cut("a") };
    assert_eq!(host.ask(&written), Err(Busy));
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(receive(&line), [5]);
}

/// One of later says that it knows more, and maybe more than that.
#[test]
fn both_sides_of_later_get_along_with_this_one() {
    let later = [FIRST, &[99, 0, 1, 2, 3]].concat();
    let (mut host, line) = Host::new(MOST).unwrap();
    send(&line, &later, &[]).unwrap();
    assert!(matches!(host.hear(), Heard::There) && host.can_move() && host.can_go_home());
    assert_eq!(receive(&line), [FIRST, &KNOWS.to_le_bytes()].concat());
    let (host, line) = pair();
    let mut guest = Guest::new(line);
    send(&host, &later, &[]).unwrap();
    assert_eq!(guest.hear(), Asked::Nothing);
    assert_eq!(receive(&host), [FIRST, &KNOWS.to_le_bytes()].concat());
}

/// A guest gets the line to another host by the one that it has, and goes there only if somebody is at its other end.
#[test]
fn a_guest_goes_to_another_line() {
    let (mut old, mut guest) = both().unwrap();
    assert_eq!(old.ask(&Question::MoveTo {}), Err(Busy), "there is a line to go with it");
    let (mut new, line) = Host::for_moving(MOST).unwrap();
    old.move_to(line).unwrap();
    assert_eq!(guest.hear(), Asked::Question(Question::MoveTo {}));
    let mut moved = Guest::new(guest.take_other_line().unwrap());
    assert!(guest.take_other_line().is_none());
    assert!(guest.say(&Said::Moved {}, None).is_ok());
    guest.done(true);
    assert!(matches!(old.hear(), Heard::Answer(answer) if answer.said == [Said::Moved {}]));
    assert!(matches!(new.hear(), Heard::There));
    new.ask(&Question::Speak {}).unwrap();
    assert_eq!(moved.hear(), Asked::Question(Question::Speak {}));
    // Of a host that has ended since it said so, too: otherwise the view would be nowhere.
    let (mut old, mut guest) = both().unwrap();
    let (_new, line) = Host::for_moving(MOST).unwrap();
    old.move_to(line).unwrap();
    drop(old);
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert_eq!(guest.hear(), Asked::Question(Question::MoveTo {}));
    assert!(guest.take_other_line().is_some());
    let (mut old, mut guest) = both().unwrap();
    // One that has gone meanwhile, one that says nothing, one of another version, and something that is no line.
    let ((gone, line), (_silent, mute), (other, strange)) = (pair(), pair(), pair());
    send(&gone, FIRST, &[]).unwrap();
    drop(gone);
    let version = [&FIRST[..14], &99_u16.to_le_bytes()].concat();
    send(&other, &version, &[]).unwrap();
    let file = std::fs::File::open("/dev/null").unwrap();
    for wrong in [line, mute, strange, file.into()] {
        old.move_to(wrong).unwrap();
        assert_eq!(guest.hear(), Asked::Question(Question::MoveTo {}));
        assert!(guest.take_other_line().is_none());
        guest.done(true);
        assert!(matches!(old.hear(), Heard::Answer(_)));
    }
}
