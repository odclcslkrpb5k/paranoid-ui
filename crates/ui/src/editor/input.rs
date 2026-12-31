//! What the user does with an editor.

use std::ops::Range;
use std::time::Duration;

use paranoid_ui_base::{Button, Key, Modifiers, Offer, Point, Rect, Want};

use super::carets::Caret;
use super::history::Kind;
use super::{By, Editor, Place, place_in};
use crate::menu::is_menu_key;
use crate::view::{Context, Editing, Measure, Response, Scroll, View as _, ViewEvent};

/// The timer that scrolls while the pointer is held outside the view, and how often.
pub(super) const ALONG: u32 = 0;
pub(super) const ALONG_EVERY: Duration = Duration::from_millis(30);

/// 120ths of a wheel's step in the height of a line: three lines a step, as in GTK.
const WHEEL: i64 = 40;

/// How the text was before an event, to say what is another now.
#[derive(Debug)]
pub(super) struct Before {
    caret: Place,
    selection: Range<usize>,
    position: (i64, i64),
    size: (usize, i64),
    lines: usize,
    /// The number of the text.
    number: u64,
    /// Where the caret is seen, and the piece that it is in.
    place: Option<(Rect, Rect)>,
    is_long: (bool, bool),
    /// Of several, of which one more or less is something else in many places.
    others: Vec<Caret>,
}

/// Whether there is more than has room, and so a scrollbar.
fn is_long(scroll: Scroll) -> bool {
    scroll.length > scroll.page
}

/// A text from elsewhere with line ends as they are here. Nothing that is not seen comes in unseen.
pub(super) fn without_unseen(new: &str) -> String {
    let new = new.replace("\r\n", "\n").replace('\r', "\n");
    new.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect()
}

