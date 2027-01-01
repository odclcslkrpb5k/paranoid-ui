//! Which process a guest is, so that the user can end it and no other.
//!
//! The kernel puts the sender's number on each message. But numbers are used again, so one that was read may belong to somebody
//! else by now. So the process is opened first, and then asked something that it cannot have answered before.

use std::os::fd::OwnedFd;

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::process::{Pid, PidfdFlags, Signal, getpid, pidfd_open, pidfd_send_signal};
use rustix::rand::{GetRandomFlags, getrandom};

use crate::question::{Number, Question};

#[derive(Debug, Default)]
pub(crate) enum Process {
    /// Nothing has been heard of it.
    #[default]
    Unknown,
    /// This one wrote.
    Wrote(Pid),
    /// It was opened, and then asked for this.
    Opened(Pid, OwnedFd, Number),
    Known(Pid, OwnedFd),
    /// It cannot be told, and never will be.
    Never,
}

impl Process {
    /// Each message of the guest's, by whom it was sent.
    pub(crate) fn wrote(&mut self, sender: Option<Pid>) {
        let sender = sender.filter(|&sender| sender != getpid());
        let is_same = match (&*self, sender) {
            (Self::Unknown, Some(sender)) => {
                *self = Self::Wrote(sender);
                true
            }
            (
                Self::Wrote(known) | Self::Opened(known, ..) | Self::Known(known, _),
                Some(sender),
            ) => *known == sender,
            (Self::Unknown | Self::Wrote(_) | Self::Opened(..) | Self::Known(..), None) => false,
            (Self::Never, _) => true,
        };
        if !is_same {
            *self = Self::Never;
        }
    }

    /// Opens it, and gives the question that tells whether it was the right one.
    pub(crate) fn question(&mut self) -> Option<Question> {
        let Self::Wrote(process) = *self else { return None };
        *self = Self::Never;
        let opened = pidfd_open(process, PidfdFlags::empty()).ok()?;
        let mut bytes = [0; 16];
        if getrandom(&mut bytes, GetRandomFlags::empty()) != Ok(bytes.len()) {
            return None;
        }
        let number = Number(bytes);
        *self = Self::Opened(process, opened, number);
        Some(Question::Who { number })
    }

    /// It has answered with this number. Its message went through `wrote` before.
    pub(crate) fn answered(&mut self, number: Number) {
        *self = match std::mem::replace(self, Self::Never) {
            Self::Opened(process, opened, asked) if asked == number && is_alive(&opened) => {
                Self::Known(process, opened)
            }
            Self::Known(process, opened) => Self::Known(process, opened),
            Self::Unknown | Self::Wrote(_) | Self::Opened(..) | Self::Never => Self::Never,
        };
    }

    pub(crate) const fn is_known(&self) -> bool {
        matches!(self, Self::Known(..))
    }

    /// Ends it at once. `false` if it is not known, or has ended already.
    pub(crate) fn end(&self) -> bool {
        match self {
            Self::Known(_, opened) => pidfd_send_signal(opened, Signal::KILL).is_ok(),
            Self::Unknown | Self::Wrote(_) | Self::Opened(..) | Self::Never => false,
        }
    }
}

/// A process that has ended can be read from, whether it was waited for or not.
fn is_alive(process: &OwnedFd) -> bool {
    let mut wait = [PollFd::new(process, PollFlags::IN)];
    poll(&mut wait, Some(&Timespec { tv_sec: 0, tv_nsec: 0 })) == Ok(0)
}
