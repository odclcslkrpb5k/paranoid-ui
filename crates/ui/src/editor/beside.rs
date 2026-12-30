//! Marks beside the text for some of its lines: what was changed since the last commit, say. One strip goes with the lines that are in sight, the other shows
//! where they are in all of the text.

use std::ops::Range;

use paranoid_ui_base::{Button, Color, Point, Rect};

use super::shared::TextCopy;
use super::text::Text;
use super::{Editor, Shown};
use crate::view::{Context, Painter, Response};

/// How wide a strip is, and the marks in it.
const STRIP: i32 = 10;
const MARK: i32 = 6;
/// How high a mark is at least, and how far beside one a press still means it.
const LEAST: i32 = 4;
/// How high a wedge is: odd, for it has a point.
const WEDGE: i32 = 9;
/// How thick the edge of a hollow bar is.
const EDGE: i32 = 2;

/// A mark beside some lines: a bar, or where there are none a wedge between two.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LineMark {
    /// Lines from 0. An empty range is the place before its first line, where some were taken out, say.
    pub lines: Range<usize>,
    pub color: Color,
    /// A bar of which only the edge is drawn, so that not only its colour tells it from others. A wedge is always full.
    pub is_hollow: bool,
}

/// Some bytes that were replaced, and how many there are now.
pub(super) type Moved = (Range<usize>, usize);

/// Where the marks of a text are in what became of it.
pub(super) fn follow(marks: &mut [LineMark], old: &Text, new: &Text, moves: &[Moved]) {
    // Of one change the lines are known, and what is before and after them is not looked at closely: a letter typed costs nothing then.
    let (first, last) = match moves {
        [] => return,
        [(bytes, _)] => (old.line(bytes.start), old.line(bytes.end)),
        _ => (0, usize::MAX),
    };
    for LineMark { lines, .. } in marks {
        if lines.end <= first {
            continue;
        }
        if lines.start > last {
            let own = |line: usize| line.saturating_add(new.lines()).saturating_sub(old.lines());
            *lines = own(lines.start)..own(lines.end);
        } else {
            *lines = follow_closely(lines, old, new, moves);
        }
    }
}

/// The same for one, by its bytes.
fn follow_closely(lines: &Range<usize>, old: &Text, new: &Text, moves: &[Moved]) -> Range<usize> {
    let go = |line: usize, is_start: bool| {
        if line >= old.lines() {
            return new.lines();
        }
        let byte = moves.iter().fold(old.line_start(line), |byte, (bytes, length)| {
            if byte < bytes.start || (byte == bytes.start && !(is_start && bytes.is_empty())) {
                byte
            } else if byte >= bytes.end {
                byte.saturating_sub(bytes.len()).saturating_add(*length)
            } else {
                bytes.start.saturating_add(byte.saturating_sub(bytes.start).min(*length))
            }
        });
        let line = new.line(byte);
        // What ends within a line now has some of it.
        if is_start || new.line_start(line) == byte { line } else { line.saturating_add(1) }
    };
    let end = go(lines.end, false);
    let start = if lines.is_empty() { end } else { go(lines.start, true).min(end) };
    start..end
}

fn mark_in(strip: Rect, top: i32, height: i32) -> Rect {
    Rect::new(strip.x().saturating_add(STRIP.saturating_sub(MARK) / 2), top, MARK, height)
}

/// Marks beside the text.
impl<M> Editor<M> {
    /// Has room for marks beside its lines, and at its right for where they are in all of the text. A press on one sends a message with its number
    /// in what `set_marks` was given last.
    #[must_use]
    pub fn with_marks(mut self, on_press: impl Fn(usize) -> M + 'static) -> Self {
        self.on_mark = Some(Box::new(on_press));
        self
    }

    /// Other marks in the place of all there are, in any order; those that come later lie over others. `of` is the text that they were made for. If
    /// it was changed since, they go to where their lines are now, and so they do when it is changed later. If it is too long ago to know that,
    /// nothing is done. Quick enough for each key, with thousands of them.
    pub fn set_marks(&mut self, of: &TextCopy, mut marks: Vec<LineMark>) -> Response<M> {
        let response = if self.known == self.shared.number() {
            Response::none()
        } else {
            self.follow_others();
            Response::none().layout()
        };
        let mut moves = Vec::new();
        if !self.shared.shifts_since(of.number(), |shift| moves.push(shift.place())) {
            return response;
        }
        for LineMark { lines, .. } in &mut marks {
            let end = lines.end.min(of.lines());
            *lines = lines.start.min(end)..end;
        }
        follow(&mut marks, of.text(), &self.text, &moves);
        if marks == self.line_marks {
            return response;
        }
        self.line_marks = marks;
        response.redraw()
    }

