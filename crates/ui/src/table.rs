//! Rows and columns to read. The application keeps the data, and the table asks for the cells in sight and for no
//! others, so a million rows cost what a screenful does. It is a `View` like any other: add it with `Ui::add_view`, and
//! change it with `Ui::update_view`.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Button, Color, Image, Key, Modifiers, Point, Pointer, Rect, Size};

pub use self::columns::{ArrangedColumn, TableColumn};
use self::columns::{Columns, Placed};
use self::picked::Picked;
use crate::menu::{Menu, MenuItem};
use crate::scrollbar::arrow;
use crate::view::{Axis, Context, Measure, Painter, Response, Scroll, TextStyle, View, ViewEvent};

mod columns;
mod picked;

/// Above and below what is in a row, and at both sides of what is in a cell.
const PADDING: i32 = 3;
const ASIDE: i32 = 6;

/// A step of the wheel, 120 parts, is some three rows of text.
const WHEEL: i64 = 2;

/// What an arrow of the lower scrollbar moves.
const STEP_ASIDE: i64 = 40;

/// The most rows that a column is made to fit: those of a screen.
const FITTED: usize = 200;

/// What a table shows. The application implements it for its own data, which the table then holds: `Table::data` and
/// `Table::change`.
pub trait TableData: 'static {
    fn rows(&self) -> usize;

    /// What is in a cell. Asked for those in sight each time they are drawn, so it should be quick. `column` counts in
    /// the order in which the columns were given, wherever the user has them now. What is not there yet may be empty,
    /// and come with `Table::change`: `Table::on_sight` says what is wanted.
    fn cell(&self, row: usize, column: usize) -> TableCell<'_>;

    /// What a row stands for, wherever it is: a number that no other row has. With this and `find`, what is selected
    /// stays selected when rows come, go or are sorted, and a click counts for what the user saw. Without them the row
    /// with the same number is selected.
    fn key(&self, _row: usize) -> Option<u64> {
        None
    }

    /// Where the row with this key is now.
    fn find(&self, _key: u64) -> Option<usize> {
        None
    }
}

/// What is in a cell: a check mark, a picture and a text, or some of them.
#[derive(Clone, Debug, Default)]
pub struct TableCell<'a> {
    text: Cow<'a, str>,
    is_bold: bool,
    is_dim: bool,
    check: Option<bool>,
    picture: Option<&'a Image>,
}

impl<'a> TableCell<'a> {
    #[must_use]
    pub fn new(text: impl Into<Cow<'a, str>>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    #[must_use]
    pub const fn bold(mut self) -> Self {
        self.is_bold = true;
        self
    }

    /// Steps back behind the others.
    #[must_use]
    pub const fn dim(mut self) -> Self {
        self.is_dim = true;
        self
    }

    /// A box that is on or off. It is a picture of that: a click on it selects the row, as anywhere.
    #[must_use]
    pub const fn check(mut self, is_on: bool) -> Self {
        self.check = Some(is_on);
        self
    }

    /// Before the text. A picture that is higher than the rows is cut: `Table::row_height`.
    #[must_use]
    pub const fn picture(mut self, picture: &'a Image) -> Self {
        self.picture = Some(picture);
        self
    }

    const fn style(&self) -> TextStyle {
        if self.is_bold { TextStyle::Bold } else { TextStyle::Regular }
    }

    /// The room before the text, with what is between.
    fn before(&self, mark: i32) -> i32 {
        let part = |width: i32| width.saturating_add(ASIDE);
        let check = self.check.map_or(0, |_| part(mark));
        check.saturating_add(self.picture.map_or(0, |picture| part(picture.size().w())))
    }
}

impl<'a> From<&'a str> for TableCell<'a> {
    fn from(text: &'a str) -> Self {
        Self::new(text)
    }
}

impl From<String> for TableCell<'_> {
    fn from(text: String) -> Self {
        Self::new(text)
    }
}

type OnActivate<M> = Box<dyn Fn(usize, Modifiers) -> M>;
type OnNumber<M> = Box<dyn Fn(usize) -> M>;
type OnSight<M> = Box<dyn Fn(Range<usize>) -> M>;

/// What the left button went down on, and is held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    /// A heading, there in the view, and whether the pointer is still on it.
    Heading { column: usize, from: i32, is_on: bool },
    /// One that is on its way to a slot.
    Moving { column: usize, slot: usize },
    /// The right border of a column that was so wide.
    Border { column: usize, from: i64, width: i32, old: Option<i32> },
}

