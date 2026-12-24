use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color, Point};
use skrifa::instance::{LocationRef, Size};
use skrifa::metrics::Decoration;
use skrifa::outline::{DrawSettings, Engine, HintingInstance, HintingOptions};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use unicode_segmentation::UnicodeSegmentation;

use crate::emoji::{AS_EMOJI, AS_TEXT, Emoji, Shown, is_presented};
use crate::kern::Kerning;
use crate::raster::{Drawn, Outline, signed};
use crate::sparse::{Source, Sparse};

/// The largest font file read. The largest on an ordinary desktop, CJK collections, are near
/// 20 MiB.
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

/// The tallest text, in pixels per em, so that a glyph's mask stays within the rasteriser's bound.
const MAX_PIXELS: u16 = 256;

/// Glyphs kept. Beyond it the cache starts over, so text of ever new characters cannot grow
/// it without end.
const MAX_CACHED: usize = 4096;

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

/// Fallback fonts one `Font` opens. Far more than text mixes, and a bound on the memory they take.
const MAX_FACES: usize = 16;

struct Glyph {
    advance: i32,
    /// Index into `Font::faces`, and the glyph there.
    face: usize,
    id: GlyphId,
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

/// Calls the font parser, which is not ours and reads what strangers made. If it panics, that costs
/// this one piece of work and not the program (ER-5). Nothing it was changing may be used afterwards.
pub(crate) fn contained<T>(work: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(work)).ok()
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

/// One font file at one size.
struct Face {
    /// The parser gave up in the middle of reading more of it: it has no characters any more.
    is_broken: bool,
    data: Data,
    index: u32,
    size: Size,
    hinting: Option<HintingInstance>,
    kerning: Kerning,
    /// Units of the font in an em.
    units: f32,
}

impl Face {
    fn new(data: Data, index: u32, text: TextSize) -> Result<(Self, Vertical), FontError> {
        if data.bytes().len() > MAX_FONT_BYTES {
            return Err(FontError::TooLarge);
        }
        let size = Size::new(text.real());
        let font =
            FontRef::from_index(data.bytes(), index).map_err(|_broken| FontError::Unreadable)?;
        let metrics = font.metrics(size, LocationRef::default());
        // The automatic hinter studies the shapes of many glyphs, which a font read in parts does not
        // have: only hints of its own are used there.
        let engine = match &data {
            Data::Whole(_) => Engine::default(),
            Data::Parts(_) => Engine::Interpreter,
        };
        let options = HintingOptions { engine, ..HintingOptions::default() };
        // A font whose hints cannot run is drawn without them.
        let hinting =
            HintingInstance::new(&font.outline_glyphs(), size, LocationRef::default(), options)
                .ok();
        // A line is never taller than four times its text, whatever the font says.
        let limit = text.real() * 2.0;
        let ascent = signed(metrics.ascent.clamp(0.0, limit).ceil());
        let descent = signed((-metrics.descent).clamp(0.0, limit).ceil());
        let rule = |rule: Option<Decoration>, offset: f32| {
            // Of the font's, whose offsets go up. Without any, a fourteenth of the size.
            let usual = Decoration { offset, thickness: text.real() / 14.0 };
            let Decoration { offset, thickness } = rule.unwrap_or(usual);
            let thickness = signed(thickness.clamp(1.0, limit).round());
            (signed((-offset).clamp(-limit, limit).round()), thickness)
        };
        let rules = Rules {
            underline: rule(metrics.underline, text.real() / -9.0),
            strike: rule(metrics.strikeout, text.real() / 3.5),
        };
        let vertical = Vertical { ascent, descent, rules };
        Ok((
            Self {
                is_broken: false,
                data,
                index,
                size,
                hinting,
                kerning: Kerning::default(),
                units: f32::from(metrics.units_per_em.max(1)),
            },
            vertical,
        ))
    }

    fn id(&self, c: char) -> Option<GlyphId> {
        if self.is_broken {
            return None;
        }
        let find = || {
            let font = FontRef::from_index(self.data.bytes(), self.index).ok()?;
            font.charmap().map(c).filter(|&id| id != GlyphId::NOTDEF)
        };
        contained(find).flatten()
    }

