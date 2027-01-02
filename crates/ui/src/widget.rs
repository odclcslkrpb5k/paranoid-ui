//! The widgets, as an application describes them. Each becomes a node of the tree in `Ui`.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use paranoid_ui_base::{Image, Key, Modifiers};
use paranoid_ui_text::Font;

use crate::choices::Source;
use crate::entry::{Line, MAX_BYTES, Outcome};
use crate::fonts::Fonts;
use crate::host::Host;
use crate::icons::ButtonIcon;
use crate::number::Number;
use crate::record::Recorder;
use crate::split::Split;
use crate::surface::Surface;
use crate::tabs::TabBar;
use crate::tree::Raw;
use crate::writing::Composed;

type OnToggle<M> = Box<dyn Fn(bool) -> M>;
type OnEdit<M> = Box<dyn Fn(&str) -> M>;

/// Text to read. It may have several lines.
#[derive(Clone, Default)]
pub struct Label {
    pub(crate) text: String,
    pub(crate) bold: bool,
    pub(crate) wrap: Option<u16>,
    pub(crate) most: Option<u16>,
    /// The text once more, with what is selected of it.
    pub(crate) line: Option<Line>,
    pub(crate) letter: Option<char>,
    /// What its letter goes to.
    pub(crate) names: Option<Raw>,
    pub(crate) dim: bool,
}

impl Label {
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// Breaks lines that are longer than this many pixels.
    #[must_use]
    pub const fn wrap(mut self, width: u16) -> Self {
        self.wrap = Some(width);
        self
    }

    /// Shortens lines in the middle that do not fit. It asks for no more than this many pixels, and
    /// uses more where its container gives it more. The whole text shows as a tip.
    #[must_use]
    pub const fn shortened(mut self, width: u16) -> Self {
        self.most = Some(width);
        self
    }

    /// Lets the user select from the text with the mouse, and copy it. It is one line then, whatever
    /// is in it, and never wrapped. The keyboard does not stop at it, but goes to it when it is pressed.
    #[must_use]
    pub fn selectable(mut self) -> Self {
        let mut line = Line::default();
        line.hold(&self.text);
        self.line = Some(line);
        self
    }

    /// Alt with this letter goes to the widget this label is for: `Ui::set_label_for`. The letter is
    /// underlined where the text has it.
    #[must_use]
    pub const fn letter(mut self, letter: char) -> Self {
        self.letter = Some(letter);
        self
    }

    pub(crate) fn set_text(&mut self, text: &str) {
        text.clone_into(&mut self.text);
        if let Some(line) = &mut self.line {
            line.hold(text);
        }
    }

    /// The part of a line that does not fit in this much room, if it is to be left out.
    pub(crate) fn left_out(&self, font: &mut Font, room: i32) -> Option<Range<usize>> {
        self.most.and_then(|_| font.left_out(&self.text, room))
    }

    /// The lines as they are drawn in this much room.
    pub(crate) fn lines(&self, font: &mut Font, room: i32) -> Vec<String> {
        if self.line.is_some() {
            let is_shortened = self.most.is_some();
            let line =
                if is_shortened { font.shorten(&self.text, room) } else { (&*self.text).into() };
            return vec![line.into_owned()];
        }
        match (self.wrap, self.most) {
            (Some(width), _) => font.wrap(&self.text, width.into(), usize::MAX),
            (None, None) => self.text.split('\n').map(str::to_owned).collect(),
            (None, Some(_)) => {
                let lines = self.text.split('\n');
                lines.map(|line| font.shorten(line, room).into_owned()).collect()
            }
        }
    }

    /// Whether it is drawn shortened in this much room.
    pub(crate) fn is_cut(&self, fonts: &mut Fonts, room: i32) -> bool {
        let font = if self.bold { &mut fonts.bold } else { &mut fonts.regular };
        if self.line.is_some() {
            return self.left_out(font, room).is_some();
        }
        let is_shortened = self.wrap.is_none() && self.most.is_some();
        is_shortened && self.text.split('\n').any(|line| font.width(line) > room)
    }

    #[must_use]
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// Less black than the rest: a note beside it.
    #[must_use]
    pub const fn dim(mut self) -> Self {
        self.dim = true;
        self
    }
}

/// An image at its own size, one pixel for one pixel. Faded while disabled.
#[derive(Clone, Debug)]
pub struct Picture {
    pub(crate) image: Arc<Image>,
}