impl<M: 'static> Editor<M> {
    pub(super) fn take(
        &mut self,
        cx: &Context<'_>,
        event: ViewEvent,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if let ViewEvent::Pressed { at, button, count, .. } = event
            && let Some(response) = self.press_beside(at, button, count)
        {
            return response;
        }
        if let Some(response) = self.block_event(event) {
            return response;
        }
        if let Some(response) = self.many_event(cx, event, text) {
            return response;
        }
        match event {
            ViewEvent::Key(key, held) => self.key(cx, key, held, text),
            ViewEvent::Pressed { at, button: Button::Left, held, count } => {
                self.press(cx, at, held, count, text)
            }
            ViewEvent::Pressed { at, button: Button::Middle, .. } if !self.is_read_only => {
                let before = self.before();
                self.caret = self.place_at(at);
                self.anchor = self.caret.byte;
                self.moved(cx, &before, text).paste_selected(Want::text())
            }
            ViewEvent::Pressed { at, button: Button::Right, .. } => self.press_right(cx, at, text),
            ViewEvent::Moved { at, .. } if self.drag.is_some() => self.drag_to(cx, at, text),
            ViewEvent::Timer(ALONG) if self.drag.is_some() => match cx.pointer {
                Some(at) => self.drag_to(cx, at, text),
                None => Response::none(),
            },
            ViewEvent::Released { button: Button::Left, .. } if self.drag.take().is_some() => {
                self.unite();
                self.offer_selected(Response::none().stop_timer(ALONG))
            }
            ViewEvent::Cancelled => {
                self.drag = None;
                Response::none().stop_timer(ALONG)
            }
            ViewEvent::Wheel { amount, .. } => {
                let by = i64::from(amount).saturating_mul(self.line.into());
                let by = by.checked_div(WHEEL).unwrap_or(0);
                self.scroll_to(cx, self.scroll().position.saturating_add(by), text)
            }
            ViewEvent::WheelAside { amount, .. } => {
                let by = i64::from(amount).saturating_mul(self.line.into());
                let by = by.checked_div(WHEEL).unwrap_or(0);
                self.aside = self.scroll_aside().position.saturating_add(by);
                self.scrolled_aside()
            }
            ViewEvent::ScrollTo(position) => self.scroll_to(cx, position, text),
            ViewEvent::ScrollAsideTo(position) => {
                self.aside = position;
                self.scrolled_aside()
            }
            ViewEvent::Focus(_) => {
                self.shared.close_step();
                Response::none().redraw()
            }
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn scroll_to(
        &mut self,
        cx: &Context<'_>,
        position: i64,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        self.position = position;
        self.settle(false, cx, text);
        Response::none().redraw()
    }

    fn scrolled_aside(&mut self) -> Response<M> {
        self.aside = self.scroll_aside().position;
        Response::none().redraw()
    }

    pub(super) fn before(&self) -> Before {
        Before {
            caret: self.caret,
            selection: self.selection(),
            position: (self.position, self.aside),
            size: (self.text.len(), self.heights.all()),
            lines: self.text.lines(),
            number: self.known,
            place: self.caret_rect(self.caret).zip(Some(self.piece_rect(self.caret.byte))),
            is_long: (is_long(self.scroll()), is_long(self.scroll_aside())),
            others: self.others.clone(),
        }
    }

    /// Brings the caret in sight, and says what is to be drawn again and told.
    pub(super) fn moved(
        &mut self,
        cx: &Context<'_>,
        before: &Before,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        self.settle(true, cx, text);
        let mut response = Response::none();
        let now = self.before();
        if now.is_long != before.is_long {
            // A scrollbar comes or goes.
            response = response.layout();
        }
        // Another line gives those below it other numbers, even if they stay where they are.
        let is_still = now.position == before.position
            && now.size.1 == before.size.1
            && now.lines == before.lines;
        let places = before.place.zip(now.place);
        response = match places {
            Some((from, to))
                if is_still
                    && before.others.is_empty()
                    && now.others.is_empty()
                    && before.selection.is_empty()
                    && now.selection.is_empty() =>
            {
                // A letter typed, or the caret moved: the pieces that it is in, and was in.
                let is_same = now.number == before.number;
                let of = |(caret, piece): (Rect, Rect)| if is_same { caret } else { piece };
                response.redraw_only(of(from)).redraw_only(of(to))
            }
            _ => response.redraw(),
        };
        let is_moved = now.caret.byte != before.caret.byte
            || now.selection != before.selection
            || now.others != before.others;
        match &self.on_move {
            Some(message) if is_moved || now.size.0 != before.size.0 => response.message(message()),
            _ => response,
        }
    }

    /// Where the piece that a byte is in is seen, across all of the view.
    fn piece_rect(&self, byte: usize) -> Rect {
        self.shown_at(byte).map_or(Rect::of(self.room), |shown| {
            Rect::new(0, self.corner(shown).y, self.room.w(), shown.layout.size().h())
        })
    }

    /// The same after the text was changed.
    pub(super) fn changed(
        &mut self,
        cx: &Context<'_>,
        before: &Before,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        self.goal = None;
        // First what was done, then where the caret is.
        let first = match &self.on_change {
            Some(message) => Response::none().message(message()),
            None => Response::none(),
        };
        first.and(self.moved(cx, before, text))
    }

    pub(super) fn offer_selected(&self, response: Response<M>) -> Response<M> {
        let text = if self.is_many() { self.all_selected() } else { self.selected_text() };
        if text.is_empty() { response } else { response.offer_selected_text(text) }
    }
}

/// The mouse.
impl<M: 'static> Editor<M> {
    fn press(
        &mut self,
        cx: &Context<'_>,
        at: Point,
        held: Modifiers,
        count: u8,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let before = self.before();
        self.goal = None;
        self.shared.close_step();
        if self.has_many && held.ctrl && !held.shift && count < 2 {
            self.keep_own();
        } else if !(self.has_many && held.ctrl) {
            // Shift goes on with the last made, and leaves the others.
            self.leave_one();
        }
        let place = self.place_at(at);
        let by = match count {
            0 | 1 => By::Letters,
            2 => By::Words,
            _ => By::Lines,
        };
        if by == By::Letters {
            if !held.shift {
                self.anchor = place.byte;
            }
            self.caret = place;
            self.drag = Some((by, self.anchor..self.anchor));
        } else {
            let first = self.around(place.byte, by);
            (self.anchor, self.caret) = (first.start, Place::at(first.end));
            self.drag = Some((by, first));
        }
        self.moved(cx, &before, text)
    }

    /// The word or the line around a byte.
    fn around(&self, byte: usize, by: By) -> Range<usize> {
        match by {
            By::Letters => byte..byte,
            By::Words => self.text.word_at(byte),
            By::Lines => {
                let line = self.text.line_around(byte);
                // With its end, if there is another after it.
                line.start..line.end.saturating_add(1).min(self.text.len())
            }
        }
    }

    fn drag_to(&mut self, cx: &Context<'_>, at: Point, text: &mut Measure<'_>) -> Response<M> {
        let Some((by, first)) = self.drag.clone() else {
            return Response::none();
        };
        let before = self.before();
        let along = self.scroll_along(cx, at, text);
        let place = self.place_at(at);
        let own = self.around(place.byte, by);
        if by == By::Letters {
            self.caret = place;
        } else if own.start < first.start {
            (self.anchor, self.caret) = (first.end, Place::at(own.start));
        } else {
            (self.anchor, self.caret) = (first.start, Place::at(own.end.max(first.end)));
        }
        self.moved(cx, &before, text).and(along)
    }

    /// The menu. A press beside what is selected puts the caret there first.
    fn press_right(&mut self, cx: &Context<'_>, at: Point, text: &mut Measure<'_>) -> Response<M> {
        let before = self.before();
        let place = self.place_at(at);
        if !self.selection().contains(&place.byte) {
            (self.caret, self.anchor) = (place, place.byte);
        }
        let response = self.moved(cx, &before, text);
        response.edit_menu(Rect::new(at.x, at.y, 1, 1), self.editing())
    }

    fn editing(&self) -> Editing {
        Editing {
            has_selection: !self.selection().is_empty(),
            has_text: !self.is_empty(),
            can_change: !self.is_read_only,
            can_undo: self.can_undo(),
            can_redo: self.can_redo(),
        }
    }
}

