//! An image to draw: decoded, and small enough to hold.

use std::fmt;

use crate::Size;

/// Red, green, blue and opacity for each pixel, the colours not multiplied by the opacity.
#[derive(Clone, Default, PartialEq, Eq)]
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

    /// The image as it is if it fits in a room, or else made smaller until it does, with the shape it
    /// has. Each new pixel is the mean of those it stands for. It is never made larger.
    #[must_use]
    pub fn fitted(&self, room: Size) -> Self {
        let (w, h) = (i64::from(self.size.w()), i64::from(self.size.h()));
        let (room_w, room_h) = (i64::from(room.w()), i64::from(room.h()));
        if w <= room_w && h <= room_h {
            return self.clone();
        }
        // The side that is too large by more decides. No side is above 2^31, so no product overflows.
        let is_wide = w.saturating_mul(room_h) > h.saturating_mul(room_w);
        let scaled = |side: i64, room: i64, other: i64| {
            side.saturating_mul(room).checked_div(other).unwrap_or(0).max(1).min(side)
        };
        let (new_w, new_h) = if is_wide {
            (room_w.max(1), scaled(h, room_w, w))
        } else {
            (scaled(w, room_h, h), room_h.max(1))
        };
        let side = |n: i64| i32::try_from(n).unwrap_or(1);
        self.shrunk(Size::new(side(new_w), side(new_h)))
    }

    /// The image made smaller to just this size, whatever that does to its shape. A side that it is to
    /// have more of stays as it is.
    #[must_use]
    pub fn shrunk(&self, size: Size) -> Self {
        let size = Size::new(size.w().min(self.size.w()), size.h().min(self.size.h()));
        if size == self.size {
            return self.clone();
        }
        let count = |n: i32| usize::try_from(n).unwrap_or(0);
        let across = spans(count(self.size.w()), count(size.w()));
        let down = spans(count(self.size.h()), count(size.h()));
        let mut pixels = Vec::with_capacity(across.len().saturating_mul(down.len()));
        for rows in &down {
            for columns in &across {
                pixels.push(self.mean(rows, columns));
            }
        }
        Self { size, width: across.len(), pixels }
    }

    /// The mean colour of some rows and columns, each with its weight. A clear pixel has none to
    /// give.
    fn mean(&self, rows: &[(usize, f64)], columns: &[(usize, f64)]) -> [u8; 4] {
        let (mut sums, mut all) = ([0.0_f64; 4], 0.0);
        for &(row, tall) in rows {
            let start = row.saturating_mul(self.width);
            for &(column, wide) in columns {
                let Some(&[r, g, b, a]) = self.pixels.get(start.saturating_add(column)) else {
                    continue;
                };
                let (weight, alpha) = (tall * wide, f64::from(a));
                all += weight;
                let parts =
                    [f64::from(r) * alpha, f64::from(g) * alpha, f64::from(b) * alpha, alpha];
                for (sum, part) in sums.iter_mut().zip(parts) {
                    *sum += part * weight;
                }
            }
        }
        let [r, g, b, a] = sums;
        if a <= 0.0 || all <= 0.0 {
            return [0; 4];
        }
        [r / a, g / a, b / a, a / all].map(level)
    }

    pub(crate) fn rows(&self) -> impl Iterator<Item = &[[u8; 4]]> {
        self.pixels.chunks_exact(self.width.max(1))
    }
}

/// For each of `to` new places in a row of `from`, the old ones it covers and how much of each.
fn spans(from: usize, to: usize) -> Vec<Vec<(usize, f64)>> {
    // The new places cut the row at multiples of `from`, and the old ones at multiples of `to`.
    let place = |at: usize| {
        let (start, end) = (at.saturating_mul(from), at.saturating_add(1).saturating_mul(from));
        let first = start.checked_div(to).unwrap_or(0);
        let covered = |old: usize| {
            let (a, b) = (old.saturating_mul(to), old.saturating_add(1).saturating_mul(to));
            let share = b.min(end).saturating_sub(a.max(start));
            (share > 0).then(|| (old, u32::try_from(share).map_or(0.0, f64::from)))
        };
        (first..from).map_while(covered).collect()
    };
    (0..to).map(place).collect()
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "float to integer casts saturate, and NaN becomes 0"
)]
fn level(value: f64) -> u8 {
    value.round() as u8
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn image(w: i32, h: i32, pixels: Vec<[u8; 4]>) -> Image {
        Image::new(Size::new(w, h), pixels).unwrap()
    }

    #[test]
    fn a_smaller_image_has_the_mean_of_what_it_stands_for() {
        let (red, blue, clear) = ([255, 0, 0, 255], [0, 0, 255, 255], [9, 9, 9, 0]);
        let four = image(2, 2, vec![red, blue, clear, clear]);
        // What cannot be seen adds no colour, only clearness.
        assert_eq!(four.fitted(Size::new(1, 1)).pixels(), [[128, 0, 128, 128]]);
        let three = image(3, 1, vec![red, red, blue]);
        let two = three.fitted(Size::new(2, 9));
        assert_eq!(two.size(), Size::new(2, 1));
        assert_eq!(two.pixels(), [red, [85, 0, 170, 255]]);
    }

    #[test]
    fn it_keeps_its_shape_and_is_never_larger() {
        let size = |w: i32, h: i32, room: (i32, i32)| {
            let count = usize::try_from(w.saturating_mul(h)).unwrap();
            image(w, h, vec![[1; 4]; count]).fitted(Size::new(room.0, room.1)).size()
        };
        assert_eq!(size(100, 50, (22, 22)), Size::new(22, 11));
        assert_eq!(size(50, 100, (22, 22)), Size::new(11, 22));
        assert_eq!(size(16, 16, (22, 22)), Size::new(16, 16));
        assert_eq!(size(300, 1, (10, 10)), Size::new(10, 1));
        assert_eq!(size(5, 5, (0, 3)), Size::new(1, 1));
        assert_eq!(size(0, 0, (0, 0)), Size::new(0, 0));
        let exact = image(4, 2, vec![[1; 4]; 8]).shrunk(Size::new(1, 9));
        assert_eq!(exact, image(1, 2, vec![[1; 4]; 2]));
    }

    proptest! {
        #[test]
        fn one_colour_stays_that_colour(
            (w, h) in (1..40_i32, 1..40_i32),
            (room_w, room_h) in (0..40_i32, 0..40_i32),
            color in any::<[u8; 3]>(),
            alpha in 1..=255_u8,
        ) {
            let [r, g, b] = color;
            let count = usize::try_from(w.saturating_mul(h)).unwrap();
            let small = image(w, h, vec![[r, g, b, alpha]; count]).fitted(Size::new(room_w, room_h));
            let size = small.size();
            prop_assert!(size.w() <= room_w.max(1) && size.h() <= room_h.max(1));
            prop_assert_eq!(small.pixels().len(), usize::try_from(size.w().saturating_mul(size.h())).unwrap());
            prop_assert!(small.pixels().iter().all(|&pixel| pixel == [r, g, b, alpha]));
        }
    }
}
