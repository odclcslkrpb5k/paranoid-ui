//! A picture from anywhere: what kind it is and how large, before anything is decoded, and then the
//! picture at the size it is shown.

use paranoid_gif::Frames;
use paranoid_jpeg::{ColorSpace, Scale, Transform};
use paranoid_svg::Fonts;
use paranoid_ui_base::{Image, Size};

use crate::turn::Turn;
use crate::{ImageError, image_of, size_of};

/// The largest file that is decoded: 40 million pixels, which take 160 MB until they are made smaller.
/// Cameras of telephones make up to 50, but as JPEG, of which only a part is ever unpacked.
const MAX_PIXELS: u64 = 40_000_000;
const MAX_JPEG_PIXELS: u64 = 200_000_000;
const MAX_SIDE: u32 = 65_535;

/// The largest picture that a drawing is made into, on a side.
const MAX_DRAWN: i32 = 4096;

/// The most work a file may cost, in the decoders' units of about a nanosecond.
const MAX_WORK: u64 = 1 << 32;
const MAX_DRAWING_WORK: u64 = 1 << 31;

/// Elements of a drawing, some 200 bytes each.
const MAX_ELEMENTS: usize = 1 << 18;

/// The formats that are read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg,
    /// The first image of an animation.
    Gif,
    /// The first image of an animation.
    Webp,
    Svg,
}

/// An image file's bytes, of which kind and size are known.
#[derive(Clone, Copy, Debug)]
pub struct ImageFile<'a> {
    bytes: &'a [u8],
    format: Format,
    /// As it is shown.
    size: Size,
    turn: Turn,
}

/// A picture from a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadImage {
    pub image: Image,
    /// Whether that is all there is to see. Not if the file is damaged or cut short, or needs something
    /// that is not known.
    pub is_whole: bool,
}

impl<'a> ImageFile<'a> {
    /// Finds out what a file is by its first bytes, whatever its name says. Decodes nothing, so it is
    /// quick for the largest file.
    ///
    /// # Errors
    /// When it is of no format known here, too large, or damaged at its start.
    pub fn new(bytes: &'a [u8]) -> Result<Self, ImageError> {
        let mut turn = Turn::NONE;
        let (format, size) = if bytes.starts_with(b"\x89PNG") {
            let info = paranoid_png::probe(bytes, png_limits()).map_err(ImageError::Png)?;
            (Format::Png, size_of(info.width, info.height))
        } else if bytes.starts_with(b"\xff\xd8\xff") {
            let info = paranoid_jpeg::probe(bytes, jpeg_limits()).map_err(ImageError::Jpeg)?;
            turn = info.exif.as_deref().map_or(Turn::NONE, Turn::of_exif);
            (Format::Jpeg, turn.size(size_of(info.width, info.height)))
        } else if bytes.starts_with(b"GIF8") {
            let info = Frames::new(bytes, gif_limits()).map_err(ImageError::Gif)?;
            let info = info.info();
            (Format::Gif, size_of(info.width.into(), info.height.into()))
        } else if is_webp(bytes) {
            let info = paranoid_webp::probe(bytes, webp_limits()).map_err(ImageError::Webp)?;
            // Some programs write it as in a JPEG, with its name in front.
            let exif = info.exif.as_deref();
            let exif = exif.map(|exif| exif.strip_prefix(b"Exif\0\0").unwrap_or(exif));
            turn = exif.map_or(Turn::NONE, Turn::of_exif);
            (Format::Webp, turn.size(size_of(info.width, info.height)))
        } else {
            let known = paranoid_svg::probe(bytes, svg_limits(), &mut 0);
            let info = known.map_err(|why| {
                let is_unknown = why == paranoid_svg::Error::NotSvg;
                if is_unknown { ImageError::Unknown } else { ImageError::Svg(why) }
            })?;
            (Format::Svg, Size::new(whole(info.width), whole(info.height)))
        };
        if size.w() < 1 || size.h() < 1 {
            return Err(ImageError::Empty);
        }
        Ok(Self { bytes, format, size, turn })
    }

