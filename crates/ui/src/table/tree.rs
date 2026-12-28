//! Rows that open to show more rows. It is a table whose rows are those that are to be seen just now, so columns, selection,
//! scrolling and headings are those of a `Table`.

use std::fmt;
use std::sync::Arc;

use paranoid_ui_base::{Button, Image, Key, Modifiers, Point, Pointer, Rect};

use super::nodes::{Below, Nodes, Shown};
use super::{ArrangedColumn, SortKey, Table, TableCell, TableColumn};
use crate::view::{Context, Measure, Painter, Response, Scroll, View, ViewEvent};

/// A row of a `Tree`.
#[derive(Clone, Debug, Default)]
pub struct TreeNode {
    pub(super) key: u64,
    pub(super) text: String,
    pub(super) is_branch: bool,
    is_bold: bool,
    is_dim: bool,
    picture: Option<Arc<Image>>,
    /// In the columns after the first, and what they are sorted by if that is something else.
    cells: Vec<(String, Option<SortKey<'static>>)>,
}

impl TreeNode {
    /// `key` is what the application knows it by. No two rows of the tree may have the same, wherever they are.
    #[must_use]
    pub fn new(key: u64, text: impl Into<String>) -> Self {
        Self { key, text: text.into(), ..Self::default() }
    }

    /// There is something below it, or may be: it has a sign to open it. What that is, `Tree::on_want` asks for when it is
    /// opened, unless `Tree::set_below` has said so by then.
    #[must_use]
    pub const fn branch(mut self) -> Self {
        self.is_branch = true;
        self
    }

    /// Before the text. One that is higher than the rows is cut: `Tree::row_height`.
    #[must_use]
    pub fn picture(mut self, picture: impl Into<Arc<Image>>) -> Self {
        self.picture = Some(picture.into());
        self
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

    /// What is in the next column.
    #[must_use]
    pub fn cell(mut self, text: impl Into<String>) -> Self {
        self.cells.push((text.into(), None));
        self
    }

    /// The same, sorted by something else than its text: "2 GiB" by a number.
    #[must_use]
    pub fn cell_by(mut self, text: impl Into<String>, key: SortKey<'static>) -> Self {
        self.cells.push((text.into(), Some(key)));
        self
    }

    fn other(&self, column: usize) -> Option<&(String, Option<SortKey<'static>>)> {
        self.cells.get(column.checked_sub(1)?)
    }

    pub(super) fn cell_in(&self, column: usize) -> TableCell<'_> {
        let text =
            if column == 0 { Some(&self.text) } else { self.other(column).map(|cell| &cell.0) };
        TableCell {
            is_bold: self.is_bold && column == 0,
            is_dim: self.is_dim,
            picture: self.picture.as_deref().filter(|_| column == 0),
            ..TableCell::new(text.map_or("", |text| text))
        }
    }

    pub(super) fn sort_key(&self, column: usize) -> SortKey<'_> {
        let text = if column == 0 {
            &self.text
        } else {
            match self.other(column) {
                Some((_, Some(key))) => return key.clone(),
                Some((text, None)) => text,
                None => return SortKey::Nothing,
            }
        };
        if text.is_empty() { SortKey::Nothing } else { SortKey::Text(text.into()) }
    }
}

/// What the table within says.
#[derive(Clone, Copy, Debug)]
enum What {
    Select,
    Activate(Modifiers),
    Sort(usize),
    Turn(usize),
    Arranged,
    Menu(usize, Rect),
}

type OnRow<M> = Box<dyn Fn(u64) -> M>;
type OnMenu<M> = Box<dyn Fn(u64, Rect) -> M>;
type OnActivate<M> = Box<dyn Fn(u64, Modifiers) -> M>;

