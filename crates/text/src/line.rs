//! Lines that need more than a glyph beside a glyph: Arabic, whose letters join, Hebrew, which goes from right to left, Hindi, whose
//! signs change places, accents that stand on a letter, and emoji. Nearly all text needs none of it, and never comes here
//! (`font.rs`).
//!
//! A line of one's own is a name or a label, which may come from a stranger. So the invisible characters that turn the
//! direction of a text do nothing in it: with them a file `photo[...]gpj.exe` would be shown as `photoexe.jpg`.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use paranoid_font::{Char, Fuel, Glyph, Shaping};
use paranoid_ui_base::{Canvas, Color, Point};
use paranoid_unicode::{Levels, REMOVED};
use paranoid_unicode::{is_mark, script};
use unicode_segmentation::UnicodeSegmentation;

use crate::Font;
use crate::font::{MAX_CACHED, is_plain, is_silent};
use crate::raster::{Drawn, signed};

/// Bytes of text whose lines are kept: some hundred names.
const MAX_KEPT: usize = 1 << 16;

/// The work that shaping may cost, at least and for each character: real fonts need some hundred.
const FUEL: u64 = 20_000;
const FUEL_EACH: u64 = 2_000;

/// Places of a glyph between two pixels. Letters that join would show their seams if each stood on a whole one.
const PLACES: i32 = 4;

/// Scripts whose letters stand side by side, unless there are marks on them. `zyyy` is of all scripts, and `zzzz` unknown.
const SIMPLE: [&[u8; 4]; 9] =
    [b"zyyy", b"zzzz", b"latn", b"grek", b"cyrl", b"hani", b"hira", b"kana", b"bopo"];

/// The first joins letters that would not, and the last two keep some apart that would, or marks in their order.
const JOINERS: [char; 3] = ['\u{200d}', '\u{200c}', '\u{34f}'];

/// Which way a text goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Way {
    /// As its letters say: a line of its own.
    Found,
    /// All of it from left to right, or from right to left: a part of a paragraph, which knows.
    Forward,
    Backward,
}

/// Where a character is.
#[derive(Clone, Copy, Debug, Default)]
struct Spot {
    x: i32,
    width: i32,
    is_backward: bool,
}

/// Characters that are one thing to the font: a letter with its marks, or several letters that became one.
#[derive(Clone, Debug)]
struct Group {
    chars: Range<usize>,
    x: i32,
    width: i32,
}

#[derive(Clone, Debug)]
enum Ink {
    Glyph {
        face: usize,
        id: u16,
    },
    /// An emoji: these bytes.
    Picture(Range<usize>),
}

#[derive(Clone, Debug)]
struct Placed {
    group: usize,
    /// From the left of the group, in parts of a pixel (`PLACES`), and pixels above the baseline.
    x: i32,
    up: i32,
    ink: Ink,
}

/// A line that was set.
#[derive(Debug, Default)]
pub(crate) struct Set {
    width: i32,
    is_backward: bool,
    spots: Vec<Spot>,
    groups: Vec<Group>,
    placed: Vec<Placed>,
}

impl Set {
    pub(crate) const fn width(&self) -> i32 {
        self.width
    }

    /// How wide each character is, in the order of the text.
    pub(crate) fn widths(&self) -> impl Iterator<Item = i32> {
        self.spots.iter().map(|spot| spot.width)
    }

    /// Where a caret before this character is, or after the last.
    pub(crate) fn caret(&self, at: usize) -> i32 {
        let edge = |spot: &Spot, is_after: bool| {
            if is_after == spot.is_backward { spot.x } else { spot.x.saturating_add(spot.width) }
        };
        let after_last = || self.spots.last().map_or(0, |spot| edge(spot, true));
        self.spots.get(at).map_or_else(after_last, |spot| edge(spot, false))
    }

    /// The places of these characters, from left to right: several, where a line goes both ways.
    pub(crate) fn spans(&self, chars: Range<usize>) -> Vec<(i32, i32)> {
        let spots = self.spots.get(chars).unwrap_or_default();
        joined(spots.iter().map(|spot| (spot.x, spot.width)).collect())
    }
}

/// Places from left to right, with those that touch made one, and without those of no width.
pub(crate) fn joined(mut places: Vec<(i32, i32)>) -> Vec<(i32, i32)> {
    places.retain(|&(_, width)| width > 0);
    places.sort_unstable();
    let mut joined: Vec<(i32, i32)> = Vec::new();
    for (x, width) in places {
        match joined.last_mut() {
            Some((from, wide)) if from.saturating_add(*wide) >= x => {
                let end = x.saturating_add(width).max(from.saturating_add(*wide));
                *wide = end.saturating_sub(*from);
            }
            _ => joined.push((x, width)),
        }
    }
    joined
}

