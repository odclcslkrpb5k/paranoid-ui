//! Many carets in one editor. The one that was made last is the editor's own; the others lie beside it, and take turns in its place when a key means each of them.

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher as _;
use std::ops::Range;
use std::sync::{LazyLock, Mutex, PoisonError};

use paranoid_ui_base::Point;

use super::follow::Moves;
use super::history::{Kind, Places, Swap};
use super::shared::MOST_PLACES;
use super::{Editor, GAP, Place};
use crate::view::{Context, Measure, Response, Scroll, View as _, ViewEvent};

/// The most carets that there may be.
pub const MOST_CARETS: usize = MOST_PLACES;

/// What a caret has selected: from where it began, and to where the caret is. The same twice if it is only a caret.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selected {
    pub anchor: usize,
    pub caret: usize,
}

impl Selected {
    #[must_use]
    pub fn bytes(self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
}

/// One of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Caret {
    pub(super) anchor: usize,
    pub(super) place: Place,
    pub(super) goal: Option<i32>,
}

impl Caret {
    pub(super) const fn selected(self) -> Selected {
        Selected { anchor: self.anchor, caret: self.place.byte }
    }

    pub(super) fn bytes(self) -> Range<usize> {
        self.selected().bytes()
    }

    const fn is_single(self) -> bool {
        self.anchor == self.place.byte
    }
}

/// A column that is being selected with the mouse.
#[derive(Clone, Copy, Debug)]
pub(super) struct Column {
    /// Where it began, across and down from the start of the text.
    from: (i32, i64),
    /// Where the button went down, until the pointer has moved: then nothing is selected yet.
    pressed: Option<Point>,
}

/// What was copied from several carets last: what all of it hashes to, and how long the text of each was. The text itself is not kept.
#[derive(Debug, Default)]
struct Copied {
    hasher: RandomState,
    last: Mutex<(u64, Vec<usize>)>,
}

static COPIED: LazyLock<Copied> = LazyLock::new(Copied::default);

fn note_copied(all: &str, each: Vec<usize>) {
    let Copied { hasher, last } = &*COPIED;
    *last.lock().unwrap_or_else(PoisonError::into_inner) = (hasher.hash_one(all), each);
}

/// What each of so many carets gets of a text that is pasted: its own part, if there are as many. Otherwise each gets all.
fn parts(all: &str, count: usize) -> Option<Vec<&str>> {
    let Copied { hasher, last } = &*COPIED;
    {
        let copied = last.lock().unwrap_or_else(PoisonError::into_inner);
        if copied.1.len() == count && copied.0 == hasher.hash_one(all) {
            let mut rest = all;
            let mut one = |length: &usize| {
                let (own, after) = rest.split_at_checked(*length)?;
                rest = after.strip_prefix('\n').unwrap_or(after);
                Some(own)
            };
            return copied.1.iter().map(&mut one).collect();
        }
    }
    let lines = all.strip_suffix('\n').unwrap_or(all);
    let lines: Vec<&str> =
        lines.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect();
    (lines.len() == count).then_some(lines)
}

/// Puts those together that lie over each other. What only touches stays apart, but for a caret with nothing selected. The last made says which
/// way, and without it they go back only if all do.
fn united(mut all: Vec<(Caret, bool)>) -> Vec<(Caret, bool)> {
    all.sort_by_key(|(caret, _)| (caret.bytes().start, caret.bytes().end));
    let mut done: Vec<(Caret, bool)> = Vec::with_capacity(all.len());
    for (caret, is_last) in all {
        let bytes = caret.bytes();
        if let Some((before, was_last)) = done.last_mut() {
            let own = before.bytes();
            let touches = bytes.start == own.end && (caret.is_single() || before.is_single());
            if bytes.start < own.end || touches || bytes == own {
                let by = if is_last { caret } else { *before };
                let all = own.start..own.end.max(bytes.end);
                let is_same = by.bytes() == all;
                let goes_back = |caret: Caret| caret.place.byte < caret.anchor;
                let is_backward = if is_last || *was_last {
                    goes_back(by)
                } else {
                    goes_back(*before) && goes_back(caret)
                };
                let (anchor, to) =
                    if is_backward { (all.end, all.start) } else { (all.start, all.end) };
                let place = if is_same && by.place.byte == to { by.place } else { Place::at(to) };
                (*before, *was_last) = (Caret { anchor, place, ..by }, *was_last || is_last);
                continue;
            }
        }
        done.push((caret, is_last));
    }
    done
}

