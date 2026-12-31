//! A text between two lines that is no part of the text: what was there before, say, with buttons above it. It can be read, selected and copied.

use std::ops::Range;
use std::sync::Arc;

use paranoid_ui_base::{Button, Point, Pointer, Rect};
use paranoid_ui_text::{Layout, Mark};

use super::follow::Moves;
use super::heights::Before;
use super::shared::TextCopy;
use super::{Editor, GAP};
use crate::view::{Context, Measure, Painter, Response, TextStyle, ViewEvent};

/// Beside the words of a button, and between two.
const BESIDE: i32 = 8;

/// Some text to show between two lines: `Editor::set_block`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextBlock {
    line: usize,
    text: Arc<str>,
    marks: Vec<(Range<usize>, Mark)>,
    buttons: Vec<String>,
}

impl TextBlock {
    /// Before the line with this number, from 0, or after the last. All of it is laid out at once: it is meant for some hundred lines, and not for a file.
    #[must_use]
    pub fn new(line: usize, text: impl Into<Arc<str>>) -> Self {
        Self { line, text: text.into(), marks: Vec::new(), buttons: Vec::new() }
    }

    /// Marks some bytes of it: the words that are others now, say.
    #[must_use]
    pub fn mark(mut self, bytes: Range<usize>, mark: Mark) -> Self {
        self.marks.push((bytes, mark));
        self
    }

    /// Adds a button above the text, from the left to the right. `with_block` has the message.
    #[must_use]
    pub fn button(mut self, words: impl Into<String>) -> Self {
        self.buttons.push(words.into());
        self
    }
}

/// The one that is shown.
#[derive(Clone, Debug)]
pub(super) struct Placed {
    block: TextBlock,
    /// The byte that the line after it starts at. None after the last.
    byte: Option<usize>,
    layout: Option<Arc<Layout>>,
    /// From its own corner.
    buttons: Vec<Rect>,
    text: Point,
    height: i32,
    /// From where to where, in its text.
    selected: (usize, usize),
    is_dragged: bool,
    /// The button that is down, and whether the pointer is still on it.
    held: Option<(usize, bool)>,
    /// It was not laid out yet, and is to be brought in sight then.
    is_new: bool,
}

impl Placed {
    fn selection(&self) -> Range<usize> {
        self.selected.0.min(self.selected.1)..self.selected.0.max(self.selected.1)
    }

    pub(super) fn selected_text(&self) -> Option<&str> {
        self.block.text.get(self.selection()).filter(|text| !text.is_empty())
    }

    fn button_at(&self, at: Point) -> Option<usize> {
        self.buttons.iter().position(|rect| rect.contains(at))
    }

    /// The byte of its text that is nearest to a point.
    fn nearest(&self, at: Point) -> usize {
        let at = Point::new(at.x.saturating_sub(self.text.x), at.y.saturating_sub(self.text.y));
        self.layout.as_ref().map_or(0, |layout| layout.nearest(at))
    }
}

/// A block between two lines.
impl<M> Editor<M> {
    /// The message when a button of the block is pressed, with its number from the left.
    #[must_use]
    pub fn with_block(mut self, on_button: impl Fn(usize) -> M + 'static) -> Self {
        self.on_block = Some(Box::new(on_button));
        self
    }

    /// Shows a text between two lines, in the place of any that is shown, and brings it in sight; or none. `of` is the text whose lines it goes by: if that was changed since, it is
    /// where its line is now, and goes on with it. It is no part of the text: the caret goes past it, and nothing finds what it says. Its own text can be selected with the mouse, and copied.
    pub fn set_block(&mut self, of: &TextCopy, block: Option<TextBlock>) -> Response<M> {
        self.follow_others();
        let Some(block) = block else {
            self.block = None;
            self.heights.set_gap(None);
            self.is_stale = true;
            return Response::none().layout();
        };
        let mut moves = Moves::default();
        if !self.shared.shifts_since(of.number(), |shift| shift.add_to(&mut moves)) {
            return Response::none().layout();
        }
        let is_within = block.line < of.lines();
        let byte = is_within.then(|| moves.ready().of(of.line(block.line).start, true));
        self.block = Some(Placed {
            block,
            byte,
            layout: None,
            buttons: Vec::new(),
            text: Point::default(),
            height: 0,
            selected: (0, 0),
            is_dragged: false,
            held: None,
            is_new: true,
        });
        self.is_stale = true;
        Response::none().layout()
    }

    /// The block that is shown, and the line that it is before now.
    #[must_use]
    pub fn block(&self) -> Option<(&TextBlock, usize)> {
        let placed = self.block.as_ref()?;
        let line = placed.byte.map_or(self.text.lines(), |byte| self.text.line(byte));
        Some((&placed.block, line))
    }

    /// What is selected in it.
    pub(super) fn block_text(&self) -> Option<&str> {
        self.block.as_ref()?.selected_text()
    }

