//! What the user does, and how large things are.

use crate::{Nonsense, Part, Rest, numbered};

/// The longest side of a picture.
const MOST_SIDE: u32 = 16_384;
/// How many function keys there can be: as many as X has names for.
const FUNCTION_KEYS: u32 = 35;

/// A width or height in pixels: from 1 to 16,384.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Side(u32);

impl Side {
    pub const ONE: Self = Self(1);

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
    /// As they are.
    pub const ONE: Self = Self(120);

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
    /// The buttons at the side of a mouse are the host's.
    Button { 0 Left, 1 Middle, 2 Right, }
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