/// What the application does with them.
impl<M> Editor<M> {
    /// Lets the user have several carets: with Ctrl and a click or a drag; with Alt, Shift and Up or Down, above and below; and a column, with the middle button dragged,
    /// or the right one with Shift. What is typed is typed at each. Escape leaves the last one made. What the middle button pastes comes when it is let go.
    #[must_use]
    pub const fn many_carets(mut self) -> Self {
        self.has_many = true;
        self
    }

    /// What each caret has selected, in the order of the text. `selection` is that of the one made last.
    #[must_use]
    pub fn selections(&self) -> Vec<Selected> {
        self.in_order().into_iter().map(|(caret, _)| caret.selected()).collect()
    }

    /// Selects all of these, with a caret for each, and brings the last of them in sight. Those that lie over each other become one. No more than `MOST_CARETS`: what is
    /// before the last of so many is left out. Without `many_carets` as well, but then the user cannot make any.
    pub fn select_many(&mut self, all: &[Selected]) -> Response<M> {
        self.follow_others();
        let Some((last, others)) = all.split_last() else {
            return Response::none();
        };
        let caret = |one: &Selected| Caret {
            anchor: self.text.stop_at(one.anchor),
            place: Place::at(self.text.stop_at(one.caret)),
            goal: None,
        };
        let skipped = others.len().saturating_sub(MOST_CARETS.saturating_sub(1));
        let (last, others) = (caret(last), others.iter().skip(skipped).map(caret).collect());
        self.others = others;
        self.set_own(last);
        self.unite();
        self.moved_from_outside()
    }
}

/// What the carets are.
impl<M> Editor<M> {
    const fn own(&self) -> Caret {
        Caret { anchor: self.anchor, place: self.caret, goal: self.goal }
    }

    const fn set_own(&mut self, caret: Caret) {
        (self.anchor, self.caret, self.goal) = (caret.anchor, caret.place, caret.goal);
    }

    pub(super) const fn is_many(&self) -> bool {
        !self.others.is_empty()
    }

    /// All of them in the order of the text, and which one was made last.
    fn in_order(&self) -> Vec<(Caret, bool)> {
        let mut all: Vec<_> = self.others.iter().map(|caret| (*caret, false)).collect();
        all.push((self.own(), true));
        all.sort_by_key(|(caret, _)| (caret.bytes().start, caret.bytes().end));
        all
    }

    /// The bytes that are selected, in the order of the text. While one is still being dragged they may lie over each other.
    pub(super) fn all_selections(&self) -> Vec<Range<usize>> {
        let own = (self.own(), true);
        let others = self.others.iter().map(|caret| (*caret, false));
        united(others.chain([own]).collect()).into_iter().map(|(caret, _)| caret.bytes()).collect()
    }

    /// Puts together what lies over each other.
    pub(super) fn unite(&mut self) {
        if !self.is_many() {
            return;
        }
        let mut all = std::mem::take(&mut self.others);
        // Those that were made first go, if there are too many.
        let more = all.len().saturating_sub(MOST_CARETS.saturating_sub(1));
        all.drain(..more);
        let all: Vec<_> = all.into_iter().map(|caret| (caret, false)).collect();
        let own = (self.own(), true);
        for (caret, is_last) in united([all, vec![own]].concat()) {
            if is_last {
                self.set_own(caret);
            } else {
                self.others.push(caret);
            }
        }
    }

    /// Does the same for each: the others first, and then the last made.
    fn each(&mut self, mut what: impl FnMut(&mut Self)) {
        let mut others = std::mem::take(&mut self.others);
        // What an input method makes is at the last one only.
        let composed = self.composed.take();
        for caret in &mut others {
            let own = self.own();
            self.set_own(*caret);
            what(self);
            *caret = self.own();
            self.set_own(own);
        }
        (self.others, self.composed) = (others, composed);
        what(self);
    }

