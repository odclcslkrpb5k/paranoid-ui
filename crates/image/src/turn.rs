//! Photographs that are stored as the camera was held: how to turn one upright.

use paranoid_ui_base::{Image, Size};

/// The tag of a picture's orientation (EXIF 2.3, 4.6.4), and a number of 16 bits.
const ORIENTATION: u16 = 0x0112;
const SHORT: u16 = 3;

/// The most entries looked through. Cameras write some dozens.
const MAX_ENTRIES: u16 = 512;

/// How a picture has to be turned to be upright, as EXIF numbers it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Turn(u16);

impl Turn {
    pub(crate) const NONE: Self = Self(1);

    /// Reads it from EXIF's data, which is a small TIFF file. Anything odd is no turn.
    pub(crate) fn of_exif(data: &[u8]) -> Self {
        Self::read(data).unwrap_or(Self::NONE)
    }

    fn read(data: &[u8]) -> Option<Self> {
        let is_little = match data.get(..4)? {
            [b'I', b'I', 42, 0] => true,
            [b'M', b'M', 0, 42] => false,
            _ => return None,
        };
        let short = |at: usize| {
            let bytes: [u8; 2] = data.get(at..at.checked_add(2)?)?.try_into().ok()?;
            Some(if is_little { u16::from_le_bytes(bytes) } else { u16::from_be_bytes(bytes) })
        };
        let long = |at: usize| {
            let bytes: [u8; 4] = data.get(at..at.checked_add(4)?)?.try_into().ok()?;
            Some(if is_little { u32::from_le_bytes(bytes) } else { u32::from_be_bytes(bytes) })
        };
        let list = usize::try_from(long(4)?).ok()?;
        let count = short(list)?.min(MAX_ENTRIES);
        // Entries of 12 bytes: a tag, a kind, how many, and the value or where it is.
        let entries = (0..usize::from(count))
            .filter_map(|at| list.checked_add(2)?.checked_add(at.checked_mul(12)?));
        let is_wanted = |&at: &usize| {
            short(at) == Some(ORIENTATION) && at.checked_add(2).and_then(short) == Some(SHORT)
        };
        let entry = entries.into_iter().find(is_wanted)?;
        short(entry.checked_add(8)?).filter(|turn| (1..=8).contains(turn)).map(Self)
    }

    /// The size of a picture once it is turned, or of the turned one as it is stored.
    pub(crate) const fn size(self, size: Size) -> Size {
        if self.0 >= 5 { Size::new(size.h(), size.w()) } else { size }
    }

    pub(crate) fn apply(self, image: Image) -> Image {
        if self == Self::NONE {
            return image;
        }
        let (from, to) = (image.size(), self.size(image.size()));
        let long = |side: i32| usize::try_from(side).unwrap_or(0);
        let (width, right) = (long(from.w()), long(from.w()).saturating_sub(1));
        let bottom = long(from.h()).saturating_sub(1);
        let place = |x: usize, y: usize| match self.0 {
            2 => (right.saturating_sub(x), y),
            3 => (right.saturating_sub(x), bottom.saturating_sub(y)),
            4 => (x, bottom.saturating_sub(y)),
            5 => (y, x),
            6 => (y, bottom.saturating_sub(x)),
            7 => (right.saturating_sub(y), bottom.saturating_sub(x)),
            8 => (right.saturating_sub(y), x),
            _ => (x, y),
        };
        let mut pixels = Vec::with_capacity(image.pixels().len());
        for y in 0..long(to.h()) {
            for x in 0..long(to.w()) {
                let (x, y) = place(x, y);
                let at = y.saturating_mul(width).saturating_add(x);
                pixels.push(image.pixels().get(at).copied().unwrap_or_default());
            }
        }
        Image::new(to, pixels).unwrap_or(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// EXIF with one entry before the orientation.
    fn exif(is_little: bool, turn: u16) -> Vec<u8> {
        let mut data = if is_little { b"II*\0".to_vec() } else { b"MM\0*".to_vec() };
        let mut add = |value: u32, bytes: usize| {
            let all = if is_little { value.to_le_bytes() } else { value.to_be_bytes() };
            data.extend(if is_little {
                &all[..bytes]
            } else {
                &all[4_usize.saturating_sub(bytes)..]
            });
        };
        for (value, bytes) in [(8, 4), (2, 2), (0x0100, 2), (3, 2), (1, 4), (9, 4)] {
            add(value, bytes);
        }
        for (value, bytes) in [(0x0112, 2), (3, 2), (1, 4), (turn.into(), 2), (0, 2), (0, 4)] {
            add(value, bytes);
        }
        data
    }

    #[test]
    fn the_turn_is_found_and_nonsense_is_none() {
        for turn in 1..=8 {
            assert_eq!(Turn::of_exif(&exif(true, turn)), Turn(turn));
            assert_eq!(Turn::of_exif(&exif(false, turn)), Turn(turn));
        }
        assert_eq!([0, 9, 600].map(|turn| Turn::of_exif(&exif(true, turn))), [Turn::NONE; 3]);
        let whole = exif(true, 6);
        for end in 0..32 {
            assert_eq!(Turn::of_exif(&whole[..end]), Turn::NONE, "{end}");
        }
        assert_eq!(Turn::of_exif(b"II*\0\xff\xff\xff\xff"), Turn::NONE);
    }

    #[test]
    fn each_turn_puts_the_corners_where_exif_says() {
        // Three wide and two high, each pixel its number.
        let pixels = (1..=6).map(|n| [n, 0, 0, 255]).collect();
        let image = Image::new(Size::new(3, 2), pixels).unwrap();
        let turned = |turn: u16| {
            let image = Turn(turn).apply(image.clone());
            assert_eq!(image.size(), Turn(turn).size(Size::new(3, 2)));
            image.pixels().iter().map(|pixel| pixel[0]).collect::<Vec<_>>()
        };
        assert_eq!(turned(1), [1, 2, 3, 4, 5, 6]);
        assert_eq!(turned(2), [3, 2, 1, 6, 5, 4]);
        assert_eq!(turned(3), [6, 5, 4, 3, 2, 1]);
        assert_eq!(turned(4), [4, 5, 6, 1, 2, 3]);
        assert_eq!(turned(5), [1, 4, 2, 5, 3, 6]);
        assert_eq!(turned(6), [4, 1, 5, 2, 6, 3]);
        assert_eq!(turned(7), [6, 3, 5, 2, 4, 1]);
        assert_eq!(turned(8), [3, 6, 2, 5, 1, 4]);
    }
}