    #[must_use]
    pub const fn format(&self) -> Format {
        self.format
    }

    /// Its own size, upright. That of a drawing is rounded.
    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    /// The size it has in a room, with the shape it has. Only a drawing becomes larger than it is.
    #[must_use]
    pub fn size_in(&self, room: Size) -> Size {
        let (w, h) = (i64::from(self.size.w()), i64::from(self.size.h()));
        let most = if self.format == Format::Svg { MAX_DRAWN } else { i32::MAX };
        let (room_w, room_h) = (room.w().clamp(1, most).into(), room.h().clamp(1, most).into());
        if self.format != Format::Svg && w <= room_w && h <= room_h {
            return self.size;
        }
        // The side that is too large by more decides. No side is above 2^31, so no product overflows.
        let is_wide = w.saturating_mul(room_h) > h.saturating_mul(room_w);
        let (part, of) = if is_wide { (room_w, w) } else { (room_h, h) };
        let scaled = |side: i64| {
            let side = side.saturating_mul(part).saturating_add(of / 2).checked_div(of);
            i32::try_from(side.unwrap_or(1)).unwrap_or(1).max(1)
        };
        Size::new(scaled(w), scaled(h))
    }

    /// Reads the picture as large as a room lets it be: `size_in`. `fonts` are for the text of drawings.
    /// It may take seconds for a large or a hostile file: do it on a thread.
    ///
    /// # Errors
    /// When there is nothing in it to show, or it would take too much work or memory.
    pub fn read(&self, room: Size, fonts: &dyn Fonts) -> Result<ReadImage, ImageError> {
        let size = self.size_in(room);
        match self.format {
            Format::Png => {
                let read = paranoid_png::decode(self.bytes, png_limits());
                let read = read.map_err(ImageError::Png)?;
                let image = image_of(&read.raster)?.shrunk(size);
                Ok(ReadImage { image, is_whole: read.complete })
            }
            Format::Jpeg => self.read_jpeg(size),
            Format::Gif => self.read_gif(size),
            Format::Webp => {
                let read = paranoid_webp::decode(self.bytes, webp_limits());
                let read = read.map_err(ImageError::Webp)?;
                let image = image_of(&read.raster)?.shrunk(self.turn.size(size));
                Ok(ReadImage { image: self.turn.apply(image), is_whole: read.complete })
            }
            Format::Svg => self.read_svg(size, fonts),
        }
    }

    fn read_jpeg(&self, size: Size) -> Result<ReadImage, ImageError> {
        let info = paranoid_jpeg::probe(self.bytes, jpeg_limits()).map_err(ImageError::Jpeg)?;
        let size = self.turn.size(size);
        let scale = Scale::covering((info.width, info.height), long(size.w()), long(size.h()));
        // What is unpacked at this scale has to stay within bounds too.
        let (width, height) = scale.output_size(info.width, info.height);
        if u64::from(width).saturating_mul(height.into()) > MAX_PIXELS {
            let (width, height) = (info.width, info.height);
            return Err(ImageError::Jpeg(paranoid_jpeg::Error::TooLarge { width, height }));
        }
        // Adobe's programs store how much of each ink is not there.
        let is_inverted = info.adobe_transform.is_some();
        let read =
            paranoid_jpeg::decode(self.bytes, scale, Transform::Auto, is_inverted, jpeg_limits());
        let read = read.map_err(ImageError::Jpeg)?;
        let image = if read.color_space == ColorSpace::Cmyk {
            let inks = read.raster.samples().as_chunks::<4>().0.iter();
            let size = size_of(read.raster.size().width(), read.raster.size().height());
            Image::new(size, inks.map(|&inks| printed(inks)).collect())
                .ok_or(ImageError::Samples)?
        } else {
            image_of(&read.raster)?
        };
        let image = self.turn.apply(image.shrunk(size));
        Ok(ReadImage { image, is_whole: read.complete })
    }