/// Rows with rows below them, to be opened and closed: folders, an outline, the parts of a message. It is a `View`: add it
/// with `Ui::add_view`, and change it with `Ui::update_view`. Rows are named by their keys, everywhere.
///
/// What is below a row can be given at once, or when the user opens it: `on_want`.
///
/// ```
/// use paranoid_ui::{Tree, TreeNode};
///
/// #[derive(Clone)]
/// enum Message {
///     Read(u64),
///     Open(u64),
/// }
///
/// let folders = vec![TreeNode::new(1, "Documents").branch(), TreeNode::new(2, "Pictures").branch()];
/// let tree = Tree::new()
///     .rows(None, folders)
///     .rows(Some(1), vec![TreeNode::new(3, "Letters").branch(), TreeNode::new(4, "notes.txt")])
///     .on_want(Message::Read)
///     .on_activate(|key, _| Message::Open(key));
/// ```
pub struct Tree<M> {
    table: Table<Nodes, What>,
    on_select: Option<Box<dyn Fn(Option<u64>) -> M>>,
    on_activate: Option<OnActivate<M>>,
    on_menu: Option<OnMenu<M>>,
    on_want: Option<OnRow<M>>,
    on_turn: Option<Box<dyn Fn(usize) -> M>>,
    on_arrange: Option<Box<dyn Fn() -> M>>,
}

impl<M> fmt::Debug for Tree<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tree").field("table", &self.table).finish_non_exhaustive()
    }
}

impl<M: 'static> Default for Tree<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: 'static> Tree<M> {
    /// In one column, without a heading.
    #[must_use]
    pub fn new() -> Self {
        let table = Table::new(vec![TableColumn::new("").grows()], Nodes::default());
        Self::with(table.without_headings())
    }

    /// With several columns, of which the first has the signs. A click on a heading that `sorts` sorts the rows below each row.
    #[must_use]
    pub fn with_columns(columns: Vec<TableColumn>) -> Self {
        Self::with(Table::new(columns, Nodes::default()))
    }

    fn with(table: Table<Nodes, What>) -> Self {
        let table = table.on_select(|_| What::Select);
        let table = table.on_activate(|_, held| What::Activate(held)).on_sort(What::Sort);
        Self {
            table: table.on_arrange(|| What::Arranged),
            on_select: None,
            on_activate: None,
            on_menu: None,
            on_want: None,
            on_turn: None,
            on_arrange: None,
        }
    }

    /// Has these rows at the start: the outermost, or those below a row that is there already.
    #[must_use]
    pub fn rows(mut self, above: Option<u64>, rows: Vec<TreeNode>) -> Self {
        drop(self.set_below(above, rows));
        self
    }

    /// Has these open at the start.
    #[must_use]
    pub fn opened(mut self, keys: &[u64]) -> Self {
        let ids: Vec<u64> = keys.iter().filter_map(|&key| self.table.data.id(key)).collect();
        self.table.data.open_all(ids);
        self
    }

    /// Lets the user select several rows, or none, as `Table::several` does.
    #[must_use]
    pub fn several(mut self) -> Self {
        self.table = self.table.several();
        self
    }

    /// Rows are at least this high, for pictures. All are as high.
    #[must_use]
    pub fn row_height(mut self, height: i32) -> Self {
        self.table = self.table.row_height(height);
        self
    }

    /// What it says in the middle when it has no rows.
    #[must_use]
    pub fn empty_text(mut self, text: impl Into<String>) -> Self {
        self.table = self.table.empty_text(text);
        self
    }

    /// The message when the user selects another row, or others. `None` is for the row that says that something is loading.
    #[must_use]
    pub fn on_select(mut self, message: impl Fn(Option<u64>) -> M + 'static) -> Self {
        self.on_select = Some(Box::new(message));
        self
    }

    /// The message at a double click on a row, or at Enter, with what was held of Shift, Ctrl and the like. Without this
    /// they open a row and close it.
    #[must_use]
    pub fn on_activate(mut self, message: impl Fn(u64, Modifiers) -> M + 'static) -> Self {
        self.on_activate = Some(Box::new(message));
        self
    }