/// Rows and columns with headings that stay when the rows scroll. The first row is selected at the start.
///
/// ```
/// use paranoid_ui::{Table, TableCell, TableColumn, TableData};
///
/// struct Processes(Vec<(u64, String)>);
///
/// impl TableData for Processes {
///     fn rows(&self) -> usize {
///         self.0.len()
///     }
///
///     fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
///         match (self.0.get(row), column) {
///             (Some((_, name)), 0) => name.as_str().into(),
///             (Some((number, _)), _) => number.to_string().into(),
///             (None, _) => TableCell::default(),
///         }
///     }
/// }
///
/// let columns = vec![TableColumn::new("Name").sorts().grows(), TableColumn::new("Number").right()];
/// let table: Table<Processes, ()> = Table::new(columns, Processes(vec![(1, "init".into())]));
/// ```
pub struct Table<D, M> {
    data: D,
    columns: Columns,
    /// Where the keyboard is.
    selected: usize,
    /// With `several`: all that are selected, and the row that Shift selects from.
    chosen: Option<(Picked, usize)>,
    position: i64,
    aside: i64,
    room: Size,
    line: i32,
    /// The height of a row, and the least that was asked for.
    row: i32,
    least: i32,
    /// The height of the headings.
    head: i32,
    /// By which column the application has sorted, and whether from the largest down.
    sorted: Option<(usize, bool)>,
    empty: String,
    on_select: Option<OnNumber<M>>,
    on_activate: Option<OnActivate<M>>,
    on_sort: Option<OnNumber<M>>,
    on_turn: Option<OnNumber<M>>,
    on_arrange: Option<Box<dyn Fn() -> M>>,
    on_sight: Option<OnSight<M>>,
    told_sight: Range<usize>,
    hand: Option<Hand>,
    /// The row last clicked on, and what it stood for.
    clicked: Option<(usize, Option<u64>)>,
    /// The data has changed since it was drawn: the first row that the user sees, and what those from there on stand for.
    seen: Option<(usize, Vec<Option<u64>>)>,
    /// The selected row is to be brought in sight, once it is known what has room.
    is_to_reveal: bool,
}

impl<D, M> fmt::Debug for Table<D, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Table").field("selected", &self.selected).finish_non_exhaustive()
    }
}

