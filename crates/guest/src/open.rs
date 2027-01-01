//! What a guest has at the host: the memories that it handed over, and the popups that are open. Both sides keep the same account, so that a guest
//! never says what its host would take for nonsense.

use std::collections::BTreeMap;

use crate::answer::Said;
use crate::limits;

#[derive(Debug)]
pub(crate) struct Open {
    /// The bytes of each memory, by its number.
    memories: BTreeMap<u32, u64>,
    /// Bytes that are left.
    left: u64,
    /// The popups that are open, each with what it is on.
    popups: BTreeMap<u32, u32>,
    last_popup: u32,
    /// The answer that goes on has a picture in it.
    has_picture: bool,
}

impl Open {
    pub(crate) const fn new(most: u64) -> Self {
        Self {
            memories: BTreeMap::new(),
            left: most,
            popups: BTreeMap::new(),
            last_popup: 0,
            has_picture: false,
        }
    }

    /// Another answer begins.
    pub(crate) const fn begin(&mut self) {
        self.has_picture = false;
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
                let gone = if self.has_picture { None } else { self.memories.remove(number) };
                self.left = self.left.saturating_add(gone.unwrap_or(0));
                gone.is_some()
            }
            Said::Picture { on, memory, width, height, .. } => {
                let pixels = u64::from(width.pixels()).saturating_mul(height.pixels().into());
                let bytes = pixels.saturating_mul(4);
                let fits = self.memories.get(memory).is_some_and(|memory| bytes <= *memory);
                let is_good = fits && self.is_open(*on);
                self.has_picture |= is_good;
                is_good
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
        }
    }

    /// Whether this is the view, or a popup that is open.
    fn is_open(&self, on: u32) -> bool {
        on == 0 || self.popups.contains_key(&on)
    }

    /// Closes a popup, and all that are on it. Each has a higher number than what it is on, so one pass finds them all.
    pub(crate) fn close(&mut self, number: u32) {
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
