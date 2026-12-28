//! Cells to select and to type in. As in a `Table` the application keeps the data, and is asked for the cells in sight and no others.
//! `docs/sheet.md` says what it does and what it leaves to a spreadsheet.

use std::borrow::Cow;
use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Got, Point, Pointer, Rect, Size};

pub use self::cells::CellRange;
use self::cells::{Cell, Selected};
pub use self::edit::SheetEdit;
use self::edit::Typed;
use super::columns::{Columns, Placed};
use super::{ASIDE, ArrangedColumn, FITTED, PADDING, TableColumn, TableData, room_in, small};
use crate::view::{Axis, Context, Measure, Painter, Response, Scroll, TextStyle, View, ViewEvent};
use crate::writing::{Composed, Written};

mod cells;
mod edit;
mod exchange;
mod input;
mod paint;

/// What stays in sight must leave so much to be scrolled, in pixels.
const LEFT_OVER: i32 = 40;

/// What a `Sheet` shows. All that it asks beside `TableData` has an answer already.
pub trait SheetData: TableData {
    /// The text of a cell as it is edited and copied. Without this it is what the cell shows. A cell that shows "1,234.50" may be edited
    /// as "1234.5", or as the formula that it comes from.
    fn text(&self, row: usize, column: usize) -> Cow<'_, str> {
        self.cell(row, column).text
    }

    /// Whether the user can type in it. Nowhere, without this.
    fn can_edit(&self, _row: usize, _column: usize) -> bool {
        false
    }

    /// What stands before a row. Without this it is its number, counted from 1.
    fn row_title(&self, row: usize) -> Cow<'_, str> {
        row.saturating_add(1).to_string().into()
    }
}

type OnCell<M> = Box<dyn Fn(usize, usize) -> M>;
type OnMenu<M> = Box<dyn Fn(usize, usize, Rect) -> M>;

/// What the left button is held on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hand {
    /// It selects cells, rows or columns.
    Selecting,
    /// It selects in the text that is being typed.
    Typing,
    /// The right border of a column that was so wide.
    Border { column: usize, from: i64, width: i32, old: Option<i32> },
}

/// Rows and columns of cells, with a cell where the keyboard is and ranges that are selected. Rows and columns have headings, which select all
/// of one, and the first of both can stay in sight while the rest scrolls.
///
/// ```
/// use std::borrow::Cow;
/// use paranoid_ui::{Response, Sheet, SheetData, SheetEdit, TableCell, TableColumn, TableData};
///
/// struct Prices(Vec<[String; 3]>);
///
/// impl TableData for Prices {
///     fn rows(&self) -> usize {
///         self.0.len()
///     }
///
///     fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
///         self.0.get(row).and_then(|row| row.get(column)).map_or_else(TableCell::default, |text| text.as_str().into())
///     }
/// }
///
/// impl SheetData for Prices {
///     fn can_edit(&self, _row: usize, _column: usize) -> bool {
///         true
///     }
/// }
///
/// enum Message {
///     Edited(SheetEdit),
/// }
///
/// let data = Prices(vec![Default::default(); 100]);
/// let sheet = Sheet::new(TableColumn::lettered(3), data).keep_rows(1).on_edit(Message::Edited);
///
/// /// For `Message::Edited`, with `Ui::update_view`. What is not taken over stays as it was.
/// fn edited(sheet: &mut Sheet<Prices, Message>, edit: &SheetEdit) -> Response<Message> {
///     sheet.change(|data| {
///         edit.each(|row, column, text| {
///             if let Some(cell) = data.0.get_mut(row).and_then(|row| row.get_mut(column)) {
///                 *cell = text.to_owned();
///             }
///         });
///     })
/// }
/// ```
pub struct Sheet<D, M> {
    data: D,
    columns: Columns,
    count: usize,
    selected: Selected,
    /// What is typed in the cell where the keyboard is.
    typed: Option<Typed>,
    /// The column that the user has come from with Tab, for Enter to go back to.
    tabbed_from: Option<usize>,
    /// How many of the first rows and columns are to stay in sight.
    kept: Cell,
    position: i64,
    aside: i64,
    room: Size,
    line: i32,
    line_step: i32,
    least: i32,
    head: i32,
    /// The room for the titles of the rows.
    side: i32,
    has_row_titles: bool,
    mark: i32,
    hand: Option<Hand>,
    is_to_reveal: bool,
    /// The far end of the newest range is to be in sight, and not its first cell.
    is_at_head: bool,
    told_sight: Range<usize>,
    on_select: Option<Box<dyn Fn() -> M>>,
    on_activate: Option<OnCell<M>>,
    on_menu: Option<OnMenu<M>>,
    on_edit: Option<Box<dyn Fn(SheetEdit) -> M>>,
    on_arrange: Option<Box<dyn Fn() -> M>>,
    on_sight: Option<Box<dyn Fn(Range<usize>) -> M>>,
}

