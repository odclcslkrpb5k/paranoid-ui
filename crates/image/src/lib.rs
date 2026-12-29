//! Turns image files into images a canvas can draw: PNG, JPEG, GIF, WebP and SVG. The decoding is all
//! paranoid-codecs': this crate finds out what a file is, chooses the limits, and puts the samples in
//! order.

mod file;
mod turn;

use std::fmt;

use paranoid_pixels::Raster;
use paranoid_png::{Limits, decode};
use paranoid_ui_base::{Image, Size};

pub use file::{Format, ImageFile, ReadImage};
pub use paranoid_svg::{Family, Font, Fonts, NoFonts, Query};

/// The longest side of an image for a user interface. The largest icons themes hold are 1024.
pub const MAX_SIDE: u16 = 2048;

/// The most work one file of `from_png` may cost, in the decoder's units of about a nanosecond: near a
/// second, where a whole image of the largest size needs far less.
const MAX_WORK: u64 = 1 << 30;

/// Why there is no image.
#[derive(Debug)]
pub enum ImageError {
    /// None of the formats that are read.
    Unknown,
    /// The decoder refused the file, or found nothing in it to show.
    Png(paranoid_png::Error),
    Jpeg(paranoid_jpeg::Error),
    Gif(paranoid_gif::Error),
    Webp(paranoid_webp::Error),
    Svg(paranoid_svg::Error),
    /// The file has no picture in it.
    Empty,
    /// The decoder's samples are not of a kind known here.
    Samples,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => f.write_str("this is no PNG, JPEG, GIF, WebP or SVG"),
            Self::Png(why) => write!(f, "cannot read the PNG: {why}"),
            Self::Jpeg(why) => write!(f, "cannot read the JPEG: {why}"),
            Self::Gif(why) => write!(f, "cannot read the GIF: {why}"),
            Self::Webp(why) => write!(f, "cannot read the WebP: {why}"),
            Self::Svg(why) => write!(f, "cannot read the SVG: {why}"),
            Self::Empty => f.write_str("there is no picture in the file"),
            Self::Samples => f.write_str("the image has an unknown kind of sample"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Reads a PNG file's bytes: an icon, or another picture of a program's own. A damaged file gives what
/// could be read of it, the rest transparent or black; one with nothing to show is an error. Of an
/// animation, the default image. For pictures of any kind and size there is `ImageFile`.
///
/// # Errors
/// When the file is no PNG, is larger than `MAX_SIDE` on a side, or holds nothing readable.
pub fn from_png(bytes: &[u8]) -> Result<Image, ImageError> {
    let longest = u32::from(MAX_SIDE);
    let limits = Limits {
        max_side: longest,
        max_pixels: u64::from(longest).saturating_mul(longest.into()),
        max_work: MAX_WORK,
    };
    image_of(&decode(bytes, limits).map_err(ImageError::Png)?.raster)
}

/// Grey or colours, with or without opacity, as an image.
fn image_of(raster: &Raster) -> Result<Image, ImageError> {
    let samples = raster.samples();
    let pixels: Vec<[u8; 4]> = match (raster.channels().count(), raster.channels().alpha()) {
        (1, false) => samples.iter().map(|&v| [v, v, v, 0xff]).collect(),
        (2, true) => samples.as_chunks().0.iter().map(|&[v, a]| [v, v, v, a]).collect(),
        (3, false) => samples.as_chunks().0.iter().map(|&[r, g, b]| [r, g, b, 0xff]).collect(),
        (4, true) => samples.as_chunks().0.to_vec(),
        _ => return Err(ImageError::Samples),
    };
    let size = size_of(raster.size().width(), raster.size().height());
    Image::new(size, pixels).ok_or(ImageError::Samples)
}

fn size_of(width: u32, height: u32) -> Size {
    let side = |length: u32| i32::try_from(length).unwrap_or(0);
    Size::new(side(width), side(height))
}
