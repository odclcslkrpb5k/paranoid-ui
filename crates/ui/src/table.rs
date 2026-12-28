//! Rows and columns to read. The application keeps the data, and the table asks for the cells in sight and for no
//! others, so a million rows cost what a screenful does. It is a `View` like any other: add it with `Ui::add_view`, and
//! change it with `Ui::update_view`.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Image, Modifiers, Point, Pointer, Rect, Size};

pub use self::columns::{ArrangedColumn, TableColumn};
use self::columns::{Columns, Placed};
use self::order::Order;
pub use self::order::SortKey;
pub use self::pager::{Pager, Pages, Paging};
use self::picked::Picked;
pub use self::sheet::{CellRange, Sheet, SheetData, SheetEdit};
pub use self::tree::{Tree, TreeNode};
use crate::view::{Axis, Context, Measure, Painter, Response, Scroll, TextStyle, View, ViewEvent};

mod columns;
mod input;
mod nodes;
mod order;
mod pager;
mod paint;
mod picked;
mod sheet;
mod tree;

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

    /// What a table that sorts by itself goes by. Without this it is what the cell shows: its text, or its check mark.
    /// Give a number where the text is one with a point, a unit or a sign, and a date as an integer.
    fn sort_key(&self, row: usize, column: usize) -> SortKey<'_> {
        let cell = self.cell(row, column);
        match cell.check {
            _ if !cell.text.is_empty() => SortKey::Text(cell.text),
            Some(is_on) => SortKey::Integer(is_on.into()),
            None => SortKey::Nothing,
        }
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
    /// Of a row in a tree.
    branch: Option<Branch>,
}

/// Where a row is in a tree.
#[derive(Clone, Copy, Debug)]
struct Branch {
    /// How many it is below.
    depth: usize,
    /// Whether it is open, if there is anything to open.
    is_open: Option<bool>,
}

impl Branch {
    /// How far from the left its sign is, which is `mark` wide.
    fn left(self, mark: i32) -> i32 {
        i32::try_from(self.depth).unwrap_or(i32::MAX).saturating_mul(mark.saturating_add(ASIDE))
    }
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

    /// Where the sign is that opens it and closes it, in the room that `room_in` gives.
    fn sign(&self, inside: Rect, mark: i32) -> Option<Rect> {
        let branch = self.branch.filter(|branch| branch.is_open.is_some())?;
        let x = inside.x().saturating_add(branch.left(mark));
        Some(Rect::new(x, inside.middle(mark), mark, mark))
    }

    const fn style(&self) -> TextStyle {
        if self.is_bold { TextStyle::Bold } else { TextStyle::Regular }
    }

