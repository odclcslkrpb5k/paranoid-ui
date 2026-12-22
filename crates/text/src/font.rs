use std::collections::BTreeMap;
use std::fmt;

use paranoid_ui_base::{Canvas, Color};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, HintingInstance, HintingOptions};
use skrifa::{FontRef, MetadataProvider};

use crate::raster::{Drawn, Outline, signed};

/// The largest font file read. The largest on an ordinary desktop, CJK collections, are near
/// 20 MiB.
pub const MAX_FONT_BYTES: usize = 64 * 1024 * 1024;

/// The tallest text, in pixels per em, so that a glyph's mask stays within the rasteriser's bound.
const MAX_PIXELS: u16 = 256;

/// Glyphs kept drawn. Beyond it the cache starts over, so text of ever new characters cannot grow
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

struct Glyph {
    advance: i32,
    drawn: Drawn,
}

/// One face at one size.
pub struct Font {
    data: Vec<u8>,
    face: u32,
    size: Size,
    hinting: Option<HintingInstance>,
    ascent: i32,
    descent: i32,
    glyphs: BTreeMap<char, Glyph>,
}

impl fmt::Debug for Font {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Font").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Font {
    /// Reads face number `face` (0 unless the file is a collection) at `pixels` per em.
    ///
    /// # Errors
    /// When the file is too large or no font, or the size is out of range.
    pub fn new(data: Vec<u8>, face: u32, pixels: u16) -> Result<Self, FontError> {
        if data.len() > MAX_FONT_BYTES {
            return Err(FontError::TooLarge);
        }
        if !(1..=MAX_PIXELS).contains(&pixels) {
            return Err(FontError::Size(pixels));
        }
        let size = Size::new(f32::from(pixels));
        let font = FontRef::from_index(&data, face).map_err(|_broken| FontError::Unreadable)?;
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
        Ok(Self { data, face, size, hinting, ascent, descent, glyphs: BTreeMap::new() })
    }

    /// From the top of a line to its baseline.
    #[must_use]
    pub const fn ascent(&self) -> i32 {
        self.ascent
    }

    #[must_use]
    pub const fn line_height(&self) -> i32 {
        self.ascent.saturating_add(self.descent)
    }

    pub fn width(&mut self, text: &str) -> i32 {
        text.chars().fold(0, |x, c| x.saturating_add(self.glyph(c).map_or(0, |g| g.advance)))
    }

    /// Draws one line with its top left corner at `x`, `y`.
    pub fn draw(&mut self, canvas: &mut Canvas, x: i32, y: i32, text: &str, color: Color) {
        let baseline = y.saturating_add(self.ascent);
        let mut pen = x;
        for c in text.chars() {
            if pen >= canvas.clip().right() {
                break;
            }
            if let Some(Glyph { advance, drawn }) = self.glyph(c) {
                let (left, top) =
                    (pen.saturating_add(drawn.left), baseline.saturating_add(drawn.top));
                canvas.mask(left, top, &drawn.mask, color);
                pen = pen.saturating_add(*advance);
            }
        }
    }

    /// The glyph of `c`; none for a control character, which has no shape and takes no room.
    fn glyph(&mut self, c: char) -> Option<&Glyph> {
        if c.is_control() {
            return None;
        }
        if self.glyphs.len() >= MAX_CACHED && !self.glyphs.contains_key(&c) {
            self.glyphs.clear();
        }
        if !self.glyphs.contains_key(&c) {
            let glyph = self.make(c);
            self.glyphs.insert(c, glyph);
        }
        self.glyphs.get(&c)
    }

    fn make(&self, c: char) -> Glyph {
        let blank = Glyph { advance: 0, drawn: Drawn::default() };
        let Ok(font) = FontRef::from_index(&self.data, self.face) else {
            return blank;
        };
        // Glyph 0 is the font's own sign for a character it lacks.
        let id = font.charmap().map(c).unwrap_or_default();
        let metrics = font.glyph_metrics(self.size, LocationRef::default());
        let mut advance = metrics.advance_width(id).unwrap_or(0.0);
        let mut outline = Outline::default();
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
        Glyph { advance: signed(advance.clamp(0.0, limit).round()), drawn: outline.draw() }
    }
}
