#![doc = include_str!("../README.md")]

mod app;
mod entry;
mod fonts;
mod host;
mod layout;
mod paint;
mod scrollbar;
pub mod theme;
mod tree;
mod ui;
mod view;
mod widget;

pub use app::{App, Closed, Options, Proxy, RunError, run};
pub use fonts::{FontFiles, Fonts, FontsError};
pub use paranoid_ui_base::{
    Button as MouseButton, Canvas, CanvasError, Color, Event, Image, Key, Modifiers, Point, Rect,
    Size,
};
pub use paranoid_ui_image::{ImageError, from_png};
pub use theme::Theme;
pub use tree::{Id, UiError};
pub use ui::{EntryId, ToggleId, Ui};
pub use view::{
    Axis, Buttons, Context, Measure, Painter, Response, Scroll, TextStyle, View, ViewEvent,
};
pub use widget::{
    Button, Column, Container, Entry, Label, Panel, Picture, Row, Text, Toggle, Widget,
};
