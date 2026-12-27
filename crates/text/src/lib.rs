//! Reads a font file and draws lines of text with it. The file is outside data: a damaged or
//! hostile one is refused, or draws empty glyphs, and never costs more than its limits. `paranoid-font` reads it, without its
//! hints.
//!
//! There is no shaping yet: one character is one glyph, left to right, with kerning between pairs. Only emoji of
//! several characters are one picture. A character
//! the font lacks comes from another font, which the caller finds. That is
//! right for the Latin, Greek and Cyrillic of a user interface, and wrong for Arabic or Hindi.

mod emoji;
mod fit;
mod font;
mod kern;
mod raster;
mod rich;
mod sparse;

pub use emoji::is_presented as is_emoji;
pub use fit::ELLIPSIS;
pub use font::{Fallback, Font, FontError, MAX_FONT_BYTES, TextSize};
pub use raster::shape;
pub use rich::{Align, Family, FindFont, Layout, Mark, RichText, TextFace, lay_out};
pub use sparse::Source;
