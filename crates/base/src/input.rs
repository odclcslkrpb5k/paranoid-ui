//! What a window tells the toolkit.

use crate::{Hotkey, Point, Rect, Size};

/// A mouse button. The wheel arrives as `Event::Wheel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    /// The buttons at the side, as in a web browser.
    Back,
    Forward,
}

/// The modifiers held while a key or button went down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[expect(clippy::struct_excessive_bools, reason = "four keys, each up or down")]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    /// The Super or Windows key.
    pub logo: bool,
}

impl Modifiers {
    /// Whether a letter pressed now is typed, and is no shortcut.
    #[must_use]
    pub const fn types(self) -> bool {
        !self.ctrl && !self.alt && !self.logo
    }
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
    /// Opens the menu of whatever has the keyboard.
    Menu,
    /// F1 and up.
    F(u8),
}

/// What the mouse looks like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Pointer {
    #[default]
    Arrow,
    /// Over text that can be selected.
    Text,
    /// Over what a click follows.
    Link,
    /// Over a border that is dragged to the left and right.
    Sideways,
    /// Over one that is dragged up and down.
    UpAndDown,
    /// None is shown.
    Hidden,
}

/// One event. Positions are relative to the window's top left corner, and may lie outside it
/// while a button is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Resized(Size),
    /// The server lost these pixels.
    Exposed(Rect),
    PointerMoved(Point),
    /// The pointer is over another window now.
    PointerLeft,
    /// The time is in milliseconds from no particular start, and wraps: only a difference between
    /// two means anything.
    Pressed(Point, Button, Modifiers, u32),
    Released(Point, Button),
    /// What scrolls from here on is fingers on a touchpad, or for `false` a wheel. It is told when that is news to the window,
    /// before the first of them.
    Fingers(bool),
    /// A turn of the wheel, in 120ths of a step, positive for further down.
    Wheel(Point, i32, Modifiers),
    /// The same to the side, positive for further right: a second wheel, one that tilts, or two fingers.
    WheelAside(Point, i32, Modifiers),
    Key(Key, Modifiers),
    /// A key went down: which one, if it can be a hotkey. What it types follows as `Key`, if it types
    /// anything.
    KeyDown(Option<Hotkey>),
    /// The key that went down last is held, and types again: that follows as `Key`.
    KeyRepeats,
    /// A popup window did not get the mouse and keyboard, as another program would not let go of them.
    NoHold,
    /// The window gained or lost the keyboard.
    Active(bool),
    /// The window has all of a monitor now, or no longer has. Whoever wanted that.
    Fullscreen(bool),
    /// The user asked the window manager to close the window.
    CloseRequested,
}