impl Picture {
    /// Many pictures can share one image.
    #[must_use]
    pub fn new(image: impl Into<Arc<Image>>) -> Self {
        Self { image: image.into() }
    }
}

/// Sends its message when clicked, or on Space or Enter.
#[derive(Clone)]
pub struct Button<M> {
    pub(crate) text: String,
    /// `None` for one that records a hotkey instead.
    pub(crate) message: Option<M>,
    pub(crate) closes: bool,
    pub(crate) letter: Option<char>,
    pub(crate) icon: ButtonIcon,
    pub(crate) is_compact: bool,
    pub(crate) recorder: Option<Recorder<M>>,
}

impl<M> Button<M> {
    #[must_use]
    pub fn new(text: impl Into<String>, message: M) -> Self {
        Self {
            text: text.into(),
            message: Some(message),
            closes: false,
            letter: None,
            icon: ButtonIcon::default(),
            is_compact: false,
            recorder: None,
        }
    }

    /// One that the toolkit itself has a use for, and that sends nothing.
    pub(crate) fn silent(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            message: None,
            closes: false,
            letter: None,
            icon: ButtonIcon::default(),
            is_compact: false,
            recorder: None,
        }
    }

    /// A picture before the text, or alone if that is empty: one of your own, or an `Icon` in the colour of the text.
    /// Without text, give it a tip.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<ButtonIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Alt with this letter does what a click does. The letter is underlined where the text has it.
    #[must_use]
    pub const fn letter(mut self, letter: char) -> Self {
        self.letter = Some(letter);
        self
    }

    /// Hardly higher than its text or picture, for a row of small things such as the one at the lower edge of a window. All that
    /// is in the row has to be low, or this is as high as the rest. The smaller a button is, the harder it is to hit: leave those
    /// that matter as they are.
    #[must_use]
    pub const fn compact(mut self) -> Self {
        self.is_compact = true;
        self
    }

    /// Closes its window as well, once the message is handled.
    #[must_use]
    pub const fn closes(mut self) -> Self {
        self.closes = true;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToggleStyle {
    Check,
    Radio,
    Button,
}

/// On or off.
pub struct Toggle<M> {
    pub(crate) text: String,
    pub(crate) style: ToggleStyle,
    pub(crate) on: bool,
    pub(crate) on_change: Option<OnToggle<M>>,
    pub(crate) letter: Option<char>,
    pub(crate) icon: ButtonIcon,
    pub(crate) is_compact: bool,
}

impl<M> Toggle<M> {
    fn new(text: impl Into<String>, style: ToggleStyle) -> Self {
        Self {
            text: text.into(),
            style,
            on: false,
            on_change: None,
            letter: None,
            icon: ButtonIcon::default(),
            is_compact: false,
        }
    }

    /// Hardly higher than its text or picture, for a row of small things. Only for a toggle that looks like a button.
    #[must_use]
    pub const fn compact(mut self) -> Self {
        self.is_compact = true;
        self
    }

    /// A picture before the text, or alone if that is empty. A toggle shows it only if it looks like a
    /// button.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<ButtonIcon>) -> Self {
        self.icon = icon.into();
        self
    }

    /// Alt with this letter does what a click does. The letter is underlined where the text has it.
    #[must_use]
    pub const fn letter(mut self, letter: char) -> Self {
        self.letter = Some(letter);
        self
    }

    /// A square indicator with its label.
    #[must_use]
    pub fn check(text: impl Into<String>) -> Self {
        Self::new(text, ToggleStyle::Check)
    }

    /// A round indicator with its label. The radio toggles directly inside one container are a
    /// group: turning one on turns the others off.
    #[must_use]
    pub fn radio(text: impl Into<String>) -> Self {
        Self::new(text, ToggleStyle::Radio)
    }

    /// A button that stays down.
    #[must_use]
    pub fn button(text: impl Into<String>) -> Self {
        Self::new(text, ToggleStyle::Button)
    }

    #[must_use]
    pub const fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }

    /// The message when the user turns it. A radio toggle that goes off because another went on
    /// sends none.
    #[must_use]
    pub fn on_change(mut self, message: impl Fn(bool) -> M + 'static) -> Self {
        self.on_change = Some(Box::new(message));
        self
    }

    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.on
    }
}

