//! The pixels of a window, in memory. Everything drawn is clipped, first to the canvas and then
//! to the current clip, by the one function that hands out rows of pixels.

use std::fmt;

use crate::{Image, Rect, Size};

/// The longest side a canvas may have: X11 windows end at 32,767, and this bounds a canvas at
/// 1 GiB before anything is allocated.
pub const MAX_SIDE: i32 = 16_384;

/// Blue, green, red, unused: the order of a 24-bit pixel on a little-endian X server, so a frame
/// is sent without converting it.
type Pixel = [u8; 4];

/// An opaque colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    r: u8,
    g: u8,
    b: u8,
}

impl Color {
    /// Its red, green and blue.
    #[must_use]
    pub const fn parts(self) -> (u8, u8, u8) {
        (self.r, self.g, self.b)
    }

    #[must_use]
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    const fn pixel(self) -> Pixel {
        [self.b, self.g, self.r, 0xff]
    }

    /// How bright it looks, 0 to 255 (the weights of ITU-R BT.601).
    #[must_use]
    pub fn luma(self) -> u8 {
        let [r, g, b] = [self.r, self.g, self.b].map(u32::from);
        let sum = r.saturating_mul(299).saturating_add(g.saturating_mul(587));
        u8::try_from(sum.saturating_add(b.saturating_mul(114)) / 1000).unwrap_or(u8::MAX)
    }

    /// This colour over `under`, at `alpha` out of 255.
    #[must_use]
    pub fn over(self, under: Self, alpha: u8) -> Self {
        let mix = |top, bottom| mix(top, bottom, alpha);
        Self { r: mix(self.r, under.r), g: mix(self.g, under.g), b: mix(self.b, under.b) }
    }
}

/// `top` over `bottom` at `alpha` out of 255, rounded to nearest: exact at both ends.
fn mix(top: u8, bottom: u8, alpha: u8) -> u8 {
    let (top, bottom, alpha) = (u32::from(top), u32::from(bottom), u32::from(alpha));
    let below = 255_u32.saturating_sub(alpha);
    let sum = top.saturating_mul(alpha).saturating_add(bottom.saturating_mul(below));
    u8::try_from(sum.saturating_add(127) / 255).unwrap_or(u8::MAX)
}

/// The two colours of a bevel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edges {
    pub top_left: Color,
    pub bottom_right: Color,
}

/// How much of each pixel a shape covers, 0 to 255, row by row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mask {
    width: usize,
    coverage: Vec<u8>,
}

impl Mask {
    /// `coverage` holds rows of `width`; a last row that is short is ignored.
    #[must_use]
    pub const fn new(width: usize, coverage: Vec<u8>) -> Self {
        Self { width, coverage }
    }

    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    pub fn rows(&self) -> impl Iterator<Item = &[u8]> {
        self.coverage.chunks_exact(self.width.max(1))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasError {
    /// A side is longer than `MAX_SIDE`.
    TooLarge(Size),
    OutOfMemory(Size),
}

impl fmt::Display for CanvasError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::TooLarge(size) | Self::OutOfMemory(size)) = self;
        let why = match self {
            Self::TooLarge(_) => "is too large",
            Self::OutOfMemory(_) => "does not fit in memory",
        };
        write!(f, "a canvas of {} by {} pixels {why}", size.w(), size.h())
    }
}

impl std::error::Error for CanvasError {}

/// Pixels, 1 MiB of them. A smaller canvas is not worth the trouble that `ROOMY` is about.
const LARGE: usize = 1 << 18;

/// Pixels, 36 MiB of them. The C library gives a block above 32 MiB back to the system as soon as it is
/// free. One below that it may keep for itself: it does so from the second canvas on.
const ROOMY: usize = 9 << 20;

pub struct Canvas {
    size: Size,
    width: usize,
    pixels: Vec<Pixel>,
    clip: Rect,
}

impl fmt::Debug for Canvas {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canvas")
            .field("size", &self.size)
            .field("clip", &self.clip)
            .finish_non_exhaustive()
    }
}

impl Canvas {
    /// A black canvas. A large one takes memory only where it is drawn on.
    ///
    /// # Errors
    /// When a side is longer than `MAX_SIDE`, or memory runs out.
    pub fn new(size: Size) -> Result<Self, CanvasError> {
        if size.w() > MAX_SIDE || size.h() > MAX_SIDE {
            return Err(CanvasError::TooLarge(size));
        }
        let (width, height) = (to_usize(size.w()), to_usize(size.h()));
        let count = width.saturating_mul(height);
        let room = if count < LARGE { count } else { count.max(ROOMY) };
        // Only this way of asking can be refused, and only the other gives memory that is clear without
        // being written to. So a large canvas costs what is drawn on it, and no more.
        let can_have = |count| Vec::<Pixel>::new().try_reserve_exact(count).is_ok();
        let room = if can_have(room) { room } else { count };
        if !can_have(room) {
            return Err(CanvasError::OutOfMemory(size));
        }
        let mut pixels = vec![[0; 4]; room];
        pixels.truncate(count);
        Ok(Self { size, width, pixels, clip: Rect::of(size) })
    }

