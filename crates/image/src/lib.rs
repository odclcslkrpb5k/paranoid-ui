//! Turns image files into images a canvas can draw. The decoding is all paranoid-codecs': this
//! crate chooses the limits and puts the samples in order. PNG only, so far.

use std::fmt;

use paranoid_png::{Error, Limits, decode};
use paranoid_ui_base::{Image, Size};

/// The longest side of an image for a user interface. The largest icons themes hold are 1024.
pub const MAX_SIDE: u16 = 2048;

/// The most work one file may cost, in the decoder's units of about a nanosecond: near a second,
/// where a whole image of the largest size needs far less.
const MAX_WORK: u64 = 1 << 30;

/// Why there is no image.
#[derive(Debug)]
pub enum ImageError {
    /// The decoder refused the file, or found nothing in it to show.
    Png(Error),
    /// The decoder's samples are not of a kind known here.
    Samples,
}

impl fmt::Display for ImageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Png(why) => write!(f, "cannot read the PNG: {why}"),
            Self::Samples => f.write_str("the PNG has an unknown kind of sample"),
        }
    }
}

impl std::error::Error for ImageError {}

/// Reads a PNG file's bytes. A damaged file gives what could be read of it, the rest transparent
/// or black; one with nothing to show is an error. Of an animation, the default image.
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
    let raster = decode(bytes, limits).map_err(ImageError::Png)?.raster;
    let samples = raster.samples();
    let pixels: Vec<[u8; 4]> = match (raster.channels().count(), raster.channels().alpha()) {
        (1, false) => samples.iter().map(|&v| [v, v, v, 0xff]).collect(),
        (2, true) => samples.as_chunks().0.iter().map(|&[v, a]| [v, v, v, a]).collect(),
        (3, false) => samples.as_chunks().0.iter().map(|&[r, g, b]| [r, g, b, 0xff]).collect(),
        (4, true) => samples.as_chunks().0.to_vec(),
        _ => return Err(ImageError::Samples),
    };
    let pixels_long = |length: u32| i32::try_from(length).unwrap_or(0);
    let size = Size::new(pixels_long(raster.size().width()), pixels_long(raster.size().height()));
    Image::new(size, pixels).ok_or(ImageError::Samples)
}
