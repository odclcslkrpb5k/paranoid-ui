//! What the host asks.

use crate::Nonsense;
use crate::message::{HEAD, Header, message};
use paranoid_ui_bytes::{
    Address, Button, Bytes, Color, Held, Key, List, Part, Place, Rest, Side, Text, Times120,
    messages, parts,
};

/// The most bytes of a request, and of one that brings a file.
const MOST: usize = 64 << 10;
const MOST_FILE: usize = (64 << 20) + MOST;

parts! {
    /// What every request says before what it is about.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    Moment {
        /// Nanoseconds of the monotonic clock. A forme has no other.
        now: u64,
        /// Microseconds from one refresh of the screen to the next, or 0 if that is not known.
        refresh: u32,
        /// Microseconds that the last answer took, by the host's clock, and 0 before there was one.
        took: u32,
    }

    /// The theme, and how large things are.
    #[derive(Clone, Debug, PartialEq, Eq)]
    Look {
        /// By the names of `Theme`'s fields. One that is not known is left alone, and one that is missing is as in the
        /// theme "classic".
        colors: List<(Text<40>, Color), 64>,
        /// In 64ths of a pixel.
        text_size: u32,
        scale: Times120,
        /// Such as `de_DE`.
        language: Text<40>,
    }
}

messages! {
    /// What the host asks. The forme says what it has to say to it, and then `Done`.
    Request {
        1 Look { look: Look, }
        2 Room { width: Side, height: Side, }
        /// The file, or another text of the same one.
        3 File {
            name: Text<255>,
            /// Its type, such as `text/markdown`.
            media: Text<100>,
            /// A heading to go to. Empty with a state.
            place: Address<2048>,
            state: Bytes<4096>,
            contents: Bytes<{ 64 << 20 }>,
        }
        4 Key { key: Key, held: Held, repeats: bool, }
        5 Press {
            place: Place,
            button: Button,
            held: Held,
            /// 2 for a double click.
            count: u8,
        }
        6 Release { place: Place, button: Button, }
        7 Move { place: Place, }
        /// The mouse is elsewhere.
        8 Leave {}
        /// In 120ths of a step, positive to the right and down.
        9 Wheel { place: Place, across: i32, down: i32, held: Held, fingers: bool, }
        10 Focus { has_keyboard: bool, is_window_active: bool, }
        /// The user chose what the forme had offered under this number.
        12 Action { number: u32, }
        /// Back or forward, to a state that this file's forme once said.
        13 Return { state: Bytes<4096>, }
        /// The time has come that the forme named.
        14 Wake {}
        /// What it wanted, or nothing: whether that is missing or not allowed is not said.
        15 Answer { ask: u32, bytes: Granted, }
    }
}

/// What a forme had asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Granted {
    Here(Bytes<{ 64 << 20 }>),
    None,
}

impl Part for Granted {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::Here(bytes) => {
                0_u8.put(out);
                bytes.put(out);
            }
            Self::None => {
                1_u8.put(out);
                0_u32.put(out);
            }
        }
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        match (u8::take(rest)?, Bytes::take(rest)?) {
            (0, bytes) => Ok(Self::Here(bytes)),
            (1, bytes) if bytes.as_slice().is_empty() => Ok(Self::None),
            _ => Err(Nonsense),
        }
    }
}

impl Request {
    /// The bytes to send.
    #[must_use]
    pub fn to_bytes(&self, moment: Moment) -> Vec<u8> {
        message(self.kind(), |out| {
            moment.put(out);
            self.put(out);
        })
    }

    /// The first eight bytes of a request, for the forme.
    ///
    /// # Errors
    /// When no request begins so.
    pub fn header(bytes: [u8; HEAD]) -> Result<Header, Nonsense> {
        Header::read(bytes, |kind| if matches!(kind, 3 | 15) { MOST_FILE } else { MOST })
    }

    /// The rest of one.
    ///
    /// # Errors
    /// When it means nothing.
    pub fn read(header: Header, bytes: &[u8]) -> Result<(Moment, Self), Nonsense> {
        let mut rest = Rest::new(bytes);
        let moment = Moment::take(&mut rest)?;
        let request = Self::take(header.kind, &mut rest)?;
        rest.end()?;
        if let Self::File { place, state, .. } = &request
            && !place.as_str().is_empty()
            && !state.as_slice().is_empty()
        {
            return Err(Nonsense);
        }
        Ok((moment, request))
    }
}