    fn read_gif(&self, size: Size) -> Result<ReadImage, ImageError> {
        let mut frames = Frames::new(self.bytes, gif_limits()).map_err(ImageError::Gif)?;
        let frame = loop {
            let frame = frames.next_frame().map_err(ImageError::Gif)?.ok_or(ImageError::Empty)?;
            if !frame.indices.is_empty() {
                break frame;
            }
        };
        let picture = image_of(&frame.rgba().map_err(ImageError::Gif)?)?;
        let is_whole = frame.complete();
        // It may take only a part of the screen, or lie outside it. The rest is clear.
        let (left, top) = (usize::from(frame.rect.left), usize::from(frame.rect.top));
        let across = usize::from(frame.rect.width).max(1);
        let width = usize::try_from(self.size.w()).unwrap_or(0);
        let height = usize::try_from(self.size.h()).unwrap_or(0);
        let mut pixels = vec![[0; 4]; width.saturating_mul(height)];
        let rows = pixels.chunks_exact_mut(width.max(1)).skip(top);
        for (row, from) in rows.zip(picture.pixels().chunks_exact(across)) {
            for (pixel, from) in row.iter_mut().skip(left).zip(from) {
                *pixel = *from;
            }
        }
        let image = Image::new(self.size, pixels).ok_or(ImageError::Samples)?.shrunk(size);
        Ok(ReadImage { image, is_whole })
    }

    fn read_svg(&self, size: Size, fonts: &dyn Fonts) -> Result<ReadImage, ImageError> {
        let picture = paranoid_svg::Size::new(long(size.w()), long(size.h()));
        let picture = picture.ok_or(ImageError::Empty)?;
        let read = paranoid_svg::render(self.bytes, picture, fonts, svg_limits(), &mut 0);
        let read = read.map_err(ImageError::Svg)?;
        Ok(ReadImage { image: image_of(&read.raster)?, is_whole: read.complete })
    }
}

/// One among many things that a RIFF file can be.
fn is_webp(bytes: &[u8]) -> bool {
    bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
}

fn long(side: i32) -> u32 {
    u32::try_from(side).unwrap_or(1).max(1)
}

/// How four inks look on paper, without a profile that says how those of a certain press do.
fn printed([cyan, magenta, yellow, black]: [u8; 4]) -> [u8; 4] {
    let light = |ink: u8| {
        let (ink, black) = (u8::MAX.saturating_sub(ink), u8::MAX.saturating_sub(black));
        let product = u32::from(ink).saturating_mul(black.into()).saturating_add(127);
        u8::try_from(product / 255).unwrap_or(u8::MAX)
    };
    [light(cyan), light(magenta), light(yellow), u8::MAX]
}

/// A drawing's side in pixels. The largest there is, not a number or nothing is a side of one.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "clamped first; NaN becomes 0"
)]
fn whole(side: f64) -> i32 {
    (side.round().clamp(1.0, 32_767.0) as i32).max(1)
}

const fn png_limits() -> paranoid_png::Limits {
    paranoid_png::Limits { max_side: MAX_SIDE, max_pixels: MAX_PIXELS, max_work: MAX_WORK }
}

const fn jpeg_limits() -> paranoid_jpeg::Limits {
    paranoid_jpeg::Limits { max_side: MAX_SIDE, max_pixels: MAX_JPEG_PIXELS, max_work: MAX_WORK }
}

const fn gif_limits() -> paranoid_gif::Limits {
    paranoid_gif::Limits { max_side: MAX_SIDE, max_pixels: MAX_PIXELS, max_work: MAX_WORK }
}

const fn webp_limits() -> paranoid_webp::Limits {
    paranoid_webp::Limits { max_side: MAX_SIDE, max_pixels: MAX_PIXELS, max_work: MAX_WORK }
}

fn svg_limits() -> paranoid_svg::Limits {
    let side = u32::try_from(MAX_DRAWN).unwrap_or(0);
    paranoid_svg::Limits {
        max_side: side,
        max_pixels: u64::from(side).saturating_mul(side.into()),
        max_work: MAX_DRAWING_WORK,
        max_elements: MAX_ELEMENTS,
        ..paranoid_svg::Limits::default()
    }
}