/// Lines that were set, by the way they go and their text, and glyphs that were drawn for them.
#[derive(Default)]
pub(crate) struct Kept {
    lines: BTreeMap<Way, BTreeMap<Box<str>, Arc<Set>>>,
    /// The length of all their texts.
    bytes: usize,
    /// By face, glyph and place between two pixels.
    drawn: BTreeMap<(usize, u16, i32), Drawn>,
}

/// Neighbours of one direction, font and script, or one emoji.
#[derive(Clone, Debug)]
struct Run {
    chars: Range<usize>,
    level: u8,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Text {
        face: usize,
        script: [u8; 4],
    },
    /// An emoji of this width.
    Picture(i32),
}

/// A run in its place, from its own left.
#[derive(Debug, Default)]
struct Piece {
    width: i32,
    groups: Vec<Group>,
    /// Their groups are numbers in `groups`.
    placed: Vec<Placed>,
}

/// What the parts of a line are made from.
struct Source<'a> {
    text: &'a str,
    /// Where each character is.
    chars: Vec<(usize, char)>,
    /// Where what a reader sees as one character starts that each is in.
    letters: Vec<usize>,
}

impl Source<'_> {
    fn chars(&self, chars: &Range<usize>) -> &[(usize, char)] {
        self.chars.get(chars.clone()).unwrap_or_default()
    }

    fn letter(&self, at: usize) -> usize {
        self.letters.get(at).copied().unwrap_or(at)
    }

    fn bytes(&self, chars: &Range<usize>) -> Range<usize> {
        let byte = |at: usize| self.chars.get(at).map_or(self.text.len(), |&(byte, _)| byte);
        byte(chars.start)..byte(chars.end)
    }
}

/// Whether a character is part of the one before it, as an accent is.
#[must_use]
pub fn is_joined(c: char) -> bool {
    is_mark(c) || c == '\u{200d}' || matches!(c, '\u{fe00}'..='\u{fe0f}')
}

/// What has no place in a line: control characters, and those that turn its direction.
fn is_dropped(c: char) -> bool {
    c.is_control() || is_silent(c) && !JOINERS.contains(&c)
}

/// Whether a script is known that the font has rules for. Signs and digits are of all.
fn is_own(script: [u8; 4]) -> bool {
    !matches!(&script, b"zyyy" | b"zinh" | b"zzzz")
}

/// The level of each character, and that of the line: odd ones go from right to left. What has no direction gets that of what is
/// before it.
pub(crate) fn levels(chars: &[char]) -> (Vec<u8>, u8) {
    let Ok(Levels { base, mut of }) = Levels::new(chars, None) else {
        return (vec![0; chars.len()], 0);
    };
    let mut last = base;
    for level in &mut of {
        last = if *level == REMOVED { last } else { *level };
        *level = last;
    }
    (of, base)
}

/// The order in which parts are shown from left to right, by their levels.
pub(crate) fn order(levels: Vec<u8>) -> Vec<usize> {
    let count = levels.len();
    // The rule needs no base: it is in the levels.
    Levels { base: 0, of: levels }.order().unwrap_or_else(|_| (0..count).collect())
}

impl Font {
    /// A line set, from those that are kept if it was there before.
    pub(crate) fn set(&mut self, text: &str, way: Way) -> Arc<Set> {
        if let Some(set) = self.kept.lines.get(&way).and_then(|lines| lines.get(text)) {
            return Arc::clone(set);
        }
        let set = Arc::new(self.make(text, way));
        if self.kept.bytes.saturating_add(text.len()) > MAX_KEPT {
            self.kept.lines.clear();
            self.kept.bytes = 0;
        }
        self.kept.bytes = self.kept.bytes.saturating_add(text.len());
        self.kept.lines.entry(way).or_default().insert(text.into(), Arc::clone(&set));
        set
    }

    fn make(&mut self, text: &str, way: Way) -> Set {
        self.learn_all(text);
        let mut line = Source { text, chars: text.char_indices().collect(), letters: Vec::new() };
        let (runs, base) = self.runs(&mut line, way);
        let pieces: Vec<Piece> = runs.iter().map(|run| self.piece(&line, run)).collect();
        let mut set = Set {
            is_backward: base % 2 == 1,
            spots: vec![Spot::default(); line.chars.len()],
            ..Set::default()
        };
        for at in order(runs.iter().map(|run| run.level).collect()) {
            let (Some(run), Some(piece)) = (runs.get(at), pieces.get(at)) else {
                continue;
            };
            let first = set.groups.len();
            for group in &piece.groups {
                let x = set.width.saturating_add(group.x);
                let group = Group { x, ..group.clone() };
                spread(&mut set.spots, &line, &group, run.level % 2 == 1);
                set.groups.push(group);
            }
            let placed = piece.placed.iter().cloned();
            set.placed.extend(
                placed.map(|placed| Placed { group: placed.group.saturating_add(first), ..placed }),
            );
            set.width = set.width.saturating_add(piece.width);
        }
        set
    }