/// One line to type in.
pub struct Entry<M> {
    pub(crate) line: Line,
    pub(crate) secret: bool,
    /// The user has a secret shown.
    pub(crate) is_revealed: bool,
    pub(crate) max: usize,
    pub(crate) columns: u16,
    /// How far the text is scrolled to the left, in pixels.
    pub(crate) scroll: i32,
    pub(crate) on_change: Option<OnEdit<M>>,
    pub(crate) on_submit: Option<M>,
    pub(crate) hint: String,
    pub(crate) number: Option<Number<M>>,
    /// What it suggests.
    pub(crate) choices: Option<Box<Source<M>>>,
    /// What an input method is making, at the caret.
    pub(crate) composed: Option<Composed>,
}

impl<M> Default for Entry<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> Entry<M> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            line: Line::default(),
            secret: false,
            is_revealed: false,
            max: MAX_BYTES,
            columns: 20,
            scroll: 0,
            on_change: None,
            on_submit: None,
            hint: String::new(),
            number: None,
            choices: None,
            composed: None,
        }
    }

    /// The text it starts with. Set `max_bytes` first if both are given.
    #[must_use]
    pub fn value(mut self, text: &str) -> Self {
        self.line.set(text, self.max);
        if let Some(number) = &mut self.number {
            number.set(text);
        }
        self
    }

    /// What it shows, dimmed, while it is empty: what to type.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// Shows a bullet for each character, and keeps the text out of `Debug` output and the clipboard. An
    /// eye at the right shows it, until the keyboard goes elsewhere.
    #[must_use]
    pub const fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// The longest text it takes, in bytes of UTF-8. Without this, 4096.
    #[must_use]
    pub const fn max_bytes(mut self, max: usize) -> Self {
        self.max = max;
        self
    }

    /// Its natural width in digits. Without this, 20.
    #[must_use]
    pub const fn columns(mut self, columns: u16) -> Self {
        self.columns = columns;
        self
    }

    /// The message when the user changes the text.
    #[must_use]
    pub fn on_change(mut self, message: impl Fn(&str) -> M + 'static) -> Self {
        self.on_change = Some(Box::new(message));
        self
    }

    /// The message on Enter.
    #[must_use]
    pub fn on_submit(mut self, message: M) -> Self {
        self.on_submit = Some(message);
        self
    }

    #[must_use]
    pub fn text(&self) -> &str {
        self.line.text()
    }

    /// How far from its start a byte of the text is, as it is drawn.
    pub(crate) fn x_of(&self, font: &mut Font, at: usize) -> i32 {
        let text = self.line.text();
        if self.is_legible() {
            font.width_to(text, at)
        } else {
            font.width(&self.shown(text.get(..at).unwrap_or_default()))
        }
    }

    pub(crate) fn key(&mut self, font: &mut Font, key: Key, held: Modifiers) -> Outcome {
        let to = if held.types() { self.arrow(font, key, held.shift) } else { None };
        match to {
            Some(to) => {
                self.line.place(to, held.shift);
                Outcome::Moved
            }
            None => self.line.key(key, held, self.max),
        }
    }

    /// Where Left or Right puts the caret in a text that may go from right to left: one step as it is seen, or to that side of what
    /// is selected. None for any other text, which needs no measuring.
    fn arrow(&self, font: &mut Font, key: Key, shift: bool) -> Option<usize> {
        let is_right = key == Key::Right;
        // The first letters of that kind are Hebrew's.
        if !(is_right || key == Key::Left)
            || !self.is_legible()
            || !self.text().chars().any(|c| c >= '\u{590}')
        {
            return None;
        }
        let selection = self.line.selection();
        if !shift && !selection.is_empty() {
            let (start, end) = (self.x_of(font, selection.start), self.x_of(font, selection.end));
            return Some(if (end > start) == is_right { selection.end } else { selection.start });
        }
        let caret = self.line.caret();
        let here = self.x_of(font, caret);
        let stops = self.line.stops().map(|stop| (self.x_of(font, stop), stop));
        let is_there = |&(x, _): &(i32, usize)| if is_right { x > here } else { x < here };
        let away = |&(x, stop): &(i32, usize)| (x.abs_diff(here), stop.abs_diff(caret));
        Some(stops.filter(is_there).min_by_key(away).map_or(caret, |(_, stop)| stop))
    }

    /// The places of these bytes as they are drawn, each with its width.
    pub(crate) fn spans(&self, font: &mut Font, bytes: Range<usize>) -> Vec<(i32, i32)> {
        if self.is_legible() {
            return font.spans(self.line.text(), bytes);
        }
        let from = self.x_of(font, bytes.start);
        vec![(from, self.x_of(font, bytes.end).saturating_sub(from))]
    }

    /// What is drawn: the text, or as many bullets as a secret has characters.
    pub(crate) fn shown(&self, text: &str) -> String {
        if self.is_legible() { text.to_owned() } else { "\u{2022}".repeat(text.chars().count()) }
    }
}