    /// How much more room there is between two glyphs than their advances give, in whole pixels as those
    /// are. A fallback font read in parts has none: what it is for is mostly Chinese.
    fn kern(&mut self, first: char, pair: (GlyphId, GlyphId)) -> i32 {
        let Data::Whole(bytes) = &self.data else {
            return 0;
        };
        let (kerning, index) = (&mut self.kerning, self.index);
        let find = || Some(kerning.between(&FontRef::from_index(bytes, index).ok()?, first, pair));
        let units = contained(find).flatten().unwrap_or(0);
        let units = f32::from(i16::try_from(units).unwrap_or(0));
        signed((units * self.size.ppem().unwrap_or(0.0) / self.units).round())
    }

    /// The glyph's advance and outline: a blank of no width if the font is damaged there.
    fn outline(&mut self, id: GlyphId) -> (i32, Outline) {
        if self.is_broken {
            return (0, Outline::default());
        }
        contained(|| self.read_outline(id)).unwrap_or_else(|| {
            // The whole file was only read. Of parts, one may be half copied.
            self.is_broken = matches!(self.data, Data::Parts(_));
            (0, Outline::default())
        })
    }

    fn read_outline(&mut self, id: GlyphId) -> (i32, Outline) {
        let mut outline = Outline::default();
        if let Data::Parts(font) = &mut self.data
            && font.load_glyph(self.index, id).is_err()
        {
            // The file went away: a blank of no width.
            return (0, outline);
        }
        let Ok(font) = FontRef::from_index(self.data.bytes(), self.index) else {
            return (0, outline);
        };
        let metrics = font.glyph_metrics(self.size, LocationRef::default());
        let mut advance = metrics.advance_width(id).unwrap_or(0.0);
        if let Some(glyph) = font.outline_glyphs().get(id) {
            let unhinted = || DrawSettings::unhinted(self.size, LocationRef::default());
            let settings =
                self.hinting.as_ref().map_or_else(unhinted, |h| DrawSettings::hinted(h, false));
            let result = glyph.draw(settings, &mut outline).or_else(|_bad_hints| {
                outline = Outline::default();
                glyph.draw(unhinted(), &mut outline)
            });
            match result {
                Ok(adjusted) => advance = adjusted.advance_width.unwrap_or(advance),
                Err(_damaged) => outline = Outline::default(),
            }
        }
        // Whole pixels, so that the same word is drawn the same wherever it stands.
        let limit = self.size.ppem().unwrap_or(0.0) * 8.0;
        (signed(advance.clamp(0.0, limit).round()), outline)
    }
}

/// Whether every character is a letter of its own, or at least no emoji: true for nearly all text, and
/// quickly found.
fn is_plain(text: &str) -> bool {
    let is_plain = |c: char| match c {
        '\u{a9}' | '\u{ae}' => false,
        // Beside letters, what printed text has: quotes, dashes, an ellipsis. Then Japanese, Chinese and
        // Korean.
        '\0'..'\u{200d}'
        | '\u{2010}'..='\u{2027}'
        | '\u{3040}'..='\u{30ff}'
        | '\u{3400}'..='\u{9fff}'
        | '\u{ac00}'..='\u{d7a3}' => true,
        _ => false,
    };
    text.is_ascii() || text.chars().all(is_plain)
}

/// The first character of the next letter, if that is a character of its own and no emoji.
fn first_of(letter: Option<&&str>) -> Option<char> {
    letter.filter(|letter| is_plain(letter))?.chars().next()
}

/// Characters that only say how others are to be shown: what joins them, turns their direction or
/// chooses their form (the usual ones of Unicode's `Default_Ignorable_Code_Point`).
const fn is_silent(c: char) -> bool {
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
    faces: Vec<Face>,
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
            contained(|| Face::new(data, face, size)).ok_or(FontError::Unreadable)??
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
        self.advances(text, |_, advance| width = width.saturating_add(advance));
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

    /// How far from the start of a line a byte of it is. The width of the text before it is not the same
    /// thing: a letter may stand nearer to the one after it.
    pub fn width_to(&mut self, text: &str, at: usize) -> i32 {
        let (mut width, mut place) = (0_i32, 0_usize);
        self.advances(text, |c, advance| {
            if place < at {
                width = width.saturating_add(advance);
            }
            place = place.saturating_add(c.len_utf8());
        });
        width
    }

    /// How far each character moves the pen. Of an emoji of several, the first has all of it.
    pub(crate) fn advances(&mut self, text: &str, mut each: impl FnMut(char, i32)) {
        if is_plain(text) {
            self.steps(text, None, each);
            return;
        }
        let mut letters = text.graphemes(true).peekable();
        while let Some(letter) = letters.next() {
            if let Some(mut advance) = self.emoji(letter).map(|shown| shown.advance) {
                for c in letter.chars() {
                    each(c, std::mem::take(&mut advance));
                }
            } else {
                self.steps(letter, first_of(letters.peek()), &mut each);
            }
        }
    }

    /// The same for characters that are no emoji, with `then` after them.
    fn steps(&mut self, text: &str, then: Option<char>, mut each: impl FnMut(char, i32)) {
        let mut chars = text.chars();
        let Some(mut c) = chars.next() else {
            return;
        };
        for next in chars.chain(then) {
            each(c, self.step(c, Some(next)));
            c = next;
        }
        if then.is_none() {
            each(c, self.step(c, None));
        }
    }

    /// How far the pen moves from a character to the next. Whatever measures or draws goes by this alone.
    fn step(&mut self, c: char, next: Option<char>) -> i32 {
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
        let mut own = |c| self.glyph(c).filter(|glyph| glyph.face == 0).map(|glyph| glyph.id);
        let Some(pair) = own(first).zip(own(second)) else {
            return 0;
        };
        self.faces.first_mut().map_or(0, |face| face.kern(first, pair))
    }

    /// The picture for a letter that is an emoji, or that no other font has.
    fn emoji(&mut self, letter: &str) -> Option<&Shown> {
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
            self.emoji = found.and_then(|(source, index)| {
                contained(|| Emoji::new(source, index, size, MAX_FONT_BYTES)).flatten()
            });
        }
        self.emoji.as_mut()?.get(letter)
    }