    /// The runs of a text in its order, and the level of the line.
    fn runs(&mut self, line: &mut Source<'_>, way: Way) -> (Vec<Run>, u8) {
        // What each letter is, and what stands for its characters where the direction is worked out.
        let (mut units, mut signs) = (Vec::new(), Vec::with_capacity(line.chars.len()));
        for letter in line.text.graphemes(true) {
            let start = signs.len();
            let picture = self.emoji(letter).map(|shown| Kind::Picture(shown.advance));
            for (number, c) in letter.chars().enumerate() {
                line.letters.push(start);
                signs.push(match (picture, number) {
                    (Some(_), 0) => '\u{fffc}',
                    (None, _) if !c.is_control() && !is_silent(c) => c,
                    _ => '\u{200b}',
                });
            }
            let kind = picture.unwrap_or_else(|| Kind::Text {
                face: self.face_of(letter),
                script: letter.chars().map(script).find(|&own| is_own(own)).unwrap_or(*b"zyyy"),
            });
            units.push((start..signs.len(), kind));
        }
        let (levels, base) = match way {
            Way::Found => levels(&signs),
            Way::Forward => (vec![0; signs.len()], 0),
            Way::Backward => (vec![1; signs.len()], 1),
        };
        let mut runs: Vec<Run> = Vec::new();
        for (chars, kind) in units {
            let level = levels.get(chars.start).copied().unwrap_or(base);
            if let Some(last) = runs.last_mut().filter(|last| last.level == level)
                && let Some(kind) = together(last.kind, kind)
            {
                last.kind = kind;
                last.chars.end = chars.end;
            } else {
                runs.push(Run { chars, level, kind });
            }
        }
        (runs, base)
    }

    /// The font for a letter with its marks: one that has all of it, or else that of the letter.
    fn face_of(&mut self, letter: &str) -> usize {
        let shown = || letter.chars().filter(|&c| !c.is_control() && !is_silent(c));
        let mut faces = shown().filter_map(|c| self.glyph(c).map(|glyph| glyph.face));
        let first = faces.next().unwrap_or(0);
        if faces.all(|face| face == first) {
            return first;
        }
        let has_all = |face: &crate::font::Face| {
            face.opened().is_some_and(|font| shown().all(|c| font.glyph(c).is_some()))
        };
        self.faces.iter().position(has_all).unwrap_or(first)
    }

    fn piece(&mut self, line: &Source<'_>, run: &Run) -> Piece {
        let (face, script) = match run.kind {
            Kind::Picture(width) => {
                let ink = Ink::Picture(line.bytes(&run.chars));
                let groups = vec![Group { chars: run.chars.clone(), x: 0, width }];
                return Piece {
                    width,
                    groups,
                    placed: vec![Placed { group: 0, x: 0, up: 0, ink }],
                };
            }
            Kind::Text { face, script } => (face, script),
        };
        let is_simple = |&(_, c): &(usize, char)| {
            !is_mark(c) && (SIMPLE.contains(&&script) || is_plain(c.encode_utf8(&mut [0; 4])))
        };
        if run.level.is_multiple_of(2) && line.chars(&run.chars).iter().all(is_simple) {
            return self.side_by_side(line, run);
        }
        self.shaped(line, run, face, script).unwrap_or_else(|| self.side_by_side(line, run))
    }

    /// A glyph for each character, as in text that never comes here.
    fn side_by_side(&mut self, line: &Source<'_>, run: &Run) -> Piece {
        let mut piece = Piece::default();
        let mut chars = line.chars(&run.chars).iter().map(|&(_, c)| c).zip(run.chars.clone());
        let mut next = chars.next();
        while let Some((c, at)) = next {
            next = chars.next();
            let width = self.step(c, next.map(|(next, _)| next));
            if let Some(glyph) = self.glyph(c) {
                let ink = Ink::Glyph { face: glyph.face, id: glyph.id };
                piece.placed.push(Placed { group: piece.groups.len(), x: 0, up: 0, ink });
            }
            piece.groups.push(Group { chars: at..at.saturating_add(1), x: piece.width, width });
            piece.width = piece.width.saturating_add(width);
        }
        if run.level % 2 == 1 {
            // Damaged fonts come here with text that goes the other way.
            for group in &mut piece.groups {
                group.x = piece.width.saturating_sub(group.x).saturating_sub(group.width);
            }
        }
        piece
    }

