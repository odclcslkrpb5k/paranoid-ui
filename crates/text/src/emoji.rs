//! Emoji in colour: pictures that a font holds as PNG files (`CBDT`), as Noto Color Emoji does. Several
//! characters may be one picture: a flag, a profession, a colour of skin. The font has a list of those
//! (`GSUB`), and of all that such a list can say only that is followed. For the 5,034 sequences of
//! Unicode's `emoji-test.txt` it finds what `HarfBuzz` finds (2026-12-23).

use std::collections::BTreeMap;

use paranoid_ui_base::{Image, Size as Room};
use paranoid_ui_image::from_png;
use skrifa::bitmap::{BitmapData, BitmapGlyph, BitmapStrikes, Origin};
use skrifa::instance::Size;
use skrifa::raw::TableProvider;
use skrifa::raw::tables::gsub::{LigatureSubst, LigatureSubstFormat1, SubstitutionLookup};
use skrifa::{FontRef, GlyphId, MetadataProvider, Tag};

use crate::font::{TextSize, contained};
use crate::raster::signed;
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
        let has_any = contained(|| {
            let font = FontRef::from_index(font.bytes(), index).ok()?;
            Some(!BitmapStrikes::new(&font).is_empty())
        });
        has_any.flatten().filter(|&has_any| has_any)?;
        Some(Self { font, index, size, known: BTreeMap::new(), kept: 0 })
    }

    /// What to show for a letter, if the font has it.
    pub(crate) fn get(&mut self, letter: &str) -> Option<&Shown> {
        if letter.len() > MAX_LETTER {
            return None;
        }
        if !self.known.contains_key(letter) {
            let shown = contained(|| self.make(letter)).flatten();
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
        let mut shown = Shown::default();
        for glyph in glyphs(&FontRef::from_index(self.font.bytes(), self.index).ok()?, letter)? {
            self.font.load_picture(self.index, glyph).ok()?;
            let font = FontRef::from_index(self.font.bytes(), self.index).ok()?;
            let size = Size::new(self.size.real());
            let glyph = BitmapStrikes::new(&font).glyph_for_size(size, glyph)?;
            let (left, top, image) = picture(&glyph, self.size)?;
            let scale = self.size.real() / glyph.ppem_y;
            // As for letters: whole pixels, and never absurdly wide.
            let limit = self.size.real() * 8.0;
            let advance = signed((glyph.advance? * scale).clamp(0.0, limit).round());
            shown.pictures.push((shown.advance.saturating_add(left), top, image));
            shown.advance = shown.advance.saturating_add(advance);
        }
        Some(shown).filter(|shown| !shown.pictures.is_empty())
    }
}

/// The glyphs of a letter: those that the font joins are one. `None` if it lacks any.
fn glyphs(font: &FontRef<'_>, letter: &str) -> Option<Vec<GlyphId>> {
    let map = font.charmap();
    let letters = letter.chars().filter(|&c| c != AS_EMOJI);
    let ids: Vec<GlyphId> = letters.map(|c| map.map(c)).collect::<Option<_>>()?;
    let joiner = map.map(JOINER);
    let tables = ligatures(font).unwrap_or_default();
    let mut whole = Vec::new();
    let mut rest = &ids[..];
    while let Some((&first, after)) = rest.split_first() {
        let found = tables.iter().find_map(|table| ligature(table, first, after));
        let (glyph, count) = found.unwrap_or((first, 0));
        if Some(glyph) != joiner {
            whole.push(glyph);
        }
        rest = after.get(count..).unwrap_or_default();
    }
    Some(whole)
}

/// The first list of joined glyphs that the font wants used always (`ccmp`).
fn ligatures<'a>(font: &FontRef<'a>) -> Option<Vec<LigatureSubstFormat1<'a>>> {
    let gsub = font.gsub().ok()?;
    let (features, lookups) = (gsub.feature_list().ok()?, gsub.lookup_list().ok()?);
    let records = features.feature_records();
    let record = records.iter().find(|record| record.feature_tag() == Tag::new(b"ccmp"))?;
    let feature = record.feature(features.offset_data()).ok()?;
    feature.lookup_list_indices().iter().find_map(|index| {
        let lookup = lookups.lookups().get(index.get().into()).ok()?;
        let SubstitutionLookup::Ligature(lookup) = lookup else {
            return None;
        };
        Some(lookup.subtables().iter().filter_map(first_format).collect())
    })
}

fn first_format<E>(table: Result<LigatureSubst<'_>, E>) -> Option<LigatureSubstFormat1<'_>> {
    if let Ok(LigatureSubst::Format1(table)) = table { Some(table) } else { None }
}

/// The glyph that `first` is joined to with the start of `after`, and how many of those.
fn ligature(
    table: &LigatureSubstFormat1<'_>,
    first: GlyphId,
    after: &[GlyphId],
) -> Option<(GlyphId, usize)> {
    let set = table.coverage().ok()?.get(first)?;
    let set = table.ligature_sets().get(usize::try_from(set).ok()?).ok()?;
    set.ligatures().iter().filter_map(Result::ok).find_map(|ligature| {
        let parts = ligature.component_glyph_ids();
        let has_all = after.len() >= parts.len()
            && parts.iter().zip(after).all(|(part, id)| GlyphId::from(part.get()) == *id);
        has_all.then(|| (ligature.ligature_glyph().into(), parts.len()))
    })
}

/// A glyph's picture at a size of text, with its place. It is made smaller and never larger: these
/// pictures are some 130 pixels wide.
fn picture(glyph: &BitmapGlyph<'_>, size: TextSize) -> Option<(i32, i32, Image)> {
    let BitmapData::Png(bytes) = glyph.data else {
        return None;
    };
    if glyph.placement_origin != Origin::TopLeft {
        return None;
    }
    let image = from_png(bytes).ok()?;
    let scale = size.real() / glyph.ppem_y;
    let limit = size.real() * 4.0;
    let scaled = |pixels: f32| signed((pixels * scale).clamp(-limit, limit).round());
    let long = |pixels: i32| scaled(f32::from(i16::try_from(pixels).unwrap_or(i16::MAX))).max(1);
    let image = image.fitted(Room::new(long(image.size().w()), long(image.size().h())));
    Some((scaled(glyph.inner_bearing_x), scaled(glyph.inner_bearing_y), image))
}
