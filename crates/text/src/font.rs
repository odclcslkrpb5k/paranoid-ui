use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use paranoid_font::{Face as Parsed, Fuel};
use paranoid_ui_base::{Canvas, Color, Point};

use crate::emoji::{AS_EMOJI, AS_TEXT, Emoji, Shown, is_presented};
use crate::kern::between;
use crate::line::{Kept, Way};
use crate::raster::{Drawn, Outline, signed};
use crate::sparse::{Source, Sparse};

/// The largest font file read. The largest on an ordinary desktop, CJK collections, are near
/// 20 MiB.
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

/// The tallest text, in pixels per em, so that a glyph's mask stays within the rasteriser's bound.
const MAX_PIXELS: u16 = 256;

/// Glyphs kept. Beyond it the cache starts over, so text of ever new characters cannot grow
/// it without end.
pub(crate) const MAX_CACHED: usize = 4096;

/// ASCII characters, whose pairs are kept in a table: nearly all text is made of these.
const ASCII: usize = 128;

/// In that table, a pair that was not looked up yet.
const UNKNOWN: i16 = i16::MIN;

/// How large text is, in 64ths of a pixel per em: 10 points at 96 dots per inch are 13 pixels and a
/// third, and a line of whole pixels would be one too low.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TextSize(u16);

impl TextSize {
    /// Pixels per em. More than there can be becomes the most there can be, which no font takes.
    #[must_use]
    pub const fn pixels(pixels: u16) -> Self {
        Self(pixels.saturating_mul(64))
    }

    /// 64ths of a pixel per em.
    #[must_use]
    pub const fn parts(parts: u16) -> Self {
        Self(parts)
    }

    /// Its 64ths of a pixel, as `parts` takes them.
    #[must_use]
    pub const fn to_parts(self) -> u16 {
        self.0
    }

    /// This many percent of it, and never less than a pixel or more than text may be.
    #[must_use]
    pub fn scaled(self, percent: u16) -> Self {
        let parts = u32::from(self.0).saturating_mul(percent.into()).saturating_add(50) / 100;
        let parts = u16::try_from(parts).unwrap_or(u16::MAX);
        Self(parts).clamp(Self::pixels(1), Self::pixels(MAX_PIXELS))
    }

    pub(crate) fn real(self) -> f32 {
        f32::from(self.0) / 64.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    TooLarge,
    /// Pixels per em must be 1 to 256.
    Size(TextSize),
    /// Not a font, or not one with this face.
    Unreadable,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the font file is over {MAX_FONT_BYTES} bytes"),
            Self::Size(size) => {
                write!(f, "a text size of {} is not 1 to {MAX_PIXELS} pixels", size.real())
            }
            Self::Unreadable => f.write_str("the font file cannot be read"),
        }
    }
}

impl std::error::Error for FontError {}

/// Finds fonts for the characters a `Font` lacks. This crate opens no files; whoever makes the font
/// knows where others are.
pub trait Fallback {
    /// The file and face number of a font that has `c`. Asked at most once for each character the
    /// cache does not hold. Only the parts of the file that are needed are read, as they are.
    fn find(&mut self, c: char) -> Option<(Box<dyn Source>, u32)>;

    /// The file and face number of a font with emoji in colour. Asked at most once.
    fn emoji(&mut self) -> Option<(Box<dyn Source>, u32)> {
        None
    }
}

/// No other fonts: a missing character shows as the font's own sign for one.
impl Fallback for () {
    fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
        None
    }
}

/// Whether a font file has a glyph for this character. Whoever has several asks before it gives one.
#[must_use]
pub fn covers(data: &[u8], index: u32, c: char) -> bool {
    data.len() <= MAX_FONT_BYTES
        && Parsed::parse(data, index).is_ok_and(|font| font.glyph(c).is_some())
}

/// Whether the glyphs of a font file are pictures, as of one with emoji in colour.
#[must_use]
pub fn has_pictures(data: &[u8], index: u32) -> bool {
    data.len() <= MAX_FONT_BYTES && Parsed::parse(data, index).is_ok_and(|font| font.has_pictures())
}

/// Fallback fonts one `Font` opens. Far more than text mixes, and a bound on the memory they take.
const MAX_FACES: usize = 16;

