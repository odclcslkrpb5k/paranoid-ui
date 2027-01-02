//! What a guest has at the host: the memories that it handed over, and the popups that are open. Both sides keep the same account, so that a guest
//! never says what its host would take for nonsense.

use std::collections::{BTreeMap, BTreeSet};

use crate::answer::Said;
use crate::limits;
use crate::question::Question;

#[derive(Debug)]
pub(crate) struct Open {
    /// The bytes of each memory, by its number.
    memories: BTreeMap<u32, u64>,
    /// Bytes that are left.
    left: u64,
    /// The popups that are open, each with what it is on.
    popups: BTreeMap<u32, u32>,
    last_popup: u32,
    /// What the answer that goes on has a picture of. One of each: to copy a large one takes the host as long as a picture of the screen's lasts.
    pictures: BTreeSet<u32>,
    /// What the guest asked for and has not been answered.
    asks: BTreeSet<u32>,
}

impl Open {
    pub(crate) const fn new(most: u64) -> Self {
        Self {
            memories: BTreeMap::new(),
            left: most,
            popups: BTreeMap::new(),
            last_popup: 0,
            pictures: BTreeSet::new(),
            asks: BTreeSet::new(),
        }
    }

    /// Another answer begins.
    pub(crate) fn begin(&mut self) {
        self.pictures.clear();
    }

    /// Takes note of a question of the host's.
    pub(crate) fn hear(&mut self, question: &Question) {
        if let Question::PopupGone { number } = question {
            self.close(*number);
        } else if let Question::Opened { ask, .. } | Question::Token { ask, .. } = question {
            self.asks.remove(ask);
        }
    }

    /// Takes note of something that is said. False if it makes no sense now, and then nothing is changed.
    pub(crate) fn take(&mut self, said: &Said) -> bool {
        match said {
            Said::Memory { number, bytes } => {
                let is_good = *bytes <= self.left
                    && self.memories.len() < limits::MEMORIES
                    && !self.memories.contains_key(number);
                if is_good {
                    self.left = self.left.saturating_sub(*bytes);
                    self.memories.insert(*number, *bytes);
                }
                is_good
            }
            // A picture in this answer may be in it, and is only read when the answer has ended.
            Said::Forget { number } => {
                let gone =
                    if self.pictures.is_empty() { self.memories.remove(number) } else { None };
                self.left = self.left.saturating_add(gone.unwrap_or(0));
                gone.is_some()
            }
            Said::Picture { on, memory, width, height, .. } => {
                let pixels = u64::from(width.pixels()).saturating_mul(height.pixels().into());
                let bytes = pixels.saturating_mul(4);
                let fits = self.memories.get(memory).is_some_and(|memory| bytes <= *memory);
                fits && self.is_open(*on) && self.pictures.insert(*on)
            }
            Said::Popup { number, on, .. } => {
                let is_good = *number > self.last_popup
                    && self.is_open(*on)
                    && self.popups.len() < limits::POPUPS;
                if is_good {
                    self.last_popup = *number;
                    self.popups.insert(*number, *on);
                }
                is_good
            }
            Said::ClosePopup { number } => {
                self.close(*number);
                true
            }
            Said::OpenOther { ask, .. } | Said::WantToken { ask } => {
                self.asks.len() < limits::ASKS && self.asks.insert(*ask)
            }
            Said::Here {}
            | Said::Elsewhere {}
            | Said::Refused { .. }
            | Said::Title { .. }
            | Said::Writes { .. }
            | Said::WritesNot {}
            | Said::Status { .. }
            | Said::Progress { .. }
            | Said::Unsaved { .. }
            | Said::File { .. }
            | Said::Pointer { .. }
            | Said::Least { .. }
            | Said::Around { .. }
            | Said::CloseMe {}
            | Said::BringForward { .. }
            | Said::Ready { .. }
            | Said::Stays { .. }
            | Said::Asking { .. }
            | Said::Moved {}
            | Said::NotMoved {}
            | Said::Others { .. }
            | Said::Me { .. } => true,
        }
    }

    /// Whether this is the view, or a popup that is open.
    fn is_open(&self, on: u32) -> bool {
        on == 0 || self.popups.contains_key(&on)
    }

    /// Closes a popup, and all that are on it. Each has a higher number than what it is on, so one pass finds them all.
    fn close(&mut self, number: u32) {
        let mut gone = vec![number];
        self.popups.retain(|&popup, on| {
            let stays = popup != number && !gone.contains(on);
            if !stays {
                gone.push(popup);
            }
            stays
        });
    }
}
