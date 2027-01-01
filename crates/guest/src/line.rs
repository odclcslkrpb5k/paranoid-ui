//! A socket that keeps messages apart, and what the kernel does not do for us there.

use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};

use rustix::io::Errno;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recvmsg, sendmsg,
};
use rustix::process::Pid;

use crate::{VERSION, aside, limits};

/// The first message, both ways, of this version and all others: these letters, and then its number.
const LETTERS: [u8; 14] = *b"paranoid-guest";

/// What a first message says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    Ours,
    Other(u16),
    Nonsense,
}

pub(crate) fn first() -> Vec<u8> {
    [&LETTERS[..], &VERSION.to_le_bytes()].concat()
}

pub(crate) fn read_first(bytes: &[u8]) -> First {
    match bytes.strip_prefix(&LETTERS).map(<[u8; 2]>::try_from) {
        Some(Ok(version)) if u16::from_le_bytes(version) == VERSION => First::Ours,
        Some(Ok(version)) => First::Other(u16::from_le_bytes(version)),
        Some(Err(_)) | None => First::Nonsense,
    }
}

/// What a look at the line brings.
#[derive(Debug)]
pub(crate) enum Came {
    Nothing,
    Message(Message),
    /// Nothing will come any more.
    End,
    /// Something was cut off, as it was longer than anything that is said.
    TooLong,
}

#[derive(Debug)]
pub(crate) struct Message {
    pub(crate) bytes: Vec<u8>,
    /// Hand these to `aside::close` if they are not wanted.
    pub(crate) handed: Vec<OwnedFd>,
    /// Who sent it, by the kernel's word, if this end was told to ask for that.
    pub(crate) sender: Option<Pid>,
}

/// One end. Neither reading nor writing ever waits.
#[derive(Debug)]
pub(crate) struct Line {
    /// `None` only while it is dropped.
    socket: Option<OwnedFd>,
    /// What there was no room for yet.
    unsent: VecDeque<(Vec<u8>, Option<OwnedFd>)>,
    /// For the longest message there is: of a longer one the kernel throws the rest away, and says so.
    room: Vec<u8>,
}

/// With the line goes what lies in it unread, and that may be anything: a lingering socket, say.
impl Drop for Line {
    fn drop(&mut self) {
        aside::close(self.socket.take().into_iter().collect());
    }
}

impl Line {
    pub(crate) fn new(socket: OwnedFd) -> Self {
        Self { socket: Some(socket), unsent: VecDeque::new(), room: vec![0; limits::MESSAGE] }
    }

    pub(crate) fn socket(&self) -> io::Result<BorrowedFd<'_>> {
        self.socket.as_ref().map(OwnedFd::as_fd).ok_or_else(|| io::ErrorKind::NotConnected.into())
    }

    /// Sends it, or keeps it until there is room. To an end that is gone it goes nowhere: what that one said last is still to
    /// be read, and then `read` says so.
    pub(crate) fn send(&mut self, bytes: Vec<u8>, handed: Option<OwnedFd>) -> io::Result<()> {
        self.unsent.push_back((bytes, handed));
        self.flush()
    }

    pub(crate) fn has_unsent(&self) -> bool {
        !self.unsent.is_empty()
    }

    pub(crate) fn flush(&mut self) -> io::Result<()> {
        while let Some((bytes, handed)) = self.unsent.front() {
            let handed: Vec<_> = handed.iter().map(OwnedFd::as_fd).collect();
            let mut space = [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(1))];
            let mut control = SendAncillaryBuffer::new(&mut space);
            if !handed.is_empty() && !control.push(SendAncillaryMessage::ScmRights(&handed)) {
                return Err(io::ErrorKind::InvalidInput.into());
            }
            let flags = SendFlags::DONTWAIT | SendFlags::NOSIGNAL;
            match sendmsg(self.socket()?, &[IoSlice::new(bytes)], &mut control, flags) {
                Ok(_) => {
                    self.unsent.pop_front();
                }
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => break,
                Err(Errno::PIPE | Errno::CONNRESET | Errno::NOTCONN) => self.unsent.clear(),
                Err(why) => return Err(why.into()),
            }
        }
        Ok(())
    }

    pub(crate) fn read(&mut self) -> io::Result<Came> {
        // For as many as one message can have: of those that there is no room for the kernel would close the rest here and now.
        let mut space =
            [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(253), ScmCredentials(1))];
        loop {
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let socket = self.socket.as_ref().ok_or(io::ErrorKind::NotConnected)?;
            let flags = RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC;
            let room = &mut [IoSliceMut::new(&mut self.room)];
            let got = match recvmsg(socket, room, &mut control, flags) {
                Ok(got) => got,
                // The other end closed with something of ours unread. The next look brings what it said last.
                Err(Errno::INTR | Errno::CONNRESET) => continue,
                Err(Errno::AGAIN) => return Ok(Came::Nothing),
                Err(why) => return Err(why.into()),
            };
            let (mut handed, mut sender) = (Vec::new(), None);
            for part in control.drain() {
                match part {
                    RecvAncillaryMessage::ScmRights(all) => handed.extend(all),
                    RecvAncillaryMessage::ScmCredentials(other) => sender = Some(other.pid),
                    _ => {}
                }
            }
            if got.flags.intersects(ReturnFlags::TRUNC | ReturnFlags::CTRUNC) {
                aside::close(handed);
                return Ok(Came::TooLong);
            }
            // An empty message reads the same as the end, so nobody sends one.
            if got.bytes == 0 {
                aside::close(handed);
                return Ok(Came::End);
            }
            let bytes = self.room.get(..got.bytes).unwrap_or_default().to_vec();
            return Ok(Came::Message(Message { bytes, handed, sender }));
        }
    }
}
