//! What another view needs to follow an editor: each change of the text, and which lines are in sight.

use std::collections::VecDeque;
use std::ops::Range;

use super::heights::Heights;
use super::text::Text;
use super::{Editor, GAP};
use crate::view::Response;

/// So many bytes of new text are kept in the log. Of what is older it only says where it was.
const MOST_KEPT: usize = 1 << 20;

/// Changes that are kept, however short they are.
const MOST_EDITS: usize = 100_000;

/// A text in the place of some bytes, of the text as the changes before it left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub bytes: Range<usize>,
    pub text: String,
}

/// All that has changed since somebody asked last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edits {
    /// The number of the text that these changes are to be made to, and that of the one they make. Each change counts one.
    pub from: u64,
    pub to: u64,
    /// In their order. `None` if there were too many, or another text was set: read all of it.
    pub edits: Option<Vec<Edit>>,
}

/// A place in the height of a line: 0.5 is its middle, whether it is broken or not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinePoint {
    /// Counted from 0.
    pub line: usize,
    pub fraction: f32,
}

/// Some bytes in the place of others: how many there are now, and what they say as long as that is kept.
#[derive(Clone, Debug)]
pub(super) struct Shift {
    bytes: Range<usize>,
    length: usize,
    text: Option<String>,
}

impl Shift {
    /// The bytes that were replaced, and how many there are now.
    pub(super) fn place(&self) -> (Range<usize>, usize) {
        (self.bytes.clone(), self.length)
    }

    /// Where a place of the text before is in the text after.
    pub(super) fn moves(&self, byte: usize) -> usize {
        if byte <= self.bytes.start {
            byte
        } else if byte >= self.bytes.end {
            byte.saturating_sub(self.bytes.len()).saturating_add(self.length)
        } else {
            // It was in what is another now: as far from the start of that, or at its end.
            let own = byte.saturating_sub(self.bytes.start).min(self.length);
            self.bytes.start.saturating_add(own)
        }
    }
}

/// The changes of a text, for all who follow it.
#[derive(Clone, Debug, Default)]
pub(super) struct Log {
    /// The number of the text now, that of the first of which the changes are here, and of the first of which they are with what they say.
    now: u64,
    first: u64,
    first_text: u64,
    shifts: VecDeque<Shift>,
    bytes: usize,
}

impl Log {
    pub(super) const fn now(&self) -> u64 {
        self.now
    }

    pub(super) fn add(&mut self, bytes: Range<usize>, new: &str) {
        self.now = self.now.saturating_add(1);
        self.bytes = self.bytes.saturating_add(new.len());
        self.shifts.push_back(Shift { bytes, length: new.len(), text: Some(new.to_owned()) });
        while self.bytes > MOST_KEPT && self.first_text < self.now {
            let place = usize::try_from(self.first_text.saturating_sub(self.first)).ok();
            let oldest = place.and_then(|place| self.shifts.get_mut(place));
            let text = oldest.and_then(|shift| shift.text.take());
            self.bytes = self.bytes.saturating_sub(text.map_or(0, |text| text.len()));
            self.first_text = self.first_text.saturating_add(1);
        }
        if self.shifts.len() > MOST_EDITS
            && let Some(shift) = self.shifts.pop_front()
        {
            self.bytes = self.bytes.saturating_sub(shift.text.map_or(0, |text| text.len()));
            self.first = self.first.saturating_add(1);
            self.first_text = self.first_text.max(self.first);
        }
    }

    /// Another text was set.
    pub(super) fn forget(&mut self) {
        let now = self.now.saturating_add(1);
        *self = Self { now, first: now, first_text: now, ..Self::default() };
    }

    /// The changes since the text of a number. `None` if they are not kept any more.
    pub(super) fn since(&self, number: u64) -> Option<impl Iterator<Item = &Shift>> {
        let skipped = usize::try_from(number.checked_sub(self.first)?).ok()?;
        Some(self.shifts.iter().skip(skipped))
    }

