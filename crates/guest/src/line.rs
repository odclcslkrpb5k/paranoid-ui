//! A socket that keeps messages apart, and what the kernel does not do for us there.

use std::collections::VecDeque;
use std::io::{self, IoSlice, IoSliceMut};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, BorrowedFd, OwnedFd};

use rustix::io::Errno;
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, SendAncillaryBuffer,
    SendAncillaryMessage, SendFlags, recv, recvmsg, sendmsg,
};
use rustix::process::Pid;

use crate::aside::{self, Strange};
use crate::{KNOWS, VERSION, limits};

/// The first message, both ways, of this version and all others: these letters, its number, and what that side knows (`KNOWS`), which the first programs did not say.
const LETTERS: [u8; 14] = *b"paranoid-guest";

/// Why a line is over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// The other end was closed.
    Closed,
    /// The other side said what means nothing, or not now.
    Nonsense,
    /// It speaks this other version.
    OtherVersion(u16),
    /// The system would not go on.
    Failed(io::ErrorKind),
}

/// What a first message says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum First {
    /// With what that side knows.
    Ours(u16),
    Other(u16),
    Nonsense,
}

/// The first words to a side that knows so much. One that knows nothing of additions takes only the words of then.
pub(crate) fn first_to(knows: u16) -> Vec<u8> {
    let (version, own) = (VERSION.to_le_bytes(), KNOWS.to_le_bytes());
    let own = if knows == 0 { &[][..] } else { &own[..] };
    [&LETTERS[..], &version, own].concat()
}

pub(crate) fn read_first(bytes: &[u8]) -> First {
    let Some((version, rest)) = bytes.strip_prefix(&LETTERS).and_then(<[u8]>::split_first_chunk)
    else {
        return First::Nonsense;
    };
    let version = u16::from_le_bytes(*version);
    // What a later one may say after that is for those that know it.
    match rest.first_chunk() {
        _ if version != VERSION => First::Other(version),
        Some(knows) => First::Ours(u16::from_le_bytes(*knows)),
        None if rest.is_empty() => First::Ours(0),
        None => First::Nonsense,
    }
}

/// The first words of the other side, if they are there. They stay there to be read.
pub(crate) fn peek_first(line: &OwnedFd) -> Option<First> {
    let mut first = [0; 32];
    let (length, _) = recv(line, &mut first, RecvFlags::PEEK | RecvFlags::DONTWAIT).ok()?;
    first.get(..length).filter(|first| !first.is_empty()).map(read_first)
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
    Failed(io::ErrorKind),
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
    /// With it goes what lies in it unread, and that may be anything: a lingering socket, say.
    socket: Strange,
    /// What there was no room for yet.
    unsent: VecDeque<(Vec<u8>, Option<OwnedFd>)>,
    /// For the longest message there is: of a longer one the kernel throws the rest away, and says so.
    room: Vec<u8>,
    /// Nothing can be sent or read any more.
    failed: Option<io::ErrorKind>,
}

impl Line {
    pub(crate) fn new(socket: OwnedFd) -> Self {
        let room = vec![0; limits::MESSAGE];
        Self { socket: Strange::new(socket), unsent: VecDeque::new(), room, failed: None }
    }

    pub(crate) fn socket(&self) -> io::Result<BorrowedFd<'_>> {
        self.socket.get()
    }

    /// Sends it, or keeps it until there is room. To an end that is gone it goes nowhere: what that one said last is still to
    /// be read, and then `read` says so. It says too if the line has failed.
    pub(crate) fn send(&mut self, bytes: Vec<u8>, handed: Option<OwnedFd>) {
        self.unsent.push_back((bytes, handed));
        self.flush();
    }

    pub(crate) fn has_unsent(&self) -> bool {
        !self.unsent.is_empty()
    }

    pub(crate) fn flush(&mut self) {
        if let Err(why) = self.try_flush() {
            self.failed = Some(why.kind());
            self.unsent.clear();
        }
    }

    fn try_flush(&mut self) -> io::Result<()> {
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

    pub(crate) fn read(&mut self) -> Came {
        match (self.try_read(), self.failed) {
            (Ok(Came::Nothing), Some(why)) => Came::Failed(why),
            (Ok(came), _) => came,
            (Err(why), _) => Came::Failed(why.kind()),
        }
    }

    fn try_read(&mut self) -> io::Result<Came> {
        // For as many as one message can have: of those that there is no room for the kernel would close the rest here and now.
        let mut space =
            [MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(253), ScmCredentials(1))];
        loop {
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let socket = self.socket.get()?;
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
