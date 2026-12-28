//! What the user types into cells, pastes, fills and empties. The sheet tells of it, and the application does it.

use std::rc::Rc;

use paranoid_ui_base::{Key, Modifiers, Offer, Point, Rect, Want};

use super::cells::{By, Cell, CellRange};
use super::exchange::{MOST_BYTES, MOST_CELLS, Texts, from_text, to_html, to_text};
use super::{Sheet, SheetData};
use crate::entry::Outcome;
use crate::paint::{field_inside, scroll};
use crate::theme::Theme;
use crate::view::{Measure, Response};
use crate::widget::Entry;
use crate::writing::{Composed, Written};

/// The longest text typed into a cell, in bytes: what Excel takes in characters.
const MOST_TYPED: usize = 32_767;

/// The least width of the field that is typed in. A narrow column has no room to see what one types.
const LEAST_FIELD: i32 = 80;

/// What the user wants done to the cells: `Sheet::on_edit`.
///
/// Every cell in it can be edited, by what `SheetData::can_edit` said, and is there. If one cannot, the user hears a beep, and nothing is told.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SheetEdit {
    /// These texts, from a cell on to the right and down: one that was typed, or many that were pasted or filled in.
    Put { row: usize, column: usize, texts: Vec<Vec<String>> },
    /// The same text in all of these. It is empty where the user has deleted what was there. Ranges may overlap.
    Fill { ranges: Vec<CellRange>, text: String },
}

impl SheetEdit {
    /// Calls this for each cell, with its row, its column and its new text.
    pub fn each(&self, mut put: impl FnMut(usize, usize, &str)) {
        match self {
            Self::Put { row, column, texts } => {
                for (row, texts) in (*row..).zip(texts) {
                    for (column, text) in (*column..).zip(texts) {
                        put(row, column, text);
                    }
                }
            }
            Self::Fill { ranges, text } => {
                for range in ranges {
                    for row in range.rows.clone() {
                        range.columns.clone().for_each(|column| put(row, column, text));
                    }
                }
            }
        }
    }
}

/// A text that is being typed into the cell where the keyboard is.
pub(super) struct Typed {
    pub(super) entry: Entry<()>,
    /// It takes the place of what was there, and the arrows leave it. Otherwise they go through the text.
    is_new: bool,
    /// An input method has begun it, and nothing was typed yet.
    is_made: bool,
}

impl Typed {
    pub(super) fn composed(&self) -> Option<Composed> {
        self.entry.composed.clone()
    }
}