    /// Goes with the text.
    pub(super) fn follow_block(&mut self, moves: &Moves) {
        if let Some(placed) = &mut self.block {
            placed.byte = placed.byte.map(|byte| {
                // Before a whole line, wherever the end of the one before it has gone.
                self.text.line_start(self.text.line(moves.of(byte, true)))
            });
            self.keep_gap();
        }
    }

    /// Has the heights leave room for it.
    fn keep_gap(&mut self) {
        let gap = self.block.as_ref().map(|placed| {
            let before = placed.byte.map(|byte| self.text.find(byte).at);
            (before.map_or(Before::End, Before::Piece), placed.height.into())
        });
        self.heights.set_gap(gap);
    }

    /// Lays it out for the room there is, if that is another or it is new.
    pub(super) fn lay_out_block(
        &mut self,
        is_other: bool,
        cx: &Context<'_>,
        measure: &mut Measure<'_>,
    ) {
        let Some(mut placed) = self.block.take() else {
            return;
        };
        if is_other || placed.layout.is_none() {
            let edge = i32::from(cx.theme.bevel);
            let inside = edge.saturating_add(GAP);
            let room = self.across().saturating_sub(GAP.saturating_mul(2)).max(1);
            let marks = placed.block.marks.iter().cloned();
            let plain = self.styled(&placed.block.text, cx, measure);
            let styled = marks.fold(plain, |text, (bytes, mark)| text.mark(bytes, mark));
            let layout = measure.lay_out(&styled, self.wraps.then_some(room));
            let mut y = inside;
            placed.buttons.clear();
            if !placed.block.buttons.is_empty() {
                let height = measure.line_height(TextStyle::Regular);
                let height = height.saturating_add(edge.saturating_add(2).saturating_mul(2));
                let mut x = inside;
                for words in &placed.block.buttons {
                    let width = measure.width(TextStyle::Regular, words);
                    let width = width.saturating_add(BESIDE.saturating_mul(2));
                    placed.buttons.push(Rect::new(x, y, width, height));
                    x = x.saturating_add(width).saturating_add(GAP);
                }
                y = y.saturating_add(height).saturating_add(GAP);
            }
            // Its letters stand below those of the text.
            placed.text = Point::new(GAP, y);
            self.widest = self.widest.max(layout.size().w());
            placed.height = y.saturating_add(layout.size().h()).saturating_add(inside);
            placed.layout = Some(Arc::new(layout));
        }
        let is_new = std::mem::take(&mut placed.is_new);
        let height = i64::from(placed.height);
        self.block = Some(placed);
        self.keep_gap();
        if is_new {
            // All of it, or as much as there is room for from its start.
            let top = self.heights.gap_top(&self.text);
            let bottom =
                top.saturating_add(height).saturating_add(i64::from(GAP).saturating_mul(2));
            let page = i64::from(self.room.h());
            self.goes_to = None;
            self.position = self.position.max(bottom.saturating_sub(page)).min(top);
        }
    }

    /// Where it is in the view.
    fn block_rect(&self) -> Option<Rect> {
        let placed = self.block.as_ref()?;
        let y = self.heights.gap_top(&self.text).saturating_sub(self.position);
        let most = i64::from(i32::MAX / 2);
        let y = i32::try_from(y.clamp(most.saturating_neg(), most)).unwrap_or(0);
        Some(Rect::new(self.gutter, y.saturating_add(GAP), self.across(), placed.height))
    }

    /// The block, and a point from its corner, if that is on it.
    fn in_block(&self, at: Point) -> Option<(&Placed, Point)> {
        let rect = self.block_rect().filter(|rect| rect.contains(at))?;
        let at = Point::new(at.x.saturating_sub(rect.x()), at.y.saturating_sub(rect.y()));
        Some((self.block.as_ref()?, at))
    }

    /// How far the text is scrolled to the side.
    fn aside_shift(&self) -> i32 {
        i32::try_from(self.aside).unwrap_or(i32::MAX)
    }

    pub(super) fn pointer_on_block(&self, at: Point) -> Option<Pointer> {
        let (placed, at) = self.in_block(at)?;
        let is_text = placed.button_at(at).is_none() && at.y >= placed.text.y;
        Some(if is_text { Pointer::Text } else { Pointer::Arrow })
    }

