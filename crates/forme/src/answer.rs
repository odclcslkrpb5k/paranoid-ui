//! What a forme says to a request.

use crate::Nonsense;
use crate::message::{HEAD, Header, message};
use crate::parts::Bytes;
use crate::parts::{
    Address, Color, List, Part, Place, Rectangle, Rest, Text, messages, numbered, parts,
};
use crate::request::Side;

/// The most bytes of a message, and of one that copies.
const MOST: usize = 64 << 10;
const MOST_COPY: usize = (8 << 20) + 16;
/// The most that is said to one request: messages, and bytes but for what is copied.
const MOST_MESSAGES: usize = 256;
const MOST_BYTES: usize = 1 << 20;
/// The kinds that are looked for here.
const COPY: u8 = 10;
const DONE: u8 = 15;

numbered! {
    /// Why a file cannot be shown.
    Problem { 1 NotMine, 2 Damaged, }

    /// What the mouse looks like.
    Shape { 0 Arrow, 1 Text, 2 Link, }

    /// Which clipboard.
    Board { 0 Clipboard, 1 Primary, }

    /// Where a link opens.
    Where { 0 Here, 1 NewTab, }

    /// Whose link it is.
    Whose { 0 Mouse, 1 Keyboard, }
}

/// What a forme wants from the host.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum What {
    /// A file beside the one that is shown, by the name as written in it.
    File(Address<1024>),
    /// An image from the network.
    Image(Address<512>),
    /// A font that has these characters.
    Font(Text<64>),
}

impl Part for What {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::File(name) => {
                0_u8.put(out);
                name.put(out);
            }
            Self::Image(address) => {
                1_u8.put(out);
                address.put(out);
            }
            Self::Font(characters) => {
                2_u8.put(out);
                characters.put(out);
            }
        }
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        match u8::take(rest)? {
            0 => Address::take(rest).map(Self::File),
            1 => Address::take(rest).map(Self::Image),
            2 => Text::take(rest).map(Self::Font),
            _ => Err(Nonsense),
        }
    }
}

/// What the user can do with a forme. The host shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub number: u32,
    /// Empty for a line between groups. For copying it says what is copied, and may be empty: the host writes "Copy" before it.
    pub label: Text<100>,
    pub shortcut: Text<30>,
    pub is_usable: bool,
    /// It can be checked, and is or is not.
    pub check: Option<bool>,
    /// It copies something. Only such a one may set the clipboard.
    pub copies: bool,
}

impl Part for Action {
    fn put(&self, out: &mut Vec<u8>) {
        self.number.put(out);
        self.label.put(out);
        self.shortcut.put(out);
        let bits = [
            (self.is_usable, 1),
            (self.check.is_some(), 2),
            (self.check == Some(true), 4),
            (self.copies, 8),
        ];
        out.push(bits.iter().filter(|(is_set, _)| *is_set).fold(0, |all, (_, bit)| all | bit));
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let (number, label, shortcut) = (u32::take(rest)?, Text::take(rest)?, Text::take(rest)?);
        let bits = u8::take(rest)?;
        let has = |bit| bits & bit != 0;
        let check = match (has(2), has(4)) {
            (true, is_checked) => Some(is_checked),
            (false, false) => None,
            (false, true) => return Err(Nonsense),
        };
        let copies = has(8);
        if bits >= 16 {
            return Err(Nonsense);
        }
        Ok(Self { number, label, shortcut, is_usable: has(1), check, copies })
    }
}

