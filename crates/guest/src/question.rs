//! What the host says.

use paranoid_ui_bytes::{
    Address, Bytes, Held, Key, Nonsense, Part, Place, Rest, Side, Text, messages, numbered,
};

numbered! {
    /// The buttons of a mouse. The last two are at its side.
    Button { 0 Left, 1 Middle, 2 Right, 3 Back, 4 Forward, }
}

/// Where in a file to begin.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Spot {
    /// Where the application likes: at the top, or where the user was the last time.
    #[default]
    Anywhere,
    /// A heading, such as `install` for a link to `other.md#install`.
    Heading(Address<2048>),
    /// Both count from 1.
    Line { line: u32, column: u32 },
}

impl Part for Spot {
    fn put(&self, out: &mut Vec<u8>) {
        match self {
            Self::Anywhere => 0_u8.put(out),
            Self::Heading(heading) => {
                1_u8.put(out);
                heading.put(out);
            }
            Self::Line { line, column } => {
                2_u8.put(out);
                line.put(out);
                column.put(out);
            }
        }
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        match u8::take(rest)? {
            0 => Ok(Self::Anywhere),
            1 => Ok(Self::Heading(Address::take(rest)?)),
            2 => Ok(Self::Line { line: u32::take(rest)?, column: u32::take(rest)? }),
            _ => Err(Nonsense),
        }
    }
}

messages! {
    /// What the host asks. The guest says what it has to say, and then that it is done.
    ///
    /// `on` is where something happened: 0 is the view, and everything else the popup of this number.
    Question {
        /// The first of all.
        1 Hello {
            /// The host's name, to be shown.
            host: Text<100>,
            /// Its window, for dialogs to be above it, as desktop portals name one: `x11:` and a number.
            above: Text<200>,
            /// The longest side that a picture may have.
            most: Side,
        }
        /// Show this file. `Here`, `Elsewhere` or `Refused` may come with a later answer.
        2 Open {
            /// Absolute, and bytes: a file's name need not be text.
            path: Bytes<4096>,
            /// Its type, such as `text/markdown`.
            media: Text<100>,
            spot: Spot,
            /// Of the user's click, for a window of the guest's own to come to the front. Empty: none.
            token: Text<256>,
            width: Side,
            height: Side,
        }
        3 Room { width: Side, height: Side, }
        /// Whether the view is seen. While it is not, no pictures are wanted.
        4 Seen { is_seen: bool, }
        /// The guest knocked.
        5 Speak {}
        10 Key { key: Key, held: Held, repeats: bool, }
        11 Press {
            on: u32,
            place: Place,
            button: Button,
            held: Held,
            /// In milliseconds of the host's, from no particular start, and wrapping: only what lies between two presses means
            /// anything. How soon a second click makes a double one is the guest's to know.
            time: u32,
        }
        12 Release { on: u32, place: Place, button: Button, }
        13 Move { on: u32, place: Place, }
        /// The mouse is elsewhere.
        14 Leave { on: u32, }
        /// In 120ths of a step, positive to the right and down.
        15 Wheel { on: u32, place: Place, across: i32, down: i32, held: Held, fingers: bool, }
        16 Focus { has_keyboard: bool, is_window_active: bool, }
        /// Every button that is down counts as let go, and not as a click.
        17 Cancel {}
        /// What an input method makes of the keys, to be shown where the caret is, in place of what was shown so before. An empty one ends that. Only for
        /// the field of this number, as `Writes` gave it.
        18 Composing {
            field: u32,
            text: Text<1000>,
            /// These count letters, which are Unicode scalar values: what the caret is before, and what is being worked on.
            caret: u32,
            lit_from: u32,
            lit_to: u32,
            /// It goes into the text as it is if the user turns to something else. Any other is forgotten then.
            is_kept: bool,
        }
        /// This goes into the text there, as if it had been typed. Nothing is being made any more.
        19 Written { field: u32, text: Text<8192>, }
        /// This popup is open, with so much room.
        20 Popup { number: u32, width: Side, height: Side, }
        /// This one is closed, and all that belonged to it: the user went elsewhere, or there was none to be had.
        21 PopupGone { number: u32, }
        /// What came of `OpenOther`. If nothing did, the guest does what it does alone.
        30 Opened { ask: u32, is_open: bool, }
        /// What came of `WantToken`. Empty: none.
        31 Token { ask: u32, token: Text<256>, }
        /// May this view be closed? `Ready`, `Stays` or `Asking` may come with a later answer, and repeat the number. It is another each time:
        /// what the user said to a question of before is no answer to this one.
        40 MayClose { ask: u32, }
        /// It is not closed after all. What the user said about its changes is void.
        41 GoOn {}
        /// It is closed. Only now is anything thrown away, and only what the user has said so of.
        42 Close {}
        /// The view goes to another window, maybe of another program: the line to that comes with this. From now on the guest shows it there, with all that it has,
        /// and says `Moved` here. Or it says `NotMoved`, and goes on here: while it reads the file, say, or if that line has ended.
        43 MoveTo {}
        /// The view becomes a window of the guest's own, with all that it has: the user has taken it out of the host's. The guest says `Moved`, and nobody is asked
        /// about anything, as nothing is closed. Or it says `NotMoved`, as above.
        44 GoHome {
            /// Of what the user did, for the window to come to the front. Empty: none.
            token: Text<256>,
        }
        /// Which process is it? The answer repeats the number, which nobody can guess.
        50 Who { number: Number, }
    }
}

/// Sixteen bytes that nobody can guess.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Number(pub(crate) [u8; 16]);

/// Not the bytes: whoever has them may speak for somebody.
impl std::fmt::Debug for Number {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Number(..)")
    }
}

impl Part for Number {
    fn put(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.0);
    }

    fn take(rest: &mut Rest<'_>) -> Result<Self, Nonsense> {
        rest.some(16)?.try_into().map(Self).map_err(|_never| Nonsense)
    }
}

impl Question {
    /// From what on a side knows the message of this number: see `KNOWS`.
    pub(crate) const fn since(kind: u8) -> u16 {
        match kind {
            18 | 19 => 1,
            43 => 2,
            44 => 3,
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
        if matches!(self, Self::MoveTo {}) { 1 } else { 0 }
    }

    pub(crate) fn read(bytes: &[u8], handed: usize) -> Result<Self, Nonsense> {
        let mut rest = Rest::new(bytes);
        let question = Self::take(u8::take(&mut rest)?, &mut rest)?;
        rest.end()?;
        if handed == question.handed() { Ok(question) } else { Err(Nonsense) }
    }
}