    pub(super) fn paint_block(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (Some(rect), Some(placed)) = (self.block_rect(), &self.block) else {
            return;
        };
        if rect.intersect(painter.exposed()).is_empty() {
            return;
        }
        let theme = cx.theme;
        // A shade of its own says that it is not the text.
        painter.fill(rect, theme.trough.over(theme.view, 0x60));
        painter.edge(rect, theme.sunken(), theme.bevel);
        for (number, (words, button)) in
            placed.block.buttons.iter().zip(&placed.buttons).enumerate()
        {
            let button = button.moved(rect.x(), rect.y());
            let is_down = placed.held == Some((number, true));
            painter.fill(button, theme.face);
            let edges = if is_down { theme.sunken() } else { theme.raised() };
            painter.edge(button, edges, theme.bevel);
            let height = painter.measure().line_height(TextStyle::Regular);
            let at = Point::new(button.x().saturating_add(BESIDE), button.middle(height));
            painter.text(at, TextStyle::Regular, words, theme.text);
        }
        if let Some(layout) = &placed.layout {
            let (x, y) = (rect.x().saturating_sub(self.aside_shift()), rect.y());
            let at = Point::new(x.saturating_add(placed.text.x), y.saturating_add(placed.text.y));
            let inside = rect.inset(theme.bevel.into());
            painter.clipped(inside, |painter| {
                painter.layout(at, layout);
                for part in layout.rects(&placed.selection()) {
                    let part = part.moved(at.x, at.y);
                    painter.fill(part, theme.selected);
                    painter.clipped(part, |painter| {
                        painter.layout_in(at, layout, theme.text_on_selected);
                    });
                }
            });
        }
    }

    /// What an event does if it is one about the block.
    pub(super) fn block_event(&mut self, event: ViewEvent) -> Option<Response<M>> {
        self.block.as_ref()?;
        match event {
            ViewEvent::Pressed { at, button, held, count } => {
                let aside = self.aside_shift();
                let found = self.in_block(at).map(|(placed, at)| {
                    let there = Point::new(at.x.saturating_add(aside), at.y);
                    (placed.button_at(at), placed.nearest(there), placed.selected.0)
                });
                // Beside it there is no line.
                let rows = self.block_rect()?;
                if found.is_none() && at.y >= rows.y() && at.y < rows.bottom() {
                    return Some(Response::none());
                }
                let had = self.block.as_ref().is_some_and(|it| !it.selection().is_empty());
                let placed = self.block.as_mut()?;
                let Some((on, byte, anchor)) = found else {
                    placed.selected = (0, 0);
                    // A press on the text does what it does there, and this is drawn without what was selected.
                    return if had { self.redraw_once() } else { None };
                };
                if button != Button::Left {
                    return Some(Response::none());
                }
                if let Some(number) = on {
                    placed.held = Some((number, true));
                } else {
                    let layout = placed.layout.as_ref()?;
                    placed.selected = match count {
                        0 | 1 => (if held.shift { anchor } else { byte }, byte),
                        2 => {
                            let word = layout.word_at(byte);
                            (word.start, word.end)
                        }
                        _ => {
                            let text = layout.text();
                            let before = text.get(..byte).unwrap_or_default();
                            let after = text.get(byte..).unwrap_or_default();
                            let start = before.rfind('\n').map_or(0, |at| at.saturating_add(1));
                            let end = after.find('\n').unwrap_or(after.len());
                            (start, byte.saturating_add(end))
                        }
                    };
                    placed.is_dragged = count < 2;
                }
                Some(Response::none().redraw())
            }
            ViewEvent::Moved { at, .. } => {
                let (rect, aside) = (self.block_rect()?, self.aside_shift());
                let own = Point::new(at.x.saturating_sub(rect.x()), at.y.saturating_sub(rect.y()));
                let placed = self.block.as_mut()?;
                if let Some((number, is_on)) = &mut placed.held {
                    *is_on = placed.buttons.get(*number).is_some_and(|rect| rect.contains(own));
                } else if placed.is_dragged {
                    let there = Point::new(own.x.saturating_add(aside), own.y);
                    placed.selected.1 = placed.nearest(there);
                } else {
                    return None;
                }
                Some(Response::none().redraw())
            }
            ViewEvent::Released { button: Button::Left, .. } => {
                let placed = self.block.as_mut()?;
                if let Some((number, is_on)) = placed.held.take() {
                    let message = self.on_block.as_ref().filter(|_| is_on);
                    let response = Response::none().redraw();
                    return Some(match message {
                        Some(message) => response.message(message(number)),
                        None => response,
                    });
                }
                let was_dragged = std::mem::take(&mut placed.is_dragged);
                let text = placed.selected_text().map(str::to_owned);
                was_dragged.then(|| match text {
                    Some(text) => Response::none().offer_selected_text(text),
                    None => Response::none(),
                })
            }
            ViewEvent::Cancelled => {
                let placed = self.block.as_mut()?;
                (placed.held, placed.is_dragged) = (None, false);
                None
            }
            ViewEvent::Released { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Wheel { .. }
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Key(..)
            | ViewEvent::Focus(_)
            | ViewEvent::Timer(_) => None,
        }
    }

    /// Has all of it drawn with the next answer, whatever that is about.
    const fn redraw_once(&mut self) -> Option<Response<M>> {
        self.is_drawn_whole = true;
        None
    }
}
