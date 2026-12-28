//! What the host asks.

use crate::Nonsense;
use crate::message::{HEAD, Header, message};
use crate::parts::{
    Address, Bytes, Color, List, Part, Place, Rest, Text, messages, numbered, parts,
};

/// The most bytes of a request, and of one that brings a file.
const MOST: usize = 64 << 10;
const MOST_FILE: usize = (64 << 20) + MOST;
/// The longest side of a room.
const MOST_SIDE: u32 = 16_384;
/// How many function keys there can be: as many as X has names for.
const FUNCTION_KEYS: u32 = 35;

/// A width or height in pixels: from 1 to 16,384.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Side(u32);

impl Side {
    #[must_use]
    pub fn new(pixels: u32) -> Option<Self> {
        (1..=MOST_SIDE).contains(&pixels).then_some(Self(pixels))
    }

    #[must_use]
    pub const fn pixels(self) -> u32 {
        self.0
    }
}

impl Part for Side {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        Self::new(u32::take(rest)?).ok_or(Nonsense)
    }
}

/// How large things are, in 120ths: 120 is as they are, 240 twice that. Up to eight times.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Times120(u32);

impl Times120 {
    #[must_use]
    pub fn new(scale: u32) -> Option<Self> {
        (1..=960).contains(&scale).then_some(Self(scale))
    }

    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl Part for Times120 {
    fn put(&self, out: &mut Vec<u8>) {
        self.0.put(out);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        Self::new(u32::take(rest)?).ok_or(Nonsense)
    }
}

numbered! {
    /// One of the four places for pictures.
    Slot { 0 First, 1 Second, 2 Third, 3 Fourth, }

    /// The buttons at the side of a mouse are the host's.
    Button { 0 Left, 1 Middle, 2 Right, }
}

impl Slot {
    /// Every one of them.
    pub const ALL: [Self; 4] = [Self::First, Self::Second, Self::Third, Self::Fourth];

    #[must_use]
    pub const fn number(self) -> usize {
        match self {
            Self::First => 0,
            Self::Second => 1,
            Self::Third => 2,
            Self::Fourth => 3,
        }
    }
}

/// The keys held while another key or a button goes down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(clippy::struct_excessive_bools, reason = "four keys, each up or down")]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The Super or Windows key.
    pub logo: bool,
}

impl Part for Held {
    fn put(&self, out: &mut Vec<u8>) {
        let bits = [(self.shift, 1), (self.ctrl, 2), (self.alt, 4), (self.logo, 8)];
        out.push(bits.iter().filter(|(is_held, _)| *is_held).fold(0, |all, (_, bit)| all | bit));
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let bits = u8::take(rest)?;
        let has = |bit| bits & bit != 0;
        let held = Self { shift: has(1), ctrl: has(2), alt: has(4), logo: has(8) };
        if bits < 16 { Ok(held) } else { Err(Nonsense) }
    }
}

/// A key by its meaning, as `Key` of `paranoid-ui`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    /// Never a control character.
    Char(char),
    Tab,
    Enter,
    Escape,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Menu,
    /// F1 to F35.
    F(u8),
}

impl Part for Key {
    fn put(&self, out: &mut Vec<u8>) {
        let (which, more): (u8, u32) = match *self {
            Self::Char(character) => (0, character.into()),
            Self::Tab => (1, 0),
            Self::Enter => (2, 0),
            Self::Escape => (3, 0),
            Self::Backspace => (4, 0),
            Self::Delete => (5, 0),
            Self::Left => (6, 0),
            Self::Right => (7, 0),
            Self::Up => (8, 0),
            Self::Down => (9, 0),
            Self::Home => (10, 0),
            Self::End => (11, 0),
            Self::PageUp => (12, 0),
            Self::PageDown => (13, 0),
            Self::Menu => (14, 0),
            Self::F(number) => (15, number.into()),
        };
        which.put(out);
        more.put(out);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let (which, more) = (u8::take(rest)?, u32::take(rest)?);
        Ok(match (which, more) {
            (0, more) => {
                let character = char::from_u32(more).filter(|character| !character.is_control());
                Self::Char(character.ok_or(Nonsense)?)
            }
            (1, 0) => Self::Tab,
            (2, 0) => Self::Enter,
            (3, 0) => Self::Escape,
            (4, 0) => Self::Backspace,
            (5, 0) => Self::Delete,
            (6, 0) => Self::Left,
            (7, 0) => Self::Right,
            (8, 0) => Self::Up,
            (9, 0) => Self::Down,
            (10, 0) => Self::Home,
            (11, 0) => Self::End,
            (12, 0) => Self::PageUp,
            (13, 0) => Self::PageDown,
            (14, 0) => Self::Menu,
            (15, 1..=FUNCTION_KEYS) => Self::F(u8::try_from(more).map_err(|_never| Nonsense)?),
            _ => return Err(Nonsense),
        })
    }
}

parts! {
    /// What every request says before what it is about.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    Moment {
        /// Nanoseconds of the monotonic clock. A forme has no other.
        now: u64,
        /// Where the next picture may be written to, and nowhere else.
        slot: Slot,
        /// Nothing of an earlier picture is there any more: draw all of it.
        emptied: bool,
        free: Free,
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

/// Two bytes that are kept free.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Free;

impl Part for Free {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&[0; 2]);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        rest.zeros::<2>().map(|()| Self)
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
