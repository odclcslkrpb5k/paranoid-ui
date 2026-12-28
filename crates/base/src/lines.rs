//! Lines that go anywhere, with smooth edges: for charts.

use crate::canvas::{Canvas, Color, Mask, coverage};
use crate::geom::Rect;

/// A place on a canvas. The first pixel goes from 0 to 1 both ways.
type Place = (f64, f64);

impl Canvas {
    /// A line through these places, so many pixels wide, with round ends and corners. It is as dark where it crosses itself as anywhere.
    /// Where a place is not a number it has a gap.
    pub fn line(&mut self, places: &[Place], width: f64, color: Color) {
        let reach = (width / 2.0).clamp(0.0, 1000.0);
        let around = |places: &[Place]| {
            let real = places.iter().filter(|place| place.0.is_finite() && place.1.is_finite());
            let mut all = real.map(|&place| Bounds::around(place, reach + 0.5));
            let first = all.next()?;
            Some(all.fold(first, Bounds::with))
        };
        let Some(room) = around(places).map(|bounds| bounds.pixels().intersect(self.clip())) else {
            return;
        };
        if room.is_empty() {
            return;
        }
        // All of it first, and then onto the canvas, or its corners would be drawn twice.
        let mut dark = Dark::new(room);
        let mut part = |from: Place, to: Place| {
            let Some(rows) = around(&[from, to]).map(|bounds| bounds.pixels().intersect(room))
            else {
                return;
            };
            let stroke = Stroke::new(from, to, reach);
            for y in rows.y()..rows.bottom() {
                let columns = stroke.columns(y, rows);
                let mut steps = stroke.steps((f64::from(columns.x()) + 0.5, f64::from(y) + 0.5));
                let mut x = columns.x();
                while x < columns.right() {
                    let row = dark.row(x, y);
                    if row.is_empty() {
                        return;
                    }
                    for (at, dark) in (x..columns.right()).zip(row) {
                        let away = steps.away();
                        if *dark < u8::MAX && away < reach + 0.5 {
                            *dark = (*dark).max(coverage(reach + 0.5 - away));
                        }
                        x = at.saturating_add(1);
                    }
                }
            }
        };
        if let [only] = places {
            part(*only, *only);
        }
        for pair in places.windows(2) {
            if let [from, to] = *pair {
                let is_real = |place: Place| place.0.is_finite() && place.1.is_finite();
                match (is_real(from), is_real(to)) {
                    (true, true) => part(from, to),
                    // One between two gaps is a dot.
                    (true, false) => part(from, from),
                    (false, true) => part(to, to),
                    (false, false) => {}
                }
            }
        }
        dark.draw(self, color);
    }
}

/// The side of a tile, in pixels.
const SIDE: usize = 64;

/// How dark each pixel of a part of a canvas is to be, in tiles that are there only where something is drawn. A line goes through few of them, and most
/// of what it does in one is near in memory.
struct Dark {
    room: Rect,
    across: usize,
    tiles: Vec<Vec<u8>>,
}

impl Dark {
    fn new(room: Rect) -> Self {
        let count = |side: i32| usize::try_from(side).unwrap_or(0).div_ceil(SIDE);
        let across = count(room.w());
        Self { room, across, tiles: vec![Vec::new(); across.saturating_mul(count(room.h()))] }
    }

    /// The pixels from one on, up to the edge of its tile. Empty outside of all.
    fn row(&mut self, x: i32, y: i32) -> &mut [u8] {
        let from = |at: i32, start: i32| usize::try_from(at.saturating_sub(start)).unwrap_or(0);
        let (x, y) = (from(x, self.room.x()), from(y, self.room.y()));
        let at = (y / SIDE).saturating_mul(self.across).saturating_add(x / SIDE);
        let Some(tile) = self.tiles.get_mut(at) else {
            return &mut [];
        };
        if tile.is_empty() {
            tile.resize(SIDE * SIDE, 0);
        }
        let start = (y % SIDE).saturating_mul(SIDE);
        tile.get_mut(start.saturating_add(x % SIDE)..start.saturating_add(SIDE)).unwrap_or_default()
    }