/// Stacks its children from the top, each as wide as the column.
#[derive(Clone, Copy, Debug)]
pub struct Column {
    /// `None` is the theme's.
    pub(crate) spacing: Option<u16>,
}

/// Puts its children side by side from the left, each as tall as the row.
#[derive(Clone, Copy, Debug)]
pub struct Row {
    /// `None` is the theme's.
    pub(crate) spacing: Option<u16>,
}

macro_rules! spaced {
    ($name:ident) => {
        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl $name {
            #[must_use]
            pub const fn new() -> Self {
                Self { spacing: None }
            }

            /// Pixels between children. Without this, the theme's.
            #[must_use]
            pub const fn spacing(mut self, spacing: u16) -> Self {
                self.spacing = Some(spacing);
                self
            }
        }
    };
}
spaced!(Column);
spaced!(Row);

/// Puts its children side by side in rows of so many, with every column as wide as its widest and
/// every row as high as its highest: labels, and what they name. A child that is hidden leaves its
/// place empty. A column with a child that expands takes a share of the room left.
#[derive(Clone, Copy, Debug)]
pub struct Grid {
    pub(crate) columns: usize,
    /// `None` is the theme's.
    pub(crate) spacing: Option<u16>,
}

impl Grid {
    /// At least one column.
    #[must_use]
    pub fn new(columns: usize) -> Self {
        Self { columns: columns.max(1), spacing: None }
    }

    /// Pixels between children. Without this, the theme's.
    #[must_use]
    pub const fn spacing(mut self, spacing: u16) -> Self {
        self.spacing = Some(spacing);
        self
    }
}

/// How far something has got.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Out of `WHOLE`; `None` while nobody knows.
    pub(crate) done: Option<u16>,
}

impl Progress {
    /// All of it.
    pub(crate) const WHOLE: u16 = 10_000;