impl<D: TableData, M: 'static> Table<D, M> {
    #[must_use]
    pub fn new(columns: Vec<TableColumn>, data: D) -> Self {
        Self {
            data,
            columns: Columns::new(columns),
            selected: 0,
            chosen: None,
            position: 0,
            aside: 0,
            room: Size::default(),
            line: 0,
            row: 0,
            least: 0,
            head: 0,
            sorted: None,
            empty: String::new(),
            on_select: None,
            on_activate: None,
            on_sort: None,
            on_turn: None,
            on_arrange: None,
            on_sight: None,
            told_sight: 0..0,
            hand: None,
            clicked: None,
            seen: None,
            is_to_reveal: false,
        }
    }

    /// Lets the user select several rows, or none: with Ctrl one more or less, with Shift all from one to another, and
    /// with Ctrl and A every one. `chosen` says which.
    #[must_use]
    pub fn several(mut self) -> Self {
        self.chosen = Some((Picked::of(0..1), 0));
        self
    }

    /// Rows are at least this high, for pictures. All are as high.
    #[must_use]
    pub const fn row_height(mut self, height: i32) -> Self {
        self.least = height;
        self
    }

    /// What it says in the middle when it has no rows.
    #[must_use]
    pub fn empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty = text.into();
        self
    }

    /// The message when the user selects another row, or others.
    #[must_use]
    pub fn on_select(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_select = Some(Box::new(message));
        self
    }

    /// The message at a double click on a row, or at Enter, with what was held of Shift, Ctrl and the like.
    #[must_use]
    pub fn on_activate(mut self, message: impl Fn(usize, Modifiers) -> M + 'static) -> Self {
        self.on_activate = Some(Box::new(message));
        self
    }

    /// The message at a click on the heading of a column that `sorts`. The table sorts nothing: it knows neither numbers
    /// nor dates nor languages. Sort with `change`, and say so with `sorted_by`.
    #[must_use]
    pub fn on_sort(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_sort = Some(Box::new(message));
        self
    }

    /// Gives the headings a menu of all columns at the right button. The message is for the one chosen, to be
    /// shown or hidden: answer with `turn_column`.
    #[must_use]
    pub fn on_turn_column(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_turn = Some(Box::new(message));
        self
    }

    /// The message when the user has moved a column or changed its width, for `arrangement` to be kept.
    #[must_use]
    pub fn on_arrange(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_arrange = Some(Box::new(message));
        self
    }

    /// The message when other rows came in sight, for data that has to be fetched first.
    #[must_use]
    pub fn on_sight(mut self, message: impl Fn(Range<usize>) -> M + 'static) -> Self {
        self.on_sight = Some(Box::new(message));
        self
    }

    #[must_use]
    pub const fn data(&self) -> &D {
        &self.data
    }

    /// Changes the data: rows come and go, are sorted, or say something else. What is selected stays so, by what
    /// `TableData::key` and `find` say, or else by its number. Sends no message.
    ///
    /// With `several`, each selected row is looked up: `find` should not search through all of them.
    pub fn change(&mut self, change: impl FnOnce(&mut D)) -> Response<M> {
        if self.seen.is_none() {
            let sight = self.in_sight();
            let keys = sight.clone().map(|row| self.data.key(row)).collect();
            self.seen = Some((sight.start, keys));
        }
        let key = |data: &D, row: usize| if row < data.rows() { data.key(row) } else { None };
        let selected = key(&self.data, self.selected);
        let has_keys = selected.is_some();
        let chosen = self.chosen.as_ref().filter(|_| has_keys).map(|(picked, from)| {
            let rows = picked.ranges().iter().cloned().flatten();
            let keys: Vec<_> = rows.filter_map(|row| key(&self.data, row)).collect();
            (keys, key(&self.data, *from))
        });
        change(&mut self.data);
        let end = self.data.rows();
        let find = |key: u64| self.data.find(key).filter(|&row| row < end);
        let go = |key: Option<u64>, old: usize| {
            key.and_then(find).unwrap_or_else(|| old.min(end.saturating_sub(1)))
        };
        let new = go(selected, self.selected);
        if let Some((picked, from)) = &mut self.chosen {
            if let Some((keys, from_key)) = chosen {
                *picked = Picked::from_rows(keys.into_iter().filter_map(find).collect());
                *from = go(from_key, *from);
            } else {
                picked.cut(end);
                *from = go(None, *from);
            }
        }
        self.selected = new;
        Response::none().layout()
    }

    /// Shows by which column the rows are sorted, and whether from the largest down.
    pub fn sorted_by(&mut self, column: Option<(usize, bool)>) -> Response<M> {
        self.sorted = column;
        Response::none().redraw()
    }

    #[must_use]
    pub const fn sorted(&self) -> Option<(usize, bool)> {
        self.sorted
    }

    /// Shows a column that is hidden, or hides it. One is always left.
    pub fn turn_column(&mut self, column: usize) -> Response<M> {
        self.columns.show(column, !self.columns.is_shown(column));
        self.hand = None;
        Response::none().layout()
    }

    /// The columns as the user has them, from left to right.
    #[must_use]
    pub fn arrangement(&self) -> Vec<ArrangedColumn> {
        self.columns.arrangement()
    }

    /// Has the columns as they were. What makes no sense is passed over, and columns that it does not name come last.
    pub fn arrange(&mut self, columns: &[ArrangedColumn]) -> Response<M> {
        self.columns.arrange(columns);
        self.hand = None;
        Response::none().layout()
    }

    /// The row where the keyboard is; nothing when there are no rows.
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (self.selected < self.data.rows()).then_some(self.selected)
    }

    /// Every selected row, from the top, as ranges: of a million rows all may be.
    #[must_use]
    pub fn chosen(&self) -> Vec<Range<usize>> {
        match (&self.chosen, self.selected()) {
            (Some((picked, _)), Some(_)) => picked.ranges().to_vec(),
            (None, Some(row)) => Picked::between(row, row).ranges().to_vec(),
            (_, None) => Vec::new(),
        }
    }

    /// Selects a row, or the last there is, and brings it in sight. Sends no message.
    pub fn select(&mut self, row: usize) -> Response<M> {
        self.selected = row.min(self.data.rows().saturating_sub(1));
        if let Some(chosen) = &mut self.chosen {
            *chosen = (Picked::between(self.selected, self.selected), self.selected);
        }
        self.is_to_reveal = true;
        Response::none().layout()
    }

    fn is_chosen(&self, row: usize) -> bool {
        self.chosen.as_ref().map_or(row == self.selected, |(picked, _)| picked.has(row))
    }
}