    /// The marks as they are now, in the order that they were given in.
    #[must_use]
    pub fn marks(&self) -> &[LineMark] {
        &self.line_marks
    }

    /// What the marks take at the left of the text, and at its right.
    pub(super) fn strips(&self) -> (i32, i32) {
        // With a line between them and the text.
        if self.on_mark.is_some() { (STRIP, STRIP.saturating_add(1)) } else { (0, 0) }
    }

    fn left_strip(&self) -> Rect {
        let x = self.gutter.saturating_sub(STRIP).saturating_sub(1);
        Rect::new(x, 0, STRIP, self.room.h())
    }

    fn right_strip(&self) -> Rect {
        Rect::new(self.room.w().saturating_sub(STRIP), 0, STRIP, self.room.h())
    }

    /// Where a mark is beside its lines, if they are in sight.
    fn at_lines(&self, mark: &LineMark) -> Option<Rect> {
        let lines = &mark.lines;
        let (first, last) = (self.shown.first()?, self.shown.last()?);
        if lines.end < first.line || lines.start > last.line.saturating_add(1) {
            return None;
        }
        let from = self.shown.partition_point(|shown| shown.line < lines.start);
        let bottom = |shown: &Shown| self.corner(shown).y.saturating_add(shown.layout.size().h());
        let (top, height) = if lines.is_empty() {
            let y = match self.shown.get(from) {
                Some(shown) if shown.number == Some(lines.start) => self.corner(shown).y,
                None if last.ends || last.end() >= self.text.len() => bottom(last),
                _ => return None,
            };
            (y.saturating_sub(WEDGE / 2), WEDGE)
        } else {
            let to = self.shown.partition_point(|shown| shown.line < lines.end);
            let seen = self.shown.get(from..to)?;
            let top = self.corner(seen.first()?).y;
            (top, bottom(seen.last()?).saturating_sub(top).max(LEAST))
        };
        Some(mark_in(self.left_strip(), top, height))
    }

    /// Where it is in all of the text.
    fn in_all(&self, mark: &LineMark) -> Rect {
        let strip = self.right_strip();
        let number = |n: usize| i64::try_from(n).unwrap_or(i64::MAX);
        let y = |line: usize| {
            let share = number(line).saturating_mul(strip.h().into());
            let y = share.checked_div(number(self.text.lines())).unwrap_or(0);
            i32::try_from(y).unwrap_or(i32::MAX)
        };
        let (top, bottom) = (y(mark.lines.start), y(mark.lines.end));
        let (top, height) = if mark.lines.is_empty() {
            (top.saturating_sub(WEDGE / 2), WEDGE)
        } else {
            (top, bottom.saturating_sub(top).max(LEAST))
        };
        // The first and the last are seen whole.
        let most = strip.h().saturating_sub(height).max(0);
        mark_in(strip, top.clamp(0, most), height)
    }

    /// The mark that a point means: the nearest, and of several the smallest, which may lie on a larger one.
    fn mark_at(&self, at: Point) -> Option<usize> {
        let place = |mark: &LineMark| {
            if self.left_strip().contains(at) {
                self.at_lines(mark)
            } else {
                Some(self.in_all(mark))
            }
        };
        if !self.is_beside(at) {
            return None;
        }
        let far = |rect: Rect| {
            let above = rect.y().saturating_sub(at.y);
            above.max(at.y.saturating_add(1).saturating_sub(rect.bottom())).max(0)
        };
        let places = self.line_marks.iter().enumerate();
        let places = places.filter_map(|(number, mark)| {
            let rect = place(mark)?;
            // Those that come later lie above.
            Some((far(rect), rect.h(), std::cmp::Reverse(number)))
        });
        places.min().filter(|(far, ..)| *far <= LEAST).map(|(.., number)| number.0)
    }

    /// Whether a point is in one of the two strips.
    pub(super) fn is_beside(&self, at: Point) -> bool {
        self.on_mark.is_some()
            && (self.left_strip().contains(at) || self.right_strip().contains(at))
    }

    /// What comes of a press in one of the strips. At the left of the text one of the left button that meets no mark is as good as one on the text.
    pub(super) fn press_beside(&self, at: Point, button: Button, count: u8) -> Option<Response<M>> {
        let message = self.on_mark.as_ref()?;
        if !self.is_beside(at) {
            return None;
        }
        match self.mark_at(at) {
            Some(number) if button == Button::Left && count < 2 => {
                Some(Response::none().message(message(number)))
            }
            None if button == Button::Left && self.left_strip().contains(at) => None,
            _ => Some(Response::none()),
        }
    }

