//! The host's end of the line.

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};

use paranoid_ui_bytes::Nonsense;
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};

use crate::answer::{Said, Word};
use crate::line::{Came, First, Line, Message, Why, first_to, read_first};
use crate::memory::Memories;
use crate::open::Open;
use crate::process::Process;
use crate::question::Question;
use crate::{KNOWS, aside, limits};

/// All that a guest said to one question. It counts only now.
///
/// What it said of memories has been seen to: of those there is nothing here. Each `Said::Picture` is in one that `Host::read` reads, on the view or
/// a popup that is open, and each `Said::Popup` is on one of those.
#[derive(Debug, Default)]
pub struct Answer {
    pub said: Vec<Said>,
    /// It had a use for the key, press or wheel.
    pub used: bool,
}

/// What belongs to an answer that has not ended.
#[derive(Debug, Default)]
struct Begun {
    said: Vec<Said>,
    /// The memory of each `Said::Memory`, in the same order.
    handed: VecDeque<OwnedFd>,
    messages: usize,
    bytes: usize,
}

/// What is not taken out is closed where nobody waits for it.
impl Drop for Begun {
    fn drop(&mut self) {
        aside::close(std::mem::take(&mut self.handed).into());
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
    /// The line is over, whatever the reason. What it had begun to say does not count.
    End(Why),
}

/// The last question has no answer yet, or nobody is there to be asked.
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
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct Host {
    line: Line,
    is_there: bool,
    /// What the guest knows, once it is there.
    knows: u16,
    /// It has spoken first.
    has_spoken: bool,
    /// A question waits for its answer.
    has_asked: bool,
    /// It knocked, and no answer has ended since.
    was_knocked: bool,
    begun: Begun,
    memories: Memories,
    open: Open,
    process: Process,
    over: Option<Why>,
}

impl Host {
    /// A new line, and the end of it that the guest gets: as the standard input of the program that is started. All its pictures together may have
    /// `most` bytes: `limits::PICTURES`, or a guest may hand over more than that.
    ///
    /// # Errors
    /// When there is none to be had.
    pub fn new(most: u64) -> io::Result<(Self, OwnedFd)> {
        // The guest speaks first, and is answered in words that it knows.
        Self::make(most, false)
    }

    /// The same for a guest that comes from another line, by `move_to` there. It goes only where a host has spoken, and it knows of that.
    ///
    /// # Errors
    /// As `new`.
    pub fn for_moving(most: u64) -> io::Result<(Self, OwnedFd)> {
        Self::make(most, true)
    }

    fn make(most: u64, has_spoken: bool) -> io::Result<(Self, OwnedFd)> {
        let (ours, theirs) =
            socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, SocketFlags::CLOEXEC, None)?;
        // Before the other end is given away, or the first message would have no sender.
        rustix::net::sockopt::set_socket_passcred(&ours, true)?;
        let mut line = Line::new(ours);
        if has_spoken {
            line.send(first_to(KNOWS), None);
        }
        let host = Self {
            line,
            is_there: false,
            knows: 0,
            has_spoken,
            has_asked: false,
            was_knocked: false,
            begun: Begun::default(),
            memories: Memories::default(),
            open: Open::new(most),
            process: Process::default(),
            over: None,
        };
        Ok((host, theirs))
    }

    /// Whether the guest has said that it is there. One that never does knows nothing of lines, and has nothing to lose.
    #[must_use]
    pub const fn is_there(&self) -> bool {
        self.is_there
    }

    /// Whether the next question can be asked.
    #[must_use]
    pub const fn can_ask(&self) -> bool {
        self.is_there && !self.has_asked && self.over.is_none()
    }

    /// # Errors
    /// When `can_ask` says no, or the guest is older than this question. Nothing was asked then. `MoveTo` is asked by `move_to`.
    pub fn ask(&mut self, question: &Question) -> Result<(), Busy> {
        if question.handed() == 0 { self.ask_with(question, None) } else { Err(Busy) }
    }

    /// Whether the guest knows how to go to another line. One that is older does not.
    #[must_use]
    pub const fn can_move(&self) -> bool {
        Question::MoveTo {}.is_known_to(self.knows)
    }

    /// Whether the guest knows how to make a window of its own of the view. One that is older does not.
    #[must_use]
    pub const fn can_go_home(&self) -> bool {
        Question::since(44) <= self.knows
    }

    /// Asks the guest to go to the other end of this line: the one that `for_moving` gave another host, maybe of another program.
    ///
    /// # Errors
    /// As `ask`. The line is closed then.
    pub fn move_to(&mut self, line: OwnedFd) -> Result<(), Busy> {
        self.ask_with(&Question::MoveTo {}, Some(line))
    }

    fn ask_with(&mut self, question: &Question, handed: Option<OwnedFd>) -> Result<(), Busy> {
        if !self.can_ask() || !question.is_known_to(self.knows) {
            return Err(Busy);
        }
        self.open.hear(question);
        self.has_asked = true;
        self.line.send(question.to_bytes(), handed);
        Ok(())
    }

