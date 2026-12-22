//! One X11 window: finished frames go out, input events come in.
//!
//! A frame is written into a sealed memory file that the X server maps read-only (MIT-SHM 1.2).
//! This process never maps it, so sharing it needs no `unsafe`. Where the server cannot take one
//! (a remote display), frames go through the socket.

mod error;
mod frame;
mod keys;
mod window;

pub use error::Error;
pub use window::{Options, Window};