messages! {
    /// One thing that a forme says. Nothing of it counts before `Done`, but `Working`.
    Said {
        /// Empty: the file's name.
        1 Title { text: Text<200>, }
        2 Status { text: Text<200>, }
        /// Shown until the user closes it, or it is empty.
        3 Notice { text: Text<1000>, }
        4 Problem { which: Problem, }
        /// All that it offers now.
        5 Actions { actions: List<Action, 64>, }
        /// Opens a menu there, of actions by their numbers.
        6 Menu { place: Place, actions: List<u32, 64>, }
        /// What to show when the mouse rests in there. Empty: nothing.
        7 Tip { area: Rectangle, text: Text<1000>, }
        8 Pointer { shape: Shape, }
        /// Where the user is in the file. `jumped`: that is a new entry for Back.
        9 State { state: Bytes<4096>, jumped: bool, }
        10 Copy { to: Board, text: Address<{ 8 << 20 }>, }
        /// The user clicked the link with this address, which the host compares with the one that it shows.
        11 Follow { address: Address<2048>, place: Where, }
        12 Want { ask: u32, what: What, }
        /// Behind and beside the picture.
        13 Background { color: Color, }
        /// A long step goes on. `of` is 0 if that is not known.
        14 Working { done: u32, of: u32, }
        /// The link under the mouse, or that the keyboard is on. Empty: there is none.
        16 Link { whose: Whose, address: Address<2048>, }
    }
}

parts! {
    /// A picture in the place that the request named.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    Frame {
        width: Side,
        height: Side,
        /// Where it differs from the picture before it.
        changed: Rectangle,
    }
}

/// The end of an answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Done {
    pub frame: Option<Frame>,
    /// The key, press or wheel was of use here. Otherwise it is the host's.
    pub used: bool,
    /// When to be asked again if nothing else happens: 0 is never, and what has passed is soon.
    pub wake: u64,
}

impl Part for Done {
    fn put(&self, out: &mut Vec<u8>) {
        self.frame.is_some().put(out);
        match &self.frame {
            Some(frame) => frame.put(out),
            None => out.extend_from_slice(&[0; 24]),
        }
        self.used.put(out);
        self.wake.put(out);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        let frame = if bool::take(rest)? {
            Some(Frame::take(rest)?)
        } else {
            rest.zeros::<24>()?;
            None
        };
        Ok(Self { frame, used: bool::take(rest)?, wake: u64::take(rest)? })
    }
}

impl Said {
    /// The bytes to send.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        message(self.kind(), |out| self.put(out))
    }
}

impl Done {
    /// The bytes to send.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        message(DONE, |out| self.put(out))
    }
}

/// What a message of a forme's means for whoever reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Turn {
    /// More is to come.
    More,
    /// A long step goes on, so the deadline moves. More is to come.
    Working { done: u32, of: u32 },
    /// All that was said, and it counts from now on. It is the host's turn.
    Done(Vec<Said>, Done),
}

/// Gathers what a forme says to one request. Make a new one for each: if the forme ends before `Turn::Done`, dropping this
/// drops all that it said.
#[derive(Debug, Default)]
pub struct Answers {
    said: Vec<Said>,
    messages: usize,
    bytes: usize,
    has_copied: bool,
}

impl Answers {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The first eight bytes of a message.
    ///
    /// # Errors
    /// When no message begins so, or the forme says more to one request than it may. End it.
    pub fn header(&mut self, bytes: [u8; HEAD]) -> Result<Header, Nonsense> {
        let header = Header::read(bytes, |kind| if kind == COPY { MOST_COPY } else { MOST })?;
        if header.kind == COPY {
            if std::mem::replace(&mut self.has_copied, true) {
                return Err(Nonsense);
            }
        } else {
            self.bytes = self.bytes.saturating_add(header.length());
        }
        self.messages = self.messages.saturating_add(1);
        if self.messages > MOST_MESSAGES || self.bytes > MOST_BYTES {
            return Err(Nonsense);
        }
        Ok(header)
    }

    /// The rest of it.
    ///
    /// # Errors
    /// When it means nothing. End the forme.
    pub fn read(&mut self, header: Header, bytes: &[u8]) -> Result<Turn, Nonsense> {
        let mut rest = Rest::new(bytes);
        if header.kind == DONE {
            let done = Done::take(&mut rest)?;
            rest.end()?;
            return Ok(Turn::Done(std::mem::take(&mut self.said), done));
        }
        let said = Said::take(header.kind, &mut rest)?;
        rest.end()?;
        if let Said::Working { done, of } = said {
            return Ok(Turn::Working { done, of });
        }
        self.said.push(said);
        Ok(Turn::More)
    }
}
