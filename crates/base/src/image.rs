//! An image to draw: decoded, and small enough to hold.

use std::fmt;

use crate::Size;

/// Red, green, blue and opacity for each pixel, the colours not multiplied by the opacity.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    size: Size,
    width: usize,
    pixels: Vec<[u8; 4]>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Image").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Image {
    /// `None` unless there is exactly one pixel for each place in `size`.
    #[must_use]
    pub fn new(size: Size, pixels: Vec<[u8; 4]>) -> Option<Self> {
        let (width, height) = (usize::try_from(size.w()).ok()?, usize::try_from(size.h()).ok()?);
        (width.checked_mul(height)? == pixels.len()).then_some(Self { size, width, pixels })
    }

    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    /// Row by row from the top left.
    #[must_use]
    pub fn pixels(&self) -> &[[u8; 4]] {
        &self.pixels
    }

    pub(crate) fn rows(&self) -> impl Iterator<Item = &[[u8; 4]]> {
        self.pixels.chunks_exact(self.width.max(1))
    }
}
