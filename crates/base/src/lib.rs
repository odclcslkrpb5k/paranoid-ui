//! What every other crate shares: geometry that cannot overflow, a canvas that cannot be drawn
//! outside of, and the input events a window delivers. No dependencies, no I/O.

mod canvas;
mod clipboard;
mod desktop;
mod drag;
mod geom;
mod hotkey;
mod image;
mod input;
pub mod keysym;
mod lines;

pub use canvas::{Canvas, CanvasError, Color, Edges, MAX_SIDE, Mask};
pub use clipboard::{Got, Offer, Selection, TEXT, Want};
pub use desktop::Desktop;
pub use drag::{Action, DragEnd, DragOver};
pub use geom::{Point, Rect, Size};
pub use hotkey::{Hotkey, NoHotkey};
pub use image::Image;
pub use input::{Button, Event, Key, Modifiers, Pointer};
