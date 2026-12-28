//! The mouse and the keyboard in a sheet.

use std::time::Duration;

use paranoid_ui_base::{Button, Key, Modifiers, Point, Rect};

use super::cells::{By, Cell};
use super::{Hand, Sheet, SheetData};
use crate::menu::is_menu_key;
use crate::table::columns::Placed;
use crate::table::{small, wheeled};
use crate::view::{Context, Measure, Response, View as _, ViewEvent};

/// The timer that scrolls while the pointer selects beyond an edge, and how often.
const ALONG: u32 = 0;
const ALONG_EVERY: Duration = Duration::from_millis(50);

/// The most cells that Ctrl and an arrow look at for the next one with something in it.
const MOST_SEARCHED: usize = 100_000;

impl<D: SheetData, M: 'static> Sheet<D, M> {
    pub(super) fn take(
        &mut self,
        cx: &Context<'_>,
        event: ViewEvent,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let response = match event {
            ViewEvent::Pressed { at, button, held, count } => {
                self.press(cx, at, button, held, count, text)
            }
            ViewEvent::Moved { at, .. } => self.moved(cx, at, text),
            ViewEvent::Released { button: Button::Left, .. } => self.released(),
            ViewEvent::Cancelled => self.cancelled(),
            ViewEvent::Wheel { amount, .. } => self.scroll_to(wheeled(amount, self.scroll())),
            ViewEvent::WheelAside { amount, .. } => {
                self.scroll_aside_to(wheeled(amount, self.scroll_aside()))
            }
            ViewEvent::ScrollTo(position) => self.scroll_to(position),
            ViewEvent::ScrollAsideTo(position) => self.scroll_aside_to(position),
            ViewEvent::Key(key, held) => self.key(cx, key, held, text),
            // Who turns to something else means what they have typed.
            ViewEvent::Focus(false) => self.finish_typing().redraw(),
            ViewEvent::Focus(true) => Response::none().redraw(),
            ViewEvent::Timer(ALONG) => self.go_along(cx),
            ViewEvent::Released { .. } | ViewEvent::Hover(_) | ViewEvent::Timer(_) => {
                Response::none()
            }
        };
        self.settle_typed(cx.theme, text);
        response
    }

    fn scroll_to(&mut self, position: i64) -> Response<M> {
        self.position = position;
        self.sighted(Response::none().redraw())
    }

    fn scroll_aside_to(&mut self, position: i64) -> Response<M> {
        self.aside = position;
        Response::none().redraw()
    }

    /// The column whose right border can be taken hold of there.
    pub(super) fn border_at(&self, at: Point) -> Option<Placed> {
        let is_head = (0..self.head).contains(&at.y) && at.x >= self.side;
        self.columns.border(self.along(at.x)).filter(|_| is_head)
    }

    fn press(
        &mut self,
        cx: &Context<'_>,
        at: Point,
        button: Button,
        held: Modifiers,
        count: u8,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        // A press without a release before it may be of a device that was unplugged.
        self.hand = None;
        if self.typed.is_some() && self.typed_rect().contains(at) && self.body().contains(at) {
            if button == Button::Left {
                self.point(at, held.shift, cx.theme, text);
                self.hand = Some(Hand::Typing);
            }
            return Response::none().redraw();
        }
        let typed = self.finish_typing();
        typed.and(match button {
            Button::Left => self.press_left(at, held, count),
            Button::Right => self.press_right(at),
            Button::Middle | Button::Back | Button::Forward => Response::none(),
        })
    }

    fn press_left(&mut self, at: Point, held: Modifiers, count: u8) -> Response<M> {
        if let Some(placed) = self.border_at(at) {
            let Placed { column, width, .. } = placed;
            if count == 2 {
                // As wide as it needs to be.
                self.columns.drag(column, None);
                return self.arranged();
            }
            let old = self.columns.width(column);
            self.hand = Some(Hand::Border { column, from: self.along(at.x), width, old });
            return Response::none().redraw();
        }
        let (is_head, is_side) = (at.y < self.head, at.x < self.side);
        let cell = (self.row_at(at.y), self.column_at(at.x));
        if is_head && is_side {
            let before = self.selected.clone();
            self.selected.all();
            return self.moved_from(&before);
        }
        let row = self.rect((cell.0, 0));
        let is_there = if is_head {
            i64::from(at.x.saturating_sub(self.side)) < self.columns.length()
        } else if is_side {
            at.y < row.bottom()
        } else {
            self.is_on_cell(at)
        };
        if !is_there || self.cursor().is_none() {
            return Response::none();
        }
        if count == 2 && !is_head && !is_side && held == Modifiers::default() {
            return self.open(cell);
        }
        // The first that is in sight has the keyboard, and not one that would have to be scrolled to.
        let (by, cell) = if is_head {
            (By::Columns, (self.first_in_sight().0, cell.1))
        } else if is_side {
            (By::Rows, (cell.0, self.first_in_sight().1))
        } else {
            (By::Cells, cell)
        };
        self.hand = Some(Hand::Selecting);
        let before = self.selected.clone();
        if held.shift && by == By::Cells {
            self.selected.extend(cell);
        } else if held.shift {
            self.selected.extend_by(cell, by);
        } else if held.ctrl {
            self.selected.add(cell, by);
        } else {
            self.selected.go(cell, by);
        }
        self.moved_from(&before)
    }

    /// The first row and column that scroll and can be seen.
    fn first_in_sight(&self) -> Cell {
        let (_, width) = self.kept_columns();
        (self.in_sight().start, self.column_at(self.side.saturating_add(width)))
    }

    /// Types in a cell, or tells of the double click on one that is not typed in.
    fn open(&mut self, cell: Cell) -> Response<M> {
        let response = self.go(cell, By::Cells);
        if self.begin(false) {
            return response.redraw();
        }
        match &self.on_activate {
            Some(message) => response.message(message(cell.0, cell.1)),
            None => response,
        }
    }

    fn press_right(&mut self, at: Point) -> Response<M> {
        if !self.is_on_cell(at) {
            return Response::none();
        }
        let cell = (self.row_at(at.y), self.column_at(at.x));
        // The menu is about all that is selected, if the press is on that.
        let is_selected = self.selected.ranges().any(|range| range.has(cell.0, cell.1));
        let response = if is_selected { Response::none() } else { self.go(cell, By::Cells) };
        match &self.on_menu {
            Some(message) => response.message(message(cell.0, cell.1, Rect::new(at.x, at.y, 1, 1))),
            None => response,
        }
    }

    fn arranged(&self) -> Response<M> {
        let response = Response::none().layout();
        self.on_arrange.iter().fold(response, |response, message| response.message(message()))
    }

    fn moved(&mut self, cx: &Context<'_>, at: Point, text: &mut Measure<'_>) -> Response<M> {
        match self.hand {
            Some(Hand::Border { column, from, width, .. }) => {
                let by = small(self.along(at.x).saturating_sub(from));
                self.columns.drag(column, Some(width.saturating_add(by)));
                Response::none().layout()
            }
            Some(Hand::Typing) => {
                self.point(at, true, cx.theme, text);
                Response::none().redraw()
            }
            Some(Hand::Selecting) => {
                let response = self.select_to(at);
                // Beyond an edge, what is there comes in sight.
                if self.body().contains(at) {
                    response.stop_timer(ALONG)
                } else {
                    response.timer(ALONG, ALONG_EVERY)
                }
            }
            None => Response::none(),
        }
    }

    /// The other end of what is being selected goes to the cell at a point, or nearest to it.
    fn select_to(&mut self, at: Point) -> Response<M> {
        let cell = (self.row_at(at.y), self.column_at(at.x));
        if cell == self.selected.head() {
            return Response::none();
        }
        let before = self.selected.clone();
        self.selected.extend(cell);
        self.told_if_other(&before)
    }

    fn go_along(&mut self, cx: &Context<'_>) -> Response<M> {
        let (Some(Hand::Selecting), Some(at)) = (self.hand, cx.pointer) else {
            return Response::none();
        };
        let body = self.body();
        let beyond = |at: i32, from: i32, to: i32| {
            if at < from {
                at.saturating_sub(from)
            } else {
                at.saturating_sub(to).saturating_add(1).max(0)
            }
        };
        // Faster, the further out it is, and at least a pixel.
        let down = i64::from(beyond(at.y, body.y(), body.bottom()).clamp(-200, 200));
        let across = i64::from(beyond(at.x, body.x(), body.right()).clamp(-200, 200));
        self.position = self.scroll().clamp(self.scroll().position.saturating_add(down));
        let aside = self.scroll_aside();
        self.aside = aside.clamp(aside.position.saturating_add(across));
        let response = self.select_to(at).redraw();
        self.sighted(response).timer(ALONG, ALONG_EVERY)
    }

    fn released(&mut self) -> Response<M> {
        let response = Response::none().stop_timer(ALONG);
        match self.hand.take() {
            Some(Hand::Border { column, width, .. })
                if self.columns.width(column) != Some(width) =>
            {
                response.and(self.arranged())
            }
            Some(_) | None => response,
        }
    }

    fn cancelled(&mut self) -> Response<M> {
        if let Some(Hand::Border { column, old, .. }) = self.hand.take() {
            self.columns.drag(column, old);
        }
        Response::none().layout().stop_timer(ALONG)
    }

    /// Selects a cell, or the row or the column that it is in, and brings it in sight.
    pub(super) fn go(&mut self, cell: Cell, by: By) -> Response<M> {
        let before = self.selected.clone();
        self.selected.go(cell, by);
        self.reveal(self.selected.cursor());
        self.moved_from(&before)
    }

    fn extend(&mut self, cell: Cell) -> Response<M> {
        let before = self.selected.clone();
        self.selected.extend(cell);
        self.reveal(self.selected.head());
        self.moved_from(&before)
    }

    /// After something else was selected by the user.
    fn moved_from(&mut self, before: &super::cells::Selected) -> Response<M> {
        self.tabbed_from = None;
        let response = self.told_if_other(before);
        self.sighted(response)
    }

    fn told_if_other(&self, before: &super::cells::Selected) -> Response<M> {
        let response = Response::none().redraw();
        if *before == self.selected { response } else { self.told(response) }
    }
}

