//! Paragraphs of mixed styles: wrapped into lines, drawn, and asked what is where.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

use crate::{Font, TextSize};

/// How many spaces wide the places are that a tab goes to.
const TAB_SPACES: i32 = 8;

/// Which fonts: the caller knows where they are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Family {
    /// The one the widgets have, which on some desktops has letters of one width.
    #[default]
    Interface,
    Sans,
    Mono,
}

/// Names a font at a size.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextFace {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
    pub size: TextSize,
}

/// What a part of a text looks like. Several may be on the same part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Bold,
    Italic,
    Family(Family),
    /// In percent of the size it would have: 75 within 200 is 150.
    Scale(u16),
    Color(Color),
    /// The colour behind it, as high as its font.
    Behind(Color),
    Underline,
    Strike,
    /// Pixels above where it would be, or below if negative.
    Rise(i32),
    /// Not text, but room for something else of this size, which stands on the line. Its characters
    /// are not shown: give it to one, by custom U+FFFC.
    Room(Size),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
}

/// A text with its styles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RichText {
    text: Arc<str>,
    face: TextFace,
    color: Color,
    align: Align,
    marks: Vec<(Range<usize>, Mark)>,
}

impl RichText {
    /// A text in one style, which marks then change in parts.
    #[must_use]
    pub fn new(text: impl Into<Arc<str>>, face: TextFace, color: Color) -> Self {
        Self { text: text.into(), face, color, align: Align::Left, marks: Vec::new() }
    }

    /// Marks these bytes of the text. Where marks contradict each other, the one given last counts. A
    /// range that covers a part of what a reader sees as one character covers all of it.
    #[must_use]
    pub fn mark(mut self, bytes: Range<usize>, mark: Mark) -> Self {
        self.marks.push((bytes, mark));
        self
    }

    /// Where its lines stand in the room they are given.
    #[must_use]
    pub const fn align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Bytes from one change of style to the next, with what each looks like there.
    fn looks(&self) -> Vec<(Range<usize>, Look)> {
        let end = self.text.len();
        let mut changes = Vec::with_capacity(self.marks.len().saturating_mul(2));
        for (number, (bytes, _)) in self.marks.iter().enumerate() {
            let (start, stop) = (bytes.start.min(end), bytes.end.min(end));
            if start < stop {
                changes.extend([(start, true, number), (stop, false, number)]);
            }
        }
        changes.sort_unstable();
        let mut letters = Letters::new(&self.text);
        for (at, starts, _) in &mut changes {
            let (before, after) = letters.around(*at);
            *at = if *starts { before } else { after };
        }
        changes.sort_unstable();
        let (mut looks, mut on, mut from) = (Vec::new(), BTreeSet::new(), 0);
        for (at, starts, number) in changes {
            if at > from {
                looks.push((from..at, self.look(&on)));
                from = at;
            }
            if starts {
                on.insert(number);
            } else {
                on.remove(&number);
            }
        }
        if end > from || looks.is_empty() {
            looks.push((from..end, self.look(&on)));
        }
        looks
    }

    fn look(&self, on: &BTreeSet<usize>) -> Look {
        let mut look = Look::plain(self.face, self.color);
        for (_, mark) in on.iter().filter_map(|&number| self.marks.get(number)) {
            match *mark {
                Mark::Bold => look.face.bold = true,
                Mark::Italic => look.face.italic = true,
                Mark::Family(family) => look.face.family = family,
                Mark::Scale(percent) => look.face.size = look.face.size.scaled(percent),
                Mark::Color(color) => look.color = color,
                Mark::Behind(color) => look.behind = Some(color),
                Mark::Underline => look.underline = true,
                Mark::Strike => look.strike = true,
                Mark::Rise(pixels) => look.rise = pixels,
                Mark::Room(size) => look.room = Some(size),
            }
        }
        look
    }
}

/// Finds where what a reader sees as one character starts and ends. It only goes forward, for some take
/// long to find: a file may have a hundred thousand emoji joined to one.
struct Letters<'a> {
    text: &'a str,
    /// The one that was found last.
    last: (usize, usize),
}