/// Where things are.
impl<D: TableData, M: 'static> Table<D, M> {
    /// What the rows have, below the headings.
    fn body(&self) -> Rect {
        Rect::of(self.room).skip_top(self.head)
    }

    fn length(&self) -> i64 {
        i64::try_from(self.data.rows()).unwrap_or(i64::MAX).saturating_mul(self.row.into())
    }

    /// The row at this height in the view, or one past the last.
    fn row_at(&self, y: i32) -> usize {
        let down = i64::from(y.saturating_sub(self.head)).max(0);
        let down = self.scroll().position.saturating_add(down);
        let row = down.checked_div(self.row.into()).unwrap_or(0);
        usize::try_from(row).unwrap_or(0).min(self.data.rows())
    }

    fn in_sight(&self) -> Range<usize> {
        let body = self.body();
        if body.is_empty() || self.row <= 0 {
            return 0..0;
        }
        let last = self.row_at(body.bottom().saturating_sub(1));
        self.row_at(body.y())..last.saturating_add(1).min(self.data.rows())
    }

    /// Where a row is in the view, or far outside it.
    fn place(&self, row: usize) -> Rect {
        let top = i64::try_from(row).unwrap_or(i64::MAX).saturating_mul(self.row.into());
        let y = small(top.saturating_sub(self.scroll().position)).saturating_add(self.head);
        Rect::new(0, y, self.room.w(), self.row)
    }

    /// A distance from the left edge of the first column, for one in the view, and back.
    fn along(&self, x: i32) -> i64 {
        self.scroll_aside().position.saturating_add(x.into())
    }

    fn back(&self, along: i64) -> i32 {
        small(along.saturating_sub(self.scroll_aside().position))
    }

    fn heading(&self, placed: Placed) -> Rect {
        Rect::new(self.back(placed.left), 0, placed.width, self.head)
    }

    fn reveal(&mut self) {
        let start = i64::try_from(self.selected).unwrap_or(0).saturating_mul(self.row.into());
        let end = start.saturating_add(self.row.into());
        let page = i64::from(self.body().h());
        self.position = self.position.max(end.saturating_sub(page)).min(start);
        self.position = self.scroll().position;
    }

    /// Tells of the rows in sight if they are others than before.
    fn sighted(&mut self, response: Response<M>) -> Response<M> {
        let sight = self.in_sight();
        match &self.on_sight {
            Some(message) if sight != self.told_sight => {
                self.told_sight = sight.clone();
                response.message(message(sight))
            }
            _ => response,
        }
    }

    /// Finds the widths of columns that have none, by what is in sight.
    fn fit(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) {
        let to_fit = self.columns.to_fit();
        let sight = self.in_sight();
        for column in to_fit {
            let title = self.columns.get(column).map_or("", |column| &column.title);
            // With room for the arrow, which may come.
            let title = text.width(TextStyle::Regular, title).saturating_add(self.line);
            let grows = self.columns.get(column).is_some_and(|column| column.grows);
            let rows = if grows { 0 } else { FITTED };
            let widths = sight.clone().take(rows).map(|row| {
                let cell = self.data.cell(row, column);
                let before = cell.before(cx.theme.indicator.into());
                text.width(cell.style(), &cell.text).saturating_add(before)
            });
            let width = widths.max().unwrap_or(0).max(title);
            // And one for the line at its right.
            let width = width.saturating_add(ASIDE.saturating_mul(2)).saturating_add(1);
            self.columns.fit(column, width);
        }
    }
}

/// Where a turn of the wheel leads.
fn wheeled(amount: i32, scroll: Scroll) -> i64 {
    let by = i64::from(amount).checked_div(WHEEL).unwrap_or(0);
    scroll.clamp(scroll.position.saturating_add(by))
}

fn small(n: i64) -> i32 {
    i32::try_from(n).unwrap_or(if n < 0 { i32::MIN } else { i32::MAX })
}

