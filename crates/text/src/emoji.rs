//! Emoji in colour: pictures that a font holds as PNG files (`CBDT`), as Noto Color Emoji does. Several
//! characters may be one picture: a flag, a profession, a colour of skin. The font has a list of those
//! (`GSUB`), and of all that such a list can say only that is followed. For the 5,034 sequences of
//! Unicode's `emoji-test.txt` it finds what `HarfBuzz` finds (2026-12-23).

use std::collections::BTreeMap;

use paranoid_font::{Char, Face, Fuel, Picture, Shaping};
use paranoid_ui_base::{Image, Size as Room};
use paranoid_ui_image::from_png;

use crate::font::TextSize;
use crate::raster::{signed, single};
use crate::sparse::{Source, Sparse};

/// The longest thing looked up as one picture, in bytes. The longest that Unicode lists has 35.
const MAX_LETTER: usize = 128;

/// Bytes of pictures kept at one size. Beyond it the cache starts over.
const MAX_KEPT: usize = 4 << 20;

/// Asks for the character before it as an emoji, or as text.
pub(crate) const AS_EMOJI: char = '\u{fe0f}';
pub(crate) const AS_TEXT: char = '\u{fe0e}';

/// Joins the characters around it.
const JOINER: char = '\u{200d}';

/// Characters that are emoji unless they are asked for as text: `Emoji_Presentation` of Unicode 15.1.
/// The last block is given whole, for new ones are added there each year.
const PRESENTED: [(char, char); 75] = [
    ('\u{231a}', '\u{231b}'),
    ('\u{23e9}', '\u{23ec}'),
    ('\u{23f0}', '\u{23f0}'),
    ('\u{23f3}', '\u{23f3}'),
    ('\u{25fd}', '\u{25fe}'),
    ('\u{2614}', '\u{2615}'),
    ('\u{2648}', '\u{2653}'),
    ('\u{267f}', '\u{267f}'),
    ('\u{2693}', '\u{2693}'),
    ('\u{26a1}', '\u{26a1}'),
    ('\u{26aa}', '\u{26ab}'),
    ('\u{26bd}', '\u{26be}'),
    ('\u{26c4}', '\u{26c5}'),
    ('\u{26ce}', '\u{26ce}'),
    ('\u{26d4}', '\u{26d4}'),
    ('\u{26ea}', '\u{26ea}'),
    ('\u{26f2}', '\u{26f3}'),
    ('\u{26f5}', '\u{26f5}'),
    ('\u{26fa}', '\u{26fa}'),
    ('\u{26fd}', '\u{26fd}'),
    ('\u{2705}', '\u{2705}'),
    ('\u{270a}', '\u{270b}'),
    ('\u{2728}', '\u{2728}'),
    ('\u{274c}', '\u{274c}'),
    ('\u{274e}', '\u{274e}'),
    ('\u{2753}', '\u{2755}'),
    ('\u{2757}', '\u{2757}'),
    ('\u{2795}', '\u{2797}'),
    ('\u{27b0}', '\u{27b0}'),
    ('\u{27bf}', '\u{27bf}'),
    ('\u{2b1b}', '\u{2b1c}'),
    ('\u{2b50}', '\u{2b50}'),
    ('\u{2b55}', '\u{2b55}'),
    ('\u{1f004}', '\u{1f004}'),
    ('\u{1f0cf}', '\u{1f0cf}'),
    ('\u{1f18e}', '\u{1f18e}'),
    ('\u{1f191}', '\u{1f19a}'),
    ('\u{1f1e6}', '\u{1f1ff}'),
    ('\u{1f201}', '\u{1f201}'),
    ('\u{1f21a}', '\u{1f21a}'),
    ('\u{1f22f}', '\u{1f22f}'),
    ('\u{1f232}', '\u{1f236}'),
    ('\u{1f238}', '\u{1f23a}'),
    ('\u{1f250}', '\u{1f251}'),
    ('\u{1f300}', '\u{1f320}'),
    ('\u{1f32d}', '\u{1f335}'),
    ('\u{1f337}', '\u{1f37c}'),
    ('\u{1f37e}', '\u{1f393}'),
    ('\u{1f3a0}', '\u{1f3ca}'),
    ('\u{1f3cf}', '\u{1f3d3}'),
    ('\u{1f3e0}', '\u{1f3f0}'),
    ('\u{1f3f4}', '\u{1f3f4}'),
    ('\u{1f3f8}', '\u{1f43e}'),
    ('\u{1f440}', '\u{1f440}'),
    ('\u{1f442}', '\u{1f4fc}'),
    ('\u{1f4ff}', '\u{1f53d}'),
    ('\u{1f54b}', '\u{1f54e}'),
    ('\u{1f550}', '\u{1f567}'),
    ('\u{1f57a}', '\u{1f57a}'),
    ('\u{1f595}', '\u{1f596}'),
    ('\u{1f5a4}', '\u{1f5a4}'),
    ('\u{1f5fb}', '\u{1f64f}'),
    ('\u{1f680}', '\u{1f6c5}'),
    ('\u{1f6cc}', '\u{1f6cc}'),
    ('\u{1f6d0}', '\u{1f6d2}'),
    ('\u{1f6d5}', '\u{1f6d7}'),
    ('\u{1f6dc}', '\u{1f6df}'),
    ('\u{1f6eb}', '\u{1f6ec}'),
    ('\u{1f6f4}', '\u{1f6fc}'),
    ('\u{1f7e0}', '\u{1f7eb}'),
    ('\u{1f7f0}', '\u{1f7f0}'),
    ('\u{1f90c}', '\u{1f93a}'),
    ('\u{1f93c}', '\u{1f945}'),
    ('\u{1f947}', '\u{1f9ff}'),
    ('\u{1fa70}', '\u{1faff}'),
];