impl<'a> Letters<'a> {
    const fn new(text: &'a str) -> Self {
        Self { text, last: (0, 0) }
    }

    /// The start and the end of the one that this byte is in, or twice this byte if it is between two.
    /// Each byte asked for is at or after the last.
    fn around(&mut self, at: usize) -> (usize, usize) {
        let byte = |at: usize| self.text.as_bytes().get(at).copied();
        let before = at.checked_sub(1).and_then(byte);
        // Nearly all text: two letters of ASCII are never one.
        let is_between = match (before, byte(at)) {
            (Some(b'\r'), Some(b'\n')) => false,
            (Some(before), Some(after)) => before.is_ascii() && after.is_ascii(),
            (None, _) | (_, None) => true,
        };
        if is_between {
            self.last = (at, at);
            return self.last;
        }
        while self.last.1 <= at {
            let start = self.last.1;
            let next = self.text.get(start..).and_then(|rest| rest.graphemes(true).next());
            let Some(next) = next else {
                break;
            };
            self.last = (start, start.saturating_add(next.len()));
        }
        if self.last.0 == at { (at, at) } else { self.last }
    }
}

/// The style of a run, with its marks added up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    face: TextFace,
    color: Color,
    behind: Option<Color>,
    underline: bool,
    strike: bool,
    rise: i32,
    room: Option<Size>,
}

impl Look {
    const fn plain(face: TextFace, color: Color) -> Self {
        Self { face, color, behind: None, underline: false, strike: false, rise: 0, room: None }
    }
}

/// Finds the font for a face. Where there is none, the text has no width and is not drawn.
pub trait FindFont {
    fn font(&mut self, face: TextFace) -> Option<&mut Font>;
}

/// Bytes of one style on one line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    bytes: Range<usize>,
    /// Number in `Layout::looks`.
    look: usize,
    /// From the start of its line.
    x: i32,
    width: i32,
    /// Where the widths of its characters start in `Layout::advances`.
    advances: usize,
    /// A tab, or room for something: one thing, whatever its text would be.
    is_whole: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Line {
    /// Numbers in `Layout::runs`.
    runs: Range<usize>,
    /// The byte that a line with nothing in it stands at.
    start: usize,
    top: i32,
    height: i32,
    /// From the top of the line.
    baseline: i32,
    left: i32,
    /// Without the spaces that it ends with.
    width: i32,
}

/// A text laid out. It is plain data: a thread may make it for another. What its marks say of colour
/// is in it too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Layout {
    text: Arc<str>,
    looks: Vec<Look>,
    runs: Vec<Run>,
    lines: Vec<Line>,
    /// The width of each character that is shown, so that no fonts are needed to say what is where.
    advances: Vec<u16>,
    size: Size,
}

/// Lays a text out in lines no wider than `room`, or in as wide ones as it needs. Lines break where
/// Unicode says they may (UAX 14), and within a word only if it is too wide for a line.
pub fn lay_out(rich: &RichText, room: Option<i32>, fonts: &mut impl FindFont) -> Layout {
    let spans = rich.looks();
    let looks: Vec<Look> = spans.iter().map(|(_, look)| *look).collect();
    let measures = looks.iter().map(|look| Measures::of(look, fonts)).collect();
    let mut setter = Setter {
        text: &rich.text,
        looks: &looks,
        measures,
        fonts,
        room: room.unwrap_or(i32::MAX).max(1),
        runs: Vec::new(),
        lines: Vec::new(),
        advances: Vec::with_capacity(rich.text.len()),
        first: 0,
        x: 0,
        solid: 0,
        top: 0,
        place: 0,
        look: 0,
    };
    let (mut start, mut span) = (0, 0);
    let mut letters = Letters::new(&rich.text);
    for (end, kind) in linebreaks(&rich.text) {
        // After a space there may be a break, but not between it and an accent on it.
        if letters.around(end).0 != end {
            continue;
        }
        let unit = rich.text.get(start..end).unwrap_or_default();
        let shown = unit.trim_end_matches(ENDS);
        let mut pieces = Vec::new();
        let mut from = start;
        let stop = start.saturating_add(shown.len());
        // The styles that this unit has parts in, from the one that the last ended in.
        while let Some((bytes, _)) = spans.get(span) {
            let to = bytes.end.min(stop);
            if from < to {
                pieces.push((from..to, span));
                from = to;
            }
            if bytes.end >= end.max(1) || span.saturating_add(1) >= spans.len() {
                break;
            }
            span = span.saturating_add(1);
        }
        setter.place = start;
        setter.unit(&pieces);
        setter.look = span;
        if kind == BreakOpportunity::Mandatory && shown.len() < unit.len() {
            setter.end_line();
        }
        start = end;
    }
    setter.place = rich.text.len();
    setter.end_line();
    let Setter { runs, mut lines, advances, top, .. } = setter;
    let widest = lines.iter().map(|line| line.width).max().unwrap_or(0);
    for line in &mut lines {
        let free = room.unwrap_or(widest).saturating_sub(line.width).max(0);
        line.left = match rich.align {
            Align::Left => 0,
            Align::Center => free.div_euclid(2),
            Align::Right => free,
        };
    }
    let size = Size::new(widest, top);
    Layout { text: Arc::clone(&rich.text), looks, runs, lines, advances, size }
}

