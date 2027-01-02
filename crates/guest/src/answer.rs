//! What the guest says.

use paranoid_ui_bytes::{
    Bytes, Color, Nonsense, Part as _, Rectangle, Rest, Side, Text, messages, numbered,
};

use crate::question::{Number, Spot};

numbered! {
    /// What the mouse looks like.
    Shape { 0 Arrow, 1 Text, 2 Link, 3 Sideways, 4 UpAndDown, 5 Hidden, }
}

messages! {
    /// What the guest says to a question, in any order.
    Said {
        /// The view will be here. Nothing is said of a picture yet.
        1 Here {}
        /// The file is open already, and was brought forward there.
        2 Elsewhere {}
        /// It cannot be shown, and the view ends. This may come after `Here`, when the file has been read.
        3 Refused { why: Text<1000>, }
        4 Title { title: Text<200>, }
        5 Status { status: Text<200>, }
        /// How far a long work is. `of` is 0 when that is not known, and both are 0 at its end.
        6 Progress { done: u64, of: u64, }
        7 Unsaved { is_unsaved: bool, }
        /// The file that is shown from now on: after "Save as", or the next picture of a folder. Absolute.
        8 File { path: Bytes<4096>, }
        9 Pointer { shape: Shape, }
        /// It cannot be shown well in less. The host may have less.
        10 Least { width: Side, height: Side, }
        /// Where a picture is held that is not of the room's size, and what is around it.
        11 Around { is_centred: bool, color: Color, }
        /// The user writes here now: what an input method offers is shown beside the caret. The number is another one for each place, and after the
        /// user has put an end to what was in the making.
        12 Writes { on: u32, field: u32, caret: Rectangle, }
        /// Nowhere, or where no input method may hear of the keys, as in a password.
        13 WritesNot {}
        /// A memory for pictures, which comes with this message, and its number from now on.
        20 Memory { number: u32, bytes: u64, }
        /// The guest uses it no longer. Its number may be given anew. Not in an answer that has a picture in it.
        21 Forget { number: u32, }
        /// A picture at the beginning of a memory: rows without gaps, of four bytes a pixel, which are blue, green, red and one that
        /// does not count. The guest leaves that memory alone until it is asked the next time.
        22 Picture {
            on: u32,
            memory: u32,
            width: Side,
            height: Side,
            /// Where it differs from the last one there. Only a help: if it is wrong, something old stays on the screen.
            changed: Rectangle,
        }
        /// Open a menu, a list or a tip. Its number is higher than all before.
        30 Popup {
            number: u32,
            /// What it belongs to: 0 the view, or another popup.
            on: u32,
            /// What it is beside, there.
            at: Rectangle,
            /// To its right, as a menu of a menu, and not below.
            is_beside: bool,
            /// It takes no input.
            is_tip: bool,
            width: Side,
            height: Side,
        }
        31 ClosePopup { number: u32, }
        /// As with `q` in a player.
        40 CloseMe {}
        /// The file was opened from elsewhere, and its one place is here.
        41 BringForward { token: Text<256>, }
        42 OpenOther { ask: u32, path: Bytes<4096>, spot: Spot, }
        /// For another program, or a window of the guest's own, to come to the front.
        43 WantToken { ask: u32, }
        /// The view may be closed: what was to be saved is.
        50 Ready { ask: u32, }
        51 Stays { ask: u32, }
        /// The user is being asked. The host shows the view.
        52 Asking { ask: u32, }
        /// How many other windows and views this program has, and how many of them have something unsaved.
        53 Others { all: u32, unsaved: u32, }
        /// The view is at the end of the line that came with `MoveTo`, or a window of the guest's own after `GoHome`. This line has nothing to show any more.
        55 Moved {}
        56 NotMoved {}
        /// Repeats the number of `Who`.
        54 Me { number: Number, }
    }
}

/// The kind of the message that ends an answer, and of the one between answers that asks to be asked.
const DONE: u8 = 254;
const KNOCK: u8 = 255;

/// One message of the guest's.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Word {
    Said(Said),
    /// That was all. Whether it had a use for the key, press or wheel.
    Done {
        used: bool,
    },
    Knock,
}

impl Said {
    /// From what on a side knows the message of this number: see `KNOWS`.
    pub(crate) const fn since(kind: u8) -> u16 {
        match kind {
            12 | 13 => 1,
            55 | 56 => 2,
            _ => 0,
        }
    }

    pub(crate) const fn is_known_to(&self, knows: u16) -> bool {
        Self::since(self.kind()) <= knows
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut out = vec![self.kind()];
        self.put(&mut out);
        out
    }

    /// How many descriptors come with it.
    pub(crate) const fn handed(&self) -> usize {
        if matches!(self, Self::Memory { .. }) { 1 } else { 0 }
    }
}

impl Word {
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        match self {
            Self::Said(said) => said.to_bytes(),
            Self::Done { used } => vec![DONE, u8::from(*used)],
            Self::Knock => vec![KNOCK],
        }
    }

    pub(crate) fn read(bytes: &[u8], handed: usize) -> Result<Self, Nonsense> {
        let mut rest = Rest::new(bytes);
        let word = match u8::take(&mut rest)? {
            DONE => Self::Done { used: bool::take(&mut rest)? },
            KNOCK => Self::Knock,
            kind => Self::Said(Said::take(kind, &mut rest)?),
        };
        rest.end()?;
        let may = if let Self::Said(said) = &word { said.handed() } else { 0 };
        if handed == may { Ok(word) } else { Err(Nonsense) }
    }
}