    /// Moves them with the text.
    pub(super) fn follow_moves(&mut self, moves: &Moves) {
        let text = &self.text;
        let go = |caret: &mut Caret| {
            // Even one that stays may be within a character now: an accent came after it.
            caret.anchor = text.stop_at(moves.of(caret.anchor, false));
            let byte = text.stop_at(moves.of(caret.place.byte, false));
            if byte != caret.place.byte {
                caret.place = Place::at(byte);
            }
        };
        self.others.iter_mut().for_each(go);
        let mut own = self.own();
        go(&mut own);
        self.set_own(own);
        self.unite();
    }

    /// As a step of the history has them.
    pub(super) fn places(&self) -> Places {
        let others = self.others.iter().map(|caret| (caret.anchor, caret.place.byte));
        others.chain([(self.anchor, self.caret.byte)]).collect()
    }

    pub(super) fn set_places(&mut self, places: &[(usize, usize)]) {
        let caret = |&(anchor, byte): &(usize, usize)| {
            let byte = if anchor == byte { self.stop_after(byte) } else { self.text.stop_at(byte) };
            let anchor = if anchor == byte { byte } else { self.text.stop_at(anchor) };
            Caret { anchor, place: Place::at(byte), goal: None }
        };
        let Some((own, others)) = places.split_last() else {
            return;
        };
        let (own, others) = (caret(own), others.iter().map(caret).collect());
        self.others = others;
        self.set_own(own);
        self.unite();
    }
}