/// What ends a line and is not shown.
const ENDS: [char; 7] = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];

/// What a style takes above and below the baseline, and the width of its tab.
#[derive(Clone, Copy, Debug)]
struct Measures {
    above: i32,
    below: i32,
    tab: i32,
}

impl Measures {
    fn of(look: &Look, fonts: &mut impl FindFont) -> Self {
        if let Some(size) = look.room {
            return Self { above: size.h().saturating_add(look.rise), below: 0, tab: 0 };
        }
        let Some(font) = fonts.font(look.face) else {
            return Self { above: 0, below: 0, tab: 0 };
        };
        Self {
            above: font.ascent().saturating_add(look.rise),
            below: font.line_height().saturating_sub(font.ascent()).saturating_sub(look.rise),
            tab: font.width(" ").saturating_mul(TAB_SPACES),
        }
    }
}

/// The width of `count` characters from number `first`.
fn sum(advances: &[u16], first: usize, count: usize) -> i32 {
    let widths = advances.iter().skip(first).take(count);
    widths.fold(0, |sum, &width| sum.saturating_add(width.into()))
}

struct Setter<'a, F> {
    text: &'a str,
    looks: &'a [Look],
    measures: Vec<Measures>,
    fonts: &'a mut F,
    room: i32,
    runs: Vec<Run>,
    lines: Vec<Line>,
    advances: Vec<u16>,
    /// The first run of the line being made.
    first: usize,
    /// How far that line goes, and how far without the spaces at its end.
    x: i32,
    solid: i32,
    top: i32,
    /// The byte where the text now is.
    place: usize,
    /// The style there, for the height of a line with nothing in it.
    look: usize,
}

