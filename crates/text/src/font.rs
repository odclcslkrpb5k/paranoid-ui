use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, HintingInstance, HintingOptions};
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::raster::{Drawn, Outline, signed};

/// The largest font file read. The largest on an ordinary desktop, CJK collections, are near
/// 20 MiB.
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

/// The tallest text, in pixels per em, so that a glyph's mask stays within the rasteriser's bound.
const MAX_PIXELS: u16 = 256;

/// Glyphs kept. Beyond it the cache starts over, so text of ever new characters cannot grow
/// it without end.
const MAX_CACHED: usize = 4096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontError {
    TooLarge,
    /// Pixels per em must be 1 to 256.
    Size(u16),
    /// Not a font, or not one with this face.
    Unreadable,
}

impl fmt::Display for FontError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => write!(f, "the font file is over {MAX_FONT_BYTES} bytes"),
            Self::Size(size) => write!(f, "a text size of {size} is not 1 to {MAX_PIXELS} pixels"),
            Self::Unreadable => f.write_str("the font file cannot be read"),
        }
    }
}

impl std::error::Error for FontError {}

/// Finds fonts for the characters a `Font` lacks. This crate opens no files; whoever makes the font
/// knows where others are.
pub trait Fallback {
    /// The bytes and face number of a font that has `c`. Asked at most once for each character the
    /// cache does not hold.
    fn find(&mut self, c: char) -> Option<(Arc<[u8]>, u32)>;
}

/// No other fonts: a missing character shows as the font's own sign for one.
impl Fallback for () {
    fn find(&mut self, _c: char) -> Option<(Arc<[u8]>, u32)> {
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

/// One font file at one size.
struct Face {
    data: Arc<[u8]>,
    index: u32,
    size: Size,
    hinting: Option<HintingInstance>,
}

impl Face {
    fn new(data: Arc<[u8]>, index: u32, pixels: u16) -> Result<(Self, i32, i32), FontError> {
        if data.len() > MAX_FONT_BYTES {
            return Err(FontError::TooLarge);
        }
        let size = Size::new(f32::from(pixels));
        let font = FontRef::from_index(&data, index).map_err(|_broken| FontError::Unreadable)?;
        let metrics = font.metrics(size, LocationRef::default());
        // A font whose hints cannot run is drawn without them.
        let hinting = HintingInstance::new(
            &font.outline_glyphs(),
            size,
            LocationRef::default(),
            HintingOptions::default(),
        )
        .ok();
        // A line is never taller than four times its text, whatever the font says.
        let limit = f32::from(pixels) * 2.0;
        let ascent = signed(metrics.ascent.clamp(0.0, limit).ceil());
        let descent = signed((-metrics.descent).clamp(0.0, limit).ceil());
        Ok((Self { data, index, size, hinting }, ascent, descent))
    }

    fn id(&self, c: char) -> Option<GlyphId> {
        let font = FontRef::from_index(&self.data, self.index).ok()?;
        font.charmap().map(c).filter(|&id| id != GlyphId::NOTDEF)
    }

    /// The glyph's advance and outline.
    fn outline(&self, id: GlyphId) -> (i32, Outline) {
        let mut outline = Outline::default();
        let Ok(font) = FontRef::from_index(&self.data, self.index) else {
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

/// One style of text at one size, with other fonts for the characters its own lacks.
pub struct Font {
    pixels: u16,
    ascent: i32,
    descent: i32,
    /// The font itself, then each fallback in the order it was needed.
    faces: Vec<Face>,
    fallback: Box<dyn Fallback>,
    /// The advance of each ASCII character once known: nearly all text is made of these.
    ascii: [Option<i32>; 128],
    glyphs: BTreeMap<char, Glyph>,
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font").field("pixels", &self.pixels).finish_non_exhaustive()
    }
}

impl Font {
    /// Reads face number `face` (0 unless the file is a collection) at `pixels` per em.
    ///
    /// # Errors
    /// When the file is too large or no font, or the size is out of range.
    pub fn new(
        data: impl Into<Arc<[u8]>>,
        face: u32,
        pixels: u16,
        fallback: impl Fallback + 'static,
    ) -> Result<Self, FontError> {
        if !(1..=MAX_PIXELS).contains(&pixels) {
            return Err(FontError::Size(pixels));
        }
        let (face, ascent, descent) = Face::new(data.into(), face, pixels)?;
        Ok(Self {
            pixels,
            ascent,
            descent,
            faces: vec![face],
            fallback: Box::new(fallback),
            ascii: [None; 128],
            glyphs: BTreeMap::new(),
        })
    }

    /// From the top of a line to its baseline.
    #[must_use]
    pub const fn ascent(&self) -> i32 {
        self.ascent
    }

    /// The font's own, whatever other fonts a line needs: rows of a list are all one height.
    #[must_use]
    pub const fn line_height(&self) -> i32 {
        self.ascent.saturating_add(self.descent)
    }

    /// The width of a line. It draws nothing, and is cheap enough for every name in a large folder.
    pub fn width(&mut self, text: &str) -> i32 {
        text.chars().fold(0, |x, c| x.saturating_add(self.advance(c)))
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
        let baseline = y.saturating_add(self.ascent);
        let mut pen = x;
        for c in text.chars() {
            if pen >= canvas.clip().right() {
                break;
            }
            let next = pen.saturating_add(self.advance(c));
            // An em is room enough for what a glyph shows outside its own advance.
            let reach = next.saturating_add(self.pixels.into());
            if reach > canvas.clip().x()
                && let Some(drawn) = self.drawn(c)
            {
                let (left, top) =
                    (pen.saturating_add(drawn.left), baseline.saturating_add(drawn.top));
                canvas.mask(left, top, &drawn.mask, color);
            }
            pen = next;
        }
    }

    fn drawn(&mut self, c: char) -> Option<&Drawn> {
        let glyph = self.glyph(c)?;
        if glyph.drawn.is_none() {
            let (face, id) = (glyph.face, glyph.id);
            let drawn = self.faces.get(face)?.outline(id).1.draw();
            self.glyphs.get_mut(&c)?.drawn = Some(drawn);
        }
        self.glyphs.get(&c)?.drawn.as_ref()
    }

    /// The glyph of `c`; none for a control character, which has no shape and takes no room.
    fn glyph(&mut self, c: char) -> Option<&Glyph> {
        if c.is_control() {
            return None;
        }
        if !self.glyphs.contains_key(&c) {
            if self.glyphs.len() >= MAX_CACHED {
                self.glyphs.clear();
            }
            let (face, id) = self.find(c);
            let advance = self.faces.get(face).map_or(0, |f| f.outline(id).0);
            self.glyphs.insert(c, Glyph { advance, face, id, drawn: None });
        }
        self.glyphs.get(&c)
    }

    /// The face that has `c` and its glyph there: this font, a fallback already open, or a new one.
    /// If none has it, this font's sign for a character it lacks.
    fn find(&mut self, c: char) -> (usize, GlyphId) {
        let open = self.faces.iter().enumerate().find_map(|(at, face)| Some((at, face.id(c)?)));
        if let Some(found) = open {
            return found;
        }
        if self.faces.len() < MAX_FACES
            && let Some((data, index)) = self.fallback.find(c)
            && let Ok((face, ..)) = Face::new(data, index, self.pixels)
            && let Some(id) = face.id(c)
        {
            self.faces.push(face);
            return (self.faces.len().saturating_sub(1), id);
        }
        (0, GlyphId::NOTDEF)
    }
}