/// What the keys do with them.
impl<M: 'static> Editor<M> {
    /// Moves each. The answer is that for the last made, which says whether it is such a key at all.
    pub(super) fn move_each(
        &mut self,
        mut to: impl FnMut(&mut Self) -> Option<Place>,
        is_selecting: bool,
        keeps_goal: bool,
    ) -> bool {
        let Some(own) = to(self) else {
            return false;
        };
        let mut is_first = true;
        let last = self.others.len();
        let mut number = 0_usize;
        self.each(|editor| {
            let place = if number == last && is_first {
                is_first = false;
                Some(own)
            } else {
                to(editor)
            };
            number = number.saturating_add(1);
            if let Some(place) = place {
                editor.caret = place;
                if !is_selecting {
                    editor.anchor = place.byte;
                }
            }
            if !keeps_goal {
                editor.goal = None;
            }
        });
        self.unite();
        true
    }

    /// Puts texts in the place of some bytes for each caret, as one step. What `what` says is worked out on the text before it. What lies over each other is done once. Every caret
    /// then stands after its text. False if there would be too much, and then nothing is done.
    pub(super) fn change_each(
        &mut self,
        mut what: impl FnMut(&mut Self, usize) -> (Range<usize>, String),
        kind: Kind,
    ) -> Option<bool> {
        // In the order of the text, for those that care which one they are.
        let mut order = self.in_order();
        let others = std::mem::take(&mut self.others);
        let own_before = self.own();
        let mut places: Vec<(Range<usize>, String, bool)> = Vec::with_capacity(order.len());
        let before = {
            let (own, others): (Vec<_>, Vec<_>) = order.iter().partition(|(_, is_own)| *is_own);
            let all = others.into_iter().chain(own);
            all.map(|(caret, _)| (caret.anchor, caret.place.byte)).collect::<Places>()
        };
        // It is not even put together if it is more than there may be: a long text for each of thousands would take all memory.
        let mut all = 0_usize;
        for (number, (caret, is_own)) in order.iter_mut().enumerate() {
            self.set_own(*caret);
            let (bytes, new) = what(self, number);
            all = all.saturating_add(new.len());
            if all > self.max {
                self.set_own(own_before);
                self.others = others;
                return None;
            }
            if let Some((last, text, was_own)) = places.last_mut()
                && bytes.start < last.end
            {
                last.end = last.end.max(bytes.end);
                text.push_str(&new);
                *was_own |= *is_own;
            } else {
                places.push((bytes, new, *is_own));
            }
        }
        self.set_own(own_before);
        let (mut gone, mut come) = (0_usize, 0_usize);
        let (mut after, mut own, mut swaps) = (Vec::new(), (0, 0), Vec::new());
        for (bytes, new, is_own) in places {
            let start = bytes.start.saturating_sub(gone).saturating_add(come);
            let end = start.saturating_add(new.len());
            gone = gone.saturating_add(bytes.len());
            come = come.saturating_add(new.len());
            if is_own {
                own = (end, end);
            } else {
                after.push((end, end));
            }
            if !bytes.is_empty() || !new.is_empty() {
                let removed = self.text.part(bytes.clone());
                swaps.push(Swap { at: bytes.start, removed, inserted: new });
            }
        }
        after.push(own);
        if swaps.is_empty() {
            self.others = others;
            return Some(false);
        }
        if come > gone && self.text.len().saturating_sub(gone).saturating_add(come) > self.max {
            self.others = others;
            return None;
        }
        // The others need not follow: where they are then is known.
        self.shared.swap(swaps, kind, before, Some(after.clone()));
        self.follow_in_place();
        self.set_places(&after);
        Some(true)
    }

    /// Types texts at each caret: the first at the first, and so on.
    pub(super) fn type_each(
        &mut self,
        cx: &Context<'_>,
        mut new: impl FnMut(&mut Self, usize) -> String,
        kind: Kind,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if self.is_read_only {
            return Response::unused();
        }
        let before = self.before();
        let is_selected = self.in_order().iter().any(|(caret, _)| !caret.is_single());
        let kind = if is_selected { Kind::Other } else { kind };
        let what = |editor: &mut Self, number: usize| (editor.selection(), new(editor, number));
        match self.change_each(what, kind) {
            Some(true) => self.changed(cx, &before, text),
            Some(false) => Response::none(),
            None => Response::none().bell(),
        }
    }

    pub(super) fn paste_each(
        &mut self,
        cx: &Context<'_>,
        new: &str,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let parts = parts(new, self.others.len().saturating_add(1));
        let clean = super::input::without_unseen;
        let parts: Option<Vec<String>> = parts.map(|parts| parts.into_iter().map(clean).collect());
        let all = clean(new);
        let own = |_: &mut Self, number: usize| match &parts {
            Some(parts) => parts.get(number).cloned().unwrap_or_default(),
            None => all.clone(),
        };
        self.type_each(cx, own, Kind::Other, text)
    }

    /// What is copied: what is selected, or with several carets the lines of those that have nothing selected. None if that is more than there may be of a text: many on
    /// one long line have it many times.
    pub(super) fn copied(&self) -> Option<String> {
        if !self.is_many() {
            return Some(self.selected_text());
        }
        let mut length = 0_usize;
        let each = |(caret, _): (Caret, bool)| {
            let bytes = caret.bytes();
            let bytes = if bytes.is_empty() { self.text.line_around(bytes.start) } else { bytes };
            length = length.saturating_add(bytes.len());
            (length <= self.max.max(self.text.len())).then(|| self.text.part(bytes))
        };
        let each: Vec<String> = self.in_order().into_iter().map(each).collect::<Option<_>>()?;
        let all = each.join("\n");
        note_copied(&all, each.iter().map(String::len).collect());
        Some(all)
    }

    /// Deletes what `copied` says.
    pub(super) fn cut_each(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        let before = self.before();
        let what = |editor: &mut Self, _| {
            let bytes = editor.selection();
            if !bytes.is_empty() {
                return (bytes, String::new());
            }
            // With its end, or that of the line before it.
            let line = editor.text.line_around(bytes.start);
            let is_last = line.end >= editor.text.len();
            let start = if is_last { line.start.saturating_sub(1) } else { line.start };
            (start..line.end.saturating_add((!is_last).into()), String::new())
        };
        match self.change_each(what, Kind::Other) {
            Some(true) => self.changed(cx, &before, text),
            Some(false) | None => Response::none(),
        }
    }

    /// What each has selected, for the middle button.
    pub(super) fn all_selected(&self) -> String {
        let all = self.in_order().into_iter().map(|(caret, _)| self.text.part(caret.bytes()));
        let all: Vec<String> = all.filter(|text| !text.is_empty()).collect();
        all.join("\n")
    }

    /// Another caret above each, or below.
    pub(super) fn add_beyond(
        &mut self,
        by: i32,
        cx: &Context<'_>,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let before = self.before();
        let mut new = Vec::new();
        self.each(|editor| {
            let place = editor.up_or_down(by, cx, text);
            new.push(Caret { anchor: place.byte, place, goal: editor.goal });
        });
        // The new ones are those made last.
        if let Some(last) = new.pop() {
            self.others.push(self.own());
            self.others.extend(new);
            self.set_own(last);
        }
        self.unite();
        self.moved(cx, &before, text)
    }

    /// Leaves the last made. False if there is no other.
    pub(super) fn leave_one(&mut self) -> bool {
        !std::mem::take(&mut self.others).is_empty()
    }
}