    /// The glyphs that the font makes of a run by its rules. None if it is damaged, or takes too long.
    fn shaped(
        &mut self,
        line: &Source<'_>,
        run: &Run,
        number: usize,
        script: [u8; 4],
    ) -> Option<Piece> {
        let face = self.faces.get_mut(number)?;
        face.load_rules();
        let chars = line.chars(&run.chars).iter().zip(run.chars.clone());
        let chars: Vec<Char> = chars
            .filter(|((_, c), _)| !is_dropped(*c))
            .map(|(&(_, c), cluster)| Char { c, cluster, apart: false })
            .collect();
        let is_backward = run.level % 2 == 1;
        let how = Shaping {
            script: if is_own(script) { script } else { *b"DFLT" },
            backward: is_backward,
            // Where letters stand side by side there are none in other text either.
            ligatures: !SIMPLE.contains(&&script),
            kerning: true,
            small_capitals: false,
            vertical: false,
        };
        let length = u64::try_from(chars.len()).unwrap_or(u64::MAX);
        let fuel = FUEL.saturating_add(FUEL_EACH.saturating_mul(length));
        let font = face.opened()?;
        let glyphs = font.shape(&chars, how, &mut Fuel::new(fuel)).ok()?;
        // Letters that do not join are whole pixels wide, as in other text: an accent makes a word no wider.
        let is_whole = SIMPLE.contains(&&script);
        let advance = |glyph: &Glyph| {
            if !is_whole {
                return face.pixels(glyph.advance).max(0.0);
            }
            let own = i32::from(font.advance(glyph.id));
            let kern = face.pixels(glyph.advance.saturating_sub(own));
            (face.pixels(own).round() + kern.round()).max(0.0)
        };
        let groups = grouped(line, run, &glyphs, is_backward);
        let mut piece = Piece { groups, ..Piece::default() };
        // Where the pen is, and where it was when the group began.
        let (mut pen, mut group) = (0.0_f32, usize::MAX);
        for glyph in &glyphs {
            let own = piece.groups.partition_point(|group| group.chars.start <= glyph.cluster);
            let own = own.saturating_sub(1);
            let left = signed(pen.round());
            if own != group {
                group = own;
                if let Some(group) = piece.groups.get_mut(own) {
                    group.x = left;
                }
            }
            let start = piece.groups.get(own).map_or(left, |group| group.x);
            let (across, up) = glyph.offset;
            let x = (pen + face.pixels(across)) * 4.0;
            piece.placed.push(Placed {
                group: own,
                x: signed(x.round()).saturating_sub(start.saturating_mul(PLACES)),
                up: signed(face.pixels(up).round()),
                ink: Ink::Glyph { face: number, id: glyph.id },
            });
            pen += advance(glyph);
            if let Some(group) = piece.groups.get_mut(own) {
                group.width = signed(pen.round()).saturating_sub(group.x);
            }
        }
        piece.width = signed(pen.round());
        Some(piece)
    }

    /// Draws a line that was set from the pen on, which stands on the baseline. `advances` are the widths of its characters if
    /// they were measured in smaller parts.
    pub(crate) fn draw_set(
        &mut self,
        canvas: &mut Canvas,
        pen: Point,
        (text, way): (&str, Way),
        color: Color,
        advances: &[u16],
    ) {
        let set = self.set(text, way);
        let lefts = lefts(&set, advances);
        for placed in &set.placed {
            let Some(&left) = lefts.get(placed.group) else {
                continue;
            };
            let left = pen.x.saturating_add(left);
            // An em is room enough for what a glyph shows outside its own place.
            let width = set.groups.get(placed.group).map_or(0, |group| group.width);
            let reach = self.em().saturating_add(width.max(0));
            if left.saturating_sub(self.em()) >= canvas.clip().right()
                || left.saturating_add(reach) <= canvas.clip().x()
            {
                continue;
            }
            match &placed.ink {
                Ink::Picture(bytes) => {
                    let letter = text.get(bytes.clone()).unwrap_or_default();
                    let shown = self.emoji(letter);
                    for (aside, top, image) in shown.iter().flat_map(|shown| &shown.pictures) {
                        let at = (left.saturating_add(*aside), pen.y.saturating_sub(*top));
                        canvas.image(at.0, at.1, image, u8::MAX);
                    }
                }
                Ink::Glyph { face, id } => {
                    let left = left.saturating_add(placed.x.div_euclid(PLACES));
                    let y = pen.y.saturating_sub(placed.up);
                    let place = placed.x.rem_euclid(PLACES);
                    if let Some(drawn) = self.drawn_at(*face, *id, place) {
                        let at = (left.saturating_add(drawn.left), y.saturating_add(drawn.top));
                        canvas.mask(at.0, at.1, &drawn.mask, color);
                    }
                }
            }
        }
    }

