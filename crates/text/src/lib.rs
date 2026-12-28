//! Reads a font file and draws lines of text with it. The file is outside data: a damaged or
//! hostile one is refused, or draws empty glyphs, and never costs more than its limits. `paranoid-font` reads it, without its
//! hints.
//!
//! Plain text, which is nearly all, is a glyph beside a glyph with kerning between pairs (`font.rs`). What needs more, such as Arabic,
//! Hebrew, Hindi and emoji, is set as a line (`line.rs`). A character the font lacks comes from another font, which the caller finds.

mod emoji;
mod fit;
mod font;
mod kern;
mod line;
mod raster;
mod rich;
mod sides;
mod sparse;

pub use emoji::is_presented as is_emoji;
pub use fit::ELLIPSIS;
pub use font::{Fallback, Font, FontError, MAX_FONT_BYTES, TextSize, covers, has_pictures};
pub use line::is_joined;
pub use raster::shape;
pub use rich::{Align, Family, FindFont, Layout, Mark, RichText, TextFace, lay_out};
pub use sparse::Source;