/// What the mouse does with them.
impl<M: 'static> Editor<M> {
    /// Keeps those that there are, as another one is made.
    pub(super) fn keep_own(&mut self) {
        self.others.push(self.own());
    }

    /// From the start of the text to a point of the view.
    fn in_text(&self, at: Point) -> (i32, i64) {
        let small = |n: i64| i32::try_from(n).unwrap_or(i32::MAX);
        let x = at.x.saturating_sub(GAP).saturating_sub(self.gutter);
        let y = i64::from(at.y.saturating_sub(GAP)).saturating_add(self.position);
        (x.saturating_add(small(self.aside)), y)
    }

    /// The button went down that selects a column if it is dragged.
    pub(super) fn press_column(&mut self, at: Point) {
        self.column = Some(Column { from: self.in_text(at), pressed: Some(at) });
    }

    /// It came up. True if the pointer had not moved.
    pub(super) const fn release_column(&mut self) -> bool {
        match self.column.take() {
            Some(column) => column.pressed.is_some(),
            None => false,
        }
    }

    /// It is moved, or held outside the view.
    pub(super) fn drag_column(
        &mut self,
        cx: &Context<'_>,
        at: Point,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let Some(column) = &mut self.column else {
            return Response::none();
        };
        let threshold = u32::try_from(cx.drag_threshold).unwrap_or(0);
        if let Some(from) = column.pressed {
            if from.x.abs_diff(at.x).max(from.y.abs_diff(at.y)) <= threshold {
                return Response::none();
            }
            column.pressed = None;
        }
        let from = column.from;
        let before = self.before();
        self.shared.close_step();
        let along = self.scroll_along(cx, at, text);
        self.select_column(from, self.in_text(at), cx, text);
        self.moved(cx, &before, text).and(along)
    }

    /// Selects in each line that is seen between two points what is between them across. Lines that do not go so far are left out, unless none does.
    fn select_column(
        &mut self,
        (from_x, from_y): (i32, i64),
        (to_x, to_y): (i32, i64),
        cx: &Context<'_>,
        text: &mut Measure<'_>,
    ) {
        let whole = self.text.clone();
        let is_up = to_y < from_y;
        let (top, bottom) = (from_y.min(to_y).max(0), from_y.max(to_y).max(0));
        let mut all = Vec::new();
        let mut found = Some(whole.get(self.heights.find_down(&whole, top)));
        while let Some(piece) = found {
            let shown = self.lay_out(piece.start, cx, text);
            if shown.top > bottom && !all.is_empty() || all.len() >= MOST_CARETS {
                break;
            }
            for line in 0..shown.layout.line_count() {
                let start = shown.layout.caret(shown.layout.line_bytes(line).start, false);
                let line_top = shown.top.saturating_add(start.y().into());
                let line_bottom = line_top.saturating_add(start.h().into());
                let is_beyond = line_top > bottom || line_bottom <= top;
                // Below the last line that is still one.
                let is_last = whole.next(&piece).is_none()
                    && line.saturating_add(1) == shown.layout.line_count();
                if is_beyond && !(is_last && all.is_empty()) || all.len() >= MOST_CARETS {
                    continue;
                }
                let place = |x: i32| super::place_in(&shown, Point::new(x, start.y()));
                let (anchor, place) = (place(from_x).byte, place(to_x));
                all.push(Caret { anchor, place, goal: None });
            }
            found = whole.next(&piece);
        }
        if all.iter().any(|caret| !caret.is_single()) {
            all.retain(|caret| !caret.is_single());
        }
        if is_up {
            all.reverse();
        }
        if let Some(last) = all.pop() {
            self.others = all;
            self.set_own(last);
            self.unite();
        }
    }

    /// What an event does if there may be several carets and it is one that is about them.
    pub(super) fn many_event(
        &mut self,
        cx: &Context<'_>,
        event: ViewEvent,
        text: &mut Measure<'_>,
    ) -> Option<Response<M>> {
        use paranoid_ui_base::{Button, Want};
        if !self.has_many {
            return None;
        }
        Some(match event {
            ViewEvent::Pressed { at, button: Button::Middle, .. } => {
                self.press_column(at);
                Response::none()
            }
            ViewEvent::Pressed { at, button: Button::Right, held, .. } if held.shift => {
                self.press_column(at);
                Response::none()
            }
            ViewEvent::Moved { at, .. } if self.column.is_some() => self.drag_column(cx, at, text),
            ViewEvent::Timer(super::input::ALONG) if self.column.is_some() => {
                self.drag_column(cx, cx.pointer?, text)
            }
            ViewEvent::Released { at, button } if self.column.is_some() => {
                if !self.release_column() {
                    let response = Response::none().stop_timer(super::input::ALONG);
                    return Some(self.offer_selected(response));
                }
                if button != Button::Middle || self.is_read_only {
                    return Some(Response::none());
                }
                let before = self.before();
                self.leave_one();
                self.caret = self.place_at(at);
                self.anchor = self.caret.byte;
                self.moved(cx, &before, text).paste_selected(Want::text())
            }
            ViewEvent::Cancelled => {
                self.column = None;
                return None;
            }
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Wheel { .. }
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Key(..)
            | ViewEvent::Focus(_)
            | ViewEvent::Timer(_) => return None,
        })
    }

    /// How far down the text is scrolled, with the scrollbar's word for it.
    pub(super) fn scroll_along(
        &mut self,
        cx: &Context<'_>,
        at: Point,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let is_outside = at.y < 0 || at.y >= self.room.h();
        if !is_outside {
            return Response::none().stop_timer(super::input::ALONG);
        }
        // Further, the further out it is.
        let out = if at.y < 0 { at.y } else { at.y.saturating_sub(self.room.h()) };
        let by = i64::from(out).clamp(-200, 200).saturating_add(out.signum().into());
        let by = by.checked_div(4).unwrap_or(0).saturating_add(out.signum().into());
        let scroll: Scroll = self.scroll();
        self.position = scroll.clamp(scroll.position.saturating_add(by));
        self.settle(false, cx, text);
        Response::none().timer(super::input::ALONG, super::input::ALONG_EVERY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unite(all: &[(usize, usize)]) -> Vec<(usize, usize)> {
        let last = all.len().saturating_sub(1);
        let caret = |(number, &(anchor, byte)): (usize, &(usize, usize))| {
            (Caret { anchor, place: Place::at(byte), goal: None }, number == last)
        };
        let all = united(all.iter().enumerate().map(caret).collect());
        all.into_iter().map(|(caret, _)| (caret.anchor, caret.place.byte)).collect()
    }

    #[test]
    fn what_lies_over_each_other_is_one() {
        // Two that touch stay two, or all that are the same in "aaaa" would be one.
        assert_eq!(unite(&[(2, 4), (0, 2)]), [(0, 2), (2, 4)]);
        assert_eq!(unite(&[(0, 2), (2, 2)]), [(0, 2)]);
        assert_eq!(unite(&[(2, 2), (2, 4)]), [(2, 4)]);
        assert_eq!(unite(&[(1, 1), (1, 1), (3, 3)]), [(1, 1), (3, 3)]);
        // The last made says which way.
        assert_eq!(unite(&[(0, 3), (5, 2)]), [(5, 0)]);
        assert_eq!(unite(&[(5, 2), (0, 3)]), [(0, 5)]);
        assert_eq!(unite(&[(0, 9), (5, 2), (4, 4)]), [(0, 9)]);
    }

    #[test]
    fn each_caret_gets_its_own_part() {
        let own = |all: &str, count| parts(all, count).map(|parts| parts.join("|"));
        assert_eq!(own("a\r\nb\n", 2), Some("a|b".into()), "lines of another program");
        assert_eq!(own("a\nb", 3), None);
        // What was copied here is known again, with line ends in it.
        note_copied("a\nb\nc", vec![3, 1]);
        assert_eq!(own("a\nb\nc", 2), Some("a\nb|c".into()));
        assert_eq!(own("a\nb\nc", 3), Some("a|b|c".into()));
        assert_eq!(own("x\ny\nz", 2), None);
    }
}