/// The keyboard.
impl<D: SheetData, M: 'static> Sheet<D, M> {
    fn key(
        &mut self,
        cx: &Context<'_>,
        key: Key,
        held: Modifiers,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let is_plain = !held.ctrl && !held.alt && !held.logo;
        if self.typed.is_some() {
            if let Some(response) = self.type_key(key, held, text) {
                return response;
            }
            let typed = self.finish_typing();
            return typed.and(self.key(cx, key, held, text));
        }
        if is_menu_key(key, held) {
            return self.menu_by_key();
        }
        if held.alt || held.logo || self.cursor().is_none() {
            return Response::unused();
        }
        if key == Key::Tab {
            // At the last cell, or the first, the keyboard goes to the next widget.
            let is_edge = if held.shift {
                self.selected.cursor() == (0, 0)
            } else {
                let last = (self.data.rows().saturating_sub(1), self.count.saturating_sub(1));
                self.selected.cursor() == last
            };
            let is_ours = is_plain && self.on_edit.is_some() && !is_edge;
            return if is_ours { self.go_on(true, held.shift) } else { Response::unused() };
        }
        if let Some(cell) = self.goes_to(key, held) {
            return if held.shift { self.extend(cell) } else { self.go(cell, By::Cells) };
        }
        if held.ctrl { self.shortcut(key, held) } else { self.other_key(cx, key, held, text) }
    }

    fn other_key(
        &mut self,
        cx: &Context<'_>,
        key: Key,
        held: Modifiers,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if key == Key::Enter {
            if self.on_edit.is_some() {
                return self.go_on(false, held.shift);
            }
            let (row, column) = self.selected.cursor();
            return match &self.on_activate {
                // Held, it goes no further than the first.
                Some(_) if cx.is_repeat => Response::none(),
                Some(message) => Response::none().message(message(row, column)),
                None => Response::unused(),
            };
        }
        if key == Key::Char(' ') && held.shift {
            // As in every spreadsheet: with Shift the row, and with Ctrl the column.
            return self.go(self.selected.cursor(), By::Rows);
        }
        if self.on_edit.is_none() {
            return Response::unused();
        }
        if key == Key::Delete {
            return self.empty();
        }
        if !matches!(key, Key::Char(_) | Key::Backspace | Key::F(2)) {
            return Response::unused();
        }
        if !self.begin(key != Key::F(2)) {
            return Response::none().bell();
        }
        if let Key::Char(_) = key {
            return self.type_key(key, held, text).unwrap_or_else(Response::none).redraw();
        }
        Response::none().redraw()
    }

    fn shortcut(&mut self, key: Key, held: Modifiers) -> Response<M> {
        let (row, column) = self.selected.cursor();
        if key == Key::Char(' ') && !held.shift {
            return self.go((row, column), By::Columns);
        }
        let letter = if let Key::Char(letter) = key { letter.to_ascii_lowercase() } else { ' ' };
        match letter {
            _ if held.shift => Response::unused(),
            'a' => {
                let before = self.selected.clone();
                self.selected.all();
                self.moved_from(&before)
            }
            'c' => self.copy(),
            'x' if self.on_edit.is_some() => self.cut(),
            'v' if self.on_edit.is_some() => Response::none().paste(paranoid_ui_base::Want::text()),
            'd' if self.on_edit.is_some() => self.fill(true),
            'r' if self.on_edit.is_some() => self.fill(false),
            _ => Response::unused(),
        }
    }

    fn menu_by_key(&mut self) -> Response<M> {
        let (Some((row, column)), true) = (self.cursor(), self.on_menu.is_some()) else {
            return Response::unused();
        };
        self.reveal((row, column));
        let part = self.rect((row, column)).intersect(self.pane((row, column)));
        let response = self.sighted(Response::none().redraw());
        match &self.on_menu {
            Some(message) => response.message(message(row, column, part)),
            None => response,
        }
    }

    /// Where a key leads. With Shift it moves the other end of what is selected.
    fn goes_to(&self, key: Key, held: Modifiers) -> Option<Cell> {
        let (row, column) = if held.shift { self.selected.head() } else { self.selected.cursor() };
        let last: Cell = (self.data.rows().saturating_sub(1), self.count.saturating_sub(1));
        let is_forward = matches!(key, Key::Down | Key::Right);
        if matches!(key, Key::Up | Key::Down | Key::Left | Key::Right) {
            let is_down = matches!(key, Key::Up | Key::Down);
            if held.ctrl {
                return Some(self.next_edge((row, column), is_down, is_forward));
            }
            let by = |at: usize, last: usize| {
                if is_forward { at.saturating_add(1).min(last) } else { at.saturating_sub(1) }
            };
            return Some(if is_down {
                (by(row, last.0), column)
            } else {
                (row, by(column, last.1))
            });
        }
        if matches!(key, Key::Home | Key::End) {
            let to = if key == Key::Home { 0 } else { last.1 };
            let line = if key == Key::Home { 0 } else { last.0 };
            return Some((if held.ctrl { line } else { row }, to));
        }
        if held.ctrl || !matches!(key, Key::PageUp | Key::PageDown) {
            return None;
        }
        let (_, kept) = self.kept_rows();
        let page = self.body().h().saturating_sub(kept).checked_div(self.line_step.max(1));
        let page = usize::try_from(page.unwrap_or(1)).unwrap_or(1).max(1);
        let to = if key == Key::PageDown {
            row.saturating_add(page).min(last.0)
        } else {
            row.saturating_sub(page)
        };
        Some((to, column))
    }

    /// The end of the cells that have something in them, from one of those. From any other, or from that end, the next that has.
    fn next_edge(&self, from: Cell, is_down: bool, is_forward: bool) -> Cell {
        let last =
            if is_down { self.data.rows().saturating_sub(1) } else { self.count.saturating_sub(1) };
        let start = if is_down { from.0 } else { from.1 };
        let cell = |at: usize| if is_down { (at, from.1) } else { (from.0, at) };
        let is_full = |at: usize| {
            let (row, column) = cell(at);
            !self.data.text(row, column).is_empty()
        };
        let next = |at: usize| {
            if is_forward {
                Some(at.saturating_add(1)).filter(|&at| at <= last)
            } else {
                at.checked_sub(1)
            }
        };
        let is_within = is_full(start) && next(start).is_some_and(is_full);
        let mut at = start;
        for _ in 0..MOST_SEARCHED {
            let Some(to) = next(at) else {
                return cell(at);
            };
            if is_within && !is_full(to) {
                return cell(at);
            }
            at = to;
            if !is_within && is_full(at) {
                return cell(at);
            }
        }
        // Nothing for that long: to the very end.
        cell(if is_forward { last } else { 0 })
    }
}
