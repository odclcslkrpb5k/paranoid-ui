//! Where a popup goes.

use paranoid_ui_base::{Rect, Size};

/// Which side of its anchor a popup opens on, if there is room.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Below, or else above: a menu.
    Below,
    /// To the right, or else the left: a menu within a menu.
    Beside,
}

/// The place for a popup of `size` by `anchor`, inside `area`: all in the same coordinates. It is no
/// larger than the area, and covers the anchor only when neither side has room.
pub(crate) fn place(anchor: Rect, size: Size, opens: Side, area: Rect) -> Rect {
    let (w, h) = (size.w().min(area.w()), size.h().min(area.h()));
    let (x, y) = match opens {
        Side::Below => {
            let above = anchor.y().saturating_sub(h);
            let fits = anchor.bottom().saturating_add(h) <= area.bottom();
            (anchor.x(), if fits || above < area.y() { anchor.bottom() } else { above })
        }
        Side::Beside => {
            let left = anchor.x().saturating_sub(w);
            let fits = anchor.right().saturating_add(w) <= area.right();
            (if fits || left < area.x() { anchor.right() } else { left }, anchor.y())
        }
    };
    let x = x.min(area.right().saturating_sub(w)).max(area.x());
    let y = y.min(area.bottom().saturating_sub(h)).max(area.y());
    Rect::new(x, y, w, h)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(100, 0, 1000, 800);

    fn at(x: i32, y: i32, side: Side) -> (i32, i32) {
        let placed = place(Rect::new(x, y, 50, 20), Size::new(200, 300), side, AREA);
        assert_eq!(placed.size(), Size::new(200, 300));
        (placed.x(), placed.y())
    }

    #[test]
    fn a_menu_opens_below_or_above_and_stays_on_the_screen() {
        assert_eq!(at(300, 100, Side::Below), (300, 120));
        assert_eq!(at(300, 700, Side::Below), (300, 400));
        assert_eq!(at(1080, 100, Side::Below), (900, 120));
        assert_eq!(at(20, 100, Side::Below), (100, 120));
    }

    #[test]
    fn a_menu_in_a_menu_opens_to_the_right_or_the_left() {
        assert_eq!(at(300, 100, Side::Beside), (350, 100));
        assert_eq!(at(1000, 100, Side::Beside), (800, 100));
        assert_eq!(at(300, 700, Side::Beside), (350, 500));
    }

    #[test]
    fn a_menu_larger_than_the_screen_is_cut_to_it() {
        let placed = place(Rect::new(300, 400, 9, 9), Size::new(5000, 5000), Side::Below, AREA);
        assert_eq!(placed, AREA);
    }
}