/// The keyboard.
impl<M: 'static> Editor<M> {
    fn key(
        &mut self,
        cx: &Context<'_>,
        key: Key,
        held: Modifiers,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if is_menu_key(key, held) {
            let caret = self.caret_rect(self.caret).unwrap_or_default();
            return Response::none().edit_menu(caret, self.editing());
        }
        let is_beyond = self.has_many && held.alt && held.shift && !held.ctrl && !held.logo;
        if is_beyond && matches!(key, Key::Up | Key::Down) {
            return self.add_beyond(if key == Key::Up { -1 } else { 1 }, cx, text);
        }
        if held.alt || held.logo {
            return Response::unused();
        }
        let before = self.before();
        if key == Key::Escape && self.leave_one() {
            return self.moved(cx, &before, text);
        }
        let keeps_goal = matches!(key, Key::Up | Key::Down | Key::PageUp | Key::PageDown);
        let to = |editor: &mut Self| editor.goes_to(key, held, cx, text);
        if self.move_each(to, held.shift, keeps_goal) {
            self.shared.close_step();
            let response = self.moved(cx, &before, text);
            return if held.shift { self.offer_selected(response) } else { response };
        }
        if held.ctrl {
            return self.shortcut(cx, key, held, text);
        }
        if let Key::Char(c) = key {
            self.typed(cx, c.encode_utf8(&mut [0; 4]), Kind::Typed, text)
        } else if key == Key::Enter {
            let new = |editor: &mut Self, _| {
                let indent = if editor.keeps_indent { editor.indent() } else { String::new() };
                ["\n", &indent].concat()
            };
            if self.is_many() {
                return self.type_each(cx, new, Kind::Typed, text);
            }
            let new = new(self, 0);
            self.typed(cx, &new, Kind::Typed, text)
        } else if let Some(indent) = self.indent.filter(|_| key == Key::Tab && self.takes_tab) {
            self.tab(held.shift, indent, cx, text)
        } else if key == Key::Tab && self.takes_tab && !held.shift {
            self.typed(cx, "\t", Kind::Typed, text)
        } else if matches!(key, Key::Backspace | Key::Delete) {
            let to = |editor: &Self| {
                let stop = editor.stop_before().filter(|_| key == Key::Backspace);
                let letter = || editor.text.step(editor.caret.byte, key == Key::Delete);
                stop.unwrap_or_else(letter)
            };
            self.erase(cx, to, text)
        } else {
            Response::unused()
        }
    }

    /// The spaces and tabs that the line of the caret begins with, up to the caret.
    fn indent(&self) -> String {
        let start = self.selection().start;
        let line = self.text.part(self.text.line_around(start).start..start);
        line.chars().take_while(|&c| c == ' ' || c == '\t').collect()
    }

    fn shortcut(
        &mut self,
        cx: &Context<'_>,
        key: Key,
        held: Modifiers,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let before = self.before();
        let can_change = !self.is_read_only;
        // Caps Lock makes them capitals.
        let letter = if let Key::Char(letter) = key { letter.to_ascii_lowercase() } else { ' ' };
        match letter {
            'a' if !held.shift => {
                self.leave_one();
                (self.anchor, self.caret) = (0, Place::at(self.text.len()));
                self.shared.close_step();
                self.goal = None;
                // What is in sight stays so.
                self.settle(false, cx, text);
                let response = Response::none().redraw();
                let response = self
                    .on_move
                    .iter()
                    .fold(response, |response, message| response.message(message()));
                self.offer_selected(response)
            }
            'c' if !held.shift && self.block_text().is_some() => {
                let text = self.block_text().unwrap_or_default().to_owned();
                Response::none().copy(Offer::new().text(text))
            }
            'c' | 'x' if !held.shift => {
                let Some(selected) = self.copied() else {
                    return Response::none().bell();
                };
                if selected.is_empty() {
                    return Response::none();
                }
                let copied = Response::none().copy(Offer::new().text(selected));
                if letter == 'x' && can_change && self.is_many() {
                    copied.and(self.cut_each(cx, text))
                } else if letter == 'x' && can_change {
                    copied.and(self.typed(cx, "", Kind::Other, text))
                } else {
                    copied
                }
            }
            'v' if can_change => Response::none().paste(Want::text()),
            'z' if can_change && !held.shift => {
                if self.turn_back() {
                    // It may have been anywhere, and not at the caret.
                    self.changed(cx, &before, text).redraw()
                } else {
                    Response::none()
                }
            }
            'z' | 'y' if can_change => {
                if self.turn_forward() {
                    self.changed(cx, &before, text).redraw()
                } else {
                    Response::none()
                }
            }
            _ if can_change && (key == Key::Backspace || key == Key::Delete) => {
                let to =
                    |editor: &Self| editor.text.word_step(editor.caret.byte, key == Key::Delete);
                self.erase(cx, to, text)
            }
            _ => Response::unused(),
        }
    }

    /// Deletes what is selected, or from the caret to a byte: at each caret.
    fn erase(
        &mut self,
        cx: &Context<'_>,
        to: impl Fn(&Self) -> usize,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if self.is_read_only {
            return Response::unused();
        }
        let before = self.before();
        let selection = self.selection();
        if self.is_many() {
            let is_selected = self.selections().iter().any(|one| !one.bytes().is_empty());
            let kind = if is_selected { Kind::Other } else { Kind::Erased };
            let what = |editor: &mut Self, _| {
                let (to, at, selection) = (to(editor), editor.caret.byte, editor.selection());
                let bytes = if selection.is_empty() { to.min(at)..to.max(at) } else { selection };
                (bytes, String::new())
            };
            return match self.change_each(what, kind) {
                Some(true) => self.changed(cx, &before, text),
                Some(false) | None => Response::none(),
            };
        }
        let to = to(self);
        let (bytes, kind) = if selection.is_empty() {
            (to.min(self.caret.byte)..to.max(self.caret.byte), Kind::Erased)
        } else {
            (selection, Kind::Other)
        };
        if bytes.is_empty() {
            return Response::none();
        }
        self.change(bytes, "", kind);
        self.changed(cx, &before, text)
    }

    /// Puts text in the place of what is selected.
    pub(super) fn typed(
        &mut self,
        cx: &Context<'_>,
        new: &str,
        kind: Kind,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if self.is_read_only {
            return Response::unused();
        }
        if self.is_many() {
            return self.type_each(cx, |_, _| new.to_owned(), kind, text);
        }
        let before = self.before();
        let selection = self.selection();
        let rest = self.text.len().saturating_sub(selection.len());
        let fits = new.floor_char_boundary(self.max.saturating_sub(rest));
        let is_cut = fits < new.len();
        let new = new.get(..fits).unwrap_or_default();
        if selection.is_empty() && new.is_empty() {
            return if is_cut { Response::none().bell() } else { Response::none() };
        }
        let kind = if selection.is_empty() { kind } else { Kind::Other };
        self.change(selection, new, kind);
        let response = self.changed(cx, &before, text);
        if is_cut { response.bell() } else { response }
    }

    pub(super) fn paste(
        &mut self,
        cx: &Context<'_>,
        new: &str,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if self.is_many() {
            return self.paste_each(cx, new, text);
        }
        self.typed(cx, &without_unseen(new), Kind::Other, text)
    }
}

