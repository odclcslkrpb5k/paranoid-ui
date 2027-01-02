//! Text that comes from an input method: made of several keys, as Chinese and Japanese are written, and shown where it will go
//! while it is being made. This is the widgets' side. Who makes it is none of their business.

use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Canvas, Color, Point, Rect};
use paranoid_ui_text::Font;

use crate::menu::PopupId;
use crate::theme::Theme;
use crate::tree::{Node, Raw};
use crate::ui::Ui;
use crate::view::Measure;
use crate::widget::{Entry, Kind};

/// Far more than anybody has in the making at once. It comes from another program.
const MAX_COMPOSED: usize = 1000;

/// What has been made of the keys so far. It is not in the text yet, and may become something else.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct Composed {
    text: String,
    caret: usize,
    lit: Range<usize>,
    is_kept: bool,
}

impl fmt::Debug for Composed {
    /// Without the text, which is nobody else's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Composed").field("bytes", &self.text.len()).finish_non_exhaustive()
    }
}

impl Composed {
    /// The caret and the part that is being worked on are counted in characters. `is_kept` is for one that goes into the text as it is if
    /// the user turns to something else; any other is forgotten then.
    #[must_use]
    pub fn new(text: &str, caret: usize, lit: Range<usize>, is_kept: bool) -> Self {
        // What cannot be shown must not make it more or less than was counted.
        let seen = |c: char| if c.is_control() { char::REPLACEMENT_CHARACTER } else { c };
        let text: String = text.chars().take(MAX_COMPOSED).map(seen).collect();
        let byte = |count: usize| text.char_indices().nth(count).map_or(text.len(), |(at, _)| at);
        let (caret, start) = (byte(caret), byte(lit.start));
        let lit = start..byte(lit.end).max(start);
        Self { text, caret, lit, is_kept }
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The byte that the caret is before.
    #[must_use]
    pub const fn caret(&self) -> usize {
        self.caret
    }

    /// Whether it goes into the text as it is if the user turns to something else.
    #[must_use]
    pub const fn is_kept(&self) -> bool {
        self.is_kept
    }

    /// The bytes that are being worked on: one word of several, for which others are offered. Empty if none is.
    #[must_use]
    pub const fn lit(&self) -> &Range<usize> {
        &self.lit
    }
}

/// What an input method has for the widget that is typed in.
#[derive(Clone, PartialEq, Eq)]
pub enum Written {
    /// Shown where the caret is, in place of what was shown so before. An empty one ends that.
    Composing(Composed),
    /// This goes into the text, as if it had been typed. Nothing is being made any more.
    Text(String),
}

impl fmt::Debug for Written {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Composing(_) => "Composing",
            Self::Text(_) => "Text",
        })
    }
}

/// Where the user writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteSpot {
    pub(crate) popup: Option<PopupId>,
    pub(crate) raw: Raw,
    pub(crate) caret: Rect,
    /// Of several places in one widget: an embedded application has many, and is one view.
    pub(crate) field: u32,
}

impl WriteSpot {
    /// The popup of the window that it is in, if it is in one.
    #[must_use]
    pub const fn popup(&self) -> Option<PopupId> {
        self.popup
    }

    /// Where the caret is, in the window or the popup: what an input method has to offer is shown beside that.
    #[must_use]
    pub const fn caret(&self) -> Rect {
        self.caret
    }

    /// Whether both are in the same place of the same widget, wherever the caret is.
    #[must_use]
    pub fn is_same_widget(&self, other: &Self) -> bool {
        (self.popup, self.raw, self.field) == (other.popup, other.raw, other.field)
    }
}

/// An entry's text with what is being made in it.
pub(crate) struct Drawn {
    pub(crate) text: String,
    pub(crate) caret: usize,
    pub(crate) composed: Range<usize>,
    lit: Range<usize>,
}

impl<M> Entry<M> {
    /// None if nothing is being made.
    pub(crate) fn drawn(&self) -> Option<Drawn> {
        let composed = self.composed.as_ref()?;
        let at = self.line.caret();
        let (before, after) = self.text().split_at_checked(at)?;
        let on = |byte: usize| at.saturating_add(byte);
        Some(Drawn {
            text: [before, &composed.text, after].concat(),
            caret: on(composed.caret),
            composed: at..on(composed.text.len()),
            lit: on(composed.lit.start)..on(composed.lit.end),
        })
    }

    /// Whether an input method may have a part in it. Never for a secret: each key would go to another program.
    const fn is_written(&self) -> bool {
        !self.secret && self.number.is_none()
    }
}

