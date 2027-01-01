//! Both ends of the line, with real sockets, and what a stranger can do at either.

use std::io::{self, IoSlice};
use std::mem::MaybeUninit;
use std::net::{TcpListener, TcpStream};
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};
use std::os::unix::process::CommandExt as _;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use paranoid_ui_guest::memory::{Drawn, NotGood, Shown, seal, unseal};
use paranoid_ui_guest::{
    Address, Answer, Asked, Button, Bytes, Color, Guest, Heard, Held, Host, Key, Place, Question,
    Rectangle, Said, Shape, Side, Spot, Text, limits, take_line,
};
use proptest::prelude::*;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketAddrUnix, sendmsg};

/// What begins each line.
const FIRST: &[u8] = b"paranoid-guest\x01\x00";

/// Two ends that know each other.
fn both() -> io::Result<(Host, Guest)> {
    let (mut host, line) = Host::new()?;
    let mut guest = Guest::new(line)?;
    let (there, nothing) = (host.hear()?, guest.hear()?);
    let good = matches!(there, Heard::There) && nothing == Asked::Nothing;
    if good { Ok((host, guest)) } else { Err(io::ErrorKind::Other.into()) }
}

/// A host, and the bare line of a guest that says what it likes.
fn stranger() -> io::Result<(Host, OwnedFd)> {
    let (mut host, line) = Host::new()?;
    send(&line, FIRST, &[])?;
    if matches!(host.hear()?, Heard::There) {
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

fn is_nonsense(heard: io::Result<Heard>) -> bool {
    heard.is_err_and(|why| why.kind() == io::ErrorKind::InvalidData)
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

fn rectangle() -> impl Strategy<Value = Rectangle> {
    any::<[i32; 4]>().prop_map(|[x, y, width, height]| Rectangle { x, y, width, height })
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
        (any::<u32>(), place(), held(), any::<u8>()).prop_map(|(on, place, held, count)| {
            Question::Press { on, place, button: Button::Right, held, count }
        }),
        (any::<u32>(), place()).prop_map(|(on, place)| Question::Release {
            on,
            place,
            button: Button::Left
        }),
        (any::<u32>(), place(), held()).prop_map(|(on, place, held)| Question::Move {
            on,
            place,
            held
        }),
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
        Just(Question::MayClose {}),
        Just(Question::GoOn {}),
        Just(Question::Close {}),
    ]
}

fn said() -> impl Strategy<Value = Said> {
    let words = prop_oneof![
        Just(Said::Here {}),
        Just(Said::Elsewhere {}),
        Just(Said::CloseMe {}),
        Just(Said::Ready {}),
        Just(Said::Stays {}),
        Just(Said::Asking {}),
    ];
    let numbers = prop_oneof![
        any::<(u64, u64)>().prop_map(|(done, of)| Said::Progress { done, of }),
        any::<(u32, u32)>().prop_map(|(all, unsaved)| Said::Others { all, unsaved }),
        any::<bool>().prop_map(|is_unsaved| Said::Unsaved { is_unsaved }),
        any::<u32>().prop_map(|number| Said::Forget { number }),
        any::<u32>().prop_map(|number| Said::ClosePopup { number }),
        any::<u32>().prop_map(|ask| Said::WantToken { ask }),
        any::<(bool, [u8; 4])>().prop_map(|(is_centred, [red, green, blue, opacity])| {
            Said::Around { is_centred, color: Color { red, green, blue, opacity } }
        }),
    ];
    let popup = (any::<(u32, u32, bool, bool)>(), rectangle(), side(), side()).prop_map(
        |((number, on, is_beside, is_tip), at, width, height)| Said::Popup {
            number,
            on,
            at,
            is_beside,
            is_tip,
            width,
            height,
        },
    );
    prop_oneof![
        words,
        numbers,
        popup,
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
        (any::<(u32, u32)>(), side(), side(), rectangle()).prop_map(
            |((on, memory), width, height, changed)| Said::Picture {
                on,
                memory,
                width,
                height,
                changed
            }
        ),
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
        prop_assert_eq!(guest.hear().unwrap(), Asked::Question(asked));
        for one in &all {
            prop_assert!(guest.say(one, None).unwrap());
        }
        prop_assert!(matches!(host.hear().unwrap(), Heard::Nothing), "it counts only at its end");
        guest.done(used).unwrap();
        let Heard::Answer(answer) = host.hear().unwrap() else { panic!("no answer") };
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
        prop_assert!(matches!(heard, Ok(Heard::Nothing | Heard::Answer(_))) || is_nonsense(heard));
        // And what a host says, to a guest.
        let (ours, theirs) = Host::new().unwrap();
        drop(ours);
        drop(theirs);
        let (strange, line) = rustix::net::socketpair(
            rustix::net::AddressFamily::UNIX,
            rustix::net::SocketType::SEQPACKET,
            rustix::net::SocketFlags::CLOEXEC,
            None,
        ).unwrap();
        let mut guest = Guest::new(line).unwrap();
        send(&strange, FIRST, &[]).unwrap();
        send(&strange, &message, &[]).unwrap();
        let asked = guest.hear();
        let is_refused = asked.as_ref().is_err_and(|why| why.kind() == io::ErrorKind::InvalidData);
        prop_assert!(matches!(asked, Ok(Asked::Question(_))) || is_refused);
    }
}

/// A question with something behind it is another question, of a version that we do not know.
#[test]
fn nothing_may_follow_what_is_said() {
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    send(&line, &[1, 0], &[]).unwrap();
    assert!(is_nonsense(host.hear()));
}

#[test]
fn another_version_is_told_apart_from_nonsense() {
    for (bytes, version) in [(&b"paranoid-guest\x02\x01"[..], Some(258)), (b"something", None)] {
        let (mut host, line) = Host::new().unwrap();
        send(&line, bytes, &[]).unwrap();
        match (host.hear(), version) {
            (Ok(Heard::OtherVersion(found)), Some(version)) => assert_eq!(found, version),
            (heard, None) => assert!(is_nonsense(heard)),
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
    assert_eq!(guest.hear().unwrap(), Asked::Question(Question::Speak {}));
    assert!(guest.say(&Said::CloseMe {}, None).unwrap());
    guest.done(false).unwrap();
    host.ask(&Question::MayClose {}).unwrap_err();
    // It is asked again before its answer was read, as by a host that is a stranger.
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    send(&line, &[40], &[]).unwrap();
    send(&line, &[254, 0], &[]).unwrap();
    drop(line);
    let Heard::Answer(answer) = host.hear().unwrap() else { panic!("the last word is lost") };
    assert_eq!(answer.said, [Said::CloseMe {}]);
    assert!(matches!(host.hear().unwrap(), Heard::End));
    // Nobody is there any more, and that is no error.
    host.ask(&Question::Speak {}).unwrap();
    assert!(matches!(host.hear().unwrap(), Heard::End));
}

/// To the kernel an empty message and a closed line are the same.
#[test]
fn an_empty_message_is_the_end() {
    let (mut host, line) = stranger().unwrap();
    send(&line, &[], &[]).unwrap();
    assert!(matches!(host.hear().unwrap(), Heard::End));
}

#[test]
fn what_is_longer_than_a_message_is_refused_and_not_cut() {
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    let mut long = vec![4, 1, 0, 0, 0, b'x'];
    long.resize(limits::MESSAGE + 7, 0);
    send(&line, &long, &[]).unwrap();
    assert!(is_nonsense(host.hear()));
}

#[test]
fn a_knock_is_heard_once_and_an_answer_is_for_a_question() {
    let (mut host, mut guest) = both().unwrap();
    guest.knock().unwrap();
    guest.knock().unwrap();
    assert!(!guest.say(&Said::Ready {}, None).unwrap(), "nobody asked");
    assert!(matches!(host.hear().unwrap(), Heard::Knock));
    assert!(matches!(host.hear().unwrap(), Heard::Nothing));
    // One that crosses with a question is answered by it, and the next counts anew.
    for _ in 0..2 {
        host.ask(&Question::Speak {}).unwrap();
        assert_eq!(guest.hear().unwrap(), Asked::Question(Question::Speak {}));
        guest.knock().unwrap();
        guest.done(false).unwrap();
        guest.knock().unwrap();
        assert!(matches!(host.hear().unwrap(), Heard::Answer(_)));
        assert!(matches!(host.hear().unwrap(), Heard::Knock));
    }
    // Strangers that knock twice, and that answer nobody.
    let (mut host, line) = stranger().unwrap();
    send(&line, &[255], &[]).unwrap();
    send(&line, &[255], &[]).unwrap();
    assert!(matches!(host.hear().unwrap(), Heard::Knock));
    assert!(is_nonsense(host.hear()));
    for word in [&[1][..], &[254, 0]] {
        let (mut host, line) = stranger().unwrap();
        send(&line, word, &[]).unwrap();
        assert!(is_nonsense(host.hear()));
    }
}

#[test]
fn a_guest_cannot_talk_for_ever_and_an_honest_one_does_not() {
    let (mut host, mut guest) = both().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(guest.hear().unwrap(), Asked::Question(Question::Speak {}));
    let said = (0..1000).filter(|_| guest.say(&Said::Ready {}, None).unwrap()).count();
    assert_eq!(said, limits::MESSAGES - 1, "one is left for the end");
    guest.done(false).unwrap();
    let Heard::Answer(answer) = hear_all(&mut host, &mut guest) else { panic!("no answer") };
    assert_eq!(answer.said.len(), said);
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    let is_refused = (0..1000).any(|_| {
        send(&line, &[50], &[]).unwrap();
        is_nonsense(host.hear())
    });
    assert!(is_refused);
}

/// Reads until something comes, while the other end gets rid of what it still has.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn hear_all(host: &mut Host, guest: &mut Guest) -> Heard {
    for _ in 0..1000 {
        guest.flush().unwrap();
        let heard = host.hear().unwrap();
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
    assert_eq!(guest.hear().unwrap(), Asked::Question(Question::Speak {}));
    let status = Said::Status { status: Text::cut(&"…".repeat(200)) };
    let said = (0..limits::MESSAGES).filter(|_| guest.say(&status, None).unwrap()).count();
    let path = Said::File { path: Bytes::new(vec![b'x'; 4096]).unwrap() };
    assert!(!guest.say(&path, None).unwrap());
    guest.done(true).unwrap();
    let Heard::Answer(answer) = hear_all(&mut host, &mut guest) else { panic!("no answer") };
    assert_eq!((answer.said.len(), answer.used), (said, true));
    assert!(!guest.has_unsent());
}

#[test]
fn a_picture_goes_over_once_and_then_by_its_number() {
    let (mut host, mut guest) = both().unwrap();
    let drawn = Drawn::new(4096).unwrap();
    let here = Said::Memory { number: 7, bytes: drawn.bytes() };
    host.ask(&Question::Speak {}).unwrap();
    assert_eq!(guest.hear().unwrap(), Asked::Question(Question::Speak {}));
    assert!(!guest.say(&here, None).unwrap(), "without the memory it means nothing");
    assert!(guest.say(&here, Some(drawn.to_hand().unwrap())).unwrap());
    guest.done(false).unwrap();
    let Heard::Answer(mut answer) = host.hear().unwrap() else { panic!("no answer") };
    let shown = Shown::new(answer.handed.remove(0), 4096, 1 << 20).unwrap();
    for word in [*b"one", *b"two"] {
        drawn.write(4093, &word).unwrap();
        let mut seen = [0; 3];
        shown.read(4093, &mut seen).unwrap();
        assert_eq!(seen, word);
    }
    assert!(drawn.write(4094, b"end").is_err() && shown.read(4094, &mut [0; 3]).is_err());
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
    let hand = || Drawn::new(64).unwrap().to_hand().unwrap();
    assert!(Shown::new(hand(), 64, 64).is_ok());
    assert_eq!(Shown::new(hand(), 65, 99).unwrap_err(), NotGood::Length);
    assert_eq!(Shown::new(hand(), 64, 63).unwrap_err(), NotGood::Length);
    let file = std::fs::File::open("/dev/null").unwrap();
    assert_eq!(Shown::new(file.into(), 0, 9).unwrap_err(), NotGood::Unsealed);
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
    assert!(took(&|mut host, _line| assert!(is_nonsense(host.hear()))) < limit);
    assert!(took(&|host, _line| drop(host)) < limit);
    // In the place of a picture, looked at and not.
    for is_looked_at in [true, false] {
        let (mut host, line) = stranger().unwrap();
        host.ask(&Question::Speak {}).unwrap();
        let (client, _other) = lingering();
        let memory = [&[20, 1, 0, 0, 0][..], &64_u64.to_le_bytes()].concat();
        send(&line, &memory, &[client.as_fd()]).unwrap();
        send(&line, &[254, 0], &[]).unwrap();
        drop(client);
        let start = Instant::now();
        let Heard::Answer(mut answer) = host.hear().unwrap() else { panic!("no answer") };
        if is_looked_at {
            let strange = answer.handed.remove(0);
            assert_eq!(Shown::new(strange, 64, 64).unwrap_err(), NotGood::Unsealed);
        }
        drop(answer);
        assert!(start.elapsed() < limit, "{is_looked_at}");
    }
}

/// The kernel tells it with each message, and the call that reads them stops the program over a name of a wrong length.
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
        assert!(matches!(host.hear().unwrap(), Heard::Answer(Answer { used: true, .. })));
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
        is_nonsense(host.hear())
    };
    assert!(!refused(&memory, 1) && refused(&memory, 0) && refused(&memory, 2));
    assert!(!refused(&[50], 0) && refused(&[50], 1) && refused(&[50], 40));
    // And only so many in one answer.
    let (mut host, line) = stranger().unwrap();
    host.ask(&Question::Speak {}).unwrap();
    for _ in 0..limits::HANDED {
        send(&line, &memory, &[file.as_fd()]).unwrap();
        assert!(matches!(host.hear().unwrap(), Heard::Nothing));
    }
    send(&line, &memory, &[file.as_fd()]).unwrap();
    assert!(is_nonsense(host.hear()));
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
    let mut guest = Guest::new(line).unwrap();
    if role == "leaves a child" {
        drop(Command::new("sleep").arg("5").spawn().unwrap());
        return;
    }
    while wait(guest.socket().unwrap(), 20) {
        match guest.hear().unwrap() {
            Asked::Nothing => {}
            Asked::Question(question) => {
                if let Question::Who { number } = question {
                    assert!(guest.say(&Said::Me { number }, None).unwrap());
                }
                guest.done(false).unwrap();
            }
            Asked::End | Asked::OtherVersion(_) => return,
        }
    }
}

/// Starts this very program as a guest.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn start(role: &str) -> (Host, std::process::Child) {
    let (host, line) = Host::new().unwrap();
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
        let heard = host.hear().unwrap();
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
    assert!(matches!(host.hear().unwrap(), Heard::End));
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
    assert!(matches!(next(&mut host), Heard::End));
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