    /// The message that asks for the menu of a row, by the right button or the menu key, with where to open it: for
    /// `Ui::open_menu_by`. The row is selected by then, and with `several` maybe others.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(u64, Rect) -> M + 'static) -> Self {
        self.table = self.table.on_menu(What::Menu);
        self.on_menu = Some(Box::new(message));
        self
    }

    /// The message when a branch is opened and nobody has said yet what is below it. Answer with `set_below` or `refuse`, late
    /// if need be. It is asked once, and again when the user tries again after a `refuse`.
    #[must_use]
    pub fn on_want(mut self, message: impl Fn(u64) -> M + 'static) -> Self {
        self.on_want = Some(Box::new(message));
        self
    }

    /// Gives the headings a menu to show and hide columns, as `Table::on_turn_column` does. Answer with `turn_column`.
    #[must_use]
    pub fn on_turn_column(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.table = self.table.on_turn_column(What::Turn);
        self.on_turn = Some(Box::new(message));
        self
    }

    /// The message when the user has moved a column, changed its width, or sorted.
    #[must_use]
    pub fn on_arrange(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_arrange = Some(Box::new(message));
        self
    }

    /// Says what is below a row now, or for `None` which rows are outermost. Rows that were there already stay open, and
    /// selected, with what is below them. The others go. A row whose key another has elsewhere in the tree is left out, and if
    /// `above` is not there any more this does nothing.
    pub fn set_below(&mut self, above: Option<u64>, rows: Vec<TreeNode>) -> Response<M> {
        let above = match above.map(|key| self.table.data.id(key)) {
            None => None,
            Some(Some(id)) => Some(id),
            Some(None) => return Response::none(),
        };
        self.change(|nodes| nodes.set_below(above, rows))
    }

    /// Says why what is below a row cannot be had, in answer to `on_want`. The user can try again.
    pub fn refuse(&mut self, key: u64, why: &str) -> Response<M> {
        match self.table.data.id(key) {
            Some(id) => self.change(|nodes| nodes.refuse(id, why)),
            None => Response::none(),
        }
    }

    /// Has the row with this key say something else. What is below it stays, if it still is a `branch`.
    pub fn set_row(&mut self, row: TreeNode) -> Response<M> {
        self.change(|nodes| nodes.set_node(row))
    }

    /// Takes a row away, with all that is below it.
    pub fn remove(&mut self, key: u64) -> Response<M> {
        match self.table.data.id(key) {
            Some(id) => self.change(|nodes| nodes.remove(id)),
            None => Response::none(),
        }
    }

    /// Opens a row, as the user does. That may send the message of `on_want`, and no other.
    pub fn open(&mut self, key: u64) -> Response<M> {
        match self.table.data.id(key) {
            Some(id) => self.open_id(id),
            None => Response::none(),
        }
    }

    /// Closes a row. If the selected one is below it, this one is selected instead. Sends no message.
    pub fn close(&mut self, key: u64) -> Response<M> {
        match self.table.data.id(key) {
            Some(id) => self.close_id(id).0,
            None => Response::none(),
        }
    }

    /// Selects a row and brings it in sight, for which it opens all that it is below. Sends no message.
    pub fn select(&mut self, key: u64) -> Response<M> {
        let Some(id) = self.table.data.id(key) else {
            return Response::none();
        };
        let mut above = Vec::new();
        let mut next = self.table.data.above(id);
        while let Some(id) = next {
            above.push(id);
            next = self.table.data.above(id);
        }
        let response = self.change(|nodes| nodes.open_all(above));
        response.and(self.select_id(id))
    }

    /// The selected row. None if there is none, or if it is the one that says that something is loading.
    #[must_use]
    pub fn selected(&self) -> Option<u64> {
        self.table.selected().and_then(|place| self.key_at(place))
    }

    /// Every selected row, from the top.
    #[must_use]
    pub fn chosen(&self) -> Vec<u64> {
        self.table.chosen().into_iter().flatten().filter_map(|place| self.key_at(place)).collect()
    }

    /// Whether a row is open. False for one that is not there, or cannot be opened.
    #[must_use]
    pub fn is_open(&self, key: u64) -> bool {
        self.table.data.id(key).and_then(|id| self.table.data.is_open(id)) == Some(true)
    }

    #[must_use]
    pub fn has(&self, key: u64) -> bool {
        self.table.data.id(key).is_some()
    }

    /// The row that this one is below.
    #[must_use]
    pub fn above(&self, key: u64) -> Option<u64> {
        let nodes = &self.table.data;
        nodes.key_of(nodes.above(nodes.id(key)?)?)
    }

    /// The rows just below this one, in the order in which they were given. None if that is not known.
    #[must_use]
    pub fn below(&self, key: u64) -> Option<Vec<u64>> {
        let nodes = &self.table.data;
        match nodes.below(nodes.id(key)?)? {
            Below::Known(ids) => Some(ids.iter().filter_map(|&id| nodes.key_of(id)).collect()),
            Below::Leaf => Some(Vec::new()),
            Below::Unknown | Below::Waiting | Below::Failed(_) => None,
        }
    }

    #[must_use]
    pub fn text(&self, key: u64) -> Option<&str> {
        self.table.data.id(key).and_then(|id| self.table.data.text(id))
    }

    /// Sorts the rows below each row by a column, from the largest down if that is said, or has them as they were given.
    pub fn sort_by(&mut self, column: Option<(usize, bool)>) -> Response<M> {
        drop(self.table.sort_by(column));
        self.change(|nodes| nodes.sort_by(column))
    }

    /// By which column the rows are sorted, and whether from the largest down.
    #[must_use]
    pub const fn sorted(&self) -> Option<(usize, bool)> {
        self.table.data.sorted()
    }

    /// Shows a column that is hidden, or hides it. One is always left.
    pub fn turn_column(&mut self, column: usize) -> Response<M> {
        plain(self.table.turn_column(column))
    }

    /// The columns as the user has them, from left to right.
    #[must_use]
    pub fn arrangement(&self) -> Vec<ArrangedColumn> {
        self.table.arrangement()
    }

    /// Has the columns as they were.
    pub fn arrange(&mut self, columns: &[ArrangedColumn]) -> Response<M> {
        plain(self.table.arrange(columns))
    }
}