impl<D, M> fmt::Debug for Sheet<D, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sheet").field("selected", &self.selected.cursor()).finish_non_exhaustive()
    }
}

impl<D: SheetData, M: 'static> Sheet<D, M> {
    /// The columns stay in this order. The user can make them wider, but not move or hide them, and `sorts` does nothing here.
    #[must_use]
    pub fn new(columns: Vec<TableColumn>, data: D) -> Self {
        let count = columns.len();
        let mut selected = Selected::default();
        selected.resize((data.rows(), count));
        Self {
            data,
            columns: Columns::new(columns),
            count,
            selected,
            typed: None,
            tabbed_from: None,
            kept: (0, 0),
            position: 0,
            aside: 0,
            room: Size::default(),
            line: 0,
            line_step: 0,
            least: 0,
            head: 0,
            side: 0,
            has_row_titles: true,
            mark: 0,
            hand: None,
            is_to_reveal: false,
            is_at_head: false,
            told_sight: 0..0,
            on_select: None,
            on_activate: None,
            on_menu: None,
            on_edit: None,
            on_arrange: None,
            on_sight: None,
        }
    }

    /// The first rows stay in sight, whatever scrolls: titles that belong to the data. In a window too low for that they scroll with the rest.
    #[must_use]
    pub const fn keep_rows(mut self, rows: usize) -> Self {
        self.kept.0 = rows;
        self
    }

    /// The same for the first columns.
    #[must_use]
    pub const fn keep_columns(mut self, columns: usize) -> Self {
        self.kept.1 = columns;
        self
    }

    /// Without the titles of the rows, and so without a place to select all of one with the mouse.
    #[must_use]
    pub const fn without_row_titles(mut self) -> Self {
        self.has_row_titles = false;
        self
    }

    /// Each row is at least so high, in pixels.
    #[must_use]
    pub const fn row_height(mut self, height: i32) -> Self {
        self.least = height;
        self
    }

    /// The message when the user selects something else, or goes to another cell. `cursor` and `selected` say what it is now.
    #[must_use]
    pub fn on_select(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_select = Some(Box::new(message));
        self
    }

    /// The message of a double click or Enter on a cell that cannot be typed in.
    #[must_use]
    pub fn on_activate(mut self, message: impl Fn(usize, usize) -> M + 'static) -> Self {
        self.on_activate = Some(Box::new(message));
        self
    }

    /// The message of the right button or the Menu key, with the cell and the part of the view that the menu belongs to. Answer with
    /// `Ui::open_menu_by`. What is selected is what it is about.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(usize, usize, Rect) -> M + 'static) -> Self {
        self.on_menu = Some(Box::new(message));
        self
    }

    /// The message when the user has changed cells: typed, pasted, filled or emptied. The sheet does not change the data itself, so an application that does
    /// nothing has refused it. Without this nothing can be typed.
    #[must_use]
    pub fn on_edit(mut self, message: impl Fn(SheetEdit) -> M + 'static) -> Self {
        self.on_edit = Some(Box::new(message));
        self
    }

    /// The message when the user has made a column wider or narrower. `arrangement` has the widths.
    #[must_use]
    pub fn on_arrange(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_arrange = Some(Box::new(message));
        self
    }

    /// The message when other rows come in sight, for data that takes time. Rows that are kept in sight are not told.
    #[must_use]
    pub fn on_sight(mut self, message: impl Fn(Range<usize>) -> M + 'static) -> Self {
        self.on_sight = Some(Box::new(message));
        self
    }

    #[must_use]
    pub const fn data(&self) -> &D {
        &self.data
    }

    /// Changes the data. What is selected stays so by its rows and columns. Sends no message.
    pub fn change(&mut self, change: impl FnOnce(&mut D)) -> Response<M> {
        change(&mut self.data);
        let cell = self.selected.cursor();
        self.selected.resize((self.data.rows(), self.count));
        if cell != self.selected.cursor() {
            // It was typed for a cell that is gone.
            self.typed = None;
        }
        Response::none().layout()
    }

    /// The cell where the keyboard is, as its row and its column.
    #[must_use]
    pub fn cursor(&self) -> Option<(usize, usize)> {
        let cell = self.selected.cursor();
        (cell.0 < self.data.rows() && cell.1 < self.count).then_some(cell)
    }

    /// All that is selected, oldest first. Ranges may overlap.
    #[must_use]
    pub fn selected(&self) -> Vec<CellRange> {
        self.selected.ranges().collect()
    }

    /// Selects a range, or a single cell, and brings its first cell in sight. Sends no message, and what was being typed is dropped.
    pub fn select(&mut self, range: &CellRange) -> Response<M> {
        self.typed = None;
        self.selected.set(range);
        (self.is_to_reveal, self.is_at_head) = (true, false);
        Response::none().layout()
    }

    /// The columns with their widths.
    #[must_use]
    pub fn arrangement(&self) -> Vec<ArrangedColumn> {
        self.columns.arrangement()
    }

    /// Has the columns as wide as they were. All are shown, in the order that they were given.
    pub fn arrange(&mut self, columns: &[ArrangedColumn]) -> Response<M> {
        for one in columns {
            self.columns.set_width(one.column, one.width);
        }
        self.hand = None;
        Response::none().layout()
    }

    fn told(&self, response: Response<M>) -> Response<M> {
        self.on_select.iter().fold(response, |response, message| response.message(message()))
    }
}

