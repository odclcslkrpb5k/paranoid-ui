//! What a window tells the toolkit.

use crate::{Point, Rect, Size};

/// A mouse button. The wheel arrives as `Event::Scroll`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// The modifiers held while a key or button went down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// A key by its meaning, after the keyboard layout, Shift, Caps Lock and `AltGr` were applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    /// A key that types this character. Never a control character.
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
}

/// One event. Positions are relative to the window's top left corner, and may lie outside it
/// while a button is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Resized(Size),
    /// The server lost these pixels.
    Exposed(Rect),
    PointerMoved(Point),
    Pressed(Point, Button, Modifiers),
    Released(Point, Button),
    /// Wheel steps, positive downwards.
    Scroll(Point, i32),
    Key(Key, Modifiers),
    /// The window gained or lost the keyboard.
    Active(bool),
    /// The user asked the window manager to close the window.
    CloseRequested,
}
