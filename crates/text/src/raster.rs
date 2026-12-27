//! Turns an outline into a mask of exact area coverage: each edge adds the area it covers to the
//! pixels it crosses, and a running sum along each row fills the inside.

use paranoid_font::{Op, Point as Place};
use paranoid_ui_base::Mask;

/// The longest side of a glyph's mask. Text here is at most `font::MAX_PIXELS` tall, so only a
/// damaged or hostile outline is larger, and that one is drawn as nothing.
const MAX_SIDE: f32 = 1024.0;

/// The most line segments one outline may flatten to. Ordinary glyphs need a few hundred.
const MAX_SEGMENTS: usize = 65_536;

/// Straight steps per curve: under a tenth of a pixel of error at user interface sizes.
const CURVE_STEPS: u8 = 8;

type Point = (f32, f32);

/// Collects an outline as line segments.
#[derive(Default)]
pub(crate) struct Outline {
    segments: Vec<(Point, Point)>,
    start: Point,
    at: Point,
    refused: bool,
}

/// A drawn glyph: its mask, and where the mask's corner lies from the pen on the baseline.
#[derive(Debug, Default)]
pub(crate) struct Drawn {
    pub(crate) left: i32,
    pub(crate) top: i32,
    pub(crate) mask: Mask,
}

impl Outline {
    fn segment(&mut self, to: Point) {
        if self.segments.len() >= MAX_SEGMENTS || !to.0.is_finite() || !to.1.is_finite() {
            self.refused = true;
            return;
        }
        self.segments.push((self.at, to));
        self.at = to;
    }

    fn curve(&mut self, point: impl Fn(f32) -> Point) {
        for step in 1..=CURVE_STEPS {
            self.segment(point(f32::from(step) / f32::from(CURVE_STEPS)));
        }
    }

    /// The mask, or an empty one for an outline that is blank, absurd or refused.
    pub(crate) fn draw(self) -> Drawn {
        if self.refused || self.segments.is_empty() {
            return Drawn::default();
        }
        let (mut min, mut max) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
        for &(a, b) in &self.segments {
            for p in [a, b] {
                min = (min.0.min(p.0), min.1.min(p.1));
                max = (max.0.max(p.0), max.1.max(p.1));
            }
        }
        let (left, top) = (min.0.floor(), min.1.floor());
        let (width, height) = (max.0.ceil() - left, max.1.ceil() - top);
        let placed = left.abs() <= MAX_SIDE && top.abs() <= MAX_SIDE;
        if !placed || !(1.0..=MAX_SIDE).contains(&width) || !(1.0..=MAX_SIDE).contains(&height) {
            return Drawn::default();
        }
        let mut area = Area::new(whole(width), whole(height));
        for ((x0, y0), (x1, y1)) in self.segments {
            area.edge((x0 - left, y0 - top), (x1 - left, y1 - top));
        }
        Drawn { left: signed(left), top: signed(top), mask: area.mask() }
    }
}

/// Font outlines have y upwards; masks have it downwards.
impl Outline {
    /// A glyph's outline, in units of its font, each of which is `scale` pixels, moved to the right by `shift` pixels.
    pub(crate) fn of(glyph: &paranoid_font::Outline, scale: f32, shift: f32) -> Self {
        let mut outline = Self::default();
        let place = |at: Place| (single(at.x) * scale + shift, single(at.y) * scale);
        for op in &glyph.ops {
            match *op {
                Op::MoveTo(to) => {
                    let (x, y) = place(to);
                    outline.move_to(x, y);
                }
                Op::LineTo(to) => {
                    let (x, y) = place(to);
                    outline.line_to(x, y);
                }
                Op::QuadTo(control, to) => {
                    let ((cx, cy), (x, y)) = (place(control), place(to));
                    outline.quad_to(cx, cy, x, y);
                }
                Op::CurveTo(first, second, to) => {
                    let ((ax, ay), (bx, by), (x, y)) = (place(first), place(second), place(to));
                    outline.curve_to(ax, ay, bx, by, x, y);
                }
                Op::Close => outline.close(),
            }
        }
        outline.close();
        outline
    }

