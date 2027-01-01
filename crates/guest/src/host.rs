//! The host's end of the line.

use std::fmt;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};

use paranoid_ui_bytes::Nonsense;
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};

use crate::answer::{Said, Word};
use crate::guest::nonsense;
use crate::line::{Came, First, Line, Message, first, read_first};
use crate::process::Process;
use crate::question::Question;
use crate::{aside, limits};

/// All that a guest said to one question. It counts only now.
#[derive(Debug, Default)]
pub struct Answer {
    pub said: Vec<Said>,
    /// The memories of each `Said::Memory`, in the same order. They are a stranger's: `memory::Shown::new` looks at them.
    pub handed: Vec<OwnedFd>,
    /// It had a use for the key, press or wheel.
    pub used: bool,
}

/// What is not taken out is closed where nobody waits for it.
impl Drop for Answer {
    fn drop(&mut self) {
        aside::close(std::mem::take(&mut self.handed));
    }
}

/// What a look at the line brings.
#[derive(Debug)]
pub enum Heard {
    Nothing,
    /// The guest is there, and speaks this version.
    There,
    Answer(Answer),
    /// It has something to say: ask it `Question::Speak`, though not more often than the screen changes.
    Knock,
    /// The line is over. What it had begun to say does not count.
    End,
    /// The guest is of this other version. The line is over.
    OtherVersion(u16),
}

/// The last question has no answer yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Busy;

impl fmt::Display for Busy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the last question has no answer yet")
    }
}

impl std::error::Error for Busy {}

/// The host's end of the line.
#[derive(Debug)]
pub struct Host {
    line: Line,
    is_there: bool,
    /// A question waits for its answer.
    has_asked: bool,
    /// It knocked, and no answer has ended since.
    was_knocked: bool,
    answer: Answer,
    messages: usize,
    bytes: usize,
    process: Process,
}

impl Host {
    /// A new line, and the end of it that the guest gets: as the standard input of the program that is started.
    ///
    /// # Errors
    /// When there is none to be had.
    pub fn new() -> io::Result<(Self, OwnedFd)> {
        let (ours, theirs) =
            socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, SocketFlags::CLOEXEC, None)?;
        // Before the other end is given away, or the first message would have no sender.
        rustix::net::sockopt::set_socket_passcred(&ours, true)?;
        let mut line = Line::new(ours);
        line.send(first(), None)?;
        let host = Self {
            line,
            is_there: false,
            has_asked: false,
            was_knocked: false,
            answer: Answer::default(),
            messages: 0,
            bytes: 0,
            process: Process::default(),
        };
        Ok((host, theirs))
    }

    /// Whether the next question can be asked.
    #[must_use]
    pub const fn can_ask(&self) -> bool {
        self.is_there && !self.has_asked
    }

    /// # Errors
    /// `Busy` within, when the last question has no answer yet or the guest has not said that it is there. Or the line fails.
    pub fn ask(&mut self, question: &Question) -> io::Result<()> {
        if !self.can_ask() {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, Busy));
        }
        self.has_asked = true;
        (self.messages, self.bytes) = (0, 0);
        self.line.send(question.to_bytes(), None)
    }

    /// Never waits. Look again when the line can be read, and until there is nothing.
    ///
    /// # Errors
    /// When the guest says what means nothing, or the line fails. Drop this then.
    pub fn hear(&mut self) -> io::Result<Heard> {
        loop {
            let message = match self.line.read()? {
                Came::Nothing => return Ok(Heard::Nothing),
                Came::End => return Ok(Heard::End),
                Came::TooLong => return Err(nonsense(Nonsense)),
                Came::Message(message) => message,
            };
            let Message { bytes, handed, sender } = message;
            self.process.wrote(sender);
            if !self.is_there {
                let count = handed.len();
                aside::close(handed);
                return match read_first(&bytes) {
                    First::Ours if count == 0 => {
                        self.is_there = true;
                        Ok(Heard::There)
                    }
                    First::Other(version) => Ok(Heard::OtherVersion(version)),
                    First::Ours | First::Nonsense => Err(nonsense(Nonsense)),
                };
            }
            let word = Word::read(&bytes, handed.len());
            // From here on `Answer` sees to it that they are closed aside.
            self.answer.handed.extend(handed);
            match word.map_err(nonsense)? {
                Word::Knock if std::mem::replace(&mut self.was_knocked, true) => {
                    return Err(nonsense(Nonsense));
                }
                // The answer that it is at is all that it can want.
                Word::Knock if self.has_asked => {}
                Word::Knock => return Ok(Heard::Knock),
                Word::Said(_) | Word::Done { .. } if !self.has_asked => {
                    return Err(nonsense(Nonsense));
                }
                Word::Said(Said::Me { number }) => {
                    self.count(bytes.len())?;
                    self.process.answered(number);
                }
                Word::Said(said) => {
                    self.count(bytes.len())?;
                    self.answer.said.push(said);
                }
                Word::Done { used } => {
                    (self.has_asked, self.was_knocked) = (false, false);
                    let mut answer = std::mem::take(&mut self.answer);
                    answer.used = used;
                    return Ok(Heard::Answer(answer));
                }
            }
        }
    }

    /// Sees to the limits of one answer.
    fn count(&mut self, bytes: usize) -> io::Result<()> {
        self.messages = self.messages.saturating_add(1);
        self.bytes = self.bytes.saturating_add(bytes);
        let is_too_much = self.messages >= limits::MESSAGES
            || self.bytes > limits::ANSWER
            || self.answer.handed.len() > limits::HANDED;
        if is_too_much { Err(nonsense(Nonsense)) } else { Ok(()) }
    }

    /// Asks which process it is, so that `end_program` can be offered. Once, after the answer to `Hello`. `false` if that cannot be found
    /// out.
    ///
    /// # Errors
    /// As `ask`.
    pub fn ask_who(&mut self) -> io::Result<bool> {
        if !self.can_ask() {
            return Err(io::Error::new(io::ErrorKind::ResourceBusy, Busy));
        }
        match self.process.question() {
            Some(question) => self.ask(&question).map(|()| true),
            None => Ok(false),
        }
    }

    /// Whether `end_program` ends the right one.
    #[must_use]
    pub const fn knows_program(&self) -> bool {
        self.process.is_known()
    }

    /// Ends the guest's program at once, with all its windows and whatever is unsaved there. **Only when the user says so.** `false` if
    /// it is not known which it is, or it has ended already.
    #[must_use]
    pub fn end_program(&self) -> bool {
        self.process.end()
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
