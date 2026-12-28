//! What a host and a forme say to each other, as bytes (docs/forme.md). A forme is a view of one program in the
//! window of another, the host.
//!
//! What can be written can be read, and the other way round: each limit is in the type of what it holds for, so
//! a value that breaks one cannot be made. What only a certain moment forbids, such as copying without a key, is
//! for the host to know.

mod answer;
mod fonts;
pub mod limits;
mod message;
mod parts;
mod request;

use std::fmt;

pub use answer::{
    Action, Answers, Board, Done, Frame, Problem, Said, Shape, Turn, What, Where, Whose,
};
pub use fonts::{Face, FontFamily, fonts_from_bytes, fonts_to_bytes};
pub use message::{HEAD, Header};
pub use parts::{Address, Bytes, Color, List, Place, Rectangle, Text};
pub use request::{Button, Granted, Held, Key, Look, Moment, Request, Side, Times120};

/// What a forme says once it is locked in, before it is asked anything. The number is the version of all of this.
pub const READY: [u8; 8] = *b"forme 1\n";

/// The other side said something that means nothing. It is not to be listened to any longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nonsense;

impl fmt::Display for Nonsense {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the other program says what nobody understands")
    }
}

impl std::error::Error for Nonsense {}