    /// At nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { done: Some(0) }
    }

    /// Moving, but nobody knows how far it has to go.
    #[must_use]
    pub const fn busy() -> Self {
        Self { done: None }
    }

    /// `done` parts of `all`. Of nothing, it is all done.
    pub(crate) fn share(done: u64, all: u64) -> Self {
        let whole = u128::from(Self::WHOLE);
        let share = u128::from(done).saturating_mul(whole).checked_div(all.into());
        let share = share.map_or(whole, |share| share.min(whole));
        Self { done: Some(u16::try_from(share).unwrap_or(Self::WHOLE)) }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Look {
    Groove,
    Notice,
    Raised,
    Sunken,
}

/// A column with an edge around it.
#[derive(Clone, Debug)]
pub struct Panel {
    pub(crate) title: String,
    pub(crate) look: Look,
}

impl Panel {
    /// A groove with a title in its top edge.
    #[must_use]
    pub fn titled(title: impl Into<String>) -> Self {
        Self { title: title.into(), look: Look::Groove }
    }

    /// Stands out of the window.
    #[must_use]
    pub const fn raised() -> Self {
        Self { title: String::new(), look: Look::Raised }
    }

    /// Stands out of the window, close around one line: something to tell the user, with its
    /// buttons, above or below what it is about. Hide it until there is something to tell.
    #[must_use]
    pub const fn notice() -> Self {
        Self { title: String::new(), look: Look::Notice }
    }

    /// Pushed into the window.
    #[must_use]
    pub const fn sunken() -> Self {
        Self { title: String::new(), look: Look::Sunken }
    }
}

/// What a node of the tree is.
#[derive(Debug)]
pub enum Kind<M> {
    Label(Label),
    Picture(Picture),
    Button(Button<M>),
    Toggle(Toggle<M>),
    Entry(Entry<M>),
    Column(Column),
    Row(Row),
    Grid(Grid),
    Panel(Panel),
    View(Host<M>),
    Progress(Progress),
    Tabs(TabBar<M>),
    Surface(Surface<M>),
    Split(Split<M>),
    /// Between the panes of a split.
    Bar,
}

impl<M> Kind<M> {
    /// Whether the keyboard can go to it.
    /// Whether a press does something to it.
    pub(crate) const fn takes_press(&self) -> bool {
        matches!(self, Self::Label(Label { line: Some(_), .. }) | Self::Surface(_))
            || self.takes_focus()
    }

    /// What Alt and a letter have to do with it.
    pub(crate) const fn letter(&self) -> Option<char> {
        match self {
            Self::Label(Label { letter, .. })
            | Self::Button(Button { letter, .. })
            | Self::Toggle(Toggle { letter, .. }) => *letter,
            Self::Entry(_)
            | Self::View(_)
            | Self::Tabs(_)
            | Self::Picture(_)
            | Self::Column(_)
            | Self::Row(_)
            | Self::Grid(_)
            | Self::Panel(_)
            | Self::Surface(_)
            | Self::Split(_)
            | Self::Bar
            | Self::Progress(_) => None,
        }
    }

    pub(crate) const fn takes_focus(&self) -> bool {
        match self {
            Self::Button(_)
            | Self::Toggle(_)
            | Self::Entry(_)
            | Self::View(_)
            | Self::Tabs(_)
            | Self::Bar => true,
            Self::Label(_)
            | Self::Picture(_)
            | Self::Column(_)
            | Self::Row(_)
            | Self::Grid(_)
            | Self::Panel(_)
            | Self::Surface(_)
            | Self::Split(_)
            | Self::Progress(_) => false,
        }
    }
}

/// What `Ui::add` takes. Only this crate's widgets are.
pub trait Widget<M>: sealed::Sealed + Sized {
    #[doc(hidden)]
    fn into_kind(self) -> Kind<M>;
    #[doc(hidden)]
    fn of(kind: &Kind<M>) -> Option<&Self>;
}

/// A widget that holds others: `Column`, `Row` and `Panel`.
pub trait Container: sealed::Sealed {}
impl Container for Column {}
impl Container for Row {}
impl Container for Grid {}
impl Container for Panel {}

/// A widget whose text can be replaced: `Label`, `Button`, `Toggle` and `Entry`.
pub trait Text: sealed::Sealed {}

/// What `Ui::set_icon` changes.
pub trait Pictured: sealed::Sealed {}
impl<M> Pictured for Button<M> {}
impl<M> Pictured for Toggle<M> {}

impl Text for Label {}
impl<M> Text for Button<M> {}
impl<M> Text for Toggle<M> {}
impl<M> Text for Entry<M> {}

mod sealed {
    pub trait Sealed {}
}

macro_rules! widget {
    ($kind:ident, $type:ty $(, $param:ident)?) => {
        impl $(<$param>)? sealed::Sealed for $type {}
        impl<M> Widget<M> for $type {
            fn into_kind(self) -> Kind<M> {
                Kind::$kind(self)
            }

            fn of(kind: &Kind<M>) -> Option<&Self> {
                if let Kind::$kind(widget) = kind { Some(widget) } else { None }
            }
        }
    };
}
widget!(Label, Label);
widget!(Picture, Picture);
widget!(Button, Button<M>, M);
widget!(Toggle, Toggle<M>, M);
widget!(Entry, Entry<M>, M);
widget!(Column, Column);
widget!(Row, Row);
widget!(Grid, Grid);
widget!(Panel, Panel);
widget!(Progress, Progress);
widget!(Tabs, TabBar<M>, M);
widget!(Surface, Surface<M>, M);

impl fmt::Debug for Label {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Label").field("text", &self.text).finish_non_exhaustive()
    }
}

impl<M> fmt::Debug for Button<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Button").field("text", &self.text).finish_non_exhaustive()
    }
}

impl<M> fmt::Debug for Toggle<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Toggle");
        s.field("text", &self.text).field("on", &self.on).finish_non_exhaustive()
    }
}

impl<M> fmt::Debug for Entry<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = if self.secret { "(secret)" } else { self.text() };
        f.debug_struct("Entry").field("text", &text).finish_non_exhaustive()
    }
}