    /// The room before the text, with what is between.
    fn before(&self, mark: i32) -> i32 {
        let part = |width: i32| width.saturating_add(ASIDE);
        let check = self.check.map_or(0, |_| part(mark));
        let branch = self.branch.map_or(0, |branch| branch.left(mark).saturating_add(part(mark)));
        branch
            .saturating_add(check)
            .saturating_add(self.picture.map_or(0, |picture| part(picture.size().w())))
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

/// Asks for the menu of a row: its number, and where in the view to open it.
type OnMenu<M> = Box<dyn Fn(usize, Rect) -> M>;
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
/// A click on the heading of a column that `sorts` sorts the rows by it, and another click the other way round. That shows
/// the rows in another order, and leaves the data as it is: every row number here is one of the data's.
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
    /// How the rows are sorted, if the table does that. What follows here counts places: the first row shown is in place 0,
    /// whichever row of the data that is.
    order: Option<Order>,
    /// With pages: how many rows each has, and the one shown.
    paging: Option<usize>,
    page: usize,
    /// Where the keyboard is.
    selected: usize,
    /// The heading that has the keyboard instead, by its column.
    at_heading: Option<usize>,
    /// With `several`: all that are selected, and the place that Shift selects from.
    chosen: Option<(Picked, usize)>,
    position: i64,
    aside: i64,
    room: Size,
    line: i32,
    /// The height of a row, and the least that was asked for.
    line_step: i32,
    least: i32,
    /// The height of the headings: none if there are to be none.
    head: i32,
    has_headings: bool,
    /// The side of a check mark, as the theme has it.
    mark: i32,
    /// By which column the rows are sorted, and whether from the largest down.
    sorted: Option<(usize, bool)>,
    empty: String,
    on_select: Option<OnNumber<M>>,
    on_activate: Option<OnActivate<M>>,
    on_menu: Option<OnMenu<M>>,
    on_sort: Option<OnNumber<M>>,
    on_turn: Option<OnNumber<M>>,
    on_arrange: Option<Box<dyn Fn() -> M>>,
    on_sight: Option<OnSight<M>>,
    on_page: Option<OnNumber<M>>,
    told_sight: Range<usize>,
    hand: Option<Hand>,
    /// The place last clicked on, and what was there.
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
            order: None,
            paging: None,
            page: 0,
            selected: 0,
            at_heading: None,
            chosen: None,
            position: 0,
            aside: 0,
            room: Size::default(),
            line: 0,
            line_step: 0,
            least: 0,
            head: 0,
            has_headings: true,
            mark: 0,
            sorted: None,
            empty: String::new(),
            on_select: None,
            on_activate: None,
            on_menu: None,
            on_sort: None,
            on_turn: None,
            on_arrange: None,
            on_sight: None,
            on_page: None,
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

    /// Leaves out the headings, and with them all that is done there.
    #[must_use]
    pub const fn without_headings(mut self) -> Self {
        self.has_headings = false;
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

    /// The message that asks for the menu of a row, by the right button or the menu key, with where to open it: for
    /// `Ui::open_menu_by`. The row is selected by then. With `several` the menu is about all that `chosen` says, for a press on one
    /// of those leaves them so.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(usize, Rect) -> M + 'static) -> Self {
        self.on_menu = Some(Box::new(message));
        self
    }

    /// Has the application sort, for data that it does not have all of: a query, say. The message is for a click on the
    /// heading of a column that `sorts`. Sort with `change`, and say so with `sort_by`.
    #[must_use]
    pub fn on_sort(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_sort = Some(Box::new(message));
        self
    }

    /// Shows this many rows at a time, one page after another. `show_page` turns to another, and a `Pager` has the buttons
    /// for it. For what people count in pages, such as results: a table without pages is as fast.
    #[must_use]
    pub fn pages_of(mut self, rows: usize) -> Self {
        self.paging = Some(rows.max(1));
        self
    }

    /// The message when the user has turned to another page by the keyboard: Page Down on the last row of one, and Page Up
    /// on the first. It is for whatever shows the number.
    #[must_use]
    pub fn on_page(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_page = Some(Box::new(message));
        self
    }

    /// Gives the headings a menu of all columns at the right button. The message is for the one chosen, to be
    /// shown or hidden: answer with `turn_column`.
    #[must_use]
    pub fn on_turn_column(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_turn = Some(Box::new(message));
        self
    }

    /// The message when the user has moved a column, changed its width, or had the table sort, for `arrangement` and
    /// `sorted` to be kept.
    #[must_use]
    pub fn on_arrange(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_arrange = Some(Box::new(message));
        self
    }

    /// The message when other rows came in sight, for data that has to be fetched first. Not for a table that sorts by
    /// itself, which has to have it all.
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
            let keys = sight.clone().map(|place| self.key_at(place)).collect();
            self.seen = Some((sight.start, keys));
        }
        let is_to_sort = self.sorted.is_some() && self.on_sort.is_none();
        if self.order.is_none() && !is_to_sort && self.key_at(self.selected).is_none() {
            // The places are the rows' numbers and stay so, and there is nothing else to go by.
            change(&mut self.data);
            if let Some((picked, _)) = &mut self.chosen {
                picked.cut(self.data.rows());
            }
            return self.settle();
        }
        let of = |place: usize| self.row(place).map(|row| (row, self.data.key(row)));
        let selected = of(self.selected);
        let chosen = self.chosen.as_ref().map(|(picked, from)| {
            let places = picked.ranges().iter().cloned().flatten();
            (places.filter_map(of).collect::<Vec<_>>(), of(*from))
        });
        change(&mut self.data);
        self.resort();
        let find = |(row, key): (usize, Option<u64>)| {
            self.place(key.map_or(Some(row), |key| self.data.find(key))?)
        };
        // One that is gone leaves the keyboard where it was.
        let new = selected.and_then(find).unwrap_or(self.selected);
        let chosen = chosen.map(|(rows, from)| {
            let picked = Picked::from_rows(rows.into_iter().filter_map(find).collect());
            (picked, from.and_then(find).unwrap_or(new))
        });
        (self.selected, self.chosen) = (new, chosen);
        self.settle()
    }

    /// Works out the order anew, if the table has one of its own.
    fn resort(&mut self) {
        let sorted = self.sorted.filter(|_| self.on_sort.is_none());
        self.order = sorted.map(|(column, is_down)| Order::new(&self.data, column, is_down));
    }

    /// After other rows: nothing is left that points behind the last.
    fn settle(&mut self) -> Response<M> {
        let last = self.data.rows().saturating_sub(1);
        self.selected = self.selected.min(last);
        if let Some((_, from)) = &mut self.chosen {
            *from = last.min(*from);
        }
        self.page = self.page.min(self.pages().count().saturating_sub(1));
        Response::none().layout()
    }

    /// Sorts by a column, from the largest down if that is said, or by none. With `on_sort` it only shows that the
    /// application has done so.
    pub fn sort_by(&mut self, column: Option<(usize, bool)>) -> Response<M> {
        self.sorted = column;
        if self.on_sort.is_some() {
            return Response::none().redraw();
        }
        self.change(|_| {})
    }

    /// By which column the rows are sorted, and whether from the largest down.
    #[must_use]
    pub const fn sorted(&self) -> Option<(usize, bool)> {
        self.sorted
    }

    /// Which page is shown, and of how many. A table without pages is one page.
    #[must_use]
    pub fn pages(&self) -> Pages {
        let rows = self.data.rows();
        Pages::new(self.page, self.paging.unwrap_or(rows), rows)
    }

    /// Turns to a page, or to the last there is, and shows its first rows. What is selected stays so, and the next key goes
    /// on from the page shown.
    pub fn show_page(&mut self, page: usize) -> Response<M> {
        let page = page.min(self.pages().count().saturating_sub(1));
        if page == self.page {
            return Response::none();
        }
        (self.page, self.position, self.is_to_reveal) = (page, 0, false);
        self.hand = None;
        Response::none().layout()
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
        self.row(self.selected)
    }

    /// Every selected row, on whatever page, as ranges in the order of the data: of a million rows all may be.
    #[must_use]
    pub fn chosen(&self) -> Vec<Range<usize>> {
        let Some((picked, _)) = &self.chosen else {
            let rows = self.selected().into_iter().collect();
            return Picked::from_rows(rows).ranges().to_vec();
        };
        if self.order.is_none() {
            return picked.ranges().to_vec();
        }
        let places = picked.ranges().iter().cloned().flatten();
        Picked::from_rows(places.filter_map(|place| self.row(place)).collect()).ranges().to_vec()
    }

    /// Selects a row, or the last there is, and brings it in sight. Sends no message.
    pub fn select(&mut self, row: usize) -> Response<M> {
        let row = row.min(self.data.rows().saturating_sub(1));
        self.selected = self.place(row).unwrap_or(0);
        if let Some(chosen) = &mut self.chosen {
            let end = self.selected.saturating_add(1).min(self.data.rows());
            *chosen = (Picked::of(self.selected..end), self.selected);
        }
        self.at_heading = None;
        self.is_to_reveal = true;
        Response::none().layout()
    }

    fn is_chosen(&self, place: usize) -> bool {
        self.chosen.as_ref().map_or(place == self.selected, |(picked, _)| picked.has(place))
    }
}

