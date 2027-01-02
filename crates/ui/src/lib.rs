#![doc = include_str!("../README.md")]

mod app;
mod chart;
mod choices;
mod clipboard;
mod dialog;
mod drag;
mod drawings;
mod editor;
mod embed;
mod embeds;
mod entry;
mod files;
mod fonts;
mod host;
mod icons;
mod input_method;
mod labels;
mod launch;
mod layout;
mod list;
mod menu;
mod number;
mod paint;
mod path_bar;
mod program;
mod record;
mod remembered;
mod rest;
mod scrollbar;
mod secret;
mod served;
mod shuttle;
mod split;
mod store;
mod subtitle_pictures;
mod subtitles;
mod surface;
mod table;
mod tabs;
pub mod theme;
mod tip;
mod tray;
mod tree;
mod ui;
mod view;
mod widget;
mod writing;

pub use app::{Options, RunError, run};
pub use chart::{Chart, Series};
pub use choices::{Choice, ChoiceQuery, Dropdown};
pub use clipboard::ClipboardAsk;
pub use dialog::Dialog;
pub use drag::{Accept, Drag, DragPlan, Taking, Verdict, Wanted};
pub use drawings::DrawingFonts;
pub use editor::{
    Edit, Editor, EditorPlace, EditorText, Edits, Find, FindBar, Finding, Indent, LineEnds,
    LineMark, LinePart, LinePoint, MOST_CARETS, NotInOrder, Selected, TextBlock, TextCopy, Version,
};
pub use embed::{AllInstalled, Application, Embed, EmbedFile, EmbedNews, Installed, Refused};
pub use embeds::EmbedsClosed;
pub use files::{FileAnswer, FileDialog, FileEvent, FileRequest};
pub use fonts::{FontChoice, FontFiles, Fonts, FontsError, GivenFont, Typefaces, Typesetter};
pub use icons::{ButtonIcon, Icon};
pub use labels::SurfaceLabel;
pub use launch::{Launch, LaunchToken, given_token, without_token};
pub use list::{List, ListRow};
pub use menu::{Menu, MenuItem, PopupId, PopupPlan};
pub use paranoid_ui_base::{
    Action, Button as MouseButton, Canvas, CanvasError, Color, Desktop, DragEnd, DragOver, Event,
    Got, Hotkey, Image, Key, Modifiers, NoHotkey, Offer, Point, Pointer, Rect, Selection, Size,
    TEXT, Want,
};
pub use paranoid_ui_guest::take_line;
pub use paranoid_ui_image::{
    Format as ImageFormat, ImageError, ImageFile, NoFonts, ReadImage, from_png,
};
pub use paranoid_ui_text::{Align, Family, Layout, Mark, RichText, TextFace, TextSize};
pub use paranoid_ui_x11::{Buffer, Buffers, FilmNews, Letters, Room, Time};
pub use path_bar::PathBar;
pub use program::{
    App, Ended, KeepAlive, Moment, Opening, Order, Program, Proxy, Window, WindowId,
};
pub use served::{HostNews, ViewAsked};
pub use shuttle::{Shuttle, Shuttling, Stills};
pub use split::{Panes, Split};
pub use subtitle_pictures::SubtitlePicture;
pub use subtitles::Subtitle;
pub use surface::{FilmPlan, Showing, Surface, Turn};
pub use table::{
    ArrangedColumn, CellRange, Pager, Pages, Paging, Sheet, SheetData, SheetEdit, SortKey, Table,
    TableCell, TableColumn, TableData, Tree, TreeNode,
};
pub use tabs::{TabBar, TabId};
pub use theme::Theme;
pub use tray::{Tray, TrayPlan};
pub use tree::{Id, UiError};
pub use ui::{EntryId, FrameNews, ToggleId, Ui};
pub use view::{
    Axis, Buttons, Context, Measure, Painter, Response, Scroll, TextStyle, View, ViewEvent,
};
pub use widget::{
    Button, Column, Container, Entry, Grid, Label, Panel, Picture, Pictured, Progress, Row, Text,
    Toggle, Widget,
};
pub use writing::{Composed, WriteSpot, Written};