pub(crate) struct Glyph {
    advance: i32,
    /// Index into `Font::faces`, and the glyph there.
    pub(crate) face: usize,
    pub(crate) id: u16,
    /// Made when it is first drawn: most text that is measured is never seen.
    drawn: Option<Drawn>,
}

enum Data {
    Whole(Arc<[u8]>),
    Parts(Sparse),
}

impl Data {
    fn bytes(&self) -> &[u8] {
        match self {
            Self::Whole(bytes) => bytes,
            Self::Parts(font) => font.bytes(),
        }
    }
}

/// Where the lines under and through text go: from the baseline down to their tops, and how thick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    pub(crate) underline: (i32, i32),
    pub(crate) strike: (i32, i32),
}

/// What a font says of the height of a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Vertical {
    ascent: i32,
    descent: i32,
    rules: Rules,
}

/// The glyph that a font shows for what it lacks.
const MISSING: u16 = 0;

/// The work that one outline may cost: a point or a step is one unit, and Chinese letters have some hundred.
const FUEL: u64 = 200_000;

/// One font file at one size.
///
/// It is opened anew for each question, for what is opened borrows the file. That is quick, but for a font for Chinese, which
/// takes a fifth of a millisecond: so whoever has many questions asks them together.
pub(crate) struct Face {
    data: Data,
    index: u32,
    /// Pixels to a unit of the font.
    scale: f32,
    /// The furthest that a glyph moves the pen, in pixels.
    limit: f32,
    /// How often it was opened.
    #[cfg(test)]
    opened: std::cell::Cell<usize>,
}

impl Face {
    fn new(data: Data, index: u32, text: TextSize) -> Result<(Self, Vertical), FontError> {
        if data.bytes().len() > MAX_FONT_BYTES {
            return Err(FontError::TooLarge);
        }
        let (metrics, scale) = {
            let font =
                Parsed::parse(data.bytes(), index).map_err(|_broken| FontError::Unreadable)?;
            (font.metrics(), text.real() / f32::from(font.units_per_em().max(1)))
        };
        // A line is never taller than four times its text, whatever the font says.
        let limit = text.real() * 2.0;
        let up = |units: i16| f32::from(units) * scale;
        let ascent = signed(up(metrics.ascent).clamp(0.0, limit).ceil());
        let descent = signed((-up(metrics.descent)).clamp(0.0, limit).ceil());
        let thickness = signed(up(metrics.underline_thickness).clamp(1.0, limit).round());
        let rule = |offset: i16| (signed((-up(offset)).clamp(-limit, limit).round()), thickness);
        let rules = Rules { underline: rule(metrics.underline), strike: rule(metrics.strikeout) };
        let limit = text.real() * 8.0;
        let face = Self {
            data,
            index,
            scale,
            limit,
            #[cfg(test)]
            opened: std::cell::Cell::default(),
        };
        Ok((face, Vertical { ascent, descent, rules }))
    }

    pub(crate) fn opened(&self) -> Option<Parsed<'_>> {
        #[cfg(test)]
        self.opened.set(self.opened.get().saturating_add(1));
        Parsed::parse(self.data.bytes(), self.index).ok()
    }

    /// The glyphs of those characters that it has, and how far each moves the pen.
    fn find(&self, wanted: impl Iterator<Item = char>) -> Vec<(char, u16, i32)> {
        let Some(font) = self.opened() else {
            return Vec::new();
        };
        let find = |c: char| font.glyph(c).map(|id| (c, id, self.advance(&font, id)));
        wanted.filter_map(find).collect()
    }

    /// In whole pixels, so that the same word is drawn the same wherever it stands.
    fn advance(&self, font: &Parsed<'_>, id: u16) -> i32 {
        signed((f32::from(font.advance(id)) * self.scale).clamp(0.0, self.limit).round())
    }

    /// How much more room there is between two characters than their advances give, in whole pixels as those
    /// are. A fallback font read in parts has none: what it is for is mostly Chinese.
    fn kern(&self, first: char, second: char) -> i32 {
        if matches!(self.data, Data::Parts(_)) {
            return 0;
        }
        let units = self.opened().map_or(0, |font| between(&font, first, second));
        let units = f32::from(i16::try_from(units).unwrap_or(0));
        signed((units * self.scale).round())
    }

    /// Units of the font in pixels, and never further than a glyph may go.
    pub(crate) fn pixels(&self, units: i32) -> f32 {
        let most = i32::from(i16::MAX);
        let units = i16::try_from(units.clamp(0_i32.saturating_sub(most), most)).unwrap_or(0);
        (f32::from(units) * self.scale).clamp(-self.limit, self.limit)
    }

    /// Reads the font's rules for scripts whose letters join or change places, if it is read in parts. Without them the
    /// letters stand side by side.
    pub(crate) fn load_rules(&mut self) {
        if let Data::Parts(font) = &mut self.data {
            drop(font.load_rules());
        }
    }

    /// The glyph's outline, moved to the right by a part of a pixel: a blank if the font is damaged there.
    pub(crate) fn outline(&mut self, id: u16, shift: f32) -> Outline {
        if let Data::Parts(font) = &mut self.data
            && font.load_glyph(id).is_err()
        {
            // The file went away.
            return Outline::default();
        }
        let outline = self.opened().and_then(|font| font.outline(id, &mut Fuel::new(FUEL)).ok());
        outline.map_or_else(Outline::default, |outline| Outline::of(&outline, self.scale, shift))
    }
}

