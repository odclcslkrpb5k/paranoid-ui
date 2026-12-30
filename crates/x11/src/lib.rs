//! A connection to an X11 server: windows and popups, finished frames going out, input coming in,
//! and the clipboard.
//!
//! A frame is written into a sealed memory file that the X server maps read-only (MIT-SHM 1.2).
//! This process never maps it, so sharing it needs no `unsafe`. Where the server cannot take one
//! (a remote display), frames go through the socket.

mod compose;
mod display;
mod drag;
mod drags;
mod error;
mod film;
mod frame;
mod keys;
mod place;
mod selection;
mod settings;
mod startup;
mod surface;
mod tray;
mod wheel;

pub use display::{Asked, Display, Incoming, Options, Popup, WindowId};
pub use drags::DragNews;
pub use error::Error;
pub use film::{Buffer, Buffers, FilmNews, Letters, Room, Time};
pub use keys::{KeyWay, RawKey};
pub use place::Side;
pub use startup::{Starting, time_of};
pub use tray::TrayLook;
