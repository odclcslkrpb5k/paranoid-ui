//! What the user does with a table.

use std::time::Duration;

use paranoid_ui_base::{Button, Key, Modifiers, Point, Rect};

use super::columns::{ArrangedColumn, Placed};
use super::picked::Picked;
use super::{Hand, STEP_ASIDE, Table, TableData, small, wheeled};
use crate::menu::{Menu, MenuItem, is_menu_key};
use crate::view::{Context, Response, View as _, ViewEvent};

/// The timer that scrolls while a column is held beyond an edge, and how often.
const ALONG: u32 = 0;
const ALONG_EVERY: Duration = Duration::from_millis(60);

/// What the user does.
impl<D: TableData, M: 'static> Table<D, M> {
    pub(super) fn take(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Pressed { at, button: Button::Left, count, .. } if at.y < self.head => {
                self.at_heading = None;
                self.press_heading(at, count)
            }
            ViewEvent::Pressed { at, button: Button::Middle, .. } if at.y < self.head => {
                Response::none()
            }
            ViewEvent::Pressed { at, button: Button::Right, .. } if at.y < self.head => {
                self.heading_menu(Rect::new(at.x, at.y, 1, 1))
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
            ViewEvent::Key(key, held) if self.at_heading.is_some() => self.heading_key(key, held),
            ViewEvent::Key(key, held) if is_menu_key(key, held) => self.menu_by_key(),
            ViewEvent::Key(key, held) if held.types() => self.key(cx, key, held),
            ViewEvent::Key(Key::Char('a'), held) if held.ctrl && !held.alt => self.all(),
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::Focus(_) => {
                self.at_heading = None;
                Response::none().redraw()
            }
            ViewEvent::Timer(ALONG) => self.go_along(cx),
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

    /// Opens the menu of all columns by a part of the view.
    fn heading_menu(&self, by: Rect) -> Response<M> {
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
        Response::none().menu(by, menu)
    }

    /// Sorts by a column, or asks the application to.
    fn sort(&mut self, column: usize) -> Response<M> {
        let sorts = self.columns.get(column).is_some_and(|column| column.sorts);
        if !sorts {
            return Response::none().redraw();
        }
        if let Some(message) = &self.on_sort {
            return Response::none().redraw().message(message(column));
        }
        let is_down = self.sorted == Some((column, false));
        // It ends in a new layout, as `arranged` does.
        drop(self.sort_by(Some((column, is_down))));
        self.arranged()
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
                let was_moving = matches!(self.hand, Some(Hand::Moving { .. }));
                self.hand = Some(Hand::Moving { column, slot });
                let response = Response::none().redraw();
                // Beyond an edge, the columns there come in sight.
                if was_moving { response } else { response.timer(ALONG, ALONG_EVERY) }
            }
            None => Response::none(),
        }
    }

    /// A column that is held beyond an edge of the view scrolls there.
    fn go_along(&mut self, cx: &Context<'_>) -> Response<M> {
        let (Some(Hand::Moving { column, .. }), Some(at)) = (self.hand, cx.pointer) else {
            return Response::none();
        };
        let by = if at.x < 0 {
            STEP_ASIDE.saturating_neg()
        } else if at.x >= self.room.w() {
            STEP_ASIDE
        } else {
            0
        };
        let scroll = self.scroll_aside();
        self.aside = scroll.clamp(scroll.position.saturating_add(by));
        let slot = self.columns.slot(self.along(at.x));
        self.hand = Some(Hand::Moving { column, slot });
        Response::none().redraw().timer(ALONG, ALONG_EVERY)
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
                let is_moved = self.columns.bring(column, slot);
                let response = if is_moved { self.arranged() } else { Response::none().redraw() };
                response.stop_timer(ALONG)
            }
            Some(Hand::Heading { column, .. }) => {
                // Let go elsewhere, it was not meant.
                if self.is_on_heading(column, at) {
                    self.sort(column)
                } else {
                    Response::none().redraw()
                }
            }
            None => Response::none(),
        }
    }

    fn cancelled(&mut self) -> Response<M> {
        if let Some(Hand::Border { column, old, .. }) = self.hand.take() {
            self.columns.drag(column, old);
        }
        Response::none().layout().stop_timer(ALONG)
    }

    fn press(&mut self, at: Point, button: Button, count: u8, held: Modifiers) -> Response<M> {
        self.at_heading = None;
        let place = self.place_at(at.y);
        if place >= self.window().end || self.line_step <= 0 {
            return Response::none();
        }
        let key = self.key_at(place);
        // Only what the user sees there was meant.
        if !self.is_as_seen(place) {
            return Response::none();
        }
        if button == Button::Right {
            // The menu that follows is about what is selected.
            let response = self.choose_for_menu(place);
            return self.row_menu(response, place, Rect::new(at.x, at.y, 1, 1));
        }
        if button != Button::Left {
            return Response::none();
        }
        let before = self.clicked.replace((place, key));
        let response = self.choose(place, held);
        let is_same = before.is_some_and(|(old, old_key)| match (old_key, key) {
            (Some(old), Some(new)) => old == new,
            (None, _) | (_, None) => old == place,
        });
        let is_double = count == 2 && is_same && !held.ctrl && !held.shift;
        if is_double { self.activate(response, held) } else { response }
    }

    /// Selects a row and no other, unless it is among those that are selected.
    fn choose_for_menu(&mut self, place: usize) -> Response<M> {
        if self.is_chosen(place) {
            Response::none()
        } else {
            self.choose(place, Modifiers::default())
        }
    }

    fn row_menu(&self, response: Response<M>, place: usize, part: Rect) -> Response<M> {
        match (&self.on_menu, self.row(place)) {
            (Some(message), Some(row)) => response.message(message(row, part)),
            _ => response,
        }
    }

    /// The menu of the row that the keyboard is at, below that row.
    fn menu_by_key(&mut self) -> Response<M> {
        if self.on_menu.is_none() || !self.window().contains(&self.selected) {
            return Response::unused();
        }
        let response = self.choose_for_menu(self.selected).redraw();
        self.reveal();
        let response = self.sighted(response);
        let part = self.rect(self.selected).intersect(self.body());
        self.row_menu(response, self.selected, part)
    }

    fn activate(&self, response: Response<M>, held: Modifiers) -> Response<M> {
        match (&self.on_activate, self.selected()) {
            (Some(message), Some(row)) => response.message(message(row, held)),
            _ => response,
        }
    }

    /// Selects the row in a place as Ctrl and Shift say, and sends the message if that changed anything.
    pub(super) fn choose(&mut self, place: usize, held: Modifiers) -> Response<M> {
        if self.data.rows() == 0 {
            return Response::none();
        }
        let before = (self.selected, self.chosen.clone());
        let place = place.min(self.data.rows().saturating_sub(1));
        self.selected = place;
        if let Some((picked, from)) = &mut self.chosen {
            if held.shift {
                *picked = Picked::between(*from, place);
            } else {
                *from = place;
                if held.ctrl {
                    picked.turn(place);
                } else {
                    *picked = Picked::between(place, place);
                }
            }
        }
        let page = self.page;
        self.reveal();
        let response = self.tell(&before);
        match &self.on_page {
            Some(message) if self.page != page => response.message(message(self.page)),
            _ => response,
        }
    }

    fn tell(&mut self, before: &(usize, Option<(Picked, usize)>)) -> Response<M> {
        let response = Response::none().redraw();
        let is_other = *before != (self.selected, self.chosen.clone());
        let response = match (&self.on_select, self.selected()) {
            (Some(message), Some(row)) if is_other => response.message(message(row)),
            _ => response,
        };
        self.sighted(response)
    }

    /// Selects every row, or with pages every one on this: nobody should delete what they do not see.
    fn all(&mut self) -> Response<M> {
        let before = (self.selected, self.chosen.clone());
        let window = self.window();
        let Some((picked, _)) = &mut self.chosen else {
            return Response::unused();
        };
        *picked = Picked::of(window);
        self.tell(&before)
    }

    fn key(&mut self, cx: &Context<'_>, key: Key, held: Modifiers) -> Response<M> {
        let window = self.window();
        let (first, last) = (window.start, window.end.saturating_sub(1));
        // The user may have turned the page since: then it goes on from this one.
        let is_here = window.contains(&self.selected);
        let page = self.body().h().checked_div(self.line_step).unwrap_or(1).max(1);
        let page = usize::try_from(page).unwrap_or(1);
        let to = if key == Key::Up {
            if self.selected == first && held == Modifiers::default() {
                // Held, it stops at the first row.
                return if cx.is_repeat { Response::none() } else { self.go_to_heading(0) };
            }
            self.selected.saturating_sub(1).max(first)
        } else if key == Key::Down {
            self.selected.saturating_add(1).min(last)
        } else if key == Key::PageUp {
            if self.selected == first {
                first.saturating_sub(1)
            } else {
                self.selected.saturating_sub(page).max(first)
            }
        } else if key == Key::PageDown {
            if self.selected == last {
                last.saturating_add(1)
            } else {
                self.selected.saturating_add(page).min(last)
            }
        } else if key == Key::Home {
            first
        } else if key == Key::End {
            last
        } else if key == Key::Enter && self.on_activate.is_some() {
            // Not what is on another page.
            return if is_here { self.activate(Response::none(), held) } else { Response::none() };
        } else if matches!(key, Key::Left | Key::Right) {
            let scroll = self.scroll_aside();
            let by = if key == Key::Left { STEP_ASIDE.saturating_neg() } else { STEP_ASIDE };
            let to = scroll.clamp(scroll.position.saturating_add(by));
            // Of no use where there is nothing at the side.
            return if scroll.end() > 0 { self.scroll_aside_to(to) } else { Response::unused() };
        } else {
            return Response::unused();
        };
        self.choose(if is_here || matches!(key, Key::Home | Key::End) { to } else { first }, held)
    }

    /// Gives the keyboard to the heading that is so many from the left, or to the last, and brings it in sight.
    fn go_to_heading(&mut self, slot: usize) -> Response<M> {
        if !self.has_headings {
            return Response::none();
        }
        let placed = self.columns.placed();
        let slot = slot.min(placed.len().saturating_sub(1));
        let Some(placed) = placed.get(slot).copied() else {
            return Response::none();
        };
        self.at_heading = Some(placed.column);
        let page = i64::from(self.room.w());
        let scroll = self.scroll_aside();
        self.aside = scroll.position.max(placed.right().saturating_sub(page)).min(placed.left);
        Response::none().redraw()
    }

    /// Enter sorts, the arrows go to the others, and with Ctrl or Shift they move the column or change its width.
    fn heading_key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        /// What an arrow with Shift adds to a width.
        const WIDER: i32 = 8;
        let column = self.at_heading.unwrap_or(0);
        let placed = self.columns.placed();
        let Some((slot, now)) =
            placed.iter().copied().enumerate().find(|(_, placed)| placed.column == column)
        else {
            self.at_heading = None;
            return Response::none().redraw();
        };
        let is_plain = held == Modifiers::default();
        let is_right = key == Key::Right;
        if is_menu_key(key, held) {
            return self.heading_menu(self.heading(now));
        }
        if matches!(key, Key::Left | Key::Right) && !held.alt && !held.logo {
            let next = if is_right { slot.saturating_add(1) } else { slot.saturating_sub(1) };
            if held.ctrl {
                // Before the one at its left, or behind the one at its right.
                let to = if is_right { next.saturating_add(1) } else { next };
                let is_moved = self.columns.bring(column, to.min(self.columns.placed().len()));
                return if is_moved { self.arranged() } else { Response::none() };
            }
            if held.shift {
                let by = if is_right { WIDER } else { WIDER.saturating_neg() };
                self.columns.drag(column, Some(now.width.saturating_add(by)));
                return self.arranged();
            }
            return self.go_to_heading(next);
        }
        if !is_plain {
            return Response::unused();
        }
        if matches!(key, Key::Enter | Key::Char(' ')) {
            return self.sort(column);
        }
        if key == Key::Home || key == Key::End {
            return self.go_to_heading(if key == Key::Home { 0 } else { usize::MAX });
        }
        if matches!(key, Key::Down | Key::Escape) {
            self.at_heading = None;
            return Response::none().redraw();
        }
        if key == Key::Up { Response::none() } else { Response::unused() }
    }
}
