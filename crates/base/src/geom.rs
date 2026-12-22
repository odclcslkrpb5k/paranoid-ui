//! Points, sizes and rectangles in whole pixels. Every operation saturates, so geometry built
//! from hostile or absurd numbers is clipped at the edge of the world instead of wrapping.

/// The world's edge, in each direction from the origin. X11 ends at 32,767; this is far beyond
/// it, and low enough that the sum or difference of any two edges fits `i32` exactly.
const EDGE: i32 = 1 << 29;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    #[must_use]
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

/// A size, never negative.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    w: i32,
    h: i32,
}

impl Size {
    /// A negative side becomes 0.
    #[must_use]
    pub const fn new(w: i32, h: i32) -> Self {
        Self { w: if w < 0 { 0 } else { w }, h: if h < 0 { 0 } else { h } }
    }

    #[must_use]
    pub const fn w(self) -> i32 {
        self.w
    }

    #[must_use]
    pub const fn h(self) -> i32 {
        self.h
    }

    /// This size with `by` more on every side.
    #[must_use]
    pub const fn grow(self, by: i32) -> Self {
        let both = by.saturating_mul(2);
        Self::new(self.w.saturating_add(both), self.h.saturating_add(both))
    }

    /// The smallest size that holds both.
    #[must_use]
    pub fn max(self, other: Self) -> Self {
        Self { w: self.w.max(other.w), h: self.h.max(other.h) }
    }
}

/// A rectangle whose sides are never negative, and whose edges are all inside the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    x: i32,
    y: i32,
    size: Size,
}

impl Rect {
    #[must_use]
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        let (left, right) = (inside(x), inside(x.saturating_add(w)));
        let (top, bottom) = (inside(y), inside(y.saturating_add(h)));
        let size = Size::new(right.saturating_sub(left), bottom.saturating_sub(top));
        Self { x: left, y: top, size }
    }

    /// The rectangle of this size at the origin.
    #[must_use]
    pub const fn of(size: Size) -> Self {
        Self::new(0, 0, size.w, size.h)
    }

    #[must_use]
    pub const fn x(self) -> i32 {
        self.x
    }

    #[must_use]
    pub const fn y(self) -> i32 {
        self.y
    }

    #[must_use]
    pub const fn w(self) -> i32 {
        self.size.w
    }

    #[must_use]
    pub const fn h(self) -> i32 {
        self.size.h
    }

    /// The first column to the right of the rectangle.
    #[must_use]
    pub const fn right(self) -> i32 {
        self.x.saturating_add(self.size.w)
    }

    /// The first row below the rectangle.
    #[must_use]
    pub const fn bottom(self) -> i32 {
        self.y.saturating_add(self.size.h)
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.size.w == 0 || self.size.h == 0
    }

    #[must_use]
    pub const fn contains(self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.right() && p.y < self.bottom()
    }

    /// What both cover; empty when they do not meet.
    #[must_use]
    pub fn intersect(self, other: Self) -> Self {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let w = self.right().min(other.right()).saturating_sub(x);
        let h = self.bottom().min(other.bottom()).saturating_sub(y);
        Self::new(x, y, w, h)
    }

    /// The smallest rectangle holding both. An empty one adds nothing.
    #[must_use]
    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        let (x, y) = (self.x.min(other.x), self.y.min(other.y));
        let w = self.right().max(other.right()).saturating_sub(x);
        let h = self.bottom().max(other.bottom()).saturating_sub(y);
        Self::new(x, y, w, h)
    }

    /// The rectangle with `by` taken off every side.
    #[must_use]
    pub const fn inset(self, by: i32) -> Self {
        let both = by.saturating_mul(2);
        Self::new(
            self.x.saturating_add(by),
            self.y.saturating_add(by),
            self.size.w.saturating_sub(both),
            self.size.h.saturating_sub(both),
        )
    }

    /// The rectangle moved.
    #[must_use]
    pub const fn moved(self, x: i32, y: i32) -> Self {
        Self::new(self.x.saturating_add(x), self.y.saturating_add(y), self.size.w, self.size.h)
    }

    #[must_use]
    pub const fn size(self) -> Size {
        self.size
    }

    /// The rectangle without its first `by` columns.
    #[must_use]
    pub const fn skip_left(self, by: i32) -> Self {
        Self::new(self.x.saturating_add(by), self.y, self.size.w.saturating_sub(by), self.size.h)
    }

    /// The rectangle without its first `by` rows.
    #[must_use]
    pub const fn skip_top(self, by: i32) -> Self {
        Self::new(self.x, self.y.saturating_add(by), self.size.w, self.size.h.saturating_sub(by))
    }

    /// Where something `h` tall starts to stand in the middle.
    #[must_use]
    pub const fn middle(self, h: i32) -> i32 {
        self.y.saturating_add(self.size.h.saturating_sub(h) / 2)
    }

    /// Where something `w` wide starts to stand in the centre.
    #[must_use]
    pub const fn center(self, w: i32) -> i32 {
        self.x.saturating_add(self.size.w.saturating_sub(w) / 2)
    }
}

/// The nearest place inside the world.
const fn inside(at: i32) -> i32 {
    if at > EDGE {
        EDGE
    } else if at < -EDGE {
        -EDGE
    } else {
        at
    }
}
