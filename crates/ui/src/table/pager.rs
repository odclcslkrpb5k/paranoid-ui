//! The buttons that turn pages: of a `Table`, or of whatever an application shows in pages.

use std::fmt;
use std::ops::Range;

use super::{Table, TableData};
use crate::icons::Icon;
use crate::tree::{Id, UiError};
use crate::ui::Ui;
use crate::widget::{Button, Container, Entry, Label, Row};

/// Rows in pages of so many, and the page that is shown. Pages are counted from 0 here, and from 1 for people.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pages {
    page: usize,
    size: usize,
    all: usize,
}

impl Pages {
    /// This page, or the last there is, of `all` rows with `size` on each.
    #[must_use]
    pub fn new(page: usize, size: usize, all: usize) -> Self {
        let mut pages = Self { page: 0, size: size.max(1), all };
        pages.page = page.min(pages.count().saturating_sub(1));
        pages
    }

    #[must_use]
    pub const fn page(&self) -> usize {
        self.page
    }

    /// How many pages there are. Of no rows there is one, which is empty.
    #[must_use]
    pub fn count(&self) -> usize {
        self.all.div_ceil(self.size).max(1)
    }

    /// The rows on the page shown.
    #[must_use]
    pub fn rows(&self) -> Range<usize> {
        let start = self.page.saturating_mul(self.size).min(self.all);
        start..start.saturating_add(self.size).min(self.all)
    }

    /// How many rows there are on all pages.
    #[must_use]
    pub const fn all(&self) -> usize {
        self.all
    }
}

/// What the user did with a `Pager`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paging {
    First,
    Previous,
    Next,
    Last,
    /// Enter, after a number was typed.
    Typed,
}

/// A row of buttons for the first page, the one before, the next and the last, with the number of the page between them, to
/// be typed as well, and which rows are shown.
///
/// ```ignore
/// let pager = Pager::add(ui, root, Message::Page)?;
/// pager.show(ui, &ui.view(table)?.pages())?;
/// // In `update`:
/// Message::Page(what) => self.pager.turn(ui, self.table, what)?,
/// // And after `Table::change`, and at the message of `Table::on_page`:
/// self.pager.follow(ui, self.table)?;
/// ```
///
/// Without a `Table`, `asked` says which page is wanted, and `show` shows which one it is.
pub struct Pager<M> {
    first: Id<Button<M>>,
    previous: Id<Button<M>>,
    number: Id<Entry<M>>,
    of: Id<Label>,
    next: Id<Button<M>>,
    last: Id<Button<M>>,
    rows: Id<Label>,
}

impl<M> Clone for Pager<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Pager<M> {}

impl<M> fmt::Debug for Pager<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pager").finish_non_exhaustive()
    }
}

impl<M: Clone + 'static> Pager<M> {
    /// Adds the buttons to a container, in a row of their own.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add(
        ui: &mut Ui<M>,
        parent: Id<impl Container>,
        message: impl Fn(Paging) -> M,
    ) -> Result<Self, UiError> {
        let row = ui.add(parent, Row::new())?;
        let button = |ui: &mut Ui<M>, icon: Icon, tip: &str, what| {
            let id = ui.add(row, Button::new("", message(what)).icon(icon))?;
            ui.set_tip(id, tip)?;
            Ok::<_, UiError>(id)
        };
        let first = button(ui, Icon::Previous, "First page", Paging::First)?;
        let previous = button(ui, Icon::Back, "Previous page", Paging::Previous)?;
        ui.add(row, Label::new("Page"))?;
        let number = Entry::new().columns(4).max_bytes(20).on_submit(message(Paging::Typed));
        let number = ui.add(row, number)?;
        ui.set_tip(number, "Type a number and press Enter")?;
        let of = ui.add(row, Label::new(""))?;
        let next = button(ui, Icon::Forward, "Next page", Paging::Next)?;
        let last = button(ui, Icon::Next, "Last page", Paging::Last)?;
        let rows = ui.add_expanding(row, Label::new("").dim())?;
        let pager = Self { first, previous, number, of, next, last, rows };
        pager.show(ui, &Pages::new(0, 1, 0))?;
        Ok(pager)
    }

    /// Shows which page it is. Buttons that lead nowhere are disabled.
    ///
    /// # Errors
    /// When the buttons were removed.
    pub fn show(&self, ui: &mut Ui<M>, pages: &Pages) -> Result<(), UiError> {
        let (page, count, rows) = (pages.page(), pages.count(), pages.rows());
        let is_first = page == 0;
        let is_last = page.saturating_add(1) >= count;
        for (button, on) in [
            (self.first, !is_first),
            (self.previous, !is_first),
            (self.next, !is_last),
            (self.last, !is_last),
        ] {
            // Whoever turned pages by the keyboard goes on from the number, and not from nowhere.
            if !on && ui.has_focus(button) {
                ui.focus(self.number)?;
            }
            ui.set_enabled(button, on)?;
        }
        ui.set_text(self.number, &page.saturating_add(1).to_string())?;
        ui.set_text(self.of, &format!("of {count}"))?;
        let text = match rows.len() {
            0 => String::from("No rows"),
            1 => format!("Row {} of {}", rows.end, pages.all()),
            _ => {
                format!("Rows {} to {} of {}", rows.start.saturating_add(1), rows.end, pages.all())
            }
        };
        ui.set_text(self.rows, &text)
    }

    /// Which page is wanted, of those there are. What was typed and is no number means the one shown.
    ///
    /// # Errors
    /// When the buttons were removed.
    pub fn asked(&self, ui: &Ui<M>, what: Paging, pages: &Pages) -> Result<usize, UiError> {
        let last = pages.count().saturating_sub(1);
        let to = match what {
            Paging::First => 0,
            Paging::Previous => pages.page().saturating_sub(1),
            Paging::Next => pages.page().saturating_add(1),
            Paging::Last => last,
            Paging::Typed => {
                let text = ui.get(self.number)?.text().trim();
                let is_number = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
                // One that is too long is too large.
                let number = is_number.then(|| text.parse().unwrap_or(usize::MAX));
                number.map_or(pages.page(), |number: usize| number.saturating_sub(1))
            }
        };
        Ok(to.min(last))
    }

    /// Turns the page of a table, and shows which it is now.
    ///
    /// # Errors
    /// When the table or the buttons were removed.
    pub fn turn<D: TableData>(
        &self,
        ui: &mut Ui<M>,
        table: Id<Table<D, M>>,
        what: Paging,
    ) -> Result<(), UiError> {
        let page = self.asked(ui, what, &ui.view(table)?.pages())?;
        ui.update_view(table, |table| table.show_page(page))?;
        self.follow(ui, table)
    }

    /// Shows which page a table shows.
    ///
    /// # Errors
    /// When the table or the buttons were removed.
    pub fn follow<D: TableData>(
        &self,
        ui: &mut Ui<M>,
        table: Id<Table<D, M>>,
    ) -> Result<(), UiError> {
        let pages = ui.view(table)?.pages();
        self.show(ui, &pages)
    }
}