impl<F: FindFont> Setter<'_, F> {
    /// Adds what stays together on a line if it can, with the spaces after it. A line may also break
    /// after any tab.
    fn unit(&mut self, pieces: &[(Range<usize>, usize)]) {
        let mut runs = Vec::new();
        let (mut width, mut solid) = (0_i32, 0_i32);
        for (bytes, look) in pieces {
            let run = |bytes, width, advances, is_whole| Run {
                bytes,
                look: *look,
                x: 0,
                width,
                advances,
                is_whole,
            };
            if let Some(room) = self.looks.get(*look).and_then(|look| look.room) {
                width = width.saturating_add(room.w());
                solid = width;
                runs.push(run(bytes.clone(), room.w(), 0, true));
                continue;
            }
            let mut at = bytes.start;
            for part in self.text.get(bytes.clone()).unwrap_or_default().split_inclusive('\t') {
                let words = part.trim_end_matches('\t');
                let end = at.saturating_add(words.len());
                if !words.is_empty() {
                    let first = self.advances.len();
                    let (all, shown) = self.measure(*look, words);
                    if shown > 0 {
                        solid = width.saturating_add(shown);
                    }
                    width = width.saturating_add(all);
                    runs.push(run(at..end, all, first, false));
                }
                at = at.saturating_add(part.len());
                if end < at {
                    self.place(std::mem::take(&mut runs), solid);
                    (width, solid) = (0, 0);
                    // To the next of the places that tabs go to.
                    let tab = self.measures.get(*look).map_or(0, |measures| measures.tab);
                    let past = self.x.checked_rem(tab).unwrap_or(0);
                    self.push(run(end..at, tab.saturating_sub(past), 0, true));
                }
            }
        }
        self.place(runs, solid);
    }

    /// The width of a text, and that without the spaces at its end. Notes that of each character.
    fn measure(&mut self, look: usize, text: &str) -> (i32, i32) {
        let face = self.looks.get(look).map(|look| look.face);
        let (mut all, mut shown) = (0_i32, 0);
        let advances = &mut self.advances;
        let mut each = |c: char, advance: i32| {
            let advance = u16::try_from(advance).unwrap_or(0);
            advances.push(advance);
            all = all.saturating_add(advance.into());
            if c != ' ' {
                shown = all;
            }
        };
        if let Some(font) = face.and_then(|face| self.fonts.font(face)) {
            font.advances(text, each);
        } else {
            text.chars().for_each(|c| each(c, 0));
        }
        (all, shown)
    }

    /// Puts runs on this line or the next. `solid` is their width without the spaces at their end.
    fn place(&mut self, runs: Vec<Run>, solid: i32) {
        if solid > 0 && self.x > 0 && self.x.saturating_add(solid) > self.room {
            self.end_line();
        }
        if solid <= self.room {
            if solid > 0 {
                self.solid = self.x.saturating_add(solid);
            }
            for run in runs {
                self.push(run);
            }
            return;
        }
        for run in runs {
            if run.is_whole {
                self.push_solid(run);
            } else {
                self.letters(&run);
            }
        }
    }

    /// Puts a thing on this line, or on the next if there is no room and this has something already.
    fn push_solid(&mut self, run: Run) {
        if run.width > 0 && self.x > 0 && self.x.saturating_add(run.width) > self.room {
            self.end_line();
        }
        self.push(run);
        self.solid = self.x;
    }

    /// A word that no line has room for: as many characters on each as there is room for, and at least
    /// one.
    fn letters(&mut self, run: &Run) {
        let text = self.text.get(run.bytes.clone()).unwrap_or_default();
        let mut first = run.advances;
        for (at, letter) in text.grapheme_indices(true) {
            let count = letter.chars().count();
            let start = run.bytes.start.saturating_add(at);
            let bytes = start..start.saturating_add(letter.len());
            let width = sum(&self.advances, first, count);
            let part = Run { bytes, width, advances: first, ..run.clone() };
            if letter == " " {
                self.push(part);
            } else {
                self.push_solid(part);
            }
            first = first.saturating_add(count);
        }
    }

    fn push(&mut self, run: Run) {
        let x = self.x;
        self.x = x.saturating_add(run.width);
        let has_run = self.first < self.runs.len();
        if let Some(last) = self.runs.last_mut().filter(|_| has_run && !run.is_whole)
            && !last.is_whole
            && last.look == run.look
            && last.bytes.end == run.bytes.start
        {
            last.bytes.end = run.bytes.end;
            last.width = last.width.saturating_add(run.width);
            return;
        }
        self.runs.push(Run { x, ..run });
    }

    fn end_line(&mut self) {
        let runs = self.first..self.runs.len();
        let looks = self.runs.get(runs.clone()).unwrap_or_default().iter().map(|run| run.look);
        // An empty line is as high as its text would be.
        let looks = looks.chain(runs.is_empty().then_some(self.look));
        let (mut above, mut below) = (i32::MIN, i32::MIN);
        for measures in looks.filter_map(|look| self.measures.get(look)) {
            (above, below) = (above.max(measures.above), below.max(measures.below));
        }
        let height = above.saturating_add(below).max(0);
        self.lines.push(Line {
            runs,
            start: self.place,
            top: self.top,
            height,
            baseline: above,
            left: 0,
            width: self.solid,
        });
        self.top = self.top.saturating_add(height);
        (self.first, self.x, self.solid) = (self.runs.len(), 0, 0);
    }
}

