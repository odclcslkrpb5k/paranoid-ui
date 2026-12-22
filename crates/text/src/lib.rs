//! Reads a font file and draws lines of text with it. The file is outside data: a damaged or
//! hostile one is refused, or draws empty glyphs, and never costs more than its limits.
//!
//! There is no shaping yet: one character is one glyph, left to right, without kerning. That is
//! right for the Latin, Greek and Cyrillic of a user interface, and wrong for Arabic or Hindi.

mod font;
mod raster;

pub use font::{Font, FontError, MAX_FONT_BYTES};