impl Drawn {
    /// Draws all of it, with a line below what is not certain yet.
    pub(crate) fn paint(
        &self,
        canvas: &mut Canvas,
        (font, theme): (&mut Font, &Theme),
        corner: Point,
        ink: Color,
    ) {
        let height = font.line_height();
        font.draw(canvas, corner.x, corner.y, &self.text, ink);
        for (x, width) in font.spans(&self.text, self.lit.clone()) {
            let lit = Rect::new(corner.x.saturating_add(x), corner.y, width, height);
            canvas.fill(lit, theme.selection);
            canvas.clipped(lit, |canvas| {
                font.draw(canvas, corner.x, corner.y, &self.text, theme.text_on_selection);
            });
        }
        let below = corner.y.saturating_add(height).saturating_sub(1);
        for (x, width) in font.spans(&self.text, self.composed.clone()) {
            canvas.fill(Rect::new(corner.x.saturating_add(x), below, width, 1), ink);
        }
        let caret = corner.x.saturating_add(font.width_to(&self.text, self.caret));
        canvas.fill(Rect::new(caret, corner.y, 1, height), ink);
    }
}

/// Input methods.
impl<M: Clone + 'static> Ui<M> {
    /// Where the user writes now, if that is something an input method may have a part in: an `Entry` that is no `secret`, or a view that
    /// says so.
    #[must_use]
    pub fn write_spot(&self) -> Option<WriteSpot> {
        if self.list_has_keyboard() {
            return self.list_write_spot();
        }
        if self.menu.is_some() || !self.active || self.is_deaf() {
            return None;
        }
        let raw = self.focus.filter(|&raw| self.tree.usable(raw))?;
        if self.embeds.contains(&raw) {
            return self.embed_write_spot(raw);
        }
        let node = self.tree.get(raw)?;
        let caret = if let Kind::View(host) = &node.kind {
            host.writes_at()?
        } else if let Kind::Entry(entry) = &node.kind {
            entry.is_written().then(|| self.entry_caret(entry, node.rect))?
        } else {
            return None;
        };
        Some(WriteSpot { popup: None, raw, caret, field: 0 })
    }

    fn entry_caret(&self, entry: &Entry<M>, rect: Rect) -> Rect {
        let mut fonts = self.fonts.get();
        let font = &mut fonts.regular;
        let inside = crate::paint::field_inside(&self.theme, rect, entry.beside(&self.theme));
        let x = match entry.drawn() {
            Some(drawn) => font.width_to(&drawn.text, drawn.caret),
            None => entry.x_of(font, entry.line.caret()),
        };
        let x = inside.x().saturating_add(x).saturating_sub(entry.scroll);
        Rect::new(x, inside.middle(font.line_height()), 1, font.line_height()).intersect(rect)
    }

    /// Hands the widget that is written in what an input method has made. With none, nothing comes of it.
    pub fn write(&mut self, what: Written) {
        if self.write_in_list(&what) {
            return;
        }
        let Some(raw) = self.write_spot().and(self.focus) else {
            return;
        };
        self.composing = match &what {
            Written::Composing(composed) if !composed.text.is_empty() => Some(raw),
            Written::Composing(_) | Written::Text(_) => None,
        };
        self.write_to(raw, what);
    }

    fn write_to(&mut self, raw: Raw, what: Written) {
        if self.is_view(raw) {
            self.with_view(raw, |view, cx, fonts| view.write(cx, what, &mut Measure { fonts }));
            return;
        }
        let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(raw) else {
            return;
        };
        let was_there = entry.composed.take().is_some();
        let text = match what {
            Written::Composing(composed) if composed.text.is_empty() => None,
            Written::Composing(composed) => {
                entry.composed = Some(composed);
                // It takes the place of what is selected, as a letter does.
                let is_first = !was_there && !entry.line.selection().is_empty();
                is_first.then(String::new)
            }
            Written::Text(text) => Some(text).filter(|text| !text.is_empty()),
        };
        self.redraw(raw);
        if let Some(text) = text {
            self.insert(raw, &text);
        }
    }

    /// The user turned to something else while a text was in the making.
    pub(crate) fn end_composing(&mut self) {
        let Some(raw) = self.composing.take() else {
            return;
        };
        self.is_composing_ended = true;
        let composed = match self.tree.get(raw).map(|node| &node.kind) {
            Some(Kind::Entry(entry)) => entry.composed.clone(),
            Some(Kind::View(host)) => host.composed(),
            _ => None,
        };
        let kept = composed.filter(|composed| composed.is_kept);
        self.write_to(
            raw,
            match kept {
                Some(composed) => Written::Text(composed.text),
                None => Written::Composing(Composed::default()),
            },
        );
    }

    /// Whether that has happened since the last call: whoever made the text has to forget it.
    #[must_use]
    pub fn take_composing_ended(&mut self) -> bool {
        let in_list = self.list_composing_ended();
        std::mem::take(&mut self.is_composing_ended) || in_list
    }
}