/// Where things are.
impl<D: TableData, M: 'static> Table<D, M> {
    /// The row of the data in a place.
    fn row(&self, place: usize) -> Option<usize> {
        match &self.order {
            Some(order) => order.row(place),
            None => (place < self.data.rows()).then_some(place),
        }
    }

    /// The place that a row of the data has.
    fn place(&self, row: usize) -> Option<usize> {
        match &self.order {
            Some(order) => order.place(row),
            None => (row < self.data.rows()).then_some(row),
        }
    }

    fn key_at(&self, place: usize) -> Option<u64> {
        self.data.key(self.row(place)?)
    }

    fn cell_at(&self, place: usize, column: usize) -> TableCell<'_> {
        self.row(place).map_or_else(TableCell::default, |row| self.data.cell(row, column))
    }

    /// The places on the page shown: all of them without pages.
    fn window(&self) -> Range<usize> {
        match self.paging {
            Some(_) => self.pages().rows(),
            None => 0..self.data.rows(),
        }
    }

    /// What the rows have, below the headings.
    fn body(&self) -> Rect {
        Rect::of(self.room).skip_top(self.head)
    }

    fn length(&self) -> i64 {
        i64::try_from(self.window().len()).unwrap_or(i64::MAX).saturating_mul(self.line_step.into())
    }

    /// The place at this height in the view, or one past the last.
    fn place_at(&self, y: i32) -> usize {
        let window = self.window();
        let down = i64::from(y.saturating_sub(self.head)).max(0);
        let down = self.scroll().position.saturating_add(down);
        let line = down.checked_div(self.line_step.into()).unwrap_or(0);
        window.start.saturating_add(usize::try_from(line).unwrap_or(0)).min(window.end)
    }

    fn in_sight(&self) -> Range<usize> {
        let body = self.body();
        if body.is_empty() || self.line_step <= 0 {
            return 0..0;
        }
        let last = self.place_at(body.bottom().saturating_sub(1));
        self.place_at(body.y())..last.saturating_add(1).min(self.window().end)
    }

    /// How far below the first of its page a place is.
    fn top(&self, place: usize) -> i64 {
        let of = |place: usize| i64::try_from(place).unwrap_or(i64::MAX);
        of(place).saturating_sub(of(self.window().start)).saturating_mul(self.line_step.into())
    }

    /// Where a place is in the view, or far outside it.
    fn rect(&self, place: usize) -> Rect {
        let top = self.top(place).saturating_sub(self.scroll().position);
        Rect::new(0, small(top).saturating_add(self.head), self.room.w(), self.line_step)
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

    /// The place whose sign to open and close is at a point of the view, or as good as.
    fn sign_at(&self, at: Point) -> Option<usize> {
        let placed = self.columns.at(self.along(at.x)).filter(|_| at.y >= self.head)?;
        let place = Some(self.place_at(at.y)).filter(|&place| place < self.window().end)?;
        let row = self.rect(place);
        let room = Rect::new(self.back(placed.left), row.y(), placed.width, row.h());
        let inside = room_in(room);
        let sign = self.cell_at(place, placed.column).sign(inside, self.mark)?;
        // As high as the row, and a little wider: a small thing to hit.
        let reach = ASIDE / 2;
        let x = sign.x().saturating_sub(reach);
        let w = sign.w().saturating_add(ASIDE).min(inside.right().saturating_sub(x));
        Rect::new(x, row.y(), w, row.h()).contains(at).then_some(place)
    }

    /// Whether what is in a place is what the user sees there: the data may have changed since it was drawn.
    fn is_as_seen(&self, place: usize) -> bool {
        self.seen.as_ref().is_none_or(|(first, keys)| {
            let saw = place.checked_sub(*first).and_then(|at| keys.get(at)).copied().flatten();
            saw.is_some() && saw == self.key_at(place)
        })
    }

    /// Brings the selected row in sight, and its page before that.
    fn reveal(&mut self) {
        if let Some(rows) = self.paging {
            self.page = self.selected.checked_div(rows).unwrap_or(0);
        }
        let start = self.top(self.selected);
        let end = start.saturating_add(self.line_step.into());
        let page = i64::from(self.body().h());
        self.position = self.position.max(end.saturating_sub(page)).min(start);
        self.position = self.scroll().position;
    }

    /// Tells of the rows in sight if they are others than before.
    fn sighted(&mut self, response: Response<M>) -> Response<M> {
        let sight = self.in_sight();
        match &self.on_sight {
            Some(message) if self.order.is_none() && sight != self.told_sight => {
                self.told_sight = sight.clone();
                response.message(message(sight))
            }
            _ => response,
        }
    }

    /// Finds the widths of columns that have none, by what is in sight.
    fn fit(&mut self, text: &mut Measure<'_>) {
        let to_fit = self.columns.to_fit();
        let sight = self.in_sight();
        for column in to_fit {
            let title = self.columns.get(column).map_or("", |column| &column.title);
            // With room for the arrow, which may come.
            let title = text.width(TextStyle::Regular, title).saturating_add(self.line);
            let grows = self.columns.get(column).is_some_and(|column| column.grows);
            let rows = if grows { 0 } else { FITTED };
            let widths = sight.clone().take(rows).map(|place| {
                let cell = self.cell_at(place, column);
                text.width(cell.style(), &cell.text).saturating_add(cell.before(self.mark))
            });
            let width = widths.max().unwrap_or(0).max(title);
            // And one for the line at its right.
            let width = width.saturating_add(ASIDE.saturating_mul(2)).saturating_add(1);
            self.columns.fit(column, width);
        }
    }

    /// The part of a heading's room for its title: all but that for the arrow.
    fn title_room(&self, placed: Placed) -> Rect {
        let inside = room_in(self.heading(placed));
        let is_sorted = self.sorted.is_some_and(|sorted| sorted.0 == placed.column);
        let sign = if is_sorted { self.line.min(inside.w()) } else { 0 };
        Rect::new(inside.x(), inside.y(), inside.w().saturating_sub(sign), inside.h())
    }
}