    fn drawn_at(&mut self, face: usize, id: u16, place: i32) -> Option<&Drawn> {
        let key = (face, id, place);
        if !self.kept.drawn.contains_key(&key) {
            if self.kept.drawn.len() >= MAX_CACHED {
                self.kept.drawn.clear();
            }
            let shift = f32::from(i16::try_from(place).unwrap_or(0)) / 4.0;
            let drawn = self.faces.get_mut(face)?.outline(id, shift).draw();
            self.kept.drawn.insert(key, drawn);
        }
        self.kept.drawn.get(&key)
    }
}

/// Whether two neighbours are one run, and of what kind that is: signs go with the script beside them.
fn together(last: Kind, next: Kind) -> Option<Kind> {
    let (Kind::Text { face, script }, Kind::Text { face: other, script: after }) = (last, next)
    else {
        return None;
    };
    let is_one = face == other && (script == after || !is_own(script) || !is_own(after));
    is_one.then_some(Kind::Text { face, script: if is_own(script) { script } else { after } })
}

/// The groups that glyphs make of the characters of a run, in the order of the text and without their places.
fn grouped(line: &Source<'_>, run: &Run, glyphs: &[Glyph], is_backward: bool) -> Vec<Group> {
    let clusters: Vec<usize> = if is_backward {
        glyphs.iter().rev().map(|glyph| glyph.cluster).collect()
    } else {
        glyphs.iter().map(|glyph| glyph.cluster).collect()
    };
    let mut starts = vec![run.chars.start];
    // The last letter that anything was made of so far.
    let mut most = run.chars.start;
    for cluster in clusters {
        let letter = line.letter(cluster).max(run.chars.start);
        // What stands before its place in the text takes in all that it passed.
        while starts.len() > 1 && starts.last().is_some_and(|&last| last > letter) {
            starts.pop();
        }
        if letter > most {
            starts.push(letter);
            most = letter;
        }
    }
    let ends = starts.iter().skip(1).copied().chain([run.chars.end]);
    starts.iter().zip(ends).map(|(&from, to)| Group { chars: from..to, x: 0, width: 0 }).collect()
}

/// Says where the characters of a group are. Letters that became one share its width.
fn spread(spots: &mut [Spot], line: &Source<'_>, group: &Group, is_backward: bool) {
    let is_start = |at: usize| {
        let is_shown = line.chars.get(at).is_some_and(|&(_, c)| !c.is_control() && !is_silent(c));
        at == group.chars.start || line.letter(at) == at && is_shown
    };
    let letters = group.chars.clone().filter(|&at| is_start(at)).count();
    let letters = i32::try_from(letters).unwrap_or(i32::MAX);
    let up_to = |letter: i32| {
        let part = i64::from(group.width).saturating_mul(letter.into());
        i32::try_from(part.checked_div(letters.into()).unwrap_or(0)).unwrap_or(0)
    };
    let mut letter = 0_i32;
    for at in group.chars.clone() {
        let from = up_to(letter);
        letter = letter.saturating_add(is_start(at).into());
        let to = up_to(letter);
        let before = if is_backward { group.width.saturating_sub(to) } else { from };
        if let Some(spot) = spots.get_mut(at) {
            let (x, width) = (group.x.saturating_add(before), to.saturating_sub(from));
            *spot = Spot { x, width, is_backward };
        }
    }
}

/// Where the groups of a line start: as it was set, or as the widths of its characters say.
fn lefts(set: &Set, advances: &[u16]) -> Vec<i32> {
    if advances.is_empty() {
        return set.groups.iter().map(|group| group.x).collect();
    }
    let mut ends = vec![0_i32];
    let mut end = 0_i32;
    for &advance in advances.iter().take(set.spots.len()) {
        end = end.saturating_add(advance.into());
        ends.push(end);
    }
    let up_to = |at: usize| ends.get(at).copied().unwrap_or(end);
    let left = |group: &Group| {
        if set.is_backward {
            end.saturating_sub(up_to(group.chars.end))
        } else {
            up_to(group.chars.start)
        }
    };
    set.groups.iter().map(left).collect()
}
