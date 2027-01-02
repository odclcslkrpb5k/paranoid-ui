//! The guest's end of the line.

use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::path::{Path, PathBuf};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::net::SocketType;

use crate::answer::{Said, Word};
use crate::aside::Strange;
use crate::line::{Came, First, Line, Why, first_to, peek_first, read_first};
use crate::open::Open;
use crate::question::Question;
use crate::{KNOWS, aside, limits};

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
    name_it();
    Ok(Some(line))
}

/// Takes the program's own name for lists of processes. An installed one is started by the number of a descriptor, and would be called by that.
fn name_it() {
    let own = std::env::args_os().next().map(PathBuf::from);
    if let Some(name) = own.as_deref().and_then(Path::file_name) {
        // Without it nothing is wrong but the name.
        drop(std::fs::write("/proc/self/comm", name.as_encoded_bytes()));
    }
}

/// Whether a host that we understand is at the other end of this. Its first message is there from the beginning, and stays there to be read. Without it a
/// view would go where nobody shows it. It says that somebody is there, and not who: anybody can say those words (Mainsheet).
fn has_host(line: &OwnedFd) -> bool {
    if rustix::net::sockopt::socket_type(line) != Ok(SocketType::SEQPACKET) {
        return false;
    }
    let is_ours = matches!(peek_first(line), Some(First::Ours(_)));
    let mut wait = [PollFd::new(line, PollFlags::empty())];
    is_ours && poll(&mut wait, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })) == Ok(0)
}

/// What a look at the line brings.
#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    /// Say what there is to say, and then `done`.
    Question(Question),
    /// The line is over, whatever the reason. **Unless the last question was `Close`, what is unsaved needs a window now.** This is the only place
    /// that says so: nothing else here fails.
    End(Why),
}

/// The guest's end of the line.
#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct Guest {
    line: Line,
    has_heard_first: bool,
    /// What the host knows, once it has spoken.
    knows: u16,
    /// It is to answer.
    is_asked: bool,
    /// It has knocked, and no answer has ended since.
    has_knocked: bool,
    /// It wanted to while it was answering. The host hears of it behind the answer.
    is_to_knock: bool,
    messages: usize,
    bytes: usize,
    handed: usize,
    open: Open,
    over: Option<Why>,
    /// What came with the last `MoveTo`.
    other: Option<Strange>,
}

/// Why something was not said.
#[derive(Debug)]
pub enum NotSaid {
    /// Nobody asked, or there was no room for it in this answer. Knock, and say it then. This is what was to go with it.
    NotNow(Option<OwnedFd>),
    /// The host would end the view for it: a picture on a popup that has closed meanwhile, say, or something that a host of its age doesn't know. Leave it.
    NoSense,
}

impl Guest {
    #[must_use]
    pub fn new(line: OwnedFd) -> Self {
        // The first hosts spoke before there was a guest, and take only words of their time. One that is silent knows more.
        let knows = if peek_first(&line) == Some(First::Ours(0)) { 0 } else { KNOWS };
        let mut line = Line::new(line);
        line.send(first_to(knows), None);
        Self {
            line,
            has_heard_first: false,
            knows: 0,
            is_asked: false,
            has_knocked: false,
            is_to_knock: false,
            messages: 0,
            bytes: 0,
            handed: 0,
            open: Open::new(limits::PICTURES),
            over: None,
            other: None,
        }
    }

    /// Never waits. Look when the line can be read, until there is nothing, and also after `say`, `done`, `knock` and `flush`: if those could not
    /// do their work, this says so.
    pub fn hear(&mut self) -> Asked {
        if let Some(why) = self.over {
            return Asked::End(why);
        }
        loop {
            let message = match self.line.read() {
                Came::Nothing => return Asked::Nothing,
                Came::End => return self.end(Why::Closed),
                Came::TooLong => return self.end(Why::Nonsense),
                Came::Failed(why) => return self.end(Why::Failed(why)),
                Came::Message(message) => message,
            };
            let handed = message.handed.len();
            // None of them is waited for, not even to close it.
            let mut all = message.handed.into_iter().map(Strange::new).collect::<Vec<_>>();
            if !self.has_heard_first {
                match read_first(&message.bytes) {
                    First::Ours(knows) if handed == 0 => {
                        (self.has_heard_first, self.knows) = (true, knows);
                    }
                    First::Other(version) => return self.end(Why::OtherVersion(version)),
                    First::Ours(_) | First::Nonsense => return self.end(Why::Nonsense),
                }
                continue;
            }
            let Ok(question) = Question::read(&message.bytes, handed) else {
                return self.end(Why::Nonsense);
            };
            if std::mem::replace(&mut self.is_asked, true) {
                return self.end(Why::Nonsense);
            }
            self.other = all.pop();
            (self.messages, self.bytes, self.handed) = (0, 0, 0);
            self.open.begin();
            self.open.hear(&question);
            return Asked::Question(question);
        }
    }

    const fn end(&mut self, why: Why) -> Asked {
        (self.over, self.is_asked) = (Some(why), false);
        Asked::End(why)
    }

    /// The line that came with `MoveTo`, once, if there is a host of this version at its other end: make another `Guest` of it, and say `Moved` here. Otherwise say `NotMoved`.
    pub fn take_other_line(&mut self) -> Option<OwnedFd> {
        let line = self.other.take()?.into_inner()?;
        if has_host(&line) {
            return Some(line);
        }
        aside::close(vec![line]);
        None
    }

    /// Whether `say` may be called: a question waits for its answer.
    #[must_use]
    pub const fn is_asked(&self) -> bool {
        self.is_asked
    }

    /// Says something to the question.
    ///
    /// # Errors
    /// See [`NotSaid`]. The view goes on in any case.
    pub fn say(&mut self, said: &Said, handed: Option<OwnedFd>) -> Result<(), NotSaid> {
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
            && all.2 <= limits::HANDED;
        if !self.is_asked || !has_room {
            return Err(NotSaid::NotNow(handed));
        }
        // What an old host doesn't know would end the view.
        if !said.is_known_to(self.knows)
            || has != said.handed()
            || bytes.len() > limits::MESSAGE
            || !self.open.take(said)
        {
            return Err(NotSaid::NoSense);
        }
        (self.messages, self.bytes, self.handed) = all;
        self.line.send(bytes, handed);
        Ok(())
    }

    /// That was all. `used` says whether there was a use for the key, press or wheel; the host may do something with the others.
    pub fn done(&mut self, used: bool) {
        if std::mem::replace(&mut self.is_asked, false) {
            self.has_knocked = false;
            self.line.send(Word::Done { used }.to_bytes(), None);
            if std::mem::replace(&mut self.is_to_knock, false) {
                self.knock();
            }
        }
    }

    /// There is something to say: ask me. As often as one likes, and at any time; the host hears it once.
    pub fn knock(&mut self) {
        if self.is_asked {
            self.is_to_knock = true;
        } else if !std::mem::replace(&mut self.has_knocked, true) {
            self.line.send(Word::Knock.to_bytes(), None);
        }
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