impl Layout {
    /// The width of its widest line, and the height of all.
    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    #[must_use]
    pub const fn line_count(&self) -> usize {
        self.lines.len()
    }

    fn runs(&self, line: &Line) -> &[Run] {
        self.runs.get(line.runs.clone()).unwrap_or_default()
    }

    /// The rooms that marks made, each with the bytes it stands for.
    pub fn rooms(&self) -> impl Iterator<Item = (Range<usize>, Rect)> {
        let of_line = move |line: &Line| {
            let base = line.top.saturating_add(line.baseline);
            let left = line.left;
            self.runs.get(line.runs.clone()).unwrap_or_default().iter().filter_map(move |run| {
                let look = self.looks.get(run.look)?;
                let (size, x) = (look.room?, left.saturating_add(run.x));
                let y = base.saturating_sub(look.rise).saturating_sub(size.h());
                Some((run.bytes.clone(), Rect::new(x, y, size.w(), size.h())))
            })
        };
        self.lines.iter().flat_map(of_line)
    }

    /// The byte where the character under a point starts, if there is one.
    #[must_use]
    pub fn index_at(&self, at: Point) -> Option<usize> {
        let line = self.lines.get(self.lines.partition_point(|line| line.bottom() <= at.y))?;
        let x = at.x.saturating_sub(line.left);
        if at.y < line.top || x < 0 {
            return None;
        }
        let ends_after = |run: &&Run| x < run.x.saturating_add(run.width);
        let run = self.runs(line).iter().find(ends_after)?;
        if run.is_whole {
            return Some(run.bytes.start);
        }
        let (mut end, mut first) = (run.x, run.advances);
        for (index, letter) in self.text.get(run.bytes.clone())?.grapheme_indices(true) {
            let count = letter.chars().count();
            end = end.saturating_add(sum(&self.advances, first, count));
            first = first.saturating_add(count);
            if x < end {
                return Some(run.bytes.start.saturating_add(index));
            }
        }
        None
    }

    /// Where these bytes are: a rectangle for each line they are on, as high as that line. Text of no
    /// width has none.
    #[must_use]
    pub fn rects(&self, bytes: &Range<usize>) -> Vec<Rect> {
        let mut rects = Vec::new();
        let first = self.runs.partition_point(|run| run.bytes.end <= bytes.start);
        let lines = self.lines.partition_point(|line| line.runs.end <= first);
        for line in self.lines.iter().skip(lines) {
            let runs = self.runs(line);
            if runs.first().is_some_and(|run| run.bytes.start >= bytes.end) {
                break;
            }
            let (mut from, mut to) = (i32::MAX, i32::MIN);
            for run in runs {
                let (start, end) = (bytes.start.max(run.bytes.start), bytes.end.min(run.bytes.end));
                if start < end {
                    from = from.min(self.x(run, start));
                    to = to.max(self.x(run, end));
                }
            }
            if from < to {
                let (x, w) = (line.left.saturating_add(from), to.saturating_sub(from));
                rects.push(Rect::new(x, line.top, w, line.height));
            }
        }
        rects
    }

    /// The place between two characters that is nearest to a point, wherever that is: where a selection
    /// would start or end.
    #[must_use]
    pub fn nearest(&self, at: Point) -> usize {
        let number = self.lines.partition_point(|line| line.bottom() <= at.y);
        let number = number.min(self.lines.len().saturating_sub(1));
        let Some(line) = self.lines.get(number) else {
            return 0;
        };
        let x = at.x.saturating_sub(line.left);
        let runs = self.runs(line);
        let Some(last) = runs.last() else {
            return line.start;
        };
        let Some(run) = runs.iter().find(|run| x < run.x.saturating_add(run.width)) else {
            return last.bytes.end;
        };
        let (mut end, mut first) = (run.x, run.advances);
        if run.is_whole {
            let is_after = x >= run.x.saturating_add(run.width / 2);
            return if is_after { run.bytes.end } else { run.bytes.start };
        }
        for (index, letter) in self.shown(run).grapheme_indices(true) {
            let count = letter.chars().count();
            let width = sum(&self.advances, first, count);
            if x < end.saturating_add(width / 2) {
                return run.bytes.start.saturating_add(index);
            }
            end = end.saturating_add(width);
            first = first.saturating_add(count);
        }
        run.bytes.end
    }