    /// Never waits. Look when the line can be read, until there is nothing, and also after `ask` and `flush`: if those could not do their work,
    /// this says so. After an end there is nothing but to drop this.
    pub fn hear(&mut self) -> Heard {
        if let Some(why) = self.over {
            return Heard::End(why);
        }
        loop {
            let message = match self.line.read() {
                Came::Nothing => return Heard::Nothing,
                Came::End => return self.end(Why::Closed),
                Came::TooLong => return self.end(Why::Nonsense),
                Came::Failed(why) => return self.end(Why::Failed(why)),
                Came::Message(message) => message,
            };
            match self.take(message) {
                Ok(None) => {}
                Ok(Some(heard)) => return heard,
                Err(Nonsense) => return self.end(Why::Nonsense),
            }
        }
    }

    fn end(&mut self, why: Why) -> Heard {
        self.over = Some(why);
        self.begun = Begun::default();
        Heard::End(why)
    }

    fn take(&mut self, message: Message) -> Result<Option<Heard>, Nonsense> {
        let Message { bytes, handed, sender } = message;
        self.process.wrote(sender);
        if !self.is_there {
            let count = handed.len();
            aside::close(handed);
            return match read_first(&bytes) {
                First::Ours(knows) if count == 0 => {
                    (self.is_there, self.knows) = (true, knows);
                    if !self.has_spoken {
                        self.line.send(first_to(knows), None);
                    }
                    Ok(Some(Heard::There))
                }
                First::Other(version) => Ok(Some(self.end(Why::OtherVersion(version)))),
                First::Ours(_) | First::Nonsense => Err(Nonsense),
            };
        }
        let word = Word::read(&bytes, handed.len());
        // From here on `Begun` sees to it that they are closed aside.
        self.begun.handed.extend(handed);
        match word? {
            Word::Knock if std::mem::replace(&mut self.was_knocked, true) => Err(Nonsense),
            // The answer that it is at is all that it can want.
            Word::Knock if self.has_asked => Ok(None),
            Word::Knock => Ok(Some(Heard::Knock)),
            Word::Said(_) | Word::Done { .. } if !self.has_asked => Err(Nonsense),
            Word::Said(said) => {
                self.count(bytes.len())?;
                if let Said::Me { number } = said {
                    self.process.answered(number);
                } else {
                    self.begun.said.push(said);
                }
                Ok(None)
            }
            Word::Done { used } => {
                (self.has_asked, self.was_knocked) = (false, false);
                let begun = std::mem::take(&mut self.begun);
                Ok(Some(Heard::Answer(Answer { said: self.settle(begun)?, used })))
            }
        }
    }

    /// Sees to the limits of one answer.
    fn count(&mut self, bytes: usize) -> Result<(), Nonsense> {
        self.begun.messages = self.begun.messages.saturating_add(1);
        self.begun.bytes = self.begun.bytes.saturating_add(bytes);
        let is_too_much = self.begun.messages >= limits::MESSAGES
            || self.begun.bytes > limits::ANSWER
            || self.begun.handed.len() > limits::HANDED;
        if is_too_much { Err(Nonsense) } else { Ok(()) }
    }

    /// Does what an answer says of memories and popups, and looks whether all that it names is there.
    fn settle(&mut self, mut begun: Begun) -> Result<Vec<Said>, Nonsense> {
        let mut said = Vec::new();
        self.open.begin();
        // What is left of them when this returns is closed with `begun`.
        for one in std::mem::take(&mut begun.said) {
            if !self.open.take(&one) {
                return Err(Nonsense);
            }
            if let Said::Memory { number, bytes } = one {
                let strange = begun.handed.pop_front().ok_or(Nonsense)?;
                self.memories.add(number, bytes, strange).map_err(|_bad| Nonsense)?;
            } else if let Said::Forget { number } = one {
                self.memories.forget(number);
            } else {
                said.push(one);
            }
        }
        Ok(said)
    }

    /// Fills `into` with what is in this memory now, from there on. The guest may be writing at the same time, if it is not honest: then it is a
    /// picture half old and half new, and nothing worse.
    ///
    /// # Errors
    /// When there is no such memory, or it is not that long.
    pub fn read(&self, memory: u32, at: u64, into: &mut [u8]) -> io::Result<()> {
        self.memories.read(memory, at, into)
    }

    /// The memory itself, for the X server, which maps it by itself.
    #[must_use]
    pub fn memory(&self, number: u32) -> Option<BorrowedFd<'_>> {
        self.memories.get(number)
    }

    /// Asks which process it is, so that `end_program` can be offered. Once, after the answer to `Hello`. `false` if that cannot be found
    /// out.
    ///
    /// # Errors
    /// As `ask`.
    pub fn ask_who(&mut self) -> Result<bool, Busy> {
        if !self.can_ask() {
            return Err(Busy);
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

    pub fn flush(&mut self) {
        self.line.flush();
    }

    /// To wait for.
    ///
    /// # Errors
    /// Never, as long as this exists.
    pub fn socket(&self) -> io::Result<BorrowedFd<'_>> {
        self.line.socket()
    }
}
