//! Whatever a guest or a host says, over a real line: it is read or refused, by both sides, and nothing of it ends the other. What is
//! read is said again and read the same.
#![no_main]

use std::io::IoSlice;
use std::os::fd::OwnedFd;

use libfuzzer_sys::fuzz_target;
use paranoid_ui_guest::{Asked, Guest, Heard, Host, Question, Said};
use rustix::net::{AddressFamily, SendAncillaryBuffer, SendFlags, SocketFlags, SocketType};

/// What a guest's pictures may have.
const MOST: u64 = 1 << 20;
/// What begins each line, both ways.
const FIRST: &[u8] = b"paranoid-guest\x01\x00";

fn send(line: &OwnedFd, bytes: &[u8]) {
    let mut control = SendAncillaryBuffer::default();
    let flags = SendFlags::NOSIGNAL | SendFlags::DONTWAIT;
    drop(rustix::net::sendmsg(line, &[IoSlice::new(bytes)], &mut control, flags));
}

fuzz_target!(|data: &[u8]| {
    // Messages, each after a byte that says how long it is.
    let mut messages = Vec::new();
    let mut rest = data;
    while let Some((&length, after)) = rest.split_first() {
        let (message, after) = after.split_at(after.len().min(length.into()));
        messages.push(message);
        rest = after;
    }
    let (mut host, line) = Host::new(MOST).unwrap();
    send(&line, FIRST);
    assert!(matches!(host.hear(), Heard::There));
    for message in &messages {
        if host.can_ask() {
            host.ask(&Question::Speak {}).unwrap();
        }
        send(&line, message);
        match host.hear() {
            Heard::Answer(answer) => {
                let (mut again, line) = Host::new(MOST).unwrap();
                let mut guest = Guest::new(line);
                assert!(matches!(again.hear(), Heard::There));
                again.ask(&Question::Speak {}).unwrap();
                assert!(matches!(guest.hear(), Asked::Question(Question::Speak {})));
                // A popup is on those that were opened before, and there are none here.
                let has_popup = |said: &Said| matches!(said, Said::Popup { .. });
                for said in answer.said.iter().filter(|said| !has_popup(said)) {
                    assert!(guest.say(said, None).is_ok());
                }
                guest.done(answer.used);
                let Heard::Answer(same) = again.hear() else { panic!("it is refused") };
                let all: Vec<_> = answer.said.iter().filter(|said| !has_popup(said)).collect();
                assert_eq!((same.said.iter().collect(), same.used), (all, answer.used));
            }
            Heard::Nothing | Heard::Knock => {}
            Heard::There | Heard::End(_) => break,
        }
    }
    let (strange, line) = rustix::net::socketpair(
        AddressFamily::UNIX,
        SocketType::SEQPACKET,
        SocketFlags::CLOEXEC,
        None,
    )
    .unwrap();
    let mut guest = Guest::new(line);
    send(&strange, FIRST);
    for message in &messages {
        send(&strange, message);
        let Asked::Question(_) = guest.hear() else { break };
        guest.done(false);
    }
});
