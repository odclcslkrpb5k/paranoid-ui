#![doc = include_str!("../README.md")]

mod app;
mod entry;
mod fonts;
mod layout;
mod paint;
pub mod theme;
mod tree;
mod ui;
mod widget;

pub use app::{App, Closed, Options, Proxy, RunError, run};
pub use fonts::{Fonts, FontsError};
pub use paranoid_ui_base::{
    Button as MouseButton, Canvas, CanvasError, Color, Event, Key, Modifiers, Point, Rect, Size,
};
pub use theme::Theme;
pub use tree::{Id, UiError};
pub use ui::{EntryId, ToggleId, Ui};
pub use widget::{Button, Column, Container, Entry, Label, Panel, Row, Text, Toggle, Widget};
