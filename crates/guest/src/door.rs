//! How a view goes to a window of another program: it asks at the door of the one that has it. The door is open for one drag, and for one view.
//!
//! Whoever has the view makes a [`Ticket`] when something is dropped, and it goes with what is dropped. Whoever takes it makes a new line, and hands the
//! guest's end of it in. The guest then gets that by its old line, `Host::move_to`.
//!
//! The door has a name of the kernel's and not a file's, so nothing stays behind. All programs of this computer can see such names. So what opens the door
//! is another number, and only programs of the same user are heard.

use std::fmt;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};

use rustix::io::Errno;
use rustix::net::sockopt::socket_peercred;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags,
    SendAncillaryBuffer, SendAncillaryMessage, SendFlags, SocketAddrUnix, SocketFlags, SocketType,
    accept_with, bind, connect, listen, recvmsg, sendmsg, socket_with,
};
use rustix::rand::{GetRandomFlags, getrandom};

use crate::aside;

/// Bytes of each of the two numbers.
const NUMBER: usize = 16;
/// Programs that have come to a door and have not said anything yet. With more the first has to go.
const WAITING: usize = 4;

/// The right to take one view over, once. Whoever has it can read the document and change it: it goes to nobody but the one it is dropped on.
#[derive(Clone, PartialEq, Eq)]
pub struct Ticket {
    name: [u8; NUMBER],
    secret: [u8; NUMBER],
}

/// Not the numbers.
impl fmt::Debug for Ticket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ticket(..)")
    }
}

fn random() -> io::Result<[u8; NUMBER]> {
    let mut bytes = [0; NUMBER];
    if getrandom(&mut bytes, GetRandomFlags::empty())? == bytes.len() {
        Ok(bytes)
    } else {
        Err(io::ErrorKind::UnexpectedEof.into())
    }
}

fn address(name: &[u8; NUMBER]) -> io::Result<SocketAddrUnix> {
    Ok(SocketAddrUnix::new_abstract_name(&[b"paranoid-ui view ", &name[..]].concat())?)
}

fn socket() -> io::Result<OwnedFd> {
    let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
    Ok(socket_with(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None)?)
}

/// The user that runs the program at the other end. On the side that connects it is the one that opened the door.
fn is_same_user(other: &OwnedFd) -> bool {
    socket_peercred(other).is_ok_and(|other| other.uid == rustix::process::geteuid())
}

impl Ticket {
    /// As 64 letters and digits, to go with what is dragged.
    #[must_use]
    pub fn to_text(&self) -> String {
        let digit = |four: u8| char::from_digit(four.into(), 16).unwrap_or_default();
        let bytes = self.name.iter().chain(&self.secret);
        bytes.flat_map(|byte| [digit(byte >> 4), digit(byte & 15)]).collect()
    }

    /// `None` for anything else.
    #[must_use]
    pub fn from_text(text: &str) -> Option<Self> {
        let digits: Option<Vec<u8>> = text
            .chars()
            .take(NUMBER.saturating_mul(4).saturating_add(1))
            .map(|digit| u8::try_from(digit.to_digit(16)?).ok())
            .collect();
        let digits = digits.filter(|digits| digits.len() == NUMBER.saturating_mul(4))?;
        let (pairs, _none) = digits.as_chunks::<2>();
        let bytes: Vec<u8> = pairs.iter().map(|[high, low]| high << 4 | low).collect();
        let (name, secret) = bytes.split_at_checked(NUMBER)?;
        Some(Self { name: name.try_into().ok()?, secret: secret.try_into().ok()? })
    }

    /// Hands a line in, for the view to go to. Never waits. That it was taken is not known from this: the guest speaks on the line, or the line ends.
    ///
    /// # Errors
    /// When there is no such door, or it is another user's.
    pub fn hand_in(&self, line: &OwnedFd) -> io::Result<()> {
        let socket = socket()?;
        connect(&socket, &address(&self.name)?)?;
        if !is_same_user(&socket) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let handed = [line.as_fd()];
        let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
        let mut control = SendAncillaryBuffer::new(&mut space);
        if !control.push(SendAncillaryMessage::ScmRights(&handed)) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let flags = SendFlags::DONTWAIT | SendFlags::NOSIGNAL;
        sendmsg(&socket, &[IoSlice::new(&self.secret)], &mut control, flags)?;
        Ok(())
    }
}

/// Where one view can be asked for. It closes when this is dropped.
#[derive(Debug)]
pub struct Door {
    socket: OwnedFd,
    ticket: Ticket,
    callers: Vec<OwnedFd>,
}

