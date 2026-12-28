//! What another view needs to follow an editor: each change of the text, and which lines are in sight.

use std::ops::Range;

use super::text::Text;
use super::{Editor, GAP};
use crate::view::Response;

/// So many bytes of changes are kept for `take_edits`. Of more it says that all is new.
const MOST_KEPT: usize = 1 << 20;

/// Changes that are kept, however short they are.
const MOST_EDITS: usize = 10_000;

/// A text in the place of some bytes, of the text as the changes before it left it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub bytes: Range<usize>,
    pub text: String,
}

/// All that has changed since this was asked last.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edits {
    /// The number of the text that these changes are to be made to, and that of the one they make. Each change counts one.
    pub from: u64,
    pub to: u64,
    /// In their order. `None` if there were too many, or another text was set: read `Editor::part` for all of it.
    pub edits: Option<Vec<Edit>>,
}

/// A place in the height of a line: 0.5 is its middle, whether it is broken or not.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LinePoint {
    /// Counted from 0.
    pub line: usize,
    pub fraction: f32,
}

/// Changes, until somebody asks for them.
#[derive(Debug)]
pub(super) struct Log {
    from: u64,
    now: u64,
    edits: Option<Vec<Edit>>,
    bytes: usize,
}

impl Log {
    /// All is new to whoever asks first.
    pub(super) const fn new() -> Self {
        Self { from: 0, now: 0, edits: None, bytes: 0 }
    }

    pub(super) fn add(&mut self, bytes: Range<usize>, new: &str) {
        self.now = self.now.saturating_add(1);
        let Some(edits) = &mut self.edits else {
            return;
        };
        self.bytes = self.bytes.saturating_add(new.len());
        if self.bytes > MOST_KEPT || edits.len() >= MOST_EDITS {
            self.edits = None;
        } else {
            edits.push(Edit { bytes, text: new.to_owned() });
        }
    }

    /// Another text was set.
    pub(super) fn forget(&mut self) {
        self.now = self.now.saturating_add(1);
        self.edits = None;
    }

    fn take(&mut self) -> Edits {
        let edits = self.edits.replace(Vec::new());
        self.bytes = 0;
        Edits { from: std::mem::replace(&mut self.from, self.now), to: self.now, edits }
    }
}

/// Where a line is: its top, and its height.
fn line_span(text: &Text, line: usize) -> (i64, i64) {
    let around = text.line_around(text.line_start(line));
    let (first, last) = (text.find(around.start), text.find(around.end));
    let bottom = last.top.saturating_add(last.height.into());
    (first.top, bottom.saturating_sub(first.top).max(1))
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

fn point_at(text: &Text, y: i64) -> LinePoint {
    let y = y.clamp(0, text.height());
    let line = text.line(text.find_down(y).start);
    let (top, height) = line_span(text, line);
    LinePoint { line, fraction: share(y.saturating_sub(top), height) }
}

/// For another view that follows this one: a page made of the text, say.
impl<M> Editor<M> {
    /// Keeps each change for `take_edits`.
    #[must_use]
    pub fn keeps_edits(mut self) -> Self {
        self.log = Some(Log::new());
        self
    }

    /// The changes since this was asked last, whoever made them: the user, or the application. The first time all is new. Ask at the message
    /// of `on_change`. Needs `keeps_edits`, and says that all is new without it.
    pub fn take_edits(&mut self) -> Edits {
        let nothing_kept = Edits { from: 0, to: 0, edits: None };
        self.log.as_mut().map_or(nothing_kept, Log::take)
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
        (point_at(&self.text, top), point_at(&self.text, bottom))
    }

    /// Scrolls until this is at the top of what is in sight, or as near as can be.
    pub fn scroll_to_line(&mut self, to: LinePoint) -> Response<M> {
        self.goes_to = Some(to);
        self.is_stale = true;
        Response::none().layout()
    }

    /// Where `position` has to be for a place in a line to be at the top.
    pub(super) fn position_of(&self, to: LinePoint) -> i64 {
        let (top, height) = line_span(&self.text, to.line.min(self.text.lines().saturating_sub(1)));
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
