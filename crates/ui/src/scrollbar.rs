//! A scrollbar: an arrow at each end, and between them a trough with a shuttle in it. It holds no
//! position of its own.

use paranoid_ui_base::{Canvas, Color, Point, Rect};

use crate::theme::Theme;
use crate::view::{Axis, Scroll};

#[derive(Clone, Copy, Debug)]
pub(crate) struct Bar {
    pub(crate) rect: Rect,
    pub(crate) scroll: Scroll,
}

/// What can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    /// The arrows, up or left and down or right.
    Back,
    Forward,
    /// The trough on either side of the shuttle.
    PageBack,
    PageForward,
    /// The shuttle, held this far from its start.
    Shuttle {
        grab: i32,
    },
}

/// Where the parts are, as distances along the bar from its start.
#[derive(Clone, Copy, Debug)]
struct Places {
    /// The length of each arrow, and so where the trough starts.
    arrow: i32,
    trough: i32,
    /// From the start of the bar.
    shuttle: i32,
    shuttle_length: i32,
}

impl Bar {
    const fn along(&self, at: Point) -> i32 {
        match self.scroll.axis {
            Axis::Horizontal => at.x.saturating_sub(self.rect.x()),
            Axis::Vertical => at.y.saturating_sub(self.rect.y()),
        }
    }

    const fn sides(&self) -> (i32, i32) {
        match self.scroll.axis {
            Axis::Horizontal => (self.rect.w(), self.rect.h()),
            Axis::Vertical => (self.rect.h(), self.rect.w()),
        }
    }

    fn places(&self) -> Places {
        let (length, thickness) = self.sides();
        // In a bar too short for square arrows, each part gets a third.
        let arrow = thickness.min(length / 3);
        let trough = length.saturating_sub(arrow.saturating_mul(2));
        let shown = share(trough, self.scroll.page, self.scroll.length);
        let shuttle_length = shown.max(thickness).min(trough);
        let travel = trough.saturating_sub(shuttle_length);
        let position = self.scroll.clamp(self.scroll.position);
        let shuttle = arrow.saturating_add(share(travel, position, self.scroll.end()));
        Places { arrow, trough, shuttle, shuttle_length }
    }

    pub(crate) fn part(&self, at: Point) -> Option<Part> {
        if !self.rect.contains(at) {
            return None;
        }
        let (at, places) = (self.along(at), self.places());
        let grab = at.saturating_sub(places.shuttle);
        Some(if at < places.arrow {
            Part::Back
        } else if at >= places.arrow.saturating_add(places.trough) {
            Part::Forward
        } else if grab < 0 {
            Part::PageBack
        } else if grab >= places.shuttle_length {
            Part::PageForward
        } else {
            Part::Shuttle { grab }
        })
    }

    /// Where a press on `part`, with the pointer now at `at`, scrolls to.
    pub(crate) fn target(&self, part: Part, at: Point) -> i64 {
        let Scroll { position, step, page, .. } = self.scroll;
        let position = self.scroll.clamp(position);
        self.scroll.clamp(match part {
            Part::Back => position.saturating_sub(step),
            Part::Forward => position.saturating_add(step),
            Part::PageBack => position.saturating_sub(page),
            Part::PageForward => position.saturating_add(page),
            Part::Shuttle { grab } => {
                let places = self.places();
                let moved = self.along(at).saturating_sub(grab).saturating_sub(places.arrow).max(0);
                let travel = places.trough.saturating_sub(places.shuttle_length);
                let far = i64::from(moved).saturating_mul(self.scroll.end());
                far.checked_div(travel.into()).unwrap_or(0)
            }
        })
    }

    fn piece(&self, start: i32, length: i32) -> Rect {
        match self.scroll.axis {
            Axis::Horizontal => {
                let x = self.rect.x().saturating_add(start);
                Rect::new(x, self.rect.y(), length, self.rect.h())
            }
            Axis::Vertical => {
                let y = self.rect.y().saturating_add(start);
                Rect::new(self.rect.x(), y, self.rect.w(), length)
            }
        }
    }