    /// The word around a byte, or the spaces, or a sign: what a double click selects.
    #[must_use]
    pub fn word_at(&self, byte: usize) -> Range<usize> {
        let byte = self.text.floor_char_boundary(byte);
        let start = self.text.get(..byte).and_then(|text| text.rfind(ENDS)).unwrap_or(0);
        let rest = self.text.get(start..).unwrap_or_default();
        let mut words = rest.split_word_bound_indices().map(|(at, word)| {
            let at = start.saturating_add(at);
            at..at.saturating_add(word.len())
        });
        words.find(|word| word.end > byte).unwrap_or(byte..byte)
    }

    fn shown(&self, run: &Run) -> &str {
        self.text.get(run.bytes.clone()).unwrap_or_default()
    }

    /// How far from the start of its line a byte of a run is.
    fn x(&self, run: &Run, byte: usize) -> i32 {
        if byte >= run.bytes.end {
            return run.x.saturating_add(run.width);
        }
        if byte <= run.bytes.start || run.is_whole {
            return run.x;
        }
        let byte = self.text.floor_char_boundary(byte);
        let before = self.text.get(run.bytes.start..byte).unwrap_or_default();
        run.x.saturating_add(sum(&self.advances, run.advances, before.chars().count()))
    }

    /// Draws it with its top left corner at `at`, as far as the clip lets it. Rooms stay empty.
    pub fn draw(&self, canvas: &mut Canvas, at: Point, fonts: &mut impl FindFont) {
        let clip = canvas.clip();
        let (top, bottom) = (clip.y().saturating_sub(at.y), clip.bottom().saturating_sub(at.y));
        // What rises out of its line, or hangs below, is at most a line away.
        let first = self.lines.partition_point(|line| line.bottom() <= top).saturating_sub(1);
        for line in self.lines.iter().skip(first) {
            if line.top.saturating_sub(line.height) >= bottom {
                break;
            }
            let corner = Point::new(at.x.saturating_add(line.left), at.y.saturating_add(line.top));
            for is_text in [false, true] {
                for run in self.runs(line) {
                    self.draw_run(canvas, corner, (line, run), is_text, fonts);
                }
            }
        }
    }

    /// Either what is behind a run, or the run.
    fn draw_run(
        &self,
        canvas: &mut Canvas,
        corner: Point,
        (line, run): (&Line, &Run),
        is_text: bool,
        fonts: &mut impl FindFont,
    ) {
        let Some(look) = self.looks.get(run.look) else {
            return;
        };
        let x = corner.x.saturating_add(run.x);
        let base = corner.y.saturating_add(line.baseline).saturating_sub(look.rise);
        // Spaces that a line ends with are not shown.
        let width = run.width.min(line.width.saturating_sub(run.x));
        let Some(font) = fonts.font(look.face) else {
            return;
        };
        let top = base.saturating_sub(font.ascent());
        if !is_text {
            if let Some(color) = look.behind {
                let (top, height) = look.room.map_or((top, font.line_height()), |room| {
                    (base.saturating_sub(room.h()), room.h())
                });
                canvas.fill(Rect::new(x, top, width, height), color);
            }
            return;
        }
        if !run.is_whole {
            let text = self.text.get(run.bytes.clone()).unwrap_or_default();
            let advances = self.advances.get(run.advances..).unwrap_or_default();
            font.draw_spaced(canvas, Point::new(x, top), text, look.color, advances);
        }
        let rules = font.rules();
        let shown = [(look.underline, rules.underline), (look.strike, rules.strike)];
        for (_, (offset, thickness)) in shown.into_iter().filter(|(is_shown, _)| *is_shown) {
            let rule = Rect::new(x, base.saturating_add(offset), width, thickness);
            canvas.fill(rule, look.color);
        }
    }
}

impl Line {
    const fn bottom(&self) -> i32 {
        self.top.saturating_add(self.height)
    }
}