    /// The same with what they say.
    pub(super) fn edits(&self, from: u64) -> Edits {
        let edit =
            |shift: &Shift| Some(Edit { bytes: shift.bytes.clone(), text: shift.text.clone()? });
        let edits = self.since(from).and_then(|shifts| shifts.map(edit).collect());
        Edits { from, to: self.now, edits }
    }
}

/// Where a line is: its top, and its height.
fn line_span(text: &Text, heights: &Heights, line: usize) -> (i64, i64) {
    let around = text.line_around(text.line_start(line));
    let (first, last) = (text.find(around.start).at, text.find(around.end).at);
    let top = heights.top(text, first);
    let bottom = heights.top(text, last).saturating_add(heights.height(text, last).into());
    (top, bottom.saturating_sub(top).max(1))
}

#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a part of a line does not need to be more exact than that"
)]
fn share(part: i64, whole: i64) -> f32 {
    (part as f32 / whole as f32).clamp(0.0, 1.0)
}

#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "what is too large, or no number, becomes the nearest there is, or 0"
)]
fn part_of(whole: i64, share: f32) -> i64 {
    (whole as f32 * share.clamp(0.0, 1.0)).round() as i64
}

fn point_at(text: &Text, heights: &Heights, y: i64) -> LinePoint {
    let y = y.clamp(0, heights.all());
    let line = text.line(text.get(heights.find_down(text, y)).start);
    let (top, height) = line_span(text, heights, line);
    LinePoint { line, fraction: share(y.saturating_sub(top), height) }
}

/// For another view that follows this one: a page made of the text, say.
impl<M> Editor<M> {
    /// The changes since this was asked last, whoever made them: the user, the application, or another editor of the same text. The first time
    /// all is new. Ask at the message of `on_change`. For several who follow it by themselves there is `EditorText::edits_since`.
    pub fn take_edits(&mut self) -> Edits {
        let edits = match self.told {
            Some(told) => self.shared.edits_since(told),
            None => Edits { from: 0, to: self.shared.number(), edits: None },
        };
        self.told = Some(edits.to);
        edits
    }

    /// The message when other lines came in sight, or other parts of them, by what the user did: scrolling, typing, moving the caret, or
    /// finding. Not when the application scrolled: then two views that follow each other do not go on for ever.
    #[must_use]
    pub fn on_sight(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_sight = Some(Box::new(message));
        self
    }

    /// Which lines are in sight, from the first to the last. Before the first layout only the start is.
    #[must_use]
    pub fn in_sight(&self) -> (LinePoint, LinePoint) {
        let top = self.scroll_down().position.saturating_sub(GAP.into());
        let bottom = top.saturating_add(self.room.h().into());
        (point_at(&self.text, &self.heights, top), point_at(&self.text, &self.heights, bottom))
    }

    /// Scrolls until this is at the top of what is in sight, or as near as can be.
    pub fn scroll_to_line(&mut self, to: LinePoint) -> Response<M> {
        self.goes_to = Some(to);
        self.is_stale = true;
        Response::none().layout()
    }

    /// Where `position` has to be for a place in a line to be at the top.
    pub(super) fn position_of(&self, to: LinePoint) -> i64 {
        let line = to.line.min(self.text.lines().saturating_sub(1));
        let (top, height) = line_span(&self.text, &self.heights, line);
        let y = top.saturating_add(part_of(height, to.fraction));
        // Nothing before the first line is worth hiding the room above it.
        if y == 0 { 0 } else { y.saturating_add(GAP.into()) }
    }

    /// Says that other lines are in sight, if they are.
    pub(super) fn tell_sight(
        &self,
        before: Option<(LinePoint, LinePoint)>,
        response: Response<M>,
    ) -> Response<M> {
        match (&self.on_sight, before) {
            (Some(message), Some(before)) if self.in_sight() != before => {
                response.message(message())
            }
            _ => response,
        }
    }

    /// Something is about to be done for the user that is laid out later: what is in sight before it is compared then.
    pub(super) fn note_sight(&mut self) {
        self.seen = self.seen.or_else(|| self.sight());
    }

    /// What is in sight now, if anyone wants to know.
    pub(super) fn sight(&self) -> Option<(LinePoint, LinePoint)> {
        self.on_sight.is_some().then(|| self.in_sight())
    }
}