/// Whether every character is a glyph of its own, from left to right: true for nearly all text, and quickly found. All other text
/// is set as a line (`line.rs`).
pub(crate) fn is_plain(text: &str) -> bool {
    let is_plain = |c: char| match c {
        // Emoji, if asked for.
        '\u{a9}' | '\u{ae}' => false,
        // Latin, Greek and Cyrillic without marks of their own, what printed text has beside letters: quotes, dashes, an
        // ellipsis. Then Japanese, Chinese and Korean.
        '\0'..='\u{2ff}'
        | '\u{370}'..='\u{482}'
        | '\u{48a}'..='\u{52f}'
        | '\u{1e00}'..='\u{1fff}'
        | '\u{2000}'..='\u{200b}'
        | '\u{2010}'..='\u{2027}'
        | '\u{3041}'..='\u{3098}'
        | '\u{309b}'..='\u{30ff}'
        | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7a3}' => true,
        _ => false,
    };
    text.is_ascii() || text.chars().all(is_plain)
}

/// Characters that only say how others are to be shown: what joins them, turns their direction or
/// chooses their form (the usual ones of Unicode's `Default_Ignorable_Code_Point`).
pub(crate) const fn is_silent(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{34f}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}'
            | '\u{e0000}'..='\u{e0fff}'
    )
}