impl Door {
    /// # Errors
    /// When the system has no descriptor or no random number left.
    pub fn open() -> io::Result<Self> {
        let ticket = Ticket { name: random()?, secret: random()? };
        let socket = socket()?;
        bind(&socket, &address(&ticket.name)?)?;
        // Other users can come too, and are sent away: they must not fill it.
        listen(&socket, 64)?;
        Ok(Self { socket, ticket, callers: Vec::new() })
    }

    #[must_use]
    pub const fn ticket(&self) -> &Ticket {
        &self.ticket
    }

    /// To wait for: one of them can be read when somebody comes or says something.
    pub fn sockets(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        std::iter::once(&self.socket).chain(&self.callers).map(OwnedFd::as_fd)
    }

    /// The line that was handed in with the right number. Never waits. The view is given away with it, so close the door.
    pub fn came(&mut self) -> Option<OwnedFd> {
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        for _ in 0..WAITING {
            let Ok(caller) = accept_with(&self.socket, flags) else { break };
            if is_same_user(&caller) {
                if self.callers.len() >= WAITING {
                    self.callers.remove(0);
                }
                self.callers.push(caller);
            }
        }
        let mut line = None;
        let secret = self.ticket.secret;
        self.callers.retain(|caller| match said(caller) {
            Err(Errno::AGAIN | Errno::INTR) => true,
            Err(_) => false,
            Ok((said, mut handed)) => {
                if said == secret && handed.len() == 1 && line.is_none() {
                    line = handed.pop();
                }
                aside::close(handed);
                false
            }
        });
        line
    }
}

/// What somebody at the door says, and hands in.
fn said(caller: &OwnedFd) -> Result<(Vec<u8>, Vec<OwnedFd>), Errno> {
    let mut bytes = [0; NUMBER];
    let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(253))];
    let mut control = RecvAncillaryBuffer::new(&mut space);
    let flags = RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC;
    let got = recvmsg(caller, &mut [IoSliceMut::new(&mut bytes)], &mut control, flags)?;
    let mut handed = Vec::new();
    for part in control.drain() {
        if let RecvAncillaryMessage::ScmRights(all) = part {
            handed.extend(all);
        }
    }
    let is_cut = got.flags.intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC);
    let bytes = bytes.get(..got.bytes).filter(|_| !is_cut).unwrap_or_default();
    Ok((bytes.to_vec(), handed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> (OwnedFd, OwnedFd) {
        let flags = SocketFlags::CLOEXEC;
        rustix::net::socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, flags, None).unwrap()
    }

    #[test]
    fn only_the_right_number_opens_the_door() {
        let mut door = Door::open().unwrap();
        let ticket = door.ticket().clone();
        assert!(door.came().is_none());
        // Whoever has seen the name has not seen the number.
        let wrong = Ticket { secret: [0; NUMBER], ..ticket.clone() };
        wrong.hand_in(&line().1).unwrap();
        assert!(door.came().is_none());
        // Many that say nothing keep nobody out.
        let silent: Vec<_> = (0..6)
            .map(|_| {
                let silent = socket().unwrap();
                let came = connect(&silent, &address(&ticket.name).unwrap());
                assert!(door.came().is_none());
                came.map(|()| silent)
            })
            .collect();
        assert!(silent.iter().all(Result::is_ok) && door.sockets().count() == 1 + WAITING);
        let (ours, theirs) = line();
        ticket.hand_in(&theirs).unwrap();
        drop(theirs);
        let came = door.came().unwrap();
        rustix::net::send(&came, b"here", SendFlags::empty()).unwrap();
        let mut bytes = [0; 9];
        assert_eq!(rustix::net::recv(&ours, &mut bytes, RecvFlags::empty()).unwrap().0, 4);
        drop(door);
        assert!(ticket.hand_in(&line().1).is_err(), "it is closed");
    }

    #[test]
    fn a_ticket_is_read_as_it_was_written_or_not_at_all() {
        let ticket = Ticket { name: [0x0f; NUMBER], secret: [0xa1; NUMBER] };
        let text = ticket.to_text();
        assert_eq!((text.len(), Ticket::from_text(&text)), (64, Some(ticket.clone())));
        for wrong in
            ["", text.trim_start_matches('0'), &format!("{text}0"), &text.replace('f', "g")]
        {
            assert_eq!(Ticket::from_text(wrong), None, "{wrong}");
        }
        assert_eq!(format!("{ticket:?}"), "Ticket(..)");
    }
}