/// Where things are.
impl<D: SheetData, M: 'static> Sheet<D, M> {
    /// What the cells have, beside the titles and below the headings.
    fn body(&self) -> Rect {
        Rect::of(self.room).skip_top(self.head).skip_left(self.side)
    }

    /// How many rows stay in sight, and their height.
    fn kept_rows(&self) -> (usize, i32) {
        let rows = self.kept.0.min(self.data.rows());
        let height = i32::try_from(rows).unwrap_or(i32::MAX).saturating_mul(self.line_step.max(1));
        let has_room = height <= self.body().h().saturating_sub(LEFT_OVER);
        if has_room { (rows, height) } else { (0, 0) }
    }

    /// How many columns stay in sight, and their width.
    fn kept_columns(&self) -> (usize, i32) {
        let columns = self.kept.1.min(self.count);
        let last = columns.checked_sub(1).and_then(|last| self.columns.placed().get(last));
        let width = last.map_or(0, |placed| small(placed.right()));
        let has_room = width <= self.body().w().saturating_sub(LEFT_OVER);
        if has_room { (columns, width) } else { (0, 0) }
    }

    fn top(&self, row: usize) -> i64 {
        i64::try_from(row).unwrap_or(i64::MAX).saturating_mul(self.line_step.into())
    }

    /// The rows that a part of the view shows, from one height to another below the headings: those that stay, and those that scroll.
    fn rows_within(&self, from: i32, to: i32) -> [Range<usize>; 2] {
        let (kept, height) = self.kept_rows();
        let rows = self.data.rows();
        let row = |along: i64| {
            let row = along.max(0).checked_div(self.line_step.into()).unwrap_or(0);
            usize::try_from(row).unwrap_or(usize::MAX)
        };
        let end = |y: i32| row(i64::from(y).saturating_sub(1)).saturating_add(1);
        let staying =
            if from < height && to > 0 { row(from.into())..end(to).min(kept) } else { 0..0 };
        if to <= height || self.line_step <= 0 {
            return [staying, 0..0];
        }
        let position = self.scroll().position;
        let first = row(position.saturating_add(from.max(height).into())).max(kept);
        let last = row(position.saturating_add(to.into()).saturating_sub(1));
        [staying, first.min(rows)..last.saturating_add(1).min(rows)]
    }

    /// The rows in sight that scroll.
    fn in_sight(&self) -> Range<usize> {
        let [_, scrolling] = self.rows_within(0, self.body().h());
        scrolling
    }

    /// Where a row is, from the top of the view.
    fn y_of(&self, row: usize) -> i32 {
        let (kept, _) = self.kept_rows();
        let up = if row < kept { 0 } else { self.scroll().position };
        self.head.saturating_add(small(self.top(row).saturating_sub(up)))
    }

    /// Where a column is, from the left of the view.
    fn x_of(&self, placed: Placed) -> i32 {
        let (kept, _) = self.kept_columns();
        let back = if placed.column < kept { 0 } else { self.scroll_aside().position };
        self.side.saturating_add(small(placed.left.saturating_sub(back)))
    }

    /// How far a point of the view is from the left of the first column, as if nothing stayed in sight.
    fn along(&self, x: i32) -> i64 {
        let x = x.saturating_sub(self.side);
        let (_, width) = self.kept_columns();
        if x < width { x.into() } else { self.scroll_aside().position.saturating_add(x.into()) }
    }

    fn placed(&self, column: usize) -> Option<Placed> {
        // Always in the order in which they were given, and all of them.
        self.columns.placed().get(column).copied()
    }

    /// Where a cell is in the view, or far outside it.
    fn rect(&self, (row, column): Cell) -> Rect {
        let placed = self.placed(column).unwrap_or(Placed { column, left: 0, width: 0 });
        Rect::new(self.x_of(placed), self.y_of(row), placed.width, self.line_step)
    }

    /// The part of the view in which a cell can be seen: not what stays in sight, for one that scrolls.
    fn pane(&self, (row, column): Cell) -> Rect {
        let (rows, height) = self.kept_rows();
        let (columns, width) = self.kept_columns();
        let mut pane = self.body();
        if row >= rows {
            pane = pane.skip_top(height);
        }
        if column >= columns {
            pane = pane.skip_left(width);
        }
        pane
    }

    /// The row at a height of the view, or the nearest there is.
    fn row_at(&self, y: i32) -> usize {
        let y = y.saturating_sub(self.head).clamp(0, self.body().h().saturating_sub(1).max(0));
        let [staying, scrolling] = self.rows_within(y, y.saturating_add(1));
        let last = self.data.rows().saturating_sub(1);
        if staying.is_empty() { scrolling.start.min(last) } else { staying.start }
    }

    fn column_at(&self, x: i32) -> usize {
        let last = self.count.saturating_sub(1);
        let right = self.room.w().saturating_sub(1).max(self.side);
        let along = self.along(x.clamp(self.side, right));
        self.columns.at(along).map_or(last, |placed| placed.column)
    }

    /// Whether there is a cell at a point, and not the empty room beside or below them.
    fn is_on_cell(&self, at: Point) -> bool {
        let (row, column) = (self.row_at(at.y), self.column_at(at.x));
        self.body().contains(at) && self.cursor().is_some() && self.rect((row, column)).contains(at)
    }

    /// Scrolls until a cell is in sight.
    fn reveal(&mut self, (row, column): Cell) {
        let (rows, height) = self.kept_rows();
        if row >= rows {
            let start = self.top(row).saturating_sub(height.into());
            let end = self.top(row).saturating_add(self.line_step.into());
            let page = i64::from(self.body().h());
            self.position = self.scroll().position.max(end.saturating_sub(page)).min(start);
            self.position = self.scroll().position;
        }
        let (columns, width) = self.kept_columns();
        if let Some(placed) = self.placed(column).filter(|placed| placed.column >= columns) {
            let start = placed.left.saturating_sub(width.into());
            let page = i64::from(self.body().w());
            let end = placed.right().saturating_sub(page);
            self.aside = self.scroll_aside().position.max(end).min(start);
            self.aside = self.scroll_aside().position;
        }
    }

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
    fn fit(&mut self, text: &mut Measure<'_>) {
        for column in self.columns.to_fit() {
            let title = self.columns.get(column).map_or("", |column| &column.title);
            let title = text.width(TextStyle::Regular, title);
            let [staying, scrolling] = self.rows_within(0, self.body().h());
            let widths = staying.chain(scrolling).take(FITTED).map(|row| {
                let cell = self.data.cell(row, column);
                text.width(cell.style(), &cell.text).saturating_add(cell.before(self.mark))
            });
            let width = widths.max().unwrap_or(0).max(title);
            self.columns.fit(column, width.saturating_add(ASIDE * 2).saturating_add(1));
        }
    }

    /// The width of the titles of the rows: for the last, and some that may come.
    fn side_for(&self, text: &mut Measure<'_>) -> i32 {
        if !self.has_row_titles {
            return 0;
        }
        let last = self.data.rows().saturating_sub(1);
        let sight = self.in_sight();
        let titles = [0, sight.start, sight.end.saturating_sub(1), last].map(|row| {
            let title = if row <= last { self.data.row_title(row) } else { Cow::Borrowed("") };
            text.width(TextStyle::Bold, &title)
        });
        let some = text.width(TextStyle::Bold, "000");
        let width = titles.into_iter().max().unwrap_or(0).max(some);
        // A stranger's title must not take all the room.
        width.min(self.room.w() / 3).saturating_add(ASIDE * 2)
    }
}