    fn draw(self, canvas: &mut Canvas, color: Color) {
        let ys = (self.room.y()..self.room.bottom()).step_by(SIDE);
        for (y, row) in ys.zip(self.tiles.chunks(self.across.max(1))) {
            let xs = (self.room.x()..self.room.right()).step_by(SIDE);
            for (x, tile) in xs.zip(row).filter(|(_, tile)| !tile.is_empty()) {
                canvas.mask(x, y, &Mask::new(SIDE, tile.clone()), color);
            }
        }
    }
}

/// A part of a line.
struct Stroke {
    from: Place,
    /// Its direction, one pixel long, and its length.
    way: Place,
    length: f64,
    reach: f64,
}

/// A walk along a row of pixels, beside a part of a line.
struct Steps {
    /// How far along the line the pixel is, how far from the line if that had no end, and the length.
    along: f64,
    aside: f64,
    way: Place,
    length: f64,
}

impl Steps {
    /// How far the pixel is from the line. Goes on to the next.
    fn away(&mut self) -> f64 {
        let (along, aside) = (self.along, self.aside);
        self.along += self.way.0;
        self.aside += self.way.1;
        if along < 0.0 {
            along.hypot(aside)
        } else if along > self.length {
            (along - self.length).hypot(aside)
        } else {
            aside.abs()
        }
    }
}

impl Stroke {
    fn new(from: Place, to: Place, reach: f64) -> Self {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let length = dx.hypot(dy);
        // A dot has no direction, and any will do.
        let way = if length > 0.0 && length.is_finite() {
            (dx / length, dy / length)
        } else {
            (1.0, 0.0)
        };
        Self { from, way, length, reach }
    }

    /// Begins a walk at the middle of a pixel.
    fn steps(&self, first: Place) -> Steps {
        let (px, py) = (first.0 - self.from.0, first.1 - self.from.1);
        let Self { way, length, .. } = *self;
        Steps { along: px * way.0 + py * way.1, aside: px * way.1 - py * way.0, way, length }
    }

    /// The pixels of a row that it may touch, within its bounds.
    fn columns(&self, y: i32, bounds: Rect) -> Rect {
        let (dx, dy) = self.way;
        let row = Rect::new(bounds.x(), y, bounds.w(), 1);
        if dy.abs() < 0.01 {
            return row;
        }
        // Where its middle is in this row, and how far it goes to the sides of that.
        let middle = self.from.0 + (f64::from(y) + 0.5 - self.from.1) * dx / dy;
        let aside = (self.reach + 0.5) / dy.abs();
        let left = whole((middle - aside - 0.5).floor());
        let right = whole((middle + aside + 0.5).ceil());
        row.intersect(Rect::new(left, y, right.saturating_sub(left).max(0), 1))
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    least: Place,
    most: Place,
}

impl Bounds {
    fn around((x, y): Place, reach: f64) -> Self {
        Self { least: (x - reach, y - reach), most: (x + reach, y + reach) }
    }

    fn with(self, other: Self) -> Self {
        Self {
            least: (self.least.0.min(other.least.0), self.least.1.min(other.least.1)),
            most: (self.most.0.max(other.most.0), self.most.1.max(other.most.1)),
        }
    }

    fn pixels(self) -> Rect {
        let (x, y) = (whole(self.least.0.floor()), whole(self.least.1.floor()));
        let (right, bottom) = (whole(self.most.0.ceil()), whole(self.most.1.ceil()));
        Rect::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y))
    }
}

