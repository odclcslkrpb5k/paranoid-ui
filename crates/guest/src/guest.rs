//! The guest's end of the line.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};

use paranoid_ui_bytes::Nonsense;
use rustix::net::SocketType;

use crate::answer::{Said, Word};
use crate::line::{Came, First, Line, first, read_first};
use crate::question::Question;
use crate::{aside, limits};

/// Takes the line that a host gave as standard input, or `None` if there is none. **First of all in `main`, before there is a
/// thread:** from then on no program that this one starts has the line, and standard input is empty.
///
/// It can be handed to another process of the same application, as long as no `Guest` was made of it.
///
/// # Errors
/// When the system has no descriptor left.
pub fn take_line() -> io::Result<Option<OwnedFd>> {
    let given = std::io::stdin();
    if rustix::net::sockopt::socket_type(&given) != Ok(SocketType::SEQPACKET) {
        return Ok(None);
    }
    let line = rustix::io::fcntl_dupfd_cloexec(&given, 3)?;
    rustix::stdio::dup2_stdin(File::open("/dev/null")?.as_fd())?;
    Ok(Some(line))
}

/// What a look at the line brings.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    /// Say what there is to say, and then `done`.
    Question(Question),
    /// The host is gone without a goodbye, unless the last question was `Close`. What is unsaved needs a window.
    End,
    /// The host is of this other version. The line is over.
    OtherVersion(u16),
}

/// The guest's end of the line.
#[derive(Debug)]
pub struct Guest {
    line: Line,
    has_heard_first: bool,
    /// It is to answer.
    is_asked: bool,
    has_knocked: bool,
    messages: usize,
    bytes: usize,
    handed: usize,
}

impl Guest {
    /// # Errors
    /// When nothing can be sent.
    pub fn new(line: OwnedFd) -> io::Result<Self> {
        let mut line = Line::new(line);
        line.send(first(), None)?;
        Ok(Self {
            line,
            has_heard_first: false,
            is_asked: false,
            has_knocked: false,
            messages: 0,
            bytes: 0,
            handed: 0,
        })
    }

    /// Never waits. Look again when the line can be read, and until there is nothing.
    ///
    /// # Errors
    /// When the host says what means nothing, or the line fails. It is over then.
    pub fn hear(&mut self) -> io::Result<Asked> {
        loop {
            let message = match self.line.read()? {
                Came::Nothing => return Ok(Asked::Nothing),
                Came::End => return Ok(Asked::End),
                Came::TooLong => return Err(nonsense(Nonsense)),
                Came::Message(message) => message,
            };
            let handed = message.handed.len();
            aside::close(message.handed);
            if !self.has_heard_first {
                match read_first(&message.bytes) {
                    First::Ours if handed == 0 => self.has_heard_first = true,
                    First::Other(version) => return Ok(Asked::OtherVersion(version)),
                    First::Ours | First::Nonsense => return Err(nonsense(Nonsense)),
                }
                continue;
            }
            let question = Question::read(&message.bytes, handed).map_err(nonsense)?;
            if std::mem::replace(&mut self.is_asked, true) {
                return Err(nonsense(Nonsense));
            }
            (self.messages, self.bytes, self.handed) = (0, 0, 0);
            return Ok(Asked::Question(question));
        }
    }

    /// Whether `say` may be called: a question waits for its answer.
    #[must_use]
    pub const fn is_asked(&self) -> bool {
        self.is_asked
    }

    /// Says something to the question. `false` if nobody asked, or there was no room for it in this answer: knock, and say it then.
    ///
    /// # Errors
    /// When the line fails.
    pub fn say(&mut self, said: &Said, handed: Option<OwnedFd>) -> io::Result<bool> {
        let bytes = said.to_bytes();
        let has = usize::from(handed.is_some());
        let all = (
            self.messages.saturating_add(1),
            self.bytes.saturating_add(bytes.len()),
            self.handed.saturating_add(has),
        );
        // A message and two bytes are for the end.
        let has_room = all.0 < limits::MESSAGES
            && all.1 <= limits::ANSWER.saturating_sub(2)
            && all.2 <= limits::HANDED
            && bytes.len() <= limits::MESSAGE;
        if !self.is_asked || !has_room || has != said.handed() {
            return Ok(false);
        }
        (self.messages, self.bytes, self.handed) = all;
        self.line.send(bytes, handed)?;
        Ok(true)
    }

    /// That was all. `used` says whether there was a use for the key, press or wheel; the host may do something with the others.
    ///
    /// # Errors
    /// When the line fails.
    pub fn done(&mut self, used: bool) -> io::Result<()> {
        if std::mem::replace(&mut self.is_asked, false) {
            self.has_knocked = false;
            self.line.send(Word::Done { used }.to_bytes(), None)?;
        }
        Ok(())
    }

    /// There is something to say: ask me. As often as one likes; the host hears it once.
    ///
    /// # Errors
    /// When the line fails.
    pub fn knock(&mut self) -> io::Result<()> {
        if !self.is_asked && !std::mem::replace(&mut self.has_knocked, true) {
            self.line.send(Word::Knock.to_bytes(), None)?;
        }
        Ok(())
    }

    /// Whether something still waits for room in the line. Call `flush` when it can be written to.
    #[must_use]
    pub fn has_unsent(&self) -> bool {
        self.line.has_unsent()
    }

    /// # Errors
    /// When the line fails.
    pub fn flush(&mut self) -> io::Result<()> {
        self.line.flush()
    }

    /// To wait for.
    ///
    /// # Errors
    /// Never, as long as this exists.
    pub fn socket(&self) -> io::Result<BorrowedFd<'_>> {
        self.line.socket()
    }
}

pub(crate) fn nonsense(why: Nonsense) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}