    /// A canvas for pictures of several sizes, of which none has more pixels than this: `reshape` then never asks for memory. It
    /// takes no more than that, unlike `new`, for a program whose heap clears memory by writing.
    ///
    /// # Errors
    /// When memory runs out.
    pub fn with_room(count: usize) -> Result<Self, CanvasError> {
        let (mut pixels, size) = (Vec::new(), Size::default());
        pixels.try_reserve_exact(count).map_err(|_none| CanvasError::OutOfMemory(size))?;
        Ok(Self { size, width: 0, pixels, clip: Rect::of(size) })
    }

    /// Makes it black and this large. `false`, and nothing done, if it has no room for that.
    pub fn reshape(&mut self, size: Size) -> bool {
        let (width, height) = (to_usize(size.w()), to_usize(size.h()));
        let count = width.saturating_mul(height);
        if size.w() > MAX_SIDE || size.h() > MAX_SIDE || count > self.pixels.capacity() {
            return false;
        }
        self.pixels.clear();
        self.pixels.resize(count, [0; 4]);
        (self.size, self.width, self.clip) = (size, width, Rect::of(size));
        true
    }

    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    #[must_use]
    pub const fn clip(&self) -> Rect {
        self.clip
    }

    /// Draws with the clip narrowed to `rect`, and puts the clip back.
    pub fn clipped(&mut self, rect: Rect, draw: impl FnOnce(&mut Self)) {
        let before = self.clip;
        self.clip = before.intersect(rect);
        if !self.clip.is_empty() {
            draw(self);
        }
        self.clip = before;
    }