/// Whether this character by itself is an emoji and no sign of text.
#[must_use]
pub fn is_presented(c: char) -> bool {
    let at = PRESENTED.partition_point(|&(_, last)| last < c);
    PRESENTED.get(at).is_some_and(|&(first, _)| first <= c)
}

/// What stands for a letter: one picture, or several side by side if the font has none for all of it.
#[derive(Debug, Default)]
pub(crate) struct Shown {
    pub(crate) advance: i32,
    /// Each with its left edge from the pen, and its top from the baseline.
    pub(crate) pictures: Vec<(i32, i32, Image)>,
}

/// The pictures of one font at one size.
pub(crate) struct Emoji {
    font: Sparse,
    index: u32,
    size: TextSize,
    /// `None` for what the font has no picture of.
    known: BTreeMap<Box<str>, Option<Shown>>,
    kept: usize,
}

impl Emoji {
    /// `None` for a font that cannot be read, or has no pictures.
    pub(crate) fn new(
        source: Box<dyn Source>,
        index: u32,
        size: TextSize,
        limit: usize,
    ) -> Option<Self> {
        let font = Sparse::of_pictures(source, index, limit).ok()?;
        font.table(*b"CBDT").filter(|pictures| !pictures.is_empty())?;
        Face::parse(font.bytes(), index).ok()?;
        Some(Self { font, index, size, known: BTreeMap::new(), kept: 0 })
    }

    /// What to show for a letter, if the font has it.
    pub(crate) fn get(&mut self, letter: &str) -> Option<&Shown> {
        if letter.len() > MAX_LETTER {
            return None;
        }
        if !self.known.contains_key(letter) {
            let shown = self.make(letter);
            let size = shown.iter().flat_map(|shown| &shown.pictures);
            let size = size.fold(MAX_LETTER, |sum, (.., image)| {
                sum.saturating_add(size_of_val(image.pixels()))
            });
            self.kept = self.kept.saturating_add(size);
            if self.kept > MAX_KEPT {
                self.known.clear();
                self.kept = size;
            }
            self.known.insert(letter.into(), shown);
        }
        self.known.get(letter)?.as_ref()
    }

    fn make(&mut self, letter: &str) -> Option<Shown> {
        let glyphs = glyphs(&Face::parse(self.font.bytes(), self.index).ok()?, letter)?;
        for &glyph in &glyphs {
            self.font.load_picture(glyph).ok()?;
        }
        let font = Face::parse(self.font.bytes(), self.index).ok()?;
        let units = f32::from(font.units_per_em());
        let mut shown = Shown::default();
        for glyph in glyphs {
            let (left, top, image) = picture(&font, glyph, self.size)?;
            // As for letters: whole pixels, and never absurdly wide.
            let limit = self.size.real() * 8.0;
            let advance = f32::from(font.advance(glyph)) * self.size.real() / units;
            shown.pictures.push((shown.advance.saturating_add(left), top, image));
            shown.advance = shown.advance.saturating_add(signed(advance.clamp(0.0, limit).round()));
        }
        Some(shown).filter(|shown| !shown.pictures.is_empty())
    }
}

/// The work that one letter may cost.
const FUEL: u64 = 100_000;

/// The glyphs of a letter: those that the font joins are one. `None` if it lacks any.
fn glyphs(font: &Face<'_>, letter: &str) -> Option<Vec<u16>> {
    let how = Shaping {
        script: *b"DFLT",
        backward: false,
        ligatures: true,
        kerning: false,
        small_capitals: false,
        vertical: false,
    };
    let letters = letter.chars().filter(|&c| c != AS_EMOJI).enumerate();
    let text: Vec<Char> = letters.map(|(cluster, c)| Char { c, cluster, apart: false }).collect();
    if !text.iter().all(|letter| font.glyph(letter.c).is_some()) {
        return None;
    }
    let joiner = font.glyph(JOINER);
    let set = font.shape(&text, how, &mut Fuel::new(FUEL)).ok()?;
    Some(set.into_iter().map(|glyph| glyph.id).filter(|&id| Some(id) != joiner).collect())
}

/// A glyph's picture at a size of text, with its place. It is made smaller and never larger: these
/// pictures are some 130 pixels wide.
fn picture(font: &Face<'_>, glyph: u16, size: TextSize) -> Option<(i32, i32, Image)> {
    let found = font.picture(glyph, [0, 0, 0, 0xff], &mut Fuel::new(FUEL)).ok()??;
    let Picture::Image { data, frame: [left, bottom, right, top] } = found else {
        return None;
    };
    let image = from_png(data).ok()?;
    let scale = f64::from(size.real()) / f64::from(font.units_per_em());
    let limit = f64::from(size.real()) * 4.0;
    let scaled = |units: f64| signed(single((units * scale).clamp(-limit, limit).round()));
    let (wide, high) = (scaled(right - left).max(1), scaled(top - bottom).max(1));
    Some((scaled(left), scaled(top), image.fitted(Room::new(wide, high))))
}
