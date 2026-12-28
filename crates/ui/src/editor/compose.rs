//! A text in the making, shown at the caret as a part of its line. It is in no layout that is kept, and in no place that is counted: only
//! `Shown` knows of it.

use std::ops::Range;

use paranoid_ui_base::Rect;
use paranoid_ui_text::{Mark, RichText};

use super::history::Kind;
use super::{Editor, Shown};
use crate::theme::Theme;
use crate::view::{Context, Measure, Response};
use crate::writing::{Composed, Written};

/// Where a piece has one.
#[derive(Clone, Copy, Debug)]
pub(super) struct Within {
    /// The byte of the piece that it is before, its length, and where the caret is in it.
    at: usize,
    length: usize,
    caret: usize,
}

impl Shown {
    /// Where a byte of the text is in the layout. That of the caret is in what is being made.
    pub(super) fn own(&self, byte: usize) -> usize {
        let own = byte.saturating_sub(self.start);
        match self.within {
            Some(within) if own == within.at => own.saturating_add(within.caret),
            Some(within) if own > within.at => own.saturating_add(within.length),
            Some(_) | None => own,
        }
    }

    /// The byte that it ends at.
    pub(super) fn end(&self) -> usize {
        let made = self.within.map_or(0, |within| within.length);
        self.start.saturating_add(self.layout.text().len()).saturating_sub(made)
    }
}

impl<M> Editor<M> {
    /// What is being made in the piece that starts at a byte, and where.
    pub(super) fn made_in(&self, start: usize) -> Option<(Within, Composed)> {
        let composed = self.composed.as_ref()?;
        let at = self.caret.byte.checked_sub(start)?;
        if self.text.find(self.caret.byte).start != start {
            return None;
        }
        let within = Within { at, length: composed.text().len(), caret: composed.caret() };
        Some((within, composed.clone()))
    }
}

/// The text of a piece with what is being made in it, with a line below that, and with its marks where they belong now.
pub(super) fn with_composed(
    (within, composed): &(Within, Composed),
    text: &str,
    marks: Vec<(Range<usize>, Mark)>,
    (styled, theme): (impl Fn(&str) -> RichText, &Theme),
) -> RichText {
    let Some((before, after)) = text.split_at_checked(within.at) else {
        return styled(text);
    };
    let all = styled(&[before, composed.text(), after].concat());
    let later = |byte: usize| byte.saturating_add(within.length);
    let moved = |byte: usize| if byte > within.at { later(byte) } else { byte };
    let marks = marks.into_iter().map(|(bytes, mark)| {
        let start = if bytes.start >= within.at { later(bytes.start) } else { bytes.start };
        (start..moved(bytes.end), mark)
    });
    let all = marks.fold(all, |all, (bytes, mark)| all.mark(bytes, mark));
    let on = |byte: usize| within.at.saturating_add(byte);
    let lit = on(composed.lit().start)..on(composed.lit().end);
    all.mark(within.at..later(within.at), Mark::Underline)
        .mark(lit.clone(), Mark::Behind(theme.selected))
        .mark(lit, Mark::Color(theme.text_on_selected))
}

impl<M: 'static> Editor<M> {
    pub(super) fn written(
        &mut self,
        cx: &Context<'_>,
        what: Written,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if self.is_read_only {
            return Response::unused();
        }
        match what {
            Written::Composing(composed) => self.compose(cx, composed, text),
            Written::Text(new) => {
                let was_there = self.composed.take().is_some();
                // As for what is pasted: nothing that is not seen comes in unseen.
                let new = super::input::without_unseen(&new);
                let typed = if new.is_empty() {
                    Response::none()
                } else {
                    self.typed(cx, &new, Kind::Typed, text)
                };
                if !was_there {
                    return typed;
                }
                self.settle(true, cx, text);
                typed.and(Response::none().redraw())
            }
        }
    }

    fn compose(
        &mut self,
        cx: &Context<'_>,
        composed: Composed,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        let is_empty = composed.text().is_empty();
        if is_empty && self.composed.is_none() {
            return Response::none();
        }
        let first = if !is_empty && self.composed.is_none() && !self.selection().is_empty() {
            // It takes the place of what is selected, as a letter does.
            self.typed(cx, "", Kind::Other, text)
        } else {
            Response::none()
        };
        let before = self.before();
        self.composed = (!is_empty).then_some(composed);
        first.and(self.moved(cx, &before, text)).redraw()
    }

    /// Where text is typed, which may be out of sight.
    pub(super) fn written_at(&self) -> Option<Rect> {
        (!self.is_read_only).then(|| self.caret_rect(self.caret).unwrap_or_default())
    }
}