impl<D: TableData, M: 'static> View<M> for Table<D, M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        self.room = cx.size;
        self.line = text.line_height(TextStyle::Regular).max(text.line_height(TextStyle::Bold));
        let around = PADDING.saturating_mul(2);
        self.row = self.line.saturating_add(around).max(self.least).max(1);
        let edges = i32::from(cx.theme.bevel).saturating_mul(2);
        self.head = self.line.saturating_add(around).saturating_add(edges);
        self.seen = None;
        if self.is_to_reveal {
            self.reveal();
        }
        // Of a table without rows the widths are found once it has some.
        if self.data.rows() > 0 && !self.body().is_empty() {
            self.fit(cx, text);
        }
        self.columns.place(self.room.w());
        self.sighted(Response::none())
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            axis: Axis::Vertical,
            length: self.length(),
            page: self.body().h().into(),
            step: self.row.into(),
            position: self.position,
        };
        Scroll { position: scroll.clamp(self.position), ..scroll }
    }

    fn scroll_aside(&self) -> Scroll {
        let scroll = Scroll {
            axis: Axis::Horizontal,
            length: self.columns.length(),
            page: self.room.w().into(),
            step: STEP_ASIDE,
            position: self.aside,
        };
        Scroll { position: scroll.clamp(self.aside), ..scroll }
    }

    fn pointer(&self, at: Point) -> Pointer {
        let is_border = match self.hand {
            Some(Hand::Border { .. }) => true,
            Some(Hand::Heading { .. } | Hand::Moving { .. }) => false,
            None => at.y < self.head && self.columns.border(self.along(at.x)).is_some(),
        };
        if is_border { Pointer::Sideways } else { Pointer::Arrow }
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        // The user goes on from where they are.
        self.is_to_reveal = false;
        self.take(cx, event)
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let body = self.body();
        painter.clipped(body, |painter| self.paint_rows(cx, painter));
        self.paint_headings(cx, painter);
    }
}