    fn move_to(&mut self, x: f32, y: f32) {
        self.close();
        self.at = (x, -y);
        self.start = self.at;
        self.refused |= !x.is_finite() || !y.is_finite();
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.segment((x, -y));
    }

    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        let (from, control, to) = (self.at, (cx, -cy), (x, -y));
        self.curve(|t| between(between(from, control, t), between(control, to, t), t));
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let (from, c0, c1, to) = (self.at, (cx0, -cy0), (cx1, -cy1), (x, -y));
        self.curve(|t| {
            let middle = between(c0, c1, t);
            let (a, b) = (between(from, c0, t), between(c1, to, t));
            between(between(a, middle, t), between(middle, b, t), t)
        });
    }

    fn close(&mut self) {
        if self.at != self.start {
            self.segment(self.start);
        }
    }
}

/// Polygons with whole pixels to a side of `square` in `side`: the mask, and where its left and top edges are. Y goes down, and
/// polygons that go round the same way add up.
#[must_use]
pub fn shape(polygons: &[&[(f32, f32)]], side: i32, square: i32) -> (i32, i32, Mask) {
    let small = |n: i32| u16::try_from(n).map_or(0.0, f32::from);
    let scale = small(side) / small(square).max(1.0);
    let mut outline = Outline::default();
    for polygon in polygons {
        let mut corners = polygon.iter().map(|&(x, y)| (x * scale, y * scale));
        if let Some((x, y)) = corners.next() {
            // As a font would say it, where y goes up.
            outline.move_to(x, -y);
            corners.for_each(|(x, y)| outline.line_to(x, -y));
        }
    }
    outline.close();
    let Drawn { left, top, mask } = outline.draw();
    (left, top, mask)
}

fn between(a: Point, b: Point, t: f32) -> Point {
    ((b.0 - a.0).mul_add(t, a.0), (b.1 - a.1).mul_add(t, a.1))
}

/// Signed area still to be summed, in rows one pixel longer than the mask.
struct Area {
    width: usize,
    cells: Vec<f32>,
}

impl Area {
    /// Both sides are at most `MAX_SIDE`.
    fn new(width: usize, height: usize) -> Self {
        let stride = width.saturating_add(2);
        Self { width, cells: vec![0.0; stride.saturating_mul(height)] }
    }

    fn edge(&mut self, from: Point, to: Point) {
        // Level, or so nearly that its slope would be noise: it covers nothing.
        if (from.1 - to.1).abs() < 1e-6 {
            return;
        }
        let (sign, high, low) = if from.1 < to.1 { (1.0, from, to) } else { (-1.0, to, from) };
        let slope = (low.0 - high.0) / (low.1 - high.1);
        let first = whole(high.1);
        let last = whole(low.1.ceil());
        let stride = self.width.saturating_add(2);
        let rows = self.cells.chunks_exact_mut(stride).enumerate();
        for (y, row) in rows.take(last).skip(first) {
            let top = high.1.max(real(y));
            let bottom = low.1.min(real(y) + 1.0);
            let x0 = (top - high.1).mul_add(slope, high.0);
            let x1 = (bottom - high.1).mul_add(slope, high.0);
            row_edge(row, x0.min(x1), x0.max(x1), sign * (bottom - top));
        }
    }

    fn mask(self) -> Mask {
        let mut coverage = Vec::with_capacity(self.cells.len());
        for row in self.cells.chunks_exact(self.width.saturating_add(2)) {
            let mut sum = 0.0_f32;
            coverage.extend(row.iter().take(self.width).map(|cell| {
                sum += cell;
                level(sum.abs())
            }));
        }
        Mask::new(self.width, coverage)
    }
}

/// Spreads the `height` an edge has in one row over the pixels from `x0` to `x1`: each pixel gets
/// the area to the right of the edge inside it, less what the pixels before it already hold.
fn row_edge(row: &mut [f32], x0: f32, x1: f32, height: f32) {
    let first = whole(x0);
    let mut before = 0.0;
    for (x, cell) in row.iter_mut().enumerate().skip(first) {
        let filled = height * share_right_of_edge(real(x), x0, x1);
        *cell += filled - before;
        before = filled;
        if real(x) >= x1 {
            break;
        }
    }
}

/// The share of the pixel at `x` lying right of an edge that runs evenly from `x0` to `x1`.
fn share_right_of_edge(x: f32, x0: f32, x1: f32) -> f32 {
    let run = x1 - x0;
    if run < 1e-4 {
        return (x + 1.0 - x0).clamp(0.0, 1.0);
    }
    // The integral, over the pixel, of how much of the edge has been passed.
    let passed = |at: f32| {
        let along = (at - x0).clamp(0.0, run);
        along * along / (2.0 * run) + (at - x1).max(0.0)
    };
    passed(x + 1.0) - passed(x)
}

