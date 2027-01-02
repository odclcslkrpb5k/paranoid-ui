//! The toolkit's words and those of the line, one by one.

use paranoid_ui_base::{Button, Key, Modifiers, Point, Pointer, Size};
use paranoid_ui_guest as line;
use paranoid_ui_guest::Question;

use crate::writing::{Composed, Written};

/// A width or height that can be said, or `None` for nothing. What is too long is cut.
pub(crate) fn side(pixels: i32) -> Option<line::Side> {
    let pixels = u32::try_from(pixels).ok()?;
    line::Side::new(pixels.min(16_384))
}

pub(crate) fn size_of(width: line::Side, height: line::Side) -> Size {
    let pixels = |side: line::Side| i32::try_from(side.pixels()).unwrap_or(i32::MAX);
    Size::new(pixels(width), pixels(height))
}

pub(crate) const fn place_of(at: Point) -> line::Place {
    line::Place { x: at.x, y: at.y }
}

pub(crate) const fn button_of(button: Button) -> line::Button {
    match button {
        Button::Left => line::Button::Left,
        Button::Middle => line::Button::Middle,
        Button::Right => line::Button::Right,
        Button::Back => line::Button::Back,
        Button::Forward => line::Button::Forward,
    }
}

pub(crate) const fn button_from(button: line::Button) -> Button {
    match button {
        line::Button::Left => Button::Left,
        line::Button::Middle => Button::Middle,
        line::Button::Right => Button::Right,
        line::Button::Back => Button::Back,
        line::Button::Forward => Button::Forward,
    }
}

pub(crate) const fn held_of(held: Modifiers) -> line::Held {
    let Modifiers { shift, ctrl, alt, logo } = held;
    line::Held { shift, ctrl, alt, logo }
}

pub(crate) const fn held_from(held: line::Held) -> Modifiers {
    let line::Held { shift, ctrl, alt, logo } = held;
    Modifiers { shift, ctrl, alt, logo }
}

/// `None` for a control character, which no key types.
pub(crate) fn key_of(key: Key) -> Option<line::Key> {
    Some(match key {
        Key::Char(letter) if letter.is_control() => return None,
        Key::Char(letter) => line::Key::Char(letter),
        Key::Tab => line::Key::Tab,
        Key::Enter => line::Key::Enter,
        Key::Escape => line::Key::Escape,
        Key::Backspace => line::Key::Backspace,
        Key::Delete => line::Key::Delete,
        Key::Left => line::Key::Left,
        Key::Right => line::Key::Right,
        Key::Up => line::Key::Up,
        Key::Down => line::Key::Down,
        Key::Home => line::Key::Home,
        Key::End => line::Key::End,
        Key::PageUp => line::Key::PageUp,
        Key::PageDown => line::Key::PageDown,
        Key::Menu => line::Key::Menu,
        Key::F(number @ 1..=35) => line::Key::F(number),
        Key::F(_) => return None,
    })
}

pub(crate) const fn key_from(key: line::Key) -> Key {
    match key {
        line::Key::Char(letter) => Key::Char(letter),
        line::Key::Tab => Key::Tab,
        line::Key::Enter => Key::Enter,
        line::Key::Escape => Key::Escape,
        line::Key::Backspace => Key::Backspace,
        line::Key::Delete => Key::Delete,
        line::Key::Left => Key::Left,
        line::Key::Right => Key::Right,
        line::Key::Up => Key::Up,
        line::Key::Down => Key::Down,
        line::Key::Home => Key::Home,
        line::Key::End => Key::End,
        line::Key::PageUp => Key::PageUp,
        line::Key::PageDown => Key::PageDown,
        line::Key::Menu => Key::Menu,
        line::Key::F(number) => Key::F(number),
    }
}

pub(crate) const fn shape_of(pointer: Pointer) -> line::Shape {
    match pointer {
        Pointer::Arrow => line::Shape::Arrow,
        Pointer::Text => line::Shape::Text,
        Pointer::Link => line::Shape::Link,
        Pointer::Sideways => line::Shape::Sideways,
        Pointer::UpAndDown => line::Shape::UpAndDown,
        Pointer::Hidden => line::Shape::Hidden,
    }
}

pub(crate) const fn pointer_of(shape: line::Shape) -> Pointer {
    match shape {
        line::Shape::Arrow => Pointer::Arrow,
        line::Shape::Text => Pointer::Text,
        line::Shape::Link => Pointer::Link,
        line::Shape::Sideways => Pointer::Sideways,
        line::Shape::UpAndDown => Pointer::UpAndDown,
        line::Shape::Hidden => Pointer::Hidden,
    }
}

/// What an input method has made.
pub(crate) fn written_of(question: &Question) -> Option<Written> {
    let at = |count: u32| usize::try_from(count).unwrap_or(usize::MAX);
    if let Question::Composing { text, caret, lit_from, lit_to, is_kept, .. } = question {
        let lit = at(*lit_from)..at(*lit_to);
        Some(Written::Composing(Composed::new(text.as_str(), at(*caret), lit, *is_kept)))
    } else if let Question::Written { text, .. } = question {
        Some(Written::Text(text.as_str().to_owned()))
    } else {
        None
    }
}