    pub(crate) fn paint(&self, canvas: &mut Canvas, theme: &Theme, held: Option<Part>, on: bool) {
        let places = self.places();
        canvas.fill(self.rect, theme.trough);
        let end = places.arrow.saturating_add(places.trough);
        let is_shuttle = matches!(held, Some(Part::Shuttle { .. }));
        for (start, length, is_held) in [
            (0, places.arrow, held == Some(Part::Back)),
            (places.shuttle, places.shuttle_length, is_shuttle),
            (end, places.arrow, held == Some(Part::Forward)),
        ] {
            let piece = self.piece(start, length);
            let (fill, edges) =
                if is_held { (theme.active, theme.sunken()) } else { (theme.face, theme.raised()) };
            canvas.fill(piece, fill);
            canvas.thick_bevel(piece, edges, theme.bevel);
        }
        let color = if on { theme.text } else { theme.text_disabled };
        arrow(canvas, self.piece(0, places.arrow), self.scroll.axis, false, color);
        arrow(canvas, self.piece(end, places.arrow), self.scroll.axis, true, color);
    }
}

/// `whole` times `part` over `all`, for a part that is no more than all.
fn share(whole: i32, part: i64, all: i64) -> i32 {
    let share = i64::from(whole).saturating_mul(part.max(0)).checked_div(all).unwrap_or(0);
    i32::try_from(share).unwrap_or(whole).min(whole)
}

/// A solid triangle in the middle of `rect`, a third of it deep.
pub(crate) fn arrow(canvas: &mut Canvas, rect: Rect, axis: Axis, forward: bool, color: Color) {
    let depth = rect.w().min(rect.h()) / 3;
    for row in 0..depth {
        // From the point to the base.
        let far = if forward { depth.saturating_sub(row).saturating_sub(1) } else { row };
        let half = row;
        let width = half.saturating_mul(2).saturating_add(1);
        canvas.fill(
            match axis {
                Axis::Vertical => {
                    let y = rect.middle(depth).saturating_add(far);
                    Rect::new(rect.center(1).saturating_sub(half), y, width, 1)
                }
                Axis::Horizontal => {
                    let x = rect.center(depth).saturating_add(far);
                    Rect::new(x, rect.middle(1).saturating_sub(half), 1, width)
                }
            },
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn bar(length: i32, scroll: Scroll) -> Bar {
        Bar { rect: Rect::new(100, 50, 15, length), scroll }
    }

    fn at(y: i32) -> Point {
        Point::new(107, y)
    }

    const ROWS: Scroll =
        Scroll { axis: Axis::Vertical, length: 1000, page: 100, position: 0, step: 20 };

    #[test]
    fn the_parts_lie_in_order_and_scroll_by_their_amounts() {
        // 230 long: arrows of 15, a trough of 200, a shuttle of a tenth.
        let bar = bar(230, Scroll { position: 450, ..ROWS });
        let parts = [51, 66, 160, 200, 279].map(|y| bar.part(at(y)).unwrap());
        let [back, page_back, shuttle, page_forward, forward] = parts;
        assert_eq!([back, page_back], [Part::Back, Part::PageBack]);
        assert_eq!([page_forward, forward], [Part::PageForward, Part::Forward]);
        assert_eq!(shuttle, Part::Shuttle { grab: 160 - 50 - 15 - 90 });
        let targets = parts.map(|part| bar.target(part, at(160)));
        assert_eq!(targets, [430, 350, 450, 550, 470]);
        assert_eq!(bar.part(Point::new(99, 60)), None);
    }

    #[test]
    fn the_shuttle_reaches_both_ends_and_stops_there() {
        let bar = bar(230, ROWS);
        let held = Part::Shuttle { grab: 3 };
        assert_eq!(bar.target(held, at(50 + 15 + 3)), 0);
        assert_eq!(bar.target(held, at(50 + 15 + 3 + 180)), 900);
        assert_eq!(bar.target(held, at(-9000)), 0);
        assert_eq!(bar.target(held, at(9000)), 900);
    }

    proptest! {
        #[test]
        fn no_numbers_break_it(
            length in 0..400_i32,
            all in any::<i64>(),
            page in any::<i64>(),
            position in any::<i64>(),
            step in any::<i64>(),
            y in any::<i32>(),
        ) {
            let scroll = Scroll { axis: Axis::Vertical, length: all, page, position, step };
            let bar = bar(length, scroll);
            let places = bar.places();
            prop_assert!(places.shuttle >= places.arrow);
            let end = places.arrow.saturating_add(places.trough);
            prop_assert!(places.shuttle.saturating_add(places.shuttle_length) <= end);
            if let Some(part) = bar.part(at(y)) {
                let target = bar.target(part, at(y));
                prop_assert!((0..=scroll.end()).contains(&target));
            }
        }
    }
}