/// The room for what is in a cell or a heading, which has this rectangle.
fn room_in(rect: Rect) -> Rect {
    // Not under the line at its right.
    let around = ASIDE.saturating_mul(2).saturating_add(1);
    let w = rect.w().saturating_sub(around).max(0);
    Rect::new(rect.x().saturating_add(ASIDE), rect.y(), w, rect.h())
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
        (self.room, self.mark) = (cx.size, cx.theme.indicator.into());
        self.line = text.line_height(TextStyle::Regular).max(text.line_height(TextStyle::Bold));
        let around = PADDING.saturating_mul(2);
        self.line_step = self.line.saturating_add(around).max(self.least).max(1);
        let edges = i32::from(cx.theme.bevel).saturating_mul(2);
        let head = self.line.saturating_add(around).saturating_add(edges);
        self.head = if self.has_headings { head } else { 0 };
        self.seen = None;
        if self.is_to_reveal {
            self.reveal();
        }
        // Of a table without rows the widths are found once it has some.
        if self.data.rows() > 0 && !self.body().is_empty() {
            self.fit(text);
        }
        self.columns.place(self.room.w());
        self.sighted(Response::none())
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            axis: Axis::Vertical,
            length: self.length(),
            page: self.body().h().into(),
            step: self.line_step.into(),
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

    /// The whole of a text that is cut.
    fn tip_measured(&self, at: Point, text: &mut Measure<'_>) -> Option<(Rect, String)> {
        let placed = self.columns.at(self.along(at.x)).filter(|_| self.hand.is_none())?;
        if at.y < self.head {
            let title = &self.columns.get(placed.column)?.title;
            let is_cut = text.width(TextStyle::Regular, title) > self.title_room(placed).w();
            return is_cut.then(|| (self.heading(placed), title.clone()));
        }
        let place = Some(self.place_at(at.y)).filter(|&place| place < self.window().end)?;
        let row = self.rect(place);
        let rect = Rect::new(self.back(placed.left), row.y(), placed.width, row.h());
        let cell = self.cell_at(place, placed.column);
        let room = room_in(rect).w().saturating_sub(cell.before(self.mark));
        let is_cut = text.width(cell.style(), &cell.text) > room;
        is_cut.then(|| (rect.intersect(self.body()), cell.text.into_owned()))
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