fn real(value: usize) -> f32 {
    u16::try_from(value).map_or(f32::MAX, f32::from)
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "a place in a font has far fewer digits, and what is too large becomes infinite and is refused"
)]
pub(crate) const fn single(value: f64) -> f32 {
    value as f32
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "float to integer casts saturate, and NaN becomes 0"
)]
fn whole(value: f32) -> usize {
    value as usize
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "float to integer casts saturate, and NaN becomes 0"
)]
pub(crate) fn signed(value: f32) -> i32 {
    value as i32
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "float to integer casts saturate, and NaN becomes 0"
)]
fn level(coverage: f32) -> u8 {
    (coverage * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn polygon(points: &[Point]) -> Drawn {
        let mut outline = Outline::default();
        let (first, rest) = points.split_first().unwrap();
        outline.move_to(first.0, first.1);
        for p in rest {
            outline.line_to(p.0, p.1);
        }
        outline.close();
        outline.draw()
    }

    fn rows(drawn: &Drawn) -> Vec<Vec<u8>> {
        drawn.mask.rows().map(<[u8]>::to_vec).collect()
    }

    #[test]
    fn a_square_off_the_grid_covers_its_exact_share_of_each_pixel() {
        let d = polygon(&[(0.5, 0.0), (2.5, 0.0), (2.5, 1.5), (0.5, 1.5)]);
        assert_eq!((d.left, d.top), (0, -2));
        assert_eq!(rows(&d), [[64, 128, 64], [128, 255, 128]]);
    }

    #[test]
    fn a_triangle_covers_half_of_the_pixels_its_edge_crosses() {
        let d = polygon(&[(0.0, 0.0), (3.0, 0.0), (0.0, 3.0)]);
        assert_eq!(rows(&d), [[128, 0, 0], [255, 128, 0], [255, 255, 128]]);
        // The other way round fills the same.
        let back = polygon(&[(0.0, 3.0), (3.0, 0.0), (0.0, 0.0)]);
        assert_eq!(rows(&back), rows(&d));
    }

    #[test]
    fn a_hole_stays_empty() {
        let mut o = Outline::default();
        for ring in [
            [(0.0, 0.0), (3.0, 0.0), (3.0, 3.0), (0.0, 3.0)],
            [(1.0, 1.0), (1.0, 2.0), (2.0, 2.0), (2.0, 1.0)],
        ] {
            let [first, rest @ ..] = ring;
            o.move_to(first.0, first.1);
            for p in rest {
                o.line_to(p.0, p.1);
            }
            o.close();
        }
        assert_eq!(rows(&o.draw()), [[255, 255, 255], [255, 0, 255], [255, 255, 255]]);
    }

    #[test]
    fn a_circle_of_curves_has_the_area_of_a_circle() {
        let k = 0.552_284_8 * 8.0;
        let mut o = Outline::default();
        o.move_to(16.0, 8.0);
        o.curve_to(16.0, 8.0 + k, 8.0 + k, 16.0, 8.0, 16.0);
        o.curve_to(8.0 - k, 16.0, 0.0, 8.0 + k, 0.0, 8.0);
        o.curve_to(0.0, 8.0 - k, 8.0 - k, 0.0, 8.0, 0.0);
        o.curve_to(8.0 + k, 0.0, 16.0, 8.0 - k, 16.0, 8.0);
        o.close();
        let sum: f64 = rows(&o.draw()).concat().iter().map(|&c| f64::from(c) / 255.0).sum();
        assert!((sum - 64.0 * std::f64::consts::PI).abs() < 1.5, "{sum}");
    }

    #[test]
    fn an_absurd_outline_draws_nothing() {
        for far in [f32::NAN, f32::INFINITY, 1e30, 5000.0] {
            let d = polygon(&[(0.0, 0.0), (far, 0.0), (far, 9.0)]);
            assert_eq!(rows(&d), Vec::<Vec<u8>>::new(), "{far}");
        }
        let mut endless = Outline::default();
        for _ in 0..=MAX_SEGMENTS {
            endless.line_to(1.0, 1.0);
        }
        assert_eq!(rows(&endless.draw()), Vec::<Vec<u8>>::new());
    }
}