/// The nearest whole number that a place can be.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "clamped to what has room; NaN becomes 0"
)]
fn whole(n: f64) -> i32 {
    // No canvas is as large, and two of them can be added.
    n.clamp(-1e9, 1e9) as i32
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::geom::Size;

    const INK: Color = Color::rgb(255, 255, 255);

    /// How far a place is from a straight line between two others, worked out in another way.
    fn distance(place: Place, from: Place, to: Place) -> f64 {
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        let (px, py) = (place.0 - from.0, place.1 - from.1);
        let square = dx * dx + dy * dy;
        let along = if square > 0.0 { ((px * dx + py * dy) / square).clamp(0.0, 1.0) } else { 0.0 };
        (px - along * dx).hypot(py - along * dy)
    }

    fn drawn(size: Size, places: &[Place], width: f64) -> Vec<Vec<u8>> {
        let mut canvas = Canvas::new(size).unwrap();
        canvas.line(places, width, INK);
        let row = |y| (0..size.w()).map(|x| canvas.pixel(x, y).unwrap().luma()).collect();
        (0..size.h()).map(row).collect()
    }

    #[test]
    fn a_level_line_is_as_sharp_as_a_rectangle() {
        let rows = drawn(Size::new(10, 5), &[(2.0, 2.0), (8.0, 2.0)], 2.0);
        assert_eq!(rows[1][3..7], [255; 4]);
        assert_eq!(rows[2][3..7], [255; 4]);
        assert_eq!((&rows[0][3..7], &rows[3][3..7]), (&[0; 4][..], &[0; 4][..]));
        assert!(rows[1][1] > 0 && rows[1][0] == 0, "round at the end");
    }

    #[test]
    fn a_slanted_line_has_the_same_width_everywhere_and_smooth_edges() {
        let rows = drawn(Size::new(60, 60), &[(5.0, 5.0), (55.0, 40.0)], 3.0);
        let slant = 50_f64.hypot(35.0) / 50.0;
        for x in 12..48 {
            let dark: u32 = rows.iter().map(|row| u32::from(row[x])).sum();
            let wide = f64::from(dark) / 255.0 / slant;
            assert!((wide - 3.0).abs() < 0.12, "{x}: {wide}");
        }
        assert!(rows.iter().flatten().any(|&dark| (60..200).contains(&dark)));
    }

    #[test]
    fn a_corner_is_no_darker_and_a_gap_is_a_gap() {
        let mut canvas = Canvas::new(Size::new(30, 30)).unwrap();
        canvas.line(&[(3.0, 25.0), (15.0, 5.0), (27.0, 25.0)], 1.0, INK);
        let faint = |canvas: &Canvas, x, y| canvas.pixel(x, y).unwrap().luma();
        let before = faint(&canvas, 9, 15);
        let mut twice = Canvas::new(Size::new(30, 30)).unwrap();
        twice.line(&[(3.0, 25.0), (15.0, 5.0), (3.0, 25.0)], 1.0, INK);
        assert_eq!(faint(&twice, 9, 15), before);
        let places = [(2.0, 2.0), (8.0, 2.0), (f64::NAN, 0.0), (14.0, 2.0), (f64::NAN, 0.0)];
        let rows = drawn(Size::new(20, 5), &places, 2.0);
        assert_eq!((rows[1][5], rows[1][10], rows[1][14]), (255, 0, rows[1][13]));
        assert!(rows[1][14] > 100, "one alone is a dot");
    }

    proptest! {
        /// A pixel is as dark as it is near, whichever way the line goes, and in a part of the canvas it is as in all of it.
        #[test]
        fn every_line_is_where_it_should_be(
            places in prop::collection::vec((-50.0..90.0_f64, -50.0..90.0_f64), 1..5),
            width in 0.5..6.0_f64,
            clip in (0..40_i32, 0..40_i32, 1..40_i32, 1..40_i32),
        ) {
            let size = Size::new(40, 40);
            let rows = drawn(size, &places, width);
            let pairs: Vec<(Place, Place)> = if let [only] = places[..] {
                vec![(only, only)]
            } else {
                places.windows(2).map(|pair| (pair[0], pair[1])).collect()
            };
            let clip = Rect::new(clip.0, clip.1, clip.2, clip.3);
            let mut part = Canvas::new(size).unwrap();
            part.clipped(clip, |canvas| canvas.line(&places, width, INK));
            for (y, row) in (0..).zip(&rows) {
                for (x, &dark) in (0..).zip(row) {
                    let middle = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                    let away = pairs.iter().map(|&(from, to)| distance(middle, from, to));
                    let away = away.fold(f64::INFINITY, f64::min);
                    let want = coverage(width / 2.0 + 0.5 - away);
                    prop_assert!(dark.abs_diff(want) <= 1, "{x} {y}: {dark} {want}");
                    let is_in = clip.contains(crate::geom::Point::new(x, y));
                    prop_assert_eq!(part.pixel(x, y).unwrap().luma(), if is_in { dark } else { 0 });
                }
            }
        }

        #[test]
        fn no_number_does_harm(
            places in prop::collection::vec((any::<f64>(), any::<f64>()), 0..5),
            width in any::<f64>(),
        ) {
            let mut canvas = Canvas::new(Size::new(20, 20)).unwrap();
            canvas.line(&places, width, INK);
        }
    }
}
