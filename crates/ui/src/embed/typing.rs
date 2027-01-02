//! Input methods for an embedded application. The one that there is is the host's: it is told where the application has its caret, and the
//! application what has been made of the keys. An application says so after each key, and until then nobody knows whether the next one goes into a
//! password: see `Ui::is_unsettled`.

use paranoid_ui_base::Rect;
use paranoid_ui_guest::{Question, Rectangle, Text};

use super::Embed;
use crate::tree::Raw;
use crate::ui::Ui;
use crate::view::Response;
use crate::writing::{Composed, WriteSpot, Written};

/// Where the application is written in.
#[derive(Clone, Copy, Debug)]
pub(super) struct Writes {
    /// 0 for the view, or a popup.
    on: u32,
    /// Another number for each place. What is made for one of them is nothing for the next.
    field: u32,
    caret: Rect,
}

/// Whether the keyboard may be somewhere else once this has been answered.
const fn moves_keyboard(question: &Question) -> bool {
    matches!(
        question,
        Question::Key { .. }
            | Question::Press { .. }
            | Question::Release { .. }
            | Question::Focus { .. }
            | Question::PopupGone { .. }
            | Question::Written { .. }
    )
}

impl<M: 'static> Embed<M> {
    pub(super) fn set_writes(&mut self, on: u32, field: u32, at: Rectangle) {
        let caret = Rect::new(at.x, at.y, at.width, at.height);
        if self.writes.is_none_or(|writes| writes.field != field) {
            self.composed = None;
        }
        self.writes = Some(Writes { on, field, caret });
    }

    pub(super) fn set_writes_not(&mut self) {
        (self.writes, self.composed) = (None, None);
    }

    /// It has just been asked this, and has not answered.
    pub(super) const fn note_asked(&mut self, question: &Question) {
        self.is_moving = moves_keyboard(question);
    }

    fn is_unsettled(&self) -> bool {
        let waits = || self.queue.has(moves_keyboard);
        self.has_come() && !self.hangs && !self.is_shut() && (self.is_moving || waits())
    }

    pub(super) fn written(&mut self, what: Written) -> Response<M> {
        /// So many letters at a time: a message has its limit.
        const AT_ONCE: usize = 8192;
        let Some(Writes { field, .. }) = self.writes else { return Response::unused() };
        self.has_acted = true;
        match what {
            Written::Composing(composed) => {
                // Both sides count in letters, as an input method does.
                let count = |end: usize| {
                    let before = composed.text().get(..end).unwrap_or_default();
                    u32::try_from(before.chars().count()).unwrap_or(u32::MAX)
                };
                let question = Question::Composing {
                    field,
                    text: Text::cut(composed.text()),
                    caret: count(composed.caret()),
                    lit_from: count(composed.lit().start),
                    lit_to: count(composed.lit().end),
                    is_kept: composed.is_kept(),
                };
                self.input(question, None);
                self.composed = Some(composed).filter(|composed| !composed.text().is_empty());
            }
            Written::Text(text) => {
                self.composed = None;
                let mut letters = text.chars().peekable();
                while letters.peek().is_some() {
                    let text = Text::cut(&letters.by_ref().take(AT_ONCE).collect::<String>());
                    self.input(Question::Written { field, text }, None);
                }
            }
        }
        self.pump(Response::none())
    }

    pub(super) fn composed_here(&self) -> Option<Composed> {
        self.composed.clone()
    }
}

impl<M: Clone + 'static> Ui<M> {
    /// Where the user writes in an embedded application that has the keyboard.
    pub(crate) fn embed_write_spot(&self, raw: Raw) -> Option<WriteSpot> {
        let embed = self.embed(raw).filter(|embed| !embed.hangs && !embed.is_shut())?;
        let Writes { on, field, caret } = embed.writes?;
        if on == 0 {
            let inside = self.view_room(raw)?;
            let caret = caret.moved(inside.x(), inside.y()).intersect(inside);
            return Some(WriteSpot { popup: None, raw, caret, field });
        }
        let (popup, size) = embed.place_of_popup(on)?;
        let caret = caret.intersect(Rect::of(size));
        Some(WriteSpot { popup: Some(popup), raw, caret, field })
    }

    /// Whether an embedded application that has the keyboard has yet to say where that is, after something that the user did: the next key may go
    /// into a password.
    pub(crate) fn is_unsettled(&self) -> bool {
        let embed = self.focus.and_then(|raw| self.embed(raw));
        self.active && embed.is_some_and(Embed::is_unsettled)
    }
}