/// The field.
impl<D: SheetData, M: 'static> Sheet<D, M> {
    fn can_type(&self) -> bool {
        self.on_edit.is_some()
            && self.cursor().is_some_and(|(row, column)| self.data.can_edit(row, column))
    }

    /// Begins to type in the cell where the keyboard is, over what is there or into it. False if that cannot be edited.
    pub(super) fn begin(&mut self, is_new: bool) -> bool {
        let Some((row, column)) = self.cursor().filter(|_| self.can_type()) else {
            return false;
        };
        let text = if is_new { "".into() } else { self.data.text(row, column) };
        let entry = Entry::new().max_bytes(MOST_TYPED).value(&text);
        self.typed = Some(Typed { entry, is_new, is_made: false });
        (self.is_to_reveal, self.is_at_head) = (true, false);
        self.reveal((row, column));
        true
    }

    /// Where the field is: the cell, or a little more of one that is narrow.
    pub(super) fn typed_rect(&self) -> Rect {
        let cell = self.selected.cursor();
        let rect = self.rect(cell);
        let pane = self.pane(cell);
        let room = pane.right().saturating_sub(rect.x()).max(rect.w());
        Rect::new(rect.x(), rect.y(), rect.w().max(LEAST_FIELD.min(room)), rect.h())
    }

    /// Keeps the caret of the field in sight.
    pub(super) fn settle_typed(&mut self, theme: &Theme, text: &mut Measure<'_>) {
        let rect = self.typed_rect();
        if let Some(typed) = &mut self.typed {
            typed.entry.scroll = scroll(&mut text.fonts.regular, theme, &typed.entry, rect);
        }
    }

    /// Where the caret is, or would be: for an input method.
    pub(super) fn typed_at(&self) -> Option<Rect> {
        if self.typed.is_none() && !self.can_type() {
            return None;
        }
        // Beside the cell, wherever the caret is in it: what there is to choose from must not hide it.
        let cell = self.selected.cursor();
        Some(self.typed_rect().intersect(self.pane(cell)))
    }

    /// Puts the caret under the pointer.
    pub(super) fn point(
        &mut self,
        at: Point,
        is_selecting: bool,
        theme: &Theme,
        text: &mut Measure<'_>,
    ) {
        let inside = field_inside(theme, self.typed_rect(), 0);
        let Some(Typed { entry, .. }) = &mut self.typed else {
            return;
        };
        let goal = at.x.saturating_sub(inside.x()).saturating_add(entry.scroll);
        let font = &mut text.fonts.regular;
        let stops = entry.line.stops().map(|stop| (entry.x_of(font, stop).abs_diff(goal), stop));
        let nearest = stops.min().map_or(0, |(_, stop)| stop);
        entry.line.place(nearest, is_selecting);
    }

    /// Ends the typing, and tells of the text if it is another. Nothing if nothing is being typed.
    pub(super) fn finish_typing(&mut self) -> Response<M> {
        let Some(typed) = self.typed.take() else {
            return Response::none();
        };
        let response = Response::none().redraw();
        let new = typed.entry.text();
        match self.cursor() {
            Some((row, column)) if self.data.text(row, column) != *new => {
                let texts = vec![vec![new.to_owned()]];
                response.and(self.told_edit(SheetEdit::Put { row, column, texts }))
            }
            _ => response,
        }
    }

    /// Takes what is being typed as if the user had pressed Enter, and stays there. Before saving, say.
    pub fn finish(&mut self) -> Response<M> {
        self.finish_typing()
    }

    /// Whether something is being typed that the application has not heard of.
    #[must_use]
    pub const fn is_typing(&self) -> bool {
        self.typed.is_some()
    }

    /// A key while something is being typed. `None` if it is over, and the key does what it does without.
    pub(super) fn type_key(
        &mut self,
        key: Key,
        held: Modifiers,
        text: &mut Measure<'_>,
    ) -> Option<Response<M>> {
        let typed = self.typed.as_mut()?;
        if held.ctrl && !held.alt && !held.logo {
            return Some(self.type_shortcut(key, held));
        }
        if !held.types() {
            return Some(Response::unused());
        }
        let leaves = match key {
            Key::Escape => {
                self.typed = None;
                return Some(Response::none().redraw());
            }
            Key::Enter | Key::Tab | Key::Up | Key::Down | Key::PageUp | Key::PageDown => true,
            Key::Left | Key::Right | Key::Home | Key::End => typed.is_new && !held.shift,
            Key::Char(_) | Key::Backspace | Key::Delete | Key::Menu | Key::F(_) => false,
        };
        if leaves {
            return None;
        }
        if key == Key::F(2) {
            // From typing anew to going through the text, and back.
            typed.is_new = !typed.is_new;
            return Some(Response::none());
        }
        typed.is_made = false;
        match typed.entry.key(&mut text.fonts.regular, key, held) {
            Outcome::Ignored => Some(Response::unused()),
            Outcome::Moved | Outcome::Changed => Some(Response::none().redraw()),
        }
    }

    fn type_shortcut(&mut self, key: Key, held: Modifiers) -> Response<M> {
        let Some(Typed { entry, .. }) = &mut self.typed else {
            return Response::unused();
        };
        let letter = if let Key::Char(letter) = key { letter.to_ascii_lowercase() } else { ' ' };
        if held.shift {
            return Response::unused();
        }
        let line = &mut entry.line;
        match letter {
            'a' => {
                line.select_all();
                Response::none().redraw()
            }
            'c' | 'x' => {
                let selected = line.text().get(line.selection()).unwrap_or_default().to_owned();
                if selected.is_empty() {
                    return Response::none();
                }
                if letter == 'x' {
                    line.insert("", MOST_TYPED);
                }
                Response::none().copy(Offer::new().text(selected)).redraw()
            }
            'v' => Response::none().paste(Want::text()),
            _ => Response::unused(),
        }
    }

    pub(super) fn written(&mut self, what: Written) -> Response<M> {
        let is_nothing = match &what {
            Written::Composing(composed) => composed.text().is_empty(),
            Written::Text(text) => text.is_empty(),
        };
        if self.typed.is_none() {
            if is_nothing || !self.begin(true) {
                return Response::none();
            }
            if let Some(typed) = &mut self.typed {
                typed.is_made = true;
            }
        }
        let Some(typed) = &mut self.typed else {
            return Response::none();
        };
        typed.entry.composed = None;
        match what {
            // Given up, it was never there: what the cell has must not be lost for it.
            Written::Composing(_) if is_nothing && typed.is_made => self.typed = None,
            Written::Composing(_) if is_nothing => {}
            Written::Composing(composed) => {
                if !typed.entry.line.selection().is_empty() {
                    typed.entry.line.insert("", MOST_TYPED);
                }
                typed.entry.composed = Some(composed);
            }
            Written::Text(text) => {
                typed.is_made = false;
                typed.entry.line.insert(&text, MOST_TYPED);
            }
        }
        Response::none().redraw()
    }
}

