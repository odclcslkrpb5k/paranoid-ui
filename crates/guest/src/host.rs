//! The host's end of the line.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};

use paranoid_ui_bytes::Nonsense;
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};

use crate::answer::{Said, Word};
use crate::line::{Came, First, Line, Message, Why, first, read_first};
use crate::memory::Memories;
use crate::process::Process;
use crate::question::Question;
use crate::{aside, limits};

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
pub struct Host {
    line: Line,
    is_there: bool,
    /// A question waits for its answer.
    has_asked: bool,
    /// It knocked, and no answer has ended since.
    was_knocked: bool,
    begun: Begun,
    memories: Memories,
    /// The popups that are open, each with what it is on.
    popups: BTreeMap<u32, u32>,
    last_popup: u32,
    process: Process,
    over: Option<Why>,
}

impl Host {
    /// A new line, and the end of it that the guest gets: as the standard input of the program that is started. All its pictures together may have
    /// `most` bytes.
    ///
    /// # Errors
    /// When there is none to be had.
    pub fn new(most: u64) -> io::Result<(Self, OwnedFd)> {
        let (ours, theirs) =
            socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, SocketFlags::CLOEXEC, None)?;
        // Before the other end is given away, or the first message would have no sender.
        rustix::net::sockopt::set_socket_passcred(&ours, true)?;
        let mut line = Line::new(ours);
        line.send(first(), None);
        let host = Self {
            line,
            is_there: false,
            has_asked: false,
            was_knocked: false,
            begun: Begun::default(),
            memories: Memories::new(most),
            popups: BTreeMap::new(),
            last_popup: 0,
            process: Process::default(),
            over: None,
        };
        Ok((host, theirs))
    }

    /// Whether the next question can be asked.
    #[must_use]
    pub const fn can_ask(&self) -> bool {
        self.is_there && !self.has_asked && self.over.is_none()
    }

    /// # Errors
    /// When `can_ask` says no. Nothing was asked then.
    pub fn ask(&mut self, question: &Question) -> Result<(), Busy> {
        if !self.can_ask() {
            return Err(Busy);
        }
        if let Question::PopupGone { number } = question {
            self.close_popup(*number);
        }
        self.has_asked = true;
        self.line.send(question.to_bytes(), None);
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
                First::Ours if count == 0 => {
                    self.is_there = true;
                    Ok(Some(Heard::There))
                }
                First::Other(version) => Ok(Some(self.end(Why::OtherVersion(version)))),
                First::Ours | First::Nonsense => Err(Nonsense),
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
        // What is left of them when this returns is closed with `begun`.
        for one in std::mem::take(&mut begun.said) {
            let is_good = match &one {
                Said::Memory { number, bytes } => {
                    let strange = begun.handed.pop_front().ok_or(Nonsense)?;
                    if self.memories.add(*number, *bytes, strange).is_err() {
                        return Err(Nonsense);
                    }
                    continue;
                }
                Said::Forget { number } => {
                    let has_picture = said.iter().any(|one| matches!(one, Said::Picture { .. }));
                    if has_picture || !self.memories.forget(*number) {
                        return Err(Nonsense);
                    }
                    continue;
                }
                Said::Picture { on, memory, width, height, .. } => {
                    self.is_open(*on)
                        && self.memories.holds(*memory, width.pixels(), height.pixels())
                }
                Said::Popup { number, on, .. } => {
                    let is_good = *number > self.last_popup
                        && self.is_open(*on)
                        && self.popups.len() < limits::POPUPS;
                    self.last_popup = *number;
                    self.popups.insert(*number, *on);
                    is_good
                }
                Said::ClosePopup { number } => {
                    self.close_popup(*number);
                    true
                }
                Said::Here {}
                | Said::Elsewhere {}
                | Said::Refused { .. }
                | Said::Title { .. }
                | Said::Status { .. }
                | Said::Progress { .. }
                | Said::Unsaved { .. }
                | Said::File { .. }
                | Said::Pointer { .. }
                | Said::Least { .. }
                | Said::Around { .. }
                | Said::CloseMe {}
                | Said::BringForward { .. }
                | Said::OpenOther { .. }
                | Said::WantToken { .. }
                | Said::Ready { .. }
                | Said::Stays { .. }
                | Said::Asking { .. }
                | Said::Others { .. }
                | Said::Me { .. } => true,
            };
            if !is_good {
                return Err(Nonsense);
            }
            said.push(one);
        }
        Ok(said)
    }

    /// Whether this is the view, or a popup that is open.
    fn is_open(&self, on: u32) -> bool {
        on == 0 || self.popups.contains_key(&on)
    }

    /// Closes it, and all that are on it. Each has a higher number than what it is on, so one pass finds them all.
    fn close_popup(&mut self, number: u32) {
        let mut gone = vec![number];
        self.popups.retain(|&popup, on| {
            let stays = popup != number && !gone.contains(on);
            if !stays {
                gone.push(popup);
            }
            stays
        });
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