/// What the user does.
impl<D: TableData, M: 'static> Table<D, M> {
    fn take(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Pressed { at, button: Button::Left, count, .. } if at.y < self.head => {
                self.press_heading(at, count)
            }
            ViewEvent::Pressed { at, button: Button::Middle, .. } if at.y < self.head => {
                Response::none()
            }
            ViewEvent::Pressed { at, button: Button::Right, .. } if at.y < self.head => {
                self.heading_menu(at)
            }
            ViewEvent::Pressed { at, button, count, held } => self.press(at, button, count, held),
            ViewEvent::Moved { at, .. } => self.moved(cx, at),
            ViewEvent::Released { at, button: Button::Left } => self.released(at),
            ViewEvent::Cancelled => self.cancelled(),
            ViewEvent::Wheel { amount, .. } => self.scroll_to(wheeled(amount, self.scroll())),
            ViewEvent::WheelAside { amount, .. } => {
                self.scroll_aside_to(wheeled(amount, self.scroll_aside()))
            }
            ViewEvent::ScrollTo(position) => self.scroll_to(position),
            ViewEvent::ScrollAsideTo(position) => self.scroll_aside_to(position),
            // Enter held goes no further than the first.
            ViewEvent::Key(Key::Enter, held) if held.types() && cx.is_repeat => Response::none(),
            ViewEvent::Key(key, held) if held.types() => self.key(key, held),
            ViewEvent::Key(Key::Char('a'), held) if held.ctrl && !held.alt => self.all(),
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::Focus(_) => Response::none().redraw(),
            ViewEvent::Released { .. } | ViewEvent::Hover(_) | ViewEvent::Timer(_) => {
                Response::none()
            }
        }
    }

    fn scroll_to(&mut self, position: i64) -> Response<M> {
        self.position = position;
        self.sighted(Response::none().redraw())
    }

    fn scroll_aside_to(&mut self, position: i64) -> Response<M> {
        self.aside = position;
        Response::none().redraw()
    }

    fn arranged(&self) -> Response<M> {
        let response = Response::none().layout();
        self.on_arrange.iter().fold(response, |response, message| response.message(message()))
    }

    fn press_heading(&mut self, at: Point, count: u8) -> Response<M> {
        let along = self.along(at.x);
        // A press without a release before it may be of a device that was unplugged.
        self.hand = None;
        if let Some(placed) = self.columns.border(along) {
            let Placed { column, width, .. } = placed;
            if count == 2 {
                // As wide as it needs to be.
                self.columns.drag(column, None);
                return self.arranged();
            }
            let old = self.columns.width(column);
            self.hand = Some(Hand::Border { column, from: along, width, old });
            return Response::none().redraw();
        }
        let Some(Placed { column, .. }) = self.columns.at(along) else {
            return Response::none().redraw();
        };
        self.hand = Some(Hand::Heading { column, from: at.x, is_on: true });
        Response::none().redraw()
    }

    fn heading_menu(&self, at: Point) -> Response<M> {
        let Some(message) = &self.on_turn else {
            return Response::none();
        };
        let mut menu = Menu::new();
        for ArrangedColumn { column, is_shown, .. } in self.columns.arrangement() {
            let title = self.columns.get(column).map_or("", |column| &column.title);
            // The last has to stay.
            let can_turn = !is_shown || self.columns.placed().len() > 1;
            menu =
                menu.item(MenuItem::new(title, message(column)).check(is_shown).enabled(can_turn));
        }
        Response::none().menu(Rect::new(at.x, at.y, 1, 1), menu)
    }

    fn is_on_heading(&self, column: usize, at: Point) -> bool {
        let is_it = |placed: Placed| placed.column == column;
        (0..self.head).contains(&at.y) && self.columns.at(self.along(at.x)).is_some_and(is_it)
    }

    fn moved(&mut self, cx: &Context<'_>, at: Point) -> Response<M> {
        match self.hand {
            Some(Hand::Border { column, from, width, .. }) => {
                let by = small(self.along(at.x).saturating_sub(from));
                self.columns.drag(column, Some(width.saturating_add(by)));
                Response::none().layout()
            }
            Some(Hand::Heading { column, from, .. })
                if i64::from(at.x.abs_diff(from)) < i64::from(cx.drag_threshold)
                    || self.columns.placed().len() < 2 =>
            {
                let is_on = self.is_on_heading(column, at);
                self.hand = Some(Hand::Heading { column, from, is_on });
                Response::none().redraw()
            }
            Some(Hand::Heading { column, .. } | Hand::Moving { column, .. }) => {
                let slot = self.columns.slot(self.along(at.x));
                self.hand = Some(Hand::Moving { column, slot });
                Response::none().redraw()
            }
            None => Response::none(),
        }
    }

    fn released(&mut self, at: Point) -> Response<M> {
        match self.hand.take() {
            Some(Hand::Border { width, column, .. }) => {
                if self.columns.width(column) == Some(width) {
                    Response::none()
                } else {
                    self.arranged()
                }
            }
            Some(Hand::Moving { column, slot }) => {
                if self.columns.bring(column, slot) {
                    self.arranged()
                } else {
                    Response::none().redraw()
                }
            }
            Some(Hand::Heading { column, .. }) => {
                let response = Response::none().redraw();
                // Let go elsewhere, it was not meant.
                let is_there = self.is_on_heading(column, at);
                let sorts = self.columns.get(column).is_some_and(|column| column.sorts);
                match &self.on_sort {
                    Some(message) if is_there && sorts => response.message(message(column)),
                    _ => response,
                }
            }
            None => Response::none(),
        }
    }

    fn cancelled(&mut self) -> Response<M> {
        if let Some(Hand::Border { column, old, .. }) = self.hand.take() {
            self.columns.drag(column, old);
        }
        Response::none().layout()
    }

    fn press(&mut self, at: Point, button: Button, count: u8, held: Modifiers) -> Response<M> {
        let row = self.row_at(at.y);
        if row >= self.data.rows() || self.row <= 0 {
            return Response::none();
        }
        let key = self.data.key(row);
        // Of data that changed since, only what the user sees there was meant.
        if let Some((first, keys)) = &self.seen {
            let saw = row.checked_sub(*first).and_then(|at| keys.get(at)).copied().flatten();
            if key.is_none() || saw != key {
                return Response::none();
            }
        }
        if button == Button::Right {
            // The menu that follows is about what is selected.
            return if self.is_chosen(row) {
                Response::none()
            } else {
                self.choose(row, Modifiers::default())
            };
        }
        if button != Button::Left {
            return Response::none();
        }
        let before = self.clicked.replace((row, key));
        let response = self.choose(row, held);
        let is_same = before.is_some_and(|(old, old_key)| match (old_key, key) {
            (Some(old), Some(new)) => old == new,
            (None, _) | (_, None) => old == row,
        });
        let is_double = count == 2 && is_same && !held.ctrl && !held.shift;
        if is_double { self.activate(response, held) } else { response }
    }

    fn activate(&self, response: Response<M>, held: Modifiers) -> Response<M> {
        match (&self.on_activate, self.selected()) {
            (Some(message), Some(row)) => response.message(message(row, held)),
            _ => response,
        }
    }

    /// Selects a row as Ctrl and Shift say, and sends the message if that changed anything.
    fn choose(&mut self, row: usize, held: Modifiers) -> Response<M> {
        let before = (self.selected, self.chosen.clone());
        self.selected = row.min(self.data.rows().saturating_sub(1));
        let row = self.selected;
        if let Some((picked, from)) = &mut self.chosen {
            if held.shift {
                *picked = Picked::between(*from, row);
            } else {
                *from = row;
                if held.ctrl {
                    picked.turn(row);
                } else {
                    *picked = Picked::between(row, row);
                }
            }
        }
        self.reveal();
        self.tell(&before)
    }

    fn tell(&mut self, before: &(usize, Option<(Picked, usize)>)) -> Response<M> {
        let response = Response::none().redraw();
        let response = match &self.on_select {
            Some(message) if *before != (self.selected, self.chosen.clone()) => {
                response.message(message(self.selected))
            }
            _ => response,
        };
        self.sighted(response)
    }

    fn all(&mut self) -> Response<M> {
        let before = (self.selected, self.chosen.clone());
        let rows = self.data.rows();
        let Some((picked, _)) = &mut self.chosen else {
            return Response::unused();
        };
        *picked = Picked::of(0..rows);
        self.tell(&before)
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        let page = self.body().h().checked_div(self.row).unwrap_or(1).max(1);
        let page = usize::try_from(page).unwrap_or(1);
        let to = if key == Key::Up {
            self.selected.saturating_sub(1)
        } else if key == Key::Down {
            self.selected.saturating_add(1)
        } else if key == Key::PageUp {
            self.selected.saturating_sub(page)
        } else if key == Key::PageDown {
            self.selected.saturating_add(page)
        } else if key == Key::Home {
            0
        } else if key == Key::End {
            usize::MAX
        } else if key == Key::Enter && self.on_activate.is_some() {
            return self.activate(Response::none(), held);
        } else if matches!(key, Key::Left | Key::Right) {
            let scroll = self.scroll_aside();
            let by = if key == Key::Left { STEP_ASIDE.saturating_neg() } else { STEP_ASIDE };
            let to = scroll.clamp(scroll.position.saturating_add(by));
            // Of no use where there is nothing at the side.
            return if scroll.end() > 0 { self.scroll_aside_to(to) } else { Response::unused() };
        } else {
            return Response::unused();
        };
        self.choose(to, held)
    }
}