/// Where the keys go.
impl<M: 'static> Editor<M> {
    /// Where a key moves the caret, if it is one that does.
    fn goes_to(
        &mut self,
        key: Key,
        held: Modifiers,
        cx: &Context<'_>,
        text: &mut Measure<'_>,
    ) -> Option<Place> {
        let at = self.caret.byte;
        if matches!(key, Key::Left | Key::Right) {
            return Some(self.aside_by_key(key == Key::Right, held, cx, text));
        }
        if matches!(key, Key::Home | Key::End) && held.ctrl {
            return Some(Place::at(if key == Key::Home { 0 } else { self.text.len() }));
        }
        if matches!(key, Key::Home | Key::End) {
            let shown = self.lay_out(self.text.find(at).start, cx, text);
            let layout = &shown.layout;
            let line = layout.line_of(at.saturating_sub(shown.start), self.caret.is_end);
            let bytes = layout.line_bytes(line);
            if key == Key::Home {
                return Some(Place::at(shown.start.saturating_add(bytes.start)));
            }
            let is_last = line.saturating_add(1) >= layout.line_count();
            return Some(Place { byte: shown.start.saturating_add(bytes.end), is_end: !is_last });
        }
        if held.ctrl {
            return None;
        }
        // One line of before stays in sight, and one more.
        let page = self.room.h().checked_div(self.line).unwrap_or(1).saturating_sub(2).max(1);
        let by = if key == Key::Up {
            -1
        } else if key == Key::Down {
            1
        } else if key == Key::PageUp {
            page.saturating_neg()
        } else if key == Key::PageDown {
            page
        } else {
            return None;
        };
        Some(self.up_or_down(by, cx, text))
    }

    /// By a letter, by a word with Ctrl, or to the end of what was selected.
    fn aside_by_key(
        &mut self,
        is_right: bool,
        held: Modifiers,
        cx: &Context<'_>,
        text: &mut Measure<'_>,
    ) -> Place {
        let selection = self.selection();
        if held.ctrl {
            let is_forward = is_right != self.is_backward(cx, text);
            return Place::at(self.text.word_step(self.caret.byte, is_forward));
        }
        if !held.shift && !selection.is_empty() {
            let is_end = is_right != self.is_backward(cx, text);
            return Place::at(if is_end { selection.end } else { selection.start });
        }
        self.beside(is_right, cx, text)
    }

    /// Whether the piece of a line that a byte is in goes from left to right, letter by letter, so that nobody has to look at how it is laid out.
    fn is_plain(&self, byte: usize) -> bool {
        self.composed.is_none() && self.text.find(byte).text.is_ascii()
    }

    /// Whether the line that the caret is on goes from right to left.
    fn is_backward(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> bool {
        let at = self.caret;
        if self.is_plain(at.byte) {
            return false;
        }
        let shown = self.lay_out(self.text.find(at.byte).start, cx, text);
        let line = shown.layout.line_of(at.byte.saturating_sub(shown.start), at.is_end);
        shown.layout.is_backward(line)
    }

    /// One step to the right or the left, as it is seen.
    fn beside(&mut self, is_right: bool, cx: &Context<'_>, text: &mut Measure<'_>) -> Place {
        let at = self.caret;
        if !at.is_end && self.is_plain(at.byte) {
            return Place::at(self.text.step(at.byte, is_right));
        }
        let shown = self.lay_out(self.text.find(at.byte).start, cx, text);
        let own = at.byte.saturating_sub(shown.start);
        if let Some(to) = shown.layout.beside(own, at.is_end, is_right) {
            return Place::at(shown.start.saturating_add(to));
        }
        // Over the edge, to the line before or after.
        let line = shown.layout.line_of(own, at.is_end);
        let bytes = shown.layout.line_bytes(line);
        let is_forward = is_right != shown.layout.is_backward(line);
        let edge = shown.start.saturating_add(if is_forward { bytes.end } else { bytes.start });
        Place::at(self.text.step(edge, is_forward))
    }

    /// So many lines further down, or up, as near as can be to where the caret was across.
    pub(super) fn up_or_down(
        &mut self,
        by: i32,
        cx: &Context<'_>,
        text: &mut Measure<'_>,
    ) -> Place {
        let at = self.caret;
        let mut shown = self.lay_out(self.text.find(at.byte).start, cx, text);
        let own = at.byte.saturating_sub(shown.start);
        let x = self.goal.unwrap_or_else(|| shown.layout.caret(own, at.is_end).x());
        self.goal = Some(x);
        let mut line = shown.layout.line_of(own, at.is_end);
        for _ in 0..by.unsigned_abs() {
            if by > 0 {
                if line.saturating_add(1) < shown.layout.line_count() {
                    line = line.saturating_add(1);
                    continue;
                }
                let next = self.text.next(&self.text.find(shown.start)).map(|next| next.start);
                let Some(next) = next else {
                    // Down on the last line goes to its end.
                    return Place::at(self.text.len());
                };
                shown = self.lay_out(next, cx, text);
                line = 0;
            } else {
                if let Some(above) = line.checked_sub(1) {
                    line = above;
                    continue;
                }
                let Some(before) = shown.start.checked_sub(1) else {
                    return Place::at(0);
                };
                shown = self.lay_out(self.text.find(before).start, cx, text);
                line = shown.layout.line_count().saturating_sub(1);
            }
        }
        let start = shown.layout.line_bytes(line).start;
        let y = shown.layout.caret(start, false).y();
        place_in(&shown, Point::new(x, y))
    }
}