/// One style of text at one size, with other fonts for the characters its own lacks.
pub struct Font {
    size: TextSize,
    vertical: Vertical,
    /// The font itself, then each fallback in the order it was needed.
    pub(crate) faces: Vec<Face>,
    fallback: Box<dyn Fallback>,
    /// The advance of each ASCII character once known: nearly all text is made of these.
    ascii: [Option<i32>; 128],
    glyphs: BTreeMap<char, Glyph>,
    /// How far the pen moves from an ASCII character to the next, a row for each first one, once there was
    /// any pair. And the kerning of other pairs.
    ascii_steps: Vec<i16>,
    pairs: BTreeMap<(char, char), i32>,
    /// The font with emoji in colour, once it was asked for: with the first emoji.
    emoji: Option<Emoji>,
    asked_for_emoji: bool,
    /// Lines that need more than a glyph beside a glyph.
    pub(crate) kept: Kept,
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Font {
    /// Reads face number `face` (0 unless the file is a collection) at one size.
    ///
    /// # Errors
    /// When the file is too large or no font, or the size is out of range.
    pub fn new(
        data: impl Into<Arc<[u8]>>,
        face: u32,
        size: TextSize,
        fallback: impl Fallback + 'static,
    ) -> Result<Self, FontError> {
        if !(TextSize::pixels(1)..=TextSize::pixels(MAX_PIXELS)).contains(&size) {
            return Err(FontError::Size(size));
        }
        let (face, vertical) = {
            let data = Data::Whole(data.into());
            Face::new(data, face, size)?
        };
        Ok(Self {
            size,
            vertical,
            faces: vec![face],
            fallback: Box::new(fallback),
            ascii: [None; 128],
            glyphs: BTreeMap::new(),
            ascii_steps: Vec::new(),
            pairs: BTreeMap::new(),
            emoji: None,
            asked_for_emoji: false,
            kept: Kept::default(),
        })
    }

    /// From the top of a line to its baseline.
    #[must_use]
    pub const fn ascent(&self) -> i32 {
        self.vertical.ascent
    }

    pub(crate) const fn rules(&self) -> Rules {
        self.vertical.rules
    }

    /// The font's own, whatever other fonts a line needs: rows of a list are all one height.
    #[must_use]
    pub const fn line_height(&self) -> i32 {
        self.vertical.ascent.saturating_add(self.vertical.descent)
    }

    /// The width of a line. It draws nothing, and is cheap enough for every name in a large folder.
    pub fn width(&mut self, text: &str) -> i32 {
        let mut width = 0_i32;
        if text.is_ascii() {
            let mut bytes = text.bytes();
            let Some(mut c) = bytes.next() else {
                return 0;
            };
            for next in bytes {
                width = width.saturating_add(self.ascii_step(c, next));
                c = next;
            }
            return width.saturating_add(self.step(c.into(), None));
        }
        if !is_plain(text) {
            return self.set(text, Way::Found).width();
        }
        self.steps(text, |_, advance| width = width.saturating_add(advance));
        width
    }

    /// `step` for two ASCII characters, which is a look in a table once they were seen.
    fn ascii_step(&mut self, c: u8, next: u8) -> i32 {
        let at = usize::from(c).saturating_mul(ASCII).saturating_add(next.into());
        if let Some(&known) = self.ascii_steps.get(at).filter(|&&known| known != UNKNOWN) {
            return known.into();
        }
        let (first, second) = (char::from(c), char::from(next));
        let kern = self.find_kern(first, second);
        let step = self.advance(first).saturating_add(kern).max(0);
        if self.ascii_steps.is_empty() {
            self.ascii_steps = vec![UNKNOWN; ASCII.saturating_mul(ASCII)];
        }
        if let (Some(known), Ok(step)) = (self.ascii_steps.get_mut(at), i16::try_from(step)) {
            *known = step;
        }
        step
    }

    /// How far from the left end of a line the caret before a byte of it is. The width of the text before it is not the same thing:
    /// a letter may stand nearer to the one after it, and Hebrew starts on the right.
    pub fn width_to(&mut self, text: &str, at: usize) -> i32 {
        if !is_plain(text) {
            let before = text.char_indices().take_while(|&(place, _)| place < at).count();
            return self.set(text, Way::Found).caret(before);
        }
        let (mut width, mut place) = (0_i32, 0_usize);
        self.steps(text, |c, advance| {
            if place < at {
                width = width.saturating_add(advance);
            }
            place = place.saturating_add(c.len_utf8());
        });
        width
    }

    /// The places of these bytes on a line, from left to right, each with its width: one for most text, and several where
    /// a line goes both ways.
    pub fn spans(&mut self, text: &str, bytes: Range<usize>) -> Vec<(i32, i32)> {
        if !is_plain(text) {
            let up_to =
                |at: usize| text.char_indices().take_while(|&(place, _)| place < at).count();
            return self.set(text, Way::Found).spans(up_to(bytes.start)..up_to(bytes.end));
        }
        let from = self.width_to(text, bytes.start);
        let width = self.width_to(text, bytes.end).saturating_sub(from);
        if width > 0 { vec![(from, width)] } else { Vec::new() }
    }

    /// How far each character moves the pen, in the order of the text. `way` is that of all of it. What letters have together is
    /// shared out among them, and marks on a letter have nothing.
    pub(crate) fn advances(&mut self, text: &str, way: Way, mut each: impl FnMut(char, i32)) {
        if way != Way::Backward && is_plain(text) {
            self.steps(text, each);
            return;
        }
        let set = self.set(text, way);
        for (c, width) in text.chars().zip(set.widths()) {
            each(c, width);
        }
    }

    /// The same for plain text.
    fn steps(&mut self, text: &str, mut each: impl FnMut(char, i32)) {
        if !text.is_ascii() {
            self.learn_all(text);
        }
        let mut chars = text.chars();
        let mut c = chars.next();
        // One place that calls `each`, and so it is compiled in here.
        while let Some(this) = c {
            c = chars.next();
            each(this, self.step(this, c));
        }
    }

    /// How far the pen moves from a character to the next. Whatever measures or draws goes by this alone.
    pub(crate) fn step(&mut self, c: char, next: Option<char>) -> i32 {
        let Some(next) = next else {
            return self.advance(c);
        };
        if let (Ok(c), Ok(next)) = (u8::try_from(c), u8::try_from(next))
            && c.is_ascii()
            && next.is_ascii()
        {
            return self.ascii_step(c, next);
        }
        self.advance(c).saturating_add(self.kern(c, next)).max(0)
    }

    /// How much more room there is between two characters.
    pub(crate) fn kern(&mut self, first: char, second: char) -> i32 {
        if first.is_ascii() && second.is_ascii() {
            return self.step(first, Some(second)).saturating_sub(self.advance(first));
        }
        if let Some(known) = self.pairs.get(&(first, second)) {
            return *known;
        }
        if self.pairs.len() >= MAX_CACHED {
            self.pairs.clear();
        }
        let kern = self.find_kern(first, second);
        self.pairs.insert((first, second), kern);
        kern
    }

    /// Only between glyphs of the font itself: two fonts know nothing of each other.
    fn find_kern(&mut self, first: char, second: char) -> i32 {
        // Nor is there anything between two signs for letters that no font has.
        let mut is_own =
            |c| self.glyph(c).is_some_and(|glyph| glyph.face == 0 && glyph.id != MISSING);
        if !(is_own(first) && is_own(second)) {
            return 0;
        }
        self.faces.first().map_or(0, |face| face.kern(first, second))
    }

    /// The picture for a letter that is an emoji, or that no other font has.
    pub(crate) fn emoji(&mut self, letter: &str) -> Option<&Shown> {
        let first = letter.chars().next()?;
        // A digit is one only on a key.
        let is_key = || !first.is_ascii() || letter.contains('\u{20e3}');
        let is_asked = letter.contains(AS_EMOJI) && is_key();
        if letter.contains(AS_TEXT) || !is_asked && !is_presented(first) && !self.is_missing(first)
        {
            return None;
        }
        if !std::mem::replace(&mut self.asked_for_emoji, true) {
            let found = self.fallback.emoji();
            let size = self.size;
            self.emoji =
                found.and_then(|(source, index)| Emoji::new(source, index, size, MAX_FONT_BYTES));
        }
        self.emoji.as_mut()?.get(letter)
    }

    fn is_missing(&mut self, c: char) -> bool {
        self.glyph(c).is_some_and(|glyph| glyph.id == MISSING)
    }

    pub(crate) fn advance(&mut self, c: char) -> i32 {
        let slot = usize::try_from(u32::from(c)).unwrap_or(usize::MAX);
        if let Some(Some(advance)) = self.ascii.get(slot) {
            return *advance;
        }
        let advance = self.glyph(c).map_or(0, |glyph| glyph.advance);
        if let Some(known) = self.ascii.get_mut(slot) {
            *known = Some(advance);
        }
        advance
    }

    /// Draws one line with its top left corner at `x`, `y`.
    pub fn draw(&mut self, canvas: &mut Canvas, x: i32, y: i32, text: &str, color: Color) {
        self.draw_spaced(canvas, Point::new(x, y), (text, Way::Found), color, &[]);
    }

    /// The same with the pen moved as `advances` says for each character, where it does: a part of a
    /// layout stands as it was measured, whatever comes after it here.
    pub(crate) fn draw_spaced(
        &mut self,
        canvas: &mut Canvas,
        at: Point,
        (text, way): (&str, Way),
        color: Color,
        advances: &[u16],
    ) {
        let mut pen = Point::new(at.x, at.y.saturating_add(self.vertical.ascent));
        if way == Way::Backward || !is_plain(text) {
            self.draw_set(canvas, pen, (text, way), color, advances);
            return;
        }
        let mut advances = advances.iter().copied();
        let mut chars = text.chars().peekable();
        while let Some(c) = chars.next().filter(|_| pen.x < canvas.clip().right()) {
            let step = advances.next().map(i32::from);
            let step = step.unwrap_or_else(|| self.step(c, chars.peek().copied()));
            let next = pen.x.saturating_add(step);
            // An em is room enough for what a glyph shows outside its own advance.
            if next.saturating_add(self.em()) > canvas.clip().x()
                && let Some(drawn) = self.drawn(c)
            {
                let (left, top) =
                    (pen.x.saturating_add(drawn.left), pen.y.saturating_add(drawn.top));
                canvas.mask(left, top, &drawn.mask, color);
            }
            pen.x = next;
        }
    }

    /// The size of the text in whole pixels.
    pub(crate) fn em(&self) -> i32 {
        self.size.0.div_ceil(64).into()
    }

    fn drawn(&mut self, c: char) -> Option<&Drawn> {
        let glyph = self.glyph(c)?;
        if glyph.drawn.is_none() {
            let (face, id) = (glyph.face, glyph.id);
            let drawn = self.faces.get_mut(face)?.outline(id, 0.0).draw();
            self.glyphs.get_mut(&c)?.drawn = Some(drawn);
        }
        self.glyphs.get(&c)?.drawn.as_ref()
    }

    /// The glyph of `c`; none for a character that says something about others, and has no shape and
    /// takes no room.
    pub(crate) fn glyph(&mut self, c: char) -> Option<&Glyph> {
        if c.is_control() || is_silent(c) {
            return None;
        }
        if !self.glyphs.contains_key(&c) {
            self.learn(std::iter::once(c));
        }
        self.glyphs.get(&c)
    }

    /// A font for characters that this one lacks.
    fn open(source: Box<dyn Source>, index: u32, size: TextSize) -> Option<Face> {
        let font = Sparse::new(source, index, MAX_FONT_BYTES).ok()?;
        Face::new(Data::Parts(font), index, size).ok().map(|(face, _)| face)
    }

    /// Finds what is not known of a text yet, all at once.
    pub(crate) fn learn_all(&mut self, text: &str) {
        let is_shown = |c: &char| !c.is_control() && !is_silent(*c);
        if text.chars().filter(is_shown).any(|c| !self.glyphs.contains_key(&c)) {
            // More than are kept would only push each other out.
            self.learn(text.chars().filter(is_shown).take(MAX_CACHED / 2));
        }
    }

    /// Finds the glyphs of characters that are not known yet, each in this font, in a fallback that is open, or in a new one. If
    /// none has it, it gets this font's sign for a character it lacks. Many at once cost little more than one.
    fn learn(&mut self, wanted: impl Iterator<Item = char>) {
        let mut wanted: BTreeSet<char> = wanted.filter(|c| !self.glyphs.contains_key(c)).collect();
        if self.glyphs.len().saturating_add(wanted.len()) > MAX_CACHED {
            self.glyphs.clear();
        }
        for face in 0..self.faces.len() {
            self.take(face, &mut wanted);
        }
        // Each of those left is asked for once, and what a font for one of them has is no question any more.
        for c in wanted.clone() {
            if wanted.contains(&c)
                && self.faces.len() < MAX_FACES
                && let Some((source, index)) = self.fallback.find(c)
                && let Some(face) = Self::open(source, index, self.size)
                // Whoever found it may be wrong.
                && !face.find(std::iter::once(c)).is_empty()
            {
                self.faces.push(face);
                self.take(self.faces.len().saturating_sub(1), &mut wanted);
            }
        }
        if wanted.is_empty() {
            return;
        }
        let missing =
            self.faces.first().and_then(|face| Some(face.advance(&face.opened()?, MISSING)));
        let advance = missing.unwrap_or(0);
        let missing = |c| (c, Glyph { advance, face: 0, id: MISSING, drawn: None });
        self.glyphs.extend(wanted.into_iter().map(missing));
    }

    /// Takes the glyphs of those characters that a face has.
    fn take(&mut self, face: usize, wanted: &mut BTreeSet<char>) {
        if wanted.is_empty() {
            return;
        }
        let found = self.faces.get(face).map(|font| font.find(wanted.iter().copied()));
        for (c, id, advance) in found.unwrap_or_default() {
            wanted.remove(&c);
            self.glyphs.insert(c, Glyph { advance, face, id, drawn: None });
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// Counts what is read of a font.
    struct Counted(Vec<u8>, Arc<AtomicUsize>);

    impl Source for Counted {
        fn length(&self) -> u64 {
            self.0.length()
        }

        fn read(&self, at: u64, into: &mut [u8]) -> std::io::Result<()> {
            self.1.fetch_add(into.len(), Ordering::Relaxed);
            self.0.read(at, into)
        }
    }

    /// How many glyphs a face has, as its table `maxp` says.
    fn glyphs(data: &[u8], index: u32) -> u16 {
        let font = Sparse::new(Box::new(data.to_vec()), index, MAX_FONT_BYTES).unwrap();
        let table = font.table(*b"maxp").unwrap().start;
        u16::from_be_bytes(*data[table..][4..].first_chunk().unwrap())
    }

    /// Draws every glyph of a face from the whole file and from parts of it. Returns how many
    /// glyphs there are, and how many bytes were read before the first.
    fn parts_equal_the_whole(data: &[u8], index: u32) -> (u32, usize) {
        let count = Arc::new(AtomicUsize::new(0));
        let source = Counted(data.to_vec(), Arc::clone(&count));
        let parts = Sparse::new(Box::new(source), index, MAX_FONT_BYTES).unwrap();
        let (mut parts, of_parts) =
            Face::new(Data::Parts(parts), index, TextSize::pixels(16)).unwrap();
        let before = count.load(Ordering::Relaxed);
        let (mut whole, of_whole) =
            Face::new(Data::Whole(data.into()), index, TextSize::pixels(16)).unwrap();
        assert_eq!(of_parts, of_whole);
        let glyphs = glyphs(data, index);
        for id in 0..glyphs {
            let advance = |face: &Face| face.advance(&face.opened().unwrap(), id);
            assert_eq!(advance(&parts), advance(&whole), "the advance of {id}");
            let (part, all) = (parts.outline(id, 0.0).draw(), whole.outline(id, 0.0).draw());
            assert_eq!((part.left, part.top), (all.left, all.top), "the place of {id}");
            assert!(part.mask == all.mask, "the shape of {id}");
        }
        (glyphs.into(), before)
    }

    /// Opening a font for Chinese takes a fifth of a millisecond, which a page of new letters must not take for each.
    #[test]
    fn many_new_letters_are_found_at_once() {
        /// Offers its font once: it has none for what that lacks.
        struct Chinese(Option<Vec<u8>>);
        impl Fallback for Chinese {
            fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
                Some((Box::new(self.0.take()?), 0))
            }
        }
        let chinese = include_bytes!("../../../fixtures/fonts/cjk-subset.otf").to_vec();
        let latin = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
        let mut font =
            Font::new(latin.to_vec(), 0, TextSize::pixels(13), Chinese(Some(chinese))).unwrap();
        font.width("\u{4e2d}");
        let opened = |font: &Font| font.faces.iter().map(|face| face.opened.get()).sum::<usize>();
        let before = opened(&font);
        let text: String = ('\u{4e00}'..'\u{4e80}').collect();
        font.width(&text);
        // Once in each font, and once for the sign that stands for what neither has.
        assert!(opened(&font) - before <= 3, "{}", opened(&font) - before);
        font.glyphs.clear();
        font.learn_all("\u{4e2d}\u{6587}\n\u{200d}ab");
        assert_eq!(font.glyphs.len(), 4, "and nothing for what has no shape");
    }

    #[test]
    fn a_font_read_in_parts_draws_every_glyph_as_the_whole_does() {
        // TrueType, with accented letters made of two glyphs.
        let liberation = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
        let (glyphs, read) = parts_equal_the_whole(liberation, 0);
        assert_eq!(glyphs, 2620);
        assert!(read < liberation.len() / 3, "{read}");
        // PostScript outlines with several private parts, as fonts for Chinese have.
        let cjk = include_bytes!("../../../fixtures/fonts/cjk-subset.otf");
        assert!(parts_equal_the_whole(cjk, 0).0 > 100);
    }

    #[test]
    #[ignore = "for a person: every font of this system, named in FONTS, a path to a line"]
    fn every_font_of_this_system_too() {
        let list = std::fs::read_to_string(std::env::var("FONTS").unwrap()).unwrap();
        for path in list.lines() {
            let data = std::fs::read(path).unwrap();
            let faces = if data.starts_with(b"ttcf") { 2 } else { 1 };
            for index in 0..faces {
                if Parsed::parse(&data, index).is_ok() {
                    let (glyphs, read) = parts_equal_the_whole(&data, index);
                    #[expect(clippy::print_stderr, reason = "a person reads it")]
                    {
                        eprintln!(
                            "{path} {index}: {glyphs} glyphs, {read} of {} bytes",
                            data.len()
                        );
                    }
                }
            }
        }
    }
}