    fn is_missing(&mut self, c: char) -> bool {
        self.glyph(c).is_some_and(|glyph| glyph.id == GlyphId::NOTDEF)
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
        self.draw_spaced(canvas, Point::new(x, y), text, color, &[]);
    }

    /// The same with the pen moved as `advances` says for each character, where it does: a part of a
    /// layout stands as it was measured, whatever comes after it here.
    pub(crate) fn draw_spaced(
        &mut self,
        canvas: &mut Canvas,
        at: Point,
        text: &str,
        color: Color,
        advances: &[u16],
    ) {
        let baseline = at.y.saturating_add(self.vertical.ascent);
        let mut pen = Point::new(at.x, baseline);
        let mut advances = advances.iter().copied();
        if is_plain(text) {
            self.draw_letters(canvas, &mut pen, (text, None), color, &mut advances);
            return;
        }
        let mut letters = text.graphemes(true).peekable();
        while let Some(letter) = letters.next() {
            if pen.x >= canvas.clip().right() {
                break;
            }
            if let Some(shown) = self.emoji(letter) {
                for (left, top, image) in &shown.pictures {
                    let at = (pen.x.saturating_add(*left), baseline.saturating_sub(*top));
                    canvas.image(at.0, at.1, image, u8::MAX);
                }
                pen.x = pen.x.saturating_add(shown.advance);
                for _ in letter.chars() {
                    advances.next();
                }
            } else {
                let then = first_of(letters.peek());
                self.draw_letters(canvas, &mut pen, (letter, then), color, &mut advances);
            }
        }
    }