    /// The colour of one pixel, or `None` outside the canvas.
    #[must_use]
    pub fn pixel(&self, x: i32, y: i32) -> Option<Color> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        let row = self.pixels.chunks_exact(self.width.max(1)).nth(y)?;
        row.get(x).map(|&[b, g, r, _]| Color::rgb(r, g, b))
    }

    /// The bytes of the full-width rows `rect` touches, for sending to the server.
    #[must_use]
    pub fn rows(&self, rect: Rect) -> &[u8] {
        let rect = rect.intersect(Rect::of(self.size));
        let start = to_usize(rect.y()).saturating_mul(self.width);
        let end = to_usize(rect.bottom()).saturating_mul(self.width);
        self.pixels.get(start..end).unwrap_or_default().as_flattened()
    }

    /// The canvas as a binary PPM picture, for tests and screenshots.
    #[must_use]
    pub fn to_ppm(&self) -> Vec<u8> {
        let mut out = format!("P6\n{} {}\n255\n", self.size.w(), self.size.h()).into_bytes();
        out.extend(self.pixels.iter().flat_map(|&[b, g, r, _]| [r, g, b]));
        out
    }

    pub fn fill(&mut self, rect: Rect, color: Color) {
        let pixel = color.pixel();
        self.each_row(rect, |_, _, row| row.fill(pixel));
    }

    /// A one-pixel bevel just inside `rect`. The two corners where the colours meet belong to
    /// the bottom right.
    pub fn bevel(&mut self, rect: Rect, edges: Edges) {
        let (x, y, w, h) = (rect.x(), rect.y(), rect.w(), rect.h());
        self.fill(Rect::new(x, y, w, h.min(1)), edges.top_left);
        self.fill(Rect::new(x, y, w.min(1), h), edges.top_left);
        if h > 0 {
            self.fill(Rect::new(x, rect.bottom().saturating_sub(1), w, 1), edges.bottom_right);
        }
        if w > 0 {
            self.fill(Rect::new(rect.right().saturating_sub(1), y, 1, h), edges.bottom_right);
        }
    }

    /// A bevel `width` pixels wide: as many one-pixel ones, each inside the last.
    pub fn thick_bevel(&mut self, rect: Rect, edges: Edges, width: u8) {
        for step in 0..i32::from(width) {
            self.bevel(rect.inset(step), edges);
        }
    }

    /// A one-pixel outline of every second pixel, just inside `rect`.
    pub fn dotted(&mut self, rect: Rect, color: Color) {
        let pixel = color.pixel();
        let (last_x, last_y) = (rect.right().saturating_sub(1), rect.bottom().saturating_sub(1));
        self.each_row(rect, |x, y, row| {
            for (at, target) in (x..).zip(row) {
                let edge = at == rect.x() || at == last_x || y == rect.y() || y == last_y;
                if edge && (at ^ y) & 1 == 0 {
                    *target = pixel;
                }
            }
        });
    }

    /// A round indicator: a disc as wide as `rect`, with a bevel lit from the top left.
    pub fn disc(&mut self, rect: Rect, fill: Color, edges: Edges) {
        let radius = f64::from(rect.w().min(rect.h())) / 2.0;
        let center_x = f64::from(rect.x()) + f64::from(rect.w()) / 2.0;
        let center_y = f64::from(rect.y()) + f64::from(rect.h()) / 2.0;
        self.each_row(rect, |x, y, row| {
            for (at, target) in (x..).zip(row) {
                let (dx, dy) = (f64::from(at) + 0.5 - center_x, f64::from(y) + 0.5 - center_y);
                let inside = radius - dx.hypot(dy);
                let rim = if dx + dy < 0.0 { edges.top_left } else { edges.bottom_right };
                blend(target, rim, coverage(inside + 0.5));
                blend(target, fill, coverage(inside - 0.5));
            }
        });
    }

    /// Paints `color` through `mask`, whose top left corner goes to `x`, `y`.
    pub fn mask(&mut self, x: i32, y: i32, mask: &Mask, color: Color) {
        let width = i32::try_from(mask.width()).unwrap_or(0);
        for (row_y, coverage) in (y..i32::MAX).zip(mask.rows()) {
            self.each_row(Rect::new(x, row_y, width, 1), |from, _, row| {
                let skipped = to_usize(from.saturating_sub(x));
                for (target, &alpha) in row.iter_mut().zip(coverage.iter().skip(skipped)) {
                    blend(target, color, alpha);
                }
            });
        }
    }

    /// Draws `image` with its top left corner at `x`, `y`, its own transparency thinned further to
    /// `alpha` out of 255.
    pub fn image(&mut self, x: i32, y: i32, image: &Image, alpha: u8) {
        for (row_y, pixels) in (y..i32::MAX).zip(image.rows()) {
            self.each_row(Rect::new(x, row_y, image.size().w(), 1), |from, _, row| {
                let skipped = to_usize(from.saturating_sub(x));
                for (target, &[r, g, b, a]) in row.iter_mut().zip(pixels.iter().skip(skipped)) {
                    blend(target, Color::rgb(r, g, b), mix(a, 0, alpha));
                }
            });
        }
    }

    /// Copies another canvas onto this one, with its top left corner at `x`, `y`.
    pub fn canvas(&mut self, x: i32, y: i32, from: &Self) {
        let size = from.size;
        self.each_row(Rect::new(x, y, size.w(), size.h()), |left, row_y, row| {
            let above = to_usize(row_y.saturating_sub(y)).saturating_mul(from.width);
            let start = above.saturating_add(to_usize(left.saturating_sub(x)));
            let pixels = from.pixels.get(start..).unwrap_or_default();
            if let Some(pixels) = pixels.get(..row.len()) {
                row.copy_from_slice(pixels);
            }
        });
    }

    /// Puts whole rows in, from the row `top` on: bytes as `rows` gives them. What is beyond the last row is left out.
    pub fn set_rows(&mut self, top: u32, bytes: &[u8]) {
        let start = usize::try_from(top).unwrap_or(usize::MAX).saturating_mul(self.width);
        let (pixels, _) = bytes.as_chunks::<4>();
        let rows = self.pixels.get_mut(start..).unwrap_or_default();
        for (to, from) in rows.iter_mut().zip(pixels) {
            *to = *from;
        }
    }

    /// Hands `draw` each row of `rect` that may be drawn on, with the position of its first
    /// pixel. Nothing else gives out pixels to write.
    fn each_row(&mut self, rect: Rect, mut draw: impl FnMut(i32, i32, &mut [Pixel])) {
        let rect = rect.intersect(self.clip);
        if rect.is_empty() {
            return;
        }
        let columns = to_usize(rect.x())..to_usize(rect.right());
        let start = to_usize(rect.y()).saturating_mul(self.width);
        let below = self.pixels.get_mut(start..).unwrap_or_default();
        let rows = below.chunks_exact_mut(self.width.max(1));
        for (y, row) in (rect.y()..rect.bottom()).zip(rows) {
            if let Some(row) = row.get_mut(columns.clone()) {
                draw(rect.x(), y, row);
            }
        }
    }
}

fn blend(target: &mut Pixel, color: Color, alpha: u8) {
    match alpha {
        0 => {}
        u8::MAX => *target = color.pixel(),
        _ => {
            let [b, g, r, _] = *target;
            *target = color.over(Color::rgb(r, g, b), alpha).pixel();
        }
    }
}

/// A share of a pixel as a mask value.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=255 first; NaN becomes 0"
)]
pub(crate) fn coverage(share: f64) -> u8 {
    (share.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// A side or an offset already clipped to the canvas; a negative one would become 0.
fn to_usize(value: i32) -> usize {
    usize::try_from(value).unwrap_or(0)
}
