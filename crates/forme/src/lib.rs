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
mod request;

pub use answer::{
    Action, Answers, Board, Done, Frame, Problem, Said, Shape, Turn, What, Where, Whose,
};
pub use fonts::{Face, FontFamily, fonts_from_bytes, fonts_to_bytes};
pub use message::{HEAD, Header};
pub use paranoid_ui_bytes::{
    Address, Button, Bytes, Color, Held, Key, List, Nonsense, Place, Rectangle, Side, Text,
    Times120, is_unseen,
};
pub use request::{Granted, Look, Moment, Request};

/// What a forme says once it is locked in, before it is asked anything. The number is the version of all of this.
pub const READY: [u8; 8] = *b"forme 1\n";