    pub(super) fn is_on_mark(&self, at: Point) -> bool {
        self.mark_at(at).is_some()
    }

    pub(super) fn paint_marks(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        if self.on_mark.is_none() {
            return;
        }
        let right = self.right_strip();
        let edge = Rect::new(right.x().saturating_sub(1), 0, 1, right.h());
        painter.fill(edge, cx.theme.selected_inactive);
        let exposed = painter.exposed();
        let mut paint = |rect: Rect, mark: &LineMark, is_left: bool| {
            if rect.intersect(exposed).is_empty() {
                return;
            }
            if !mark.lines.is_empty() {
                painter.fill(rect, mark.color);
                let twice = EDGE.saturating_mul(2);
                let (w, h) = (rect.w().saturating_sub(twice), rect.h().saturating_sub(twice));
                if mark.is_hollow && h > 0 {
                    let (x, y) = (rect.x().saturating_add(EDGE), rect.y().saturating_add(EDGE));
                    painter.fill(Rect::new(x, y, w, h), cx.theme.view);
                }
                return;
            }
            for row in 0..rect.h() {
                // Widest in the middle, with its point to the text.
                let below = rect.h().saturating_sub(row).saturating_sub(1);
                let width = row.min(below).saturating_add(2).min(rect.w());
                let x = if is_left { rect.x() } else { rect.right().saturating_sub(width) };
                painter.fill(Rect::new(x, rect.y().saturating_add(row), width, 1), mark.color);
            }
        };
        for mark in &self.line_marks {
            if let Some(rect) = self.at_lines(mark) {
                paint(rect, mark, true);
            }
            paint(self.in_all(mark), mark, false);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn mark(lines: Range<usize>) -> LineMark {
        LineMark { lines, color: Color::rgb(1, 2, 3), is_hollow: false }
    }

    /// Where the lines of a text are after some bytes of it were replaced.
    fn after(text: &str, bytes: Range<usize>, new: &str, lines: Range<usize>) -> Range<usize> {
        let old = Text::new(text);
        let mut now = old.clone();
        now.replace(bytes.clone(), new);
        let mut marks = [mark(lines)];
        follow(&mut marks, &old, &now, &[(bytes, new.len())]);
        marks[0].lines.clone()
    }

    #[test]
    fn marks_go_with_their_lines() {
        let text = "a\nb\nc\nd";
        // Lines before it, in it, at its start, right after it, and after that.
        assert_eq!(after(text, 0..0, "x\ny\n", 1..2), 3..4);
        assert_eq!(after(text, 3..3, "\nx", 1..2), 1..3);
        assert_eq!(after(text, 2..2, "x\n", 1..2), 2..3);
        assert_eq!(after(text, 4..4, "x\n", 1..2), 1..2);
        assert_eq!(after(text, 5..5, "x\n", 1..2), 1..2);
        // A letter in it, and all of it gone: then something is missing there.
        assert_eq!(after(text, 2..3, "x", 1..2), 1..2);
        assert_eq!(after(text, 2..4, "", 1..2), 1..1);
        // To the end of all, where no line begins.
        assert_eq!(after(text, 7..7, "\ne", 3..4), 3..5);
        assert_eq!(after(text, 0..1, "", 4..4), 4..4);
        assert_eq!(after(text, 0..2, "", 4..4), 3..3);
    }

    proptest! {
        /// What is not looked at closely comes to the same, and all stay within the text.
        #[test]
        fn the_quick_way_is_as_good(
            text in "([ab]|\n){0,40}",
            new in "([ab]|\n){0,9}",
            places in any::<[prop::sample::Index; 4]>(),
        ) {
            let old = Text::new(&text);
            let mut now = old.clone();
            let mut bytes = [0, 1].map(|n| places[n].index(text.len().saturating_add(1)));
            bytes.sort_unstable();
            let mut lines = [2, 3].map(|n| places[n].index(old.lines().saturating_add(1)));
            lines.sort_unstable();
            let (bytes, lines) = (bytes[0]..bytes[1], lines[0]..lines[1]);
            now.replace(bytes.clone(), &new);
            let moves = [(bytes, new.len())];
            let mut marks = [mark(lines.clone())];
            follow(&mut marks, &old, &now, &moves);
            prop_assert_eq!(&marks[0].lines, &follow_closely(&lines, &old, &now, &moves));
            prop_assert!(marks[0].lines.start <= marks[0].lines.end);
            prop_assert!(marks[0].lines.end <= now.lines());
        }
    }
}