/// Many cells at once.
impl<D: SheetData, M: 'static> Sheet<D, M> {
    fn told_edit(&self, edit: SheetEdit) -> Response<M> {
        match &self.on_edit {
            Some(message) if self.can_do(&edit) => Response::none().message(message(edit)),
            _ => Response::none().bell(),
        }
    }

    /// Whether all of its cells are there and can be edited.
    fn can_do(&self, edit: &SheetEdit) -> bool {
        let (rows, columns) = (self.data.rows(), self.count);
        let can = |row: usize, column: usize| {
            row < rows && column < columns && self.data.can_edit(row, column)
        };
        match edit {
            SheetEdit::Put { row, column, texts } => (*row..)
                .zip(texts)
                .all(|(row, texts)| (*column..).zip(texts).all(|(column, _)| can(row, column))),
            SheetEdit::Fill { ranges, .. } => ranges.iter().all(|range| {
                range.rows.clone().all(|row| range.columns.clone().all(|column| can(row, column)))
            }),
        }
    }

    /// What the cells of a range say. None if it is too much for one copy.
    fn texts(&self, range: &CellRange) -> Option<Texts> {
        if range.count() > MOST_CELLS {
            return None;
        }
        let mut bytes = 0_usize;
        let mut rows = Vec::with_capacity(range.rows.len());
        for row in range.rows.clone() {
            let texts =
                range.columns.clone().map(|column| self.data.text(row, column).into_owned());
            let texts: Vec<String> = texts.collect();
            let length = texts.iter().map(String::len);
            bytes = length.fold(bytes, usize::saturating_add);
            if bytes > MOST_BYTES {
                return None;
            }
            rows.push(texts);
        }
        Some(rows)
    }

    /// Copies what is selected, if it is one range: of several, nobody knows how they lie to each other.
    pub(super) fn copy(&self) -> Response<M> {
        let range = self.selected.newest();
        let is_one = self.selected.is_one_range();
        let texts = is_one.then(|| self.texts(&range)).flatten();
        let Some(texts) = texts.map(Rc::new) else {
            return Response::none().bell();
        };
        let html = Rc::clone(&texts);
        let offer = Offer::new()
            .format(paranoid_ui_base::TEXT, move || to_text(&texts).into_bytes())
            .format("text/html", move || to_html(&html).into_bytes());
        Response::none().copy(offer)
    }

    pub(super) fn cut(&self) -> Response<M> {
        let edit = SheetEdit::Fill { ranges: self.selected(), text: String::new() };
        if !self.selected.is_one_range() || self.on_edit.is_none() || !self.can_do(&edit) {
            return Response::none().bell();
        }
        self.copy().and(self.told_edit(edit))
    }

    pub(super) fn empty(&self) -> Response<M> {
        self.told_edit(SheetEdit::Fill { ranges: self.selected(), text: String::new() })
    }

    /// Takes a text from the clipboard: into the field, or into the cells.
    pub(super) fn paste(&mut self, new: &str) -> Response<M> {
        if let Some(typed) = &mut self.typed {
            typed.is_made = false;
            typed.entry.line.insert(new, MOST_TYPED);
            return Response::none().redraw();
        }
        let Some(mut texts) = from_text(new).filter(|_| self.cursor().is_some()) else {
            return Response::none().bell();
        };
        if let [row] = &mut texts[..]
            && let [text] = &mut row[..]
        {
            // One text for all that is selected.
            let edit = SheetEdit::Fill { ranges: self.selected(), text: std::mem::take(text) };
            return self.told_edit(edit);
        }
        if !self.selected.is_one_range() {
            return Response::none().bell();
        }
        let to = self.selected.newest();
        let texts = repeated(texts, &to);
        let (row, column) = (to.rows.start, to.columns.start);
        let width = texts.iter().map(Vec::len).max().unwrap_or(0);
        let pasted = CellRange::new(
            row..row.saturating_add(texts.len()),
            column..column.saturating_add(width),
        );
        let edit = SheetEdit::Put { row, column, texts };
        if !self.can_do(&edit) {
            return Response::none().bell();
        }
        let response = self.told_edit(edit);
        if pasted == to {
            return response;
        }
        // What was pasted is selected, to be seen and moved on with.
        self.selected.set(&pasted);
        self.told(response.redraw())
    }

    /// Fills the selected range with what its first row says, or its first column. A single row takes that from the row above it.
    pub(super) fn fill(&self, is_down: bool) -> Response<M> {
        let CellRange { rows, columns } = self.selected.newest();
        let along = if is_down { &rows } else { &columns };
        let from = if along.len() > 1 { Some(along.start) } else { along.start.checked_sub(1) };
        let Some(from) = from.filter(|_| self.selected.is_one_range() && !along.is_empty()) else {
            return Response::none().bell();
        };
        let to = from.saturating_add(1)..along.end;
        let (first, target) = if is_down {
            let first = CellRange::new(from..from.saturating_add(1), columns.clone());
            (first, CellRange::new(to, columns))
        } else {
            let first = CellRange::new(rows.clone(), from..from.saturating_add(1));
            (first, CellRange::new(rows, to))
        };
        let Some(texts) = self.texts(&first).filter(|_| target.count() <= MOST_CELLS) else {
            return Response::none().bell();
        };
        let texts = tiled(&texts, target.rows.len(), target.columns.len());
        let (row, column) = (target.rows.start, target.columns.start);
        self.told_edit(SheetEdit::Put { row, column, texts })
    }

    /// Goes on from a cell that was typed in: Enter down, Tab to the right, and with Shift back. Enter after some Tabs goes to where they began.
    pub(super) fn go_on(&mut self, is_tab: bool, is_back: bool) -> Response<M> {
        let (row, column) = self.selected.cursor();
        let columns = self.count;
        let began = self.tabbed_from;
        let to: Cell = match (is_tab, is_back) {
            (false, false) => (row.saturating_add(1), began.unwrap_or(column)),
            (false, true) => (row.saturating_sub(1), column),
            (true, false) if column.saturating_add(1) < columns => (row, column.saturating_add(1)),
            (true, false) => (row.saturating_add(1), 0),
            (true, true) if column > 0 => (row, column.saturating_sub(1)),
            (true, true) => (row.saturating_sub(1), columns.saturating_sub(1)),
        };
        let response = self.go(to, By::Cells);
        self.tabbed_from = is_tab.then(|| began.unwrap_or(column));
        response
    }
}

/// So often as a range has room for, if that is a whole number of times both ways. Else once.
fn repeated(texts: Texts, to: &CellRange) -> Texts {
    let (rows, columns) = (to.rows.len(), to.columns.len());
    let width = texts.first().map_or(0, Vec::len);
    let is_even = texts.iter().all(|row| row.len() == width);
    let fits = |all: usize, part: usize| all >= part && all.checked_rem(part) == Some(0);
    if is_even && fits(rows, texts.len()) && fits(columns, width) && to.count() <= MOST_CELLS {
        tiled(&texts, rows, columns)
    } else {
        texts
    }
}

fn tiled(texts: &[Vec<String>], rows: usize, columns: usize) -> Texts {
    let row = |texts: &Vec<String>| texts.iter().cycle().take(columns).cloned().collect();
    texts.iter().cycle().take(rows).map(row).collect()
}
