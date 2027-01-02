//! What the messages between two programs are made of, when one is shown in the window of another: numbers, texts and lists, keys
//! and buttons. Two contracts are written with it, `docs/forme.md` and `docs/embedding.md`.
//!
//! What can be written can be read, and the other way round: each limit is in the type of what it holds for, so a value that
//! breaks one cannot be made.

mod input;
mod parts;
mod unseen;

use std::fmt;

pub use input::{Button, Held, Key, Side, Times120};
pub use parts::{Address, Bytes, Color, List, Part, Place, Rectangle, Rest, Text};
pub use unseen::{in_sight, is_unseen};

/// The other side said something that means nothing. It is not to be listened to any longer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nonsense;

impl fmt::Display for Nonsense {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the other program says what nobody understands")
    }
}

impl std::error::Error for Nonsense {}