/// An answer of the table that has no messages.
fn plain<M>(response: Response<What>) -> Response<M> {
    response.split(&|_| None).1
}

/// What the user does.
impl<M: 'static> Tree<M> {
    fn key_at(&self, place: usize) -> Option<u64> {
        let shown = self.table.data.shown(place).filter(|shown| !shown.is_note)?;
        self.table.data.key_of(shown.id)
    }

    fn change(&mut self, change: impl FnOnce(&mut Nodes)) -> Response<M> {
        plain(self.table.change(change))
    }

    fn select_id(&mut self, id: u64) -> Response<M> {
        match self.table.data.place_of(id) {
            Some(place) => plain(self.table.select(place)),
            None => Response::none(),
        }
    }

    fn open_id(&mut self, id: u64) -> Response<M> {
        let can_ask = self.on_want.is_some();
        let mut is_asked = false;
        let response = self.change(|nodes| {
            is_asked = can_ask && nodes.ask(id);
            nodes.turn(id, true);
        });
        let key = self.table.data.key_of(id).filter(|_| is_asked);
        match (&self.on_want, key) {
            (Some(message), Some(key)) => response.message(message(key)),
            _ => response,
        }
    }

    /// Closes a row, and says whether other rows are selected for that.
    fn close_id(&mut self, id: u64) -> (Response<M>, bool) {
        let count =
            |tree: &Self| -> usize { tree.table.chosen().iter().map(ExactSizeIterator::len).sum() };
        let place = self.table.data.place_of(id);
        let is_below =
            place.is_some_and(|place| self.table.data.under(place).contains(&self.table.selected));
        let before = count(self);
        let response = self.change(|nodes| nodes.turn(id, false));
        if is_below {
            return (response.and(self.select_id(id)), true);
        }
        let is_other = count(self) != before;
        (response, is_other)
    }

    /// Opens a row that is closed, and closes one that is open.
    fn turn(&mut self, id: u64) -> Response<M> {
        match self.table.data.is_open(id) {
            Some(true) => self.fold_up(id),
            Some(false) => self.open_id(id),
            None => Response::none(),
        }
    }

    /// Closes a row for the user, who hears of what that does to the selection.
    fn fold_up(&mut self, id: u64) -> Response<M> {
        let (response, is_other) = self.close_id(id);
        if is_other { self.tell_selected(response) } else { response }
    }

    fn tell_selected(&self, response: Response<M>) -> Response<M> {
        match &self.on_select {
            Some(message) => response.message(message(self.selected())),
            None => response,
        }
    }

    fn at_keyboard(&self) -> Option<Shown> {
        self.table.data.shown(self.table.selected()?)
    }

    fn activate(&mut self, held: Modifiers) -> Response<M> {
        let Some(shown) = self.at_keyboard() else {
            return Response::none();
        };
        if shown.is_note {
            return self.try_again(shown.id);
        }
        match (&self.on_activate, self.table.data.key_of(shown.id)) {
            (Some(message), Some(key)) => Response::none().message(message(key, held)),
            _ => self.turn(shown.id),
        }
    }

    fn try_again(&mut self, id: u64) -> Response<M> {
        match self.table.data.below(id) {
            Some(Below::Failed(_)) => self.open_id(id),
            _ => Response::none(),
        }
    }

    /// Sends what the table within has to say.
    fn pass(&mut self, response: Response<What>) -> Response<M> {
        let on_turn = &self.on_turn;
        let (said, response) = response.split(&|what| match what {
            What::Turn(column) => on_turn.as_ref().map(|message| message(column)),
            What::Select | What::Activate(_) | What::Sort(_) | What::Arranged | What::Menu(..) => {
                None
            }
        });
        said.into_iter().fold(response, |response, what| match what {
            What::Select => self.tell_selected(response),
            What::Activate(held) => response.and(self.activate(held)),
            What::Sort(column) => {
                let is_down = self.sorted() == Some((column, false));
                let sorted = self.sort_by(Some((column, is_down)));
                self.arranged(response.and(sorted))
            }
            What::Arranged => self.arranged(response),
            What::Menu(row, part) => {
                // What only says that something is on its way, or failed, has none.
                let shown = self.table.data.shown(row).filter(|shown| !shown.is_note);
                let key = shown.and_then(|shown| self.table.data.key_of(shown.id));
                match (&self.on_menu, key) {
                    (Some(message), Some(key)) => response.message(message(key, part)),
                    _ => response,
                }
            }
            // Only a menu says so.
            What::Turn(_) => response,
        })
    }

    fn arranged(&self, response: Response<M>) -> Response<M> {
        self.on_arrange.iter().fold(response, |response, message| response.message(message()))
    }

    /// Right opens a row or goes to the first below it, and Left closes it or goes to the one above. None for other keys.
    fn fold_key(&mut self, key: Key) -> Option<Response<M>> {
        let shown = self.at_keyboard()?;
        let is_open = self.table.data.is_open(shown.id).filter(|_| !shown.is_note);
        let is_right = key == Key::Right;
        if is_right || key == Key::Char('+') {
            return Some(match is_open {
                Some(false) => self.open_id(shown.id),
                Some(true) if is_right => {
                    let next = self.table.selected.saturating_add(1);
                    self.go_to(next)
                }
                _ if shown.is_note => self.try_again(shown.id),
                Some(true) | None => Response::none(),
            });
        }
        if key != Key::Left && key != Key::Char('-') {
            return None;
        }
        if is_open == Some(true) {
            return Some(self.fold_up(shown.id));
        }
        let above = if shown.is_note { Some(shown.id) } else { self.table.data.above(shown.id) };
        let place = above.filter(|_| key == Key::Left).and_then(|id| self.table.data.place_of(id));
        Some(place.map_or_else(Response::none, |place| self.go_to(place)))
    }

    /// Selects a row for the user.
    fn go_to(&mut self, place: usize) -> Response<M> {
        let response = self.table.choose(place, Modifiers::default());
        self.pass(response)
    }
}

impl<M: 'static> View<M> for Tree<M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        let response = self.table.layout(cx, text);
        self.pass(response)
    }

    fn scroll(&self) -> Scroll {
        self.table.scroll()
    }

    fn scroll_aside(&self) -> Scroll {
        self.table.scroll_aside()
    }

    fn pointer(&self, at: Point) -> Pointer {
        self.table.pointer(at)
    }

    fn tip_measured(&self, at: Point, text: &mut Measure<'_>) -> Option<(Rect, String)> {
        self.table.tip_measured(at, text)
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        if let ViewEvent::Pressed { at, button: Button::Left, .. } = event
            && let Some(place) = self.table.sign_at(at)
        {
            // It opens the row, and does not select it. Only what the user sees there was meant.
            let shown = self.table.data.shown(place).filter(|_| self.table.is_as_seen(place));
            return shown.map_or_else(Response::none, |shown| self.turn(shown.id));
        }
        if let ViewEvent::Key(key, held) = event
            && held.types()
            && self.table.at_heading.is_none()
            && let Some(response) = self.fold_key(key)
        {
            return response;
        }
        let response = self.table.event(cx, event);
        self.pass(response)
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        self.table.paint(cx, painter);
    }
}
