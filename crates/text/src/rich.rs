//! Paragraphs of mixed styles: wrapped into lines, drawn, and asked what is where.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_unicode::is_mark;
use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

use crate::font::is_silent;
use crate::line::{Way, joined, order};
use crate::sides::Sides;
use crate::{Font, TextSize};

/// How many spaces wide the places are that a tab goes to, if nobody says otherwise.
const TAB_SPACES: u8 = 8;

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
    /// Where the text of each paragraph begins: on the left, and on the right for Arabic or Hebrew.
    #[default]
    Start,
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
    tab_width: u8,
    marks: Vec<(Range<usize>, Mark)>,
}

impl RichText {
    /// A text in one style, which marks then change in parts.
    #[must_use]
    pub fn new(text: impl Into<Arc<str>>, face: TextFace, color: Color) -> Self {
        let (align, tab_width) = (Align::Start, TAB_SPACES);
        Self { text: text.into(), face, color, align, tab_width, marks: Vec::new() }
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

    /// How many spaces wide the places are that a tab goes to: at least one, and 8 if this is not said.
    #[must_use]
    pub fn tab_width(mut self, spaces: u8) -> Self {
        self.tab_width = spaces.max(1);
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
    /// How deep it is in text of the other direction: from right to left if odd.
    level: u8,
}

impl Run {
    const fn is_backward(&self) -> bool {
        self.level % 2 == 1
    }

    const fn way(&self) -> Way {
        if self.is_backward() { Way::Backward } else { Way::Forward }
    }

    const fn right(&self) -> i32 {
        self.x.saturating_add(self.width)
    }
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
    /// Its paragraph begins on the right.
    is_backward: bool,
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
    let measures = looks.iter().map(|look| Measures::of(look, rich.tab_width, fonts)).collect();
    let mut setter = Setter {
        sides: Some(Sides::of(&rich.text)).filter(|sides| !sides.is_simple()),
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
            Align::Start if line.is_backward => free,
            Align::Start | Align::Left => 0,
            Align::Center => free.div_euclid(2),
            Align::Right => free,
        };
    }
    let size = Size::new(widest, top);
    Layout { text: Arc::clone(&rich.text), looks, runs, lines, advances, size }
}

/// What ends a line and is not shown.
pub(crate) const ENDS: [char; 7] = ['\n', '\r', '\u{b}', '\u{c}', '\u{85}', '\u{2028}', '\u{2029}'];

/// What a style takes above and below the baseline, and the width of its tab.
#[derive(Clone, Copy, Debug)]
struct Measures {
    above: i32,
    below: i32,
    tab: i32,
}

impl Measures {
    fn of(look: &Look, tab_width: u8, fonts: &mut impl FindFont) -> Self {
        if let Some(size) = look.room {
            return Self { above: size.h().saturating_add(look.rise), below: 0, tab: 0 };
        }
        let Some(font) = fonts.font(look.face) else {
            return Self { above: 0, below: 0, tab: 0 };
        };
        Self {
            above: font.ascent().saturating_add(look.rise),
            below: font.line_height().saturating_sub(font.ascent()).saturating_sub(look.rise),
            tab: font.width(" ").saturating_mul(tab_width.into()),
        }
    }
}

/// What a line may end with that nobody sees.
const fn is_unseen(c: char) -> bool {
    c == ' ' || !c.is_ascii() && is_silent(c)
}

/// The width of `count` characters from number `first`.
fn sum(advances: &[u16], first: usize, count: usize) -> i32 {
    let widths = advances.iter().skip(first).take(count);
    widths.fold(0, |sum, &width| sum.saturating_add(width.into()))
}

struct Setter<'a, F> {
    /// Which way its parts go, if not all from left to right.
    sides: Option<Sides>,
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
            if let Some(room) = self.looks.get(*look).and_then(|look| look.room) {
                width = width.saturating_add(room.w());
                solid = width;
                runs.push(self.whole(bytes.clone(), *look, room.w()));
                continue;
            }
            let mut at = bytes.start;
            for part in self.text.get(bytes.clone()).unwrap_or_default().split_inclusive('\t') {
                let words = part.trim_end_matches('\t');
                let end = at.saturating_add(words.len());
                if !words.is_empty() {
                    self.words(*look, at..end, (&mut width, &mut solid), &mut runs);
                }
                at = at.saturating_add(part.len());
                if end < at {
                    self.place(std::mem::take(&mut runs), solid);
                    (width, solid) = (0, 0);
                    // To the next of the places that tabs go to.
                    let tab = self.measures.get(*look).map_or(0, |measures| measures.tab);
                    let past = self.x.checked_rem(tab).unwrap_or(0);
                    self.push(self.whole(end..at, *look, tab.saturating_sub(past)));
                }
            }
        }
        self.place(runs, solid);
    }

    /// A run that is one thing: a tab, or room for something.
    fn whole(&self, bytes: Range<usize>, look: usize, width: i32) -> Run {
        let level = self.sides.as_ref().map_or(0, |sides| sides.at(bytes.start).1);
        Run { bytes, look, x: 0, width, advances: 0, is_whole: true, level }
    }

    /// Measures text without tabs, a run for each part that goes one way. Adds to the width of its unit, and to that without the
    /// spaces at its end.
    fn words(
        &mut self,
        look: usize,
        bytes: Range<usize>,
        (width, solid): (&mut i32, &mut i32),
        runs: &mut Vec<Run>,
    ) {
        let mut at = bytes.start;
        while at < bytes.end {
            // Nearly all text goes one way.
            let (level, next) = self.sides.as_ref().map_or((0, usize::MAX), |sides| {
                let (_, level, next) = sides.at(at);
                (level, next)
            });
            let part = at..next.min(bytes.end);
            let run = Run {
                bytes: part.clone(),
                look,
                x: 0,
                width: 0,
                advances: self.advances.len(),
                is_whole: false,
                level,
            };
            let (all, shown) =
                self.measure(look, self.text.get(part.clone()).unwrap_or_default(), run.way());
            if shown > 0 {
                *solid = width.saturating_add(shown);
            }
            *width = width.saturating_add(all);
            runs.push(Run { width: all, ..run });
            at = part.end;
        }
    }

    /// The width of a text, and that without the spaces at its end. Notes that of each character.
    fn measure(&mut self, look: usize, text: &str, way: Way) -> (i32, i32) {
        let face = self.looks.get(look).map(|look| look.face);
        let (mut all, mut shown) = (0_i32, 0);
        let advances = &mut self.advances;
        let mut each = |c: char, advance: i32| {
            let advance = u16::try_from(advance).unwrap_or(0);
            advances.push(advance);
            all = all.saturating_add(advance.into());
            if !is_unseen(c) {
                shown = all;
            }
        };
        if let Some(font) = face.and_then(|face| self.fonts.font(face)) {
            font.advances(text, way, each);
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
        // An accent by itself takes no room, and a space before it still hangs out of the line.
        let is_wide = run.width > 0;
        self.push(run);
        if is_wide {
            self.solid = self.x;
        }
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
            if letter.chars().all(is_unseen) {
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
            && last.level == run.level
            && last.bytes.end == run.bytes.start
        {
            last.bytes.end = run.bytes.end;
            last.width = last.width.saturating_add(run.width);
            return;
        }
        self.runs.push(Run { x, ..run });
    }

    /// Puts the runs of a line in the order that they are seen in, if any goes from right to left.
    fn arrange(&mut self, base: u8) {
        self.part_spaces(base);
        let runs = self.runs.get_mut(self.first..).unwrap_or_default();
        if base == 0 && runs.iter().all(|run| run.level == 0) {
            return;
        }
        // The spaces that a line ends with hang out of it, on the left if it goes there.
        let hanging = self.x.saturating_sub(self.solid);
        let mut x = if base % 2 == 1 { 0_i32.saturating_sub(hanging) } else { 0 };
        for at in order(runs.iter().map(|run| run.level).collect()) {
            if let Some(run) = runs.get_mut(at) {
                run.x = x;
                x = x.saturating_add(run.width);
            }
        }
    }

    /// The spaces at the end of a line go as its paragraph does, whatever is before them.
    fn part_spaces(&mut self, base: u8) {
        let mut at = self.runs.len();
        while at > self.first {
            at = at.saturating_sub(1);
            let Some(run) = self.runs.get_mut(at) else {
                return;
            };
            let text = self.text.get(run.bytes.clone()).unwrap_or_default();
            if run.is_whole && text != "\t" {
                return;
            }
            let words = without_end(text, self.text.get(..run.bytes.start));
            if words.is_empty() {
                // All of it, and so maybe the run before.
                run.level = base;
                continue;
            }
            let end = text.get(words.len()..).unwrap_or_default();
            if let Some(space) = end.find(' ').filter(|_| run.level != base) {
                let middle = words.len().saturating_add(space);
                let shown = text.get(..middle).unwrap_or_default().chars().count();
                let first = run.advances.saturating_add(shown);
                let width = sum(&self.advances, first, text.chars().count().saturating_sub(shown));
                let middle = run.bytes.start.saturating_add(middle);
                let bytes = middle..run.bytes.end;
                run.bytes.end = middle;
                run.width = run.width.saturating_sub(width);
                let spaces = Run { bytes, width, advances: first, level: base, ..run.clone() };
                self.runs.insert(at.saturating_add(1), spaces);
            }
            return;
        }
    }

    fn end_line(&mut self) {
        let mut base = 0;
        if let Some(sides) = &self.sides {
            let start = self.runs.get(self.first).map_or(self.place, |run| run.bytes.start);
            base = sides.at(start).0;
            self.arrange(base);
        }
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
            is_backward: base % 2 == 1,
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
        if at.y < line.top {
            return None;
        }
        let run = self.runs(line).iter().find(|run| (run.x..run.right()).contains(&x))?;
        if run.is_whole {
            return Some(run.bytes.start);
        }
        self.letters(run).find(|(_, place)| place.contains(&x)).map(|(bytes, _)| bytes.start)
    }

    /// What a reader sees as the characters of a run, in the order of the text: their bytes, and from where to where they are.
    fn letters(&self, run: &Run) -> impl Iterator<Item = (Range<usize>, Range<i32>)> {
        let (mut before, mut first) = (0_i32, run.advances);
        self.shown(run).grapheme_indices(true).map(move |(index, letter)| {
            let count = letter.chars().count();
            let after = before.saturating_add(sum(&self.advances, first, count));
            let place = if run.is_backward() {
                run.right().saturating_sub(after)..run.right().saturating_sub(before)
            } else {
                run.x.saturating_add(before)..run.x.saturating_add(after)
            };
            (before, first) = (after, first.saturating_add(count));
            let start = run.bytes.start.saturating_add(index);
            (start..start.saturating_add(letter.len()), place)
        })
    }

    /// Where these bytes are: a rectangle for each line they are on, as high as that line, or several where a line goes
    /// both ways. Text of no width has none.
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
            let mut places = Vec::new();
            for run in runs {
                let (start, end) = (bytes.start.max(run.bytes.start), bytes.end.min(run.bytes.end));
                if start < end {
                    let (one, other) = (self.x(run, start), self.x(run, end));
                    places.push((one.min(other), one.max(other).saturating_sub(one.min(other))));
                }
            }
            let rect = |(x, w)| Rect::new(line.left.saturating_add(x), line.top, w, line.height);
            rects.extend(joined(places).into_iter().map(rect));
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
        let Some((first, last)) = runs.first().zip(runs.last()) else {
            return line.start;
        };
        let Some(run) = runs.iter().find(|run| (run.x..run.right()).contains(&x)) else {
            // Beside the line: before its start or after its end.
            let is_left = runs.iter().all(|run| x < run.right());
            return if is_left == line.is_backward { last.bytes.end } else { first.bytes.start };
        };
        let side = |bytes: &Range<usize>, place: &Range<i32>| {
            let is_right =
                x >= place.start.saturating_add(place.end.saturating_sub(place.start) / 2);
            if is_right == run.is_backward() { bytes.start } else { bytes.end }
        };
        if run.is_whole {
            return side(&run.bytes, &(run.x..run.right()));
        }
        let mut letters = self.letters(run);
        let under = letters.find(|(_, place)| place.contains(&x));
        under.map_or(run.bytes.end, |(bytes, place)| side(&bytes, &place))
    }

    /// The line that a caret at a byte is on. Where a line was broken, that place is on two: at the end of one if `is_end` says so,
    /// and else at the start of the next.
    #[must_use]
    pub fn line_of(&self, byte: usize, is_end: bool) -> usize {
        let is_after = |line: &Line| {
            let start = self.start_of(line);
            if is_end { start < byte } else { start <= byte }
        };
        self.lines.partition_point(is_after).saturating_sub(1)
    }

    fn start_of(&self, line: &Line) -> usize {
        self.runs(line).first().map_or(line.start, |run| run.bytes.start)
    }

    /// The bytes that are on a line, with the spaces it ends with.
    #[must_use]
    pub fn line_bytes(&self, line: usize) -> Range<usize> {
        self.lines.get(line).map_or(0..0, |line| {
            let start = self.start_of(line);
            start..self.runs(line).last().map_or(start, |run| run.bytes.end)
        })
    }

    /// The line at a height, or the nearest.
    #[must_use]
    pub fn line_down(&self, y: i32) -> usize {
        let number = self.lines.partition_point(|line| line.bottom() <= y);
        number.min(self.lines.len().saturating_sub(1))
    }

    /// Where a caret at a byte stands: one pixel wide, and as high as its line. `is_end` is as for `line_of`.
    #[must_use]
    pub fn caret(&self, byte: usize, is_end: bool) -> Rect {
        let Some(line) = self.lines.get(self.line_of(byte, is_end)) else {
            return Rect::new(0, 0, 1, 0);
        };
        let x = self.caret_x(line, byte);
        Rect::new(line.left.saturating_add(x), line.top, 1, line.height)
    }

    fn caret_x(&self, line: &Line, byte: usize) -> i32 {
        let runs = self.runs(line);
        let run = runs.iter().find(|run| run.bytes.contains(&byte)).or_else(|| runs.last());
        run.map_or(0, |run| self.x(run, byte))
    }

    /// The place between two characters that a caret goes to from another by one step to the right, or the left, as it is
    /// seen: where a line goes from right to left, that is back in the text. None at the edge of the line.
    #[must_use]
    pub fn beside(&self, byte: usize, is_end: bool, is_right: bool) -> Option<usize> {
        let line = self.lines.get(self.line_of(byte, is_end))?;
        let here = (self.caret_x(line, byte), byte);
        let runs = self.runs(line);
        let starts = runs.iter().flat_map(|run| {
            let edge = |place: &Range<i32>| if run.is_backward() { place.end } else { place.start };
            let whole = run.is_whole.then(|| (edge(&(run.x..run.right())), run.bytes.start));
            let letters = (!run.is_whole).then(|| self.letters(run)).into_iter().flatten();
            whole.into_iter().chain(letters.map(move |(bytes, place)| (edge(&place), bytes.start)))
        });
        let end = runs.last().map(|run| (self.x(run, run.bytes.end), run.bytes.end));
        let stops = starts.chain(end);
        // Of several at one place the one that is nearest in the text.
        let away = |&(x, at): &(i32, usize)| (x.abs_diff(here.0), at.abs_diff(byte));
        let is_there = |&(x, _): &(i32, usize)| if is_right { x > here.0 } else { x < here.0 };
        stops.filter(is_there).min_by_key(away).map(|(_, at)| at)
    }

    /// Whether the paragraph that a line is of begins on the right.
    #[must_use]
    pub fn is_backward(&self, line: usize) -> bool {
        self.lines.get(line).is_some_and(|line| line.is_backward)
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
        let before = if byte >= run.bytes.end {
            run.width
        } else if byte <= run.bytes.start || run.is_whole {
            0
        } else {
            let byte = self.text.floor_char_boundary(byte);
            let before = self.text.get(run.bytes.start..byte).unwrap_or_default();
            sum(&self.advances, run.advances, before.chars().count())
        };
        if run.is_backward() {
            run.right().saturating_sub(before)
        } else {
            run.x.saturating_add(before)
        }
    }

    /// Draws it with its top left corner at `at`, as far as the clip lets it. Rooms stay empty.
    pub fn draw(&self, canvas: &mut Canvas, at: Point, fonts: &mut impl FindFont) {
        self.draw_as(canvas, at, None, fonts);
    }

    /// The same in one colour, and without what its marks put behind it: for what is selected, clipped to that.
    pub fn draw_in(&self, canvas: &mut Canvas, at: Point, ink: Color, fonts: &mut impl FindFont) {
        self.draw_as(canvas, at, Some(ink), fonts);
    }

    fn draw_as(
        &self,
        canvas: &mut Canvas,
        at: Point,
        ink: Option<Color>,
        fonts: &mut impl FindFont,
    ) {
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
                    self.draw_run(canvas, corner, (line, run), (is_text, ink), fonts);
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
        (is_text, ink): (bool, Option<Color>),
        fonts: &mut impl FindFont,
    ) {
        let Some(look) = self.looks.get(run.look) else {
            return;
        };
        let color = ink.unwrap_or(look.color);
        let x = corner.x.saturating_add(run.x);
        let base = corner.y.saturating_add(line.baseline).saturating_sub(look.rise);
        // Spaces that a line ends with are not shown.
        let from = run.x.max(0);
        let width = run.right().min(line.width).saturating_sub(from).max(0);
        let left = corner.x.saturating_add(from);
        let Some(font) = fonts.font(look.face) else {
            return;
        };
        let top = base.saturating_sub(font.ascent());
        if !is_text {
            if let Some(color) = look.behind.filter(|_| ink.is_none()) {
                let (top, height) = look.room.map_or((top, font.line_height()), |room| {
                    (base.saturating_sub(room.h()), room.h())
                });
                canvas.fill(Rect::new(left, top, width, height), color);
            }
            return;
        }
        if !run.is_whole {
            let text = self.text.get(run.bytes.clone()).unwrap_or_default();
            let advances = self.advances.get(run.advances..).unwrap_or_default();
            let at = Point::new(x, top);
            font.draw_spaced(canvas, at, (text, run.way()), color, advances);
        }
        let rules = font.rules();
        let shown = [(look.underline, rules.underline), (look.strike, rules.strike)];
        for (_, (offset, thickness)) in shown.into_iter().filter(|(is_shown, _)| *is_shown) {
            let rule = Rect::new(left, base.saturating_add(offset), width, thickness);
            canvas.fill(rule, color);
        }
    }
}

impl Line {
    const fn bottom(&self) -> i32 {
        self.top.saturating_add(self.height)
    }
}
/// A text without what nobody sees at its end: spaces, signs, and accents that stand on no letter. `before` is what comes before it.
fn without_end<'a>(text: &'a str, before: Option<&str>) -> &'a str {
    let is_nothing = |c: char| c == '\t' || is_unseen(c);
    let mut words = text.trim_end_matches(is_nothing);
    while let Some(accent) = words.chars().next_back().filter(|c| !c.is_ascii()) {
        let rest = words.strip_suffix(accent).unwrap_or_default();
        let last = rest.chars().next_back().or_else(|| before?.chars().next_back());
        if !is_mark(accent) || !last.is_none_or(is_nothing) {
            break;
        }
        words = rest.trim_end_matches(is_nothing);
    }
    words
}