/// How it looks.
impl<D: TableData, M: 'static> Table<D, M> {
    fn paint_rows(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (theme, exposed) = (cx.theme, painter.exposed());
        if exposed.is_empty() {
            return;
        }
        if self.data.rows() == 0 {
            let width = painter.measure().width(TextStyle::Regular, &self.empty);
            let body = self.body();
            let at = Point::new(body.center(width), body.middle(self.line));
            painter.text(at, TextStyle::Regular, &self.empty, theme.text_on_view);
            return;
        }
        let first = self.row_at(exposed.y());
        let end = self.row_at(exposed.bottom().saturating_sub(1)).saturating_add(1);
        let (left, right) = (self.along(exposed.x()), self.along(exposed.right()));
        let columns: Vec<Placed> = self.columns.within(left, right).collect();
        for row in first..end.min(self.data.rows()) {
            let place = self.place(row);
            let (mut ink, mut behind) = (theme.text_on_view, theme.view);
            if self.is_chosen(row) {
                behind = if cx.focused { theme.selected } else { theme.selected_inactive };
                ink = theme.text_on_selected;
                painter.fill(place, behind);
            }
            for &placed in &columns {
                let room = Rect::new(self.back(placed.left), place.y(), placed.width, self.row);
                let is_right = self.columns.get(placed.column).is_some_and(|c| c.is_right);
                let cell = self.data.cell(row, placed.column);
                let ink = if cell.is_dim { ink.over(behind, 0xa0) } else { ink };
                self.paint_cell(cx, painter, room, &cell, (is_right, ink));
            }
            if row == self.selected && cx.focus_visible {
                painter.dotted(place, ink);
            }
        }
        // Between the columns, down to the end of the rows.
        let line = theme.text_on_view.over(theme.view, 0x30);
        let bottom = self.place(self.data.rows()).y().min(exposed.bottom());
        let height = bottom.saturating_sub(exposed.y());
        for placed in columns {
            let x = self.back(placed.right()).saturating_sub(1);
            painter.fill(Rect::new(x, exposed.y(), 1, height.max(0)), line);
        }
    }

    fn paint_cell(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        room: Rect,
        cell: &TableCell<'_>,
        (is_right, ink): (bool, Color),
    ) {
        let theme = cx.theme;
        // Not under the line at its right.
        let around = ASIDE.saturating_mul(2).saturating_add(1);
        let w = room.w().saturating_sub(around).max(0);
        let inside = Rect::new(room.x().saturating_add(ASIDE), room.y(), w, room.h());
        let before = cell.before(theme.indicator.into());
        let left = inside.w().saturating_sub(before).max(0);
        let text = painter.measure().cut(cell.style(), &cell.text, left);
        let width = painter.measure().width(cell.style(), &text);
        let free = if is_right { left.saturating_sub(width).max(0) } else { 0 };
        let mut x = inside.x().saturating_add(free);
        if cell.check.is_some() || cell.picture.is_some() {
            painter.clipped(inside, |painter| {
                if let Some(is_on) = cell.check {
                    let side = i32::from(theme.indicator);
                    let mark = Rect::new(x, inside.middle(side), side, side);
                    let fill = if is_on { theme.field } else { theme.face };
                    let edges = if is_on { theme.sunken() } else { theme.raised() };
                    painter.fill(mark, fill);
                    painter.edge(mark, edges, theme.bevel);
                    x = x.saturating_add(side).saturating_add(ASIDE);
                }
                if let Some(picture) = cell.picture {
                    painter.image(Point::new(x, inside.middle(picture.size().h())), picture);
                    x = x.saturating_add(picture.size().w()).saturating_add(ASIDE);
                }
            });
        }
        // A sign for what is left out may be wider than a very narrow column.
        painter.clipped(inside, |painter| {
            painter.text(Point::new(x, inside.middle(self.line)), cell.style(), &text, ink);
        });
    }

    fn paint_headings(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        let all = Rect::new(0, 0, self.room.w(), self.head);
        if painter.exposed().intersect(all).is_empty() {
            return;
        }
        painter.clipped(all, |painter| {
            painter.fill(all, theme.face);
            for &placed in self.columns.placed() {
                let place = self.heading(placed);
                if !place.intersect(painter.exposed()).is_empty() {
                    self.paint_heading(cx, painter, placed, place);
                }
            }
            // What is beside them is of the same kind, and has nothing to press.
            let end = self.back(self.columns.length());
            let rest = all.skip_left(end.max(0));
            painter.edge(rest, theme.raised(), theme.bevel);
            if let Some(Hand::Moving { slot, .. }) = self.hand {
                let x = self.back(self.columns.line(slot)).min(self.room.w().saturating_sub(2));
                painter.fill(Rect::new(x.max(0), 0, 2, self.head), theme.text);
            }
        });
    }

    fn paint_heading(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        placed: Placed,
        place: Rect,
    ) {
        let theme = cx.theme;
        let Some(column) = self.columns.get(placed.column) else {
            return;
        };
        // One that can be pressed goes in, and only while the pointer is on it, as a button does.
        let is_held = match self.hand {
            Some(Hand::Heading { column, is_on, .. }) => column == placed.column && is_on,
            Some(Hand::Moving { column, .. }) => column == placed.column,
            Some(Hand::Border { .. }) | None => false,
        };
        let is_in = is_held && (column.sorts || matches!(self.hand, Some(Hand::Moving { .. })));
        let (fill, edges, ink) = if is_in {
            (theme.active, theme.sunken(), theme.text_on_active)
        } else {
            (theme.face, theme.raised(), theme.text)
        };
        painter.fill(place, fill);
        painter.edge(place, edges, theme.bevel);
        let w = place.w().saturating_sub(ASIDE.saturating_mul(2)).max(0);
        let mut inside = Rect::new(place.x().saturating_add(ASIDE), place.y(), w, place.h());
        if let Some((_, is_down)) = self.sorted.filter(|sorted| sorted.0 == placed.column) {
            let side = self.line.min(inside.w());
            let left = inside.w().saturating_sub(side);
            let sign = inside.skip_left(left);
            painter.arrow(sign, Axis::Vertical, is_down, ink);
            inside = Rect::new(inside.x(), inside.y(), left, inside.h());
        }
        let text = painter.measure().cut(TextStyle::Regular, &column.title, inside.w());
        let width = painter.measure().width(TextStyle::Regular, &text);
        let free = if column.is_right { inside.w().saturating_sub(width).max(0) } else { 0 };
        let at = Point::new(inside.x().saturating_add(free), inside.middle(self.line));
        painter.clipped(inside, |painter| painter.text(at, TextStyle::Regular, &text, ink));
    }
}

/// What a table draws and other views have no need of.
impl Painter<'_> {
    fn edge(&mut self, rect: Rect, edges: paranoid_ui_base::Edges, width: u8) {
        self.canvas.thick_bevel(self.placed(rect), edges, width);
    }

    fn arrow(&mut self, rect: Rect, axis: Axis, forward: bool, ink: Color) {
        arrow(self.canvas, self.placed(rect), axis, forward, ink);
    }
}