impl<D: SheetData, M: 'static> View<M> for Sheet<D, M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        (self.room, self.mark) = (cx.size, cx.theme.indicator.into());
        self.line = text.line_height(TextStyle::Regular).max(text.line_height(TextStyle::Bold));
        let around = PADDING * 2;
        self.line_step = self.line.saturating_add(around).max(self.least).max(1);
        let edges = i32::from(cx.theme.bevel).saturating_mul(2);
        self.head = self.line.saturating_add(around).saturating_add(edges);
        self.side = self.side_for(text);
        if self.data.rows() > 0 && !self.body().is_empty() {
            self.fit(text);
        }
        self.columns.place(self.body().w());
        if self.is_to_reveal {
            let to = if self.is_at_head { self.selected.head() } else { self.selected.cursor() };
            self.reveal(to);
        }
        self.settle_typed(cx.theme, text);
        self.sighted(Response::none())
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            axis: Axis::Vertical,
            length: self.top(self.data.rows()),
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
            page: self.body().w().into(),
            step: super::STEP_ASIDE,
            position: self.aside,
        };
        Scroll { position: scroll.clamp(self.aside), ..scroll }
    }

    fn takes_tab(&self) -> bool {
        self.on_edit.is_some()
    }

    fn pointer(&self, at: Point) -> Pointer {
        let is_border = match self.hand {
            Some(Hand::Border { .. }) => true,
            Some(Hand::Selecting | Hand::Typing) => false,
            None => self.border_at(at).is_some(),
        };
        let is_typed = self.typed.is_some() && self.typed_rect().contains(at);
        if is_border {
            Pointer::Sideways
        } else if is_typed && self.hand.is_none() {
            Pointer::Text
        } else {
            Pointer::Arrow
        }
    }

    /// The whole of a text that is cut.
    fn tip_measured(&self, at: Point, text: &mut Measure<'_>) -> Option<(Rect, String)> {
        if self.hand.is_some() || !self.is_on_cell(at) {
            return None;
        }
        let place = (self.row_at(at.y), self.column_at(at.x));
        if self.typed.is_some() && place == self.selected.cursor() {
            return None;
        }
        let cell = self.data.cell(place.0, place.1);
        let rect = self.rect(place);
        let room = room_in(rect).w().saturating_sub(cell.before(self.mark));
        let is_cut = text.width(cell.style(), &cell.text) > room;
        is_cut.then(|| (rect.intersect(self.pane(place)), cell.text.into_owned()))
    }

    fn event(&mut self, _cx: &Context<'_>, _event: ViewEvent) -> Response<M> {
        // All of them come with the means to measure.
        Response::unused()
    }

    fn event_measured(
        &mut self,
        cx: &Context<'_>,
        event: ViewEvent,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        self.is_to_reveal = false;
        self.take(cx, event, text)
    }

    fn pasted(&mut self, cx: &Context<'_>, got: Got, text: &mut Measure<'_>) -> Response<M> {
        let response = got.text().map_or_else(Response::none, |got| self.paste(&got));
        self.settle_typed(cx.theme, text);
        response
    }

    fn writes_at(&self) -> Option<Rect> {
        self.typed_at()
    }

    fn write(&mut self, cx: &Context<'_>, what: Written, text: &mut Measure<'_>) -> Response<M> {
        let response = self.written(what);
        self.settle_typed(cx.theme, text);
        response
    }

    fn composed(&self) -> Option<Composed> {
        self.typed.as_ref()?.composed()
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        self.paint_cells(cx, painter);
        self.paint_headings(cx, painter);
        self.paint_typed(cx, painter);
    }
}