    /// Draws characters from the pen on, and moves it.
    fn draw_letters(
        &mut self,
        canvas: &mut Canvas,
        pen: &mut Point,
        (text, then): (&str, Option<char>),
        color: Color,
        advances: &mut impl Iterator<Item = u16>,
    ) {
        let mut chars = text.chars().chain(then).peekable();
        for _ in text.chars() {
            let Some(c) = chars.next().filter(|_| pen.x < canvas.clip().right()) else {
                break;
            };
            let step = advances.next().map(i32::from);
            let step = step.unwrap_or_else(|| self.step(c, chars.peek().copied()));
            let next = pen.x.saturating_add(step);
            // An em is room enough for what a glyph shows outside its own advance.
            let reach = next.saturating_add(self.size.0.div_ceil(64).into());
            if reach > canvas.clip().x()
                && let Some(drawn) = self.drawn(c)
            {
                let (left, top) =
                    (pen.x.saturating_add(drawn.left), pen.y.saturating_add(drawn.top));
                canvas.mask(left, top, &drawn.mask, color);
            }
            pen.x = next;
        }
    }

    fn drawn(&mut self, c: char) -> Option<&Drawn> {
        let glyph = self.glyph(c)?;
        if glyph.drawn.is_none() {
            let (face, id) = (glyph.face, glyph.id);
            let drawn = self.faces.get_mut(face)?.outline(id).1.draw();
            self.glyphs.get_mut(&c)?.drawn = Some(drawn);
        }
        self.glyphs.get(&c)?.drawn.as_ref()
    }

    /// The glyph of `c`; none for a character that says something about others, and has no shape and
    /// takes no room.
    fn glyph(&mut self, c: char) -> Option<&Glyph> {
        if c.is_control() || is_silent(c) {
            return None;
        }
        if !self.glyphs.contains_key(&c) {
            if self.glyphs.len() >= MAX_CACHED {
                self.glyphs.clear();
            }
            let (face, id) = self.find(c);
            let advance = self.faces.get_mut(face).map_or(0, |f| f.outline(id).0);
            self.glyphs.insert(c, Glyph { advance, face, id, drawn: None });
        }
        self.glyphs.get(&c)
    }

    /// A font for characters that this one lacks.
    fn open(source: Box<dyn Source>, index: u32, size: TextSize) -> Option<Face> {
        let font = Sparse::new(source, index, MAX_FONT_BYTES).ok()?;
        Face::new(Data::Parts(font), index, size).ok().map(|(face, _)| face)
    }

    /// The face that has `c` and its glyph there: this font, a fallback already open, or a new one.
    /// If none has it, this font's sign for a character it lacks.
    fn find(&mut self, c: char) -> (usize, GlyphId) {
        let open = self.faces.iter().enumerate().find_map(|(at, face)| Some((at, face.id(c)?)));
        if let Some(found) = open {
            return found;
        }
        if self.faces.len() < MAX_FACES
            && let Some((source, index)) = self.fallback.find(c)
            && let Some(face) = contained(|| Self::open(source, index, self.size)).flatten()
            && let Some(id) = face.id(c)
        {
            self.faces.push(face);
            return (self.faces.len().saturating_sub(1), id);
        }
        (0, GlyphId::NOTDEF)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use skrifa::raw::TableProvider;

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
        // The one setting that differs on purpose.
        let font = FontRef::from_index(data, index).unwrap();
        let options = HintingOptions { engine: Engine::Interpreter, ..HintingOptions::default() };
        let (outlines, location) = (font.outline_glyphs(), LocationRef::default());
        whole.hinting = HintingInstance::new(&outlines, whole.size, location, options).ok();
        let glyphs = font.maxp().unwrap().num_glyphs();
        for id in (0..glyphs).map(GlyphId::from) {
            let (part, all) = (parts.outline(id), whole.outline(id));
            assert_eq!(part.0, all.0, "the advance of {id}");
            let (part, all) = (part.1.draw(), all.1.draw());
            assert_eq!((part.left, part.top), (all.left, all.top), "the place of {id}");
            assert!(part.mask == all.mask, "the shape of {id}");
        }
        (glyphs.into(), before)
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
                if FontRef::from_index(&data, index).is_ok_and(|font| font.head().is_ok()) {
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
