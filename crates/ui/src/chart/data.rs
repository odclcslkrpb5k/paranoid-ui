//! What a chart shows: series of points.

use std::ops::Range;

use paranoid_ui_base::Color;

/// The most points of one series, unless `Chart::keeps` says otherwise.
pub(super) const MOST_POINTS: usize = 100_000;

/// Values of one kind, each at a place along the chart: a time, a number, or the number of a bar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Series {
    pub(super) name: String,
    /// In the order of their places.
    pub(super) points: Vec<(f64, f64)>,
    pub(super) color: Option<Color>,
}

impl Series {
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into(), points: Vec::new(), color: None }
    }

    /// Its points, each with its place and its value, in any order. A value that is no number is a gap in the line. A place that is none is left out.
    #[must_use]
    pub fn points(mut self, points: impl IntoIterator<Item = (f64, f64)>) -> Self {
        self.points = points.into_iter().filter(|point| point.0.is_finite()).collect();
        self.points.sort_by(|one, other| one.0.total_cmp(&other.0));
        self
    }

    /// Values for the bars, from the left.
    #[must_use]
    pub fn values(self, values: impl IntoIterator<Item = f64>) -> Self {
        self.points((0..u32::MAX).map(f64::from).zip(values))
    }

    /// A colour of its own. Without one it has the next of `Theme::series`, which can be told apart on the ground they are on, also by those
    /// who see no red or green.
    #[must_use]
    pub const fn color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn all(&self) -> &[(f64, f64)] {
        &self.points
    }

    /// Adds a point where it belongs, which is the end nearly always.
    pub(super) fn push(&mut self, point: (f64, f64)) {
        if point.0.is_finite() {
            let at = self.points.partition_point(|other| other.0 <= point.0);
            self.points.insert(at, point);
        }
    }

    /// Forgets what is before a place, but for the last point there: the line comes from it. And the oldest, if there are too many.
    pub(super) fn cut(&mut self, before: f64, most: usize) {
        let old = self.points.partition_point(|point| point.0 < before).saturating_sub(1);
        let over = self.points.len().saturating_sub(most);
        self.points.drain(..old.max(over).min(self.points.len()));
    }

    /// Those from one place to another.
    pub(super) fn inside(&self, low: f64, high: f64) -> &[(f64, f64)] {
        let start = self.points.partition_point(|point| point.0 < low);
        let end = self.points.partition_point(|point| point.0 <= high);
        self.points.get(start.min(end)..end).unwrap_or_default()
    }

    /// Those from one place to another, with one more at each side.
    pub(super) fn within(&self, low: f64, high: f64) -> &[(f64, f64)] {
        let range: Range<usize> =
            self.points.partition_point(|point| point.0 < low).saturating_sub(1)
                ..self.points.partition_point(|point| point.0 <= high).saturating_add(1);
        let end = range.end.min(self.points.len());
        self.points.get(range.start.min(end)..end).unwrap_or_default()
    }

    /// The place of a point that is nearest to this.
    pub(super) fn nearest(&self, place: f64) -> Option<f64> {
        let after = self.points.partition_point(|point| point.0 < place);
        let around = [after.checked_sub(1), Some(after)].into_iter().flatten();
        let places = around.filter_map(|at| self.points.get(at)).map(|point| point.0);
        places.min_by(|one, other| (one - place).abs().total_cmp(&(other - place).abs()))
    }

    /// The value at just this place.
    pub(super) fn at(&self, place: f64) -> Option<f64> {
        let at = self.points.partition_point(|point| point.0 < place);
        self.points.get(at).filter(|point| point.0 <= place).map(|point| point.1)
    }
}

/// The least and the largest value, if there is any.
pub(super) fn extent(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    let mut values = points.iter().map(|point| point.1).filter(|value| value.is_finite());
    let first = values.next()?;
    Some(values.fold((first, first), |(low, high), value| (low.min(value), high.max(value))))
}

/// As few points as look the same in columns of pixels: of each column the lowest and the highest, so that a peak is never lost, and the first and the
/// last if there are few.
pub(super) fn thinned(points: impl Iterator<Item = (f64, f64)>) -> Vec<(f64, f64)> {
    type Point = (f64, f64);
    /// Those of a column, each with its number.
    struct Few {
        column: f64,
        first: (usize, Point),
        low: (usize, Point),
        high: (usize, Point),
        last: (usize, Point),
        count: usize,
    }
    /// With more than these a column is a bar from the lowest to the highest, wherever the line comes from.
    const FEW: usize = 8;
    let mut all = Vec::new();
    let mut now: Option<Few> = None;
    let mut out = |few: &mut Option<Few>| {
        if let Some(Few { first, low, high, last, count, .. }) = few.take() {
            let mut some = [first, low, high, last];
            some.sort_unstable_by_key(|one| one.0);
            let mut before = None;
            for (at, point) in some {
                let is_edge = at == low.0 || at == high.0;
                if before != Some(at) && (is_edge || count <= FEW) {
                    all.push(point);
                }
                before = Some(at);
            }
        }
    };
    for (at, point) in points.enumerate() {
        let is_gap = !point.1.is_finite();
        // A gap is a column of its own.
        let one = (at, if is_gap { (f64::NAN, f64::NAN) } else { point });
        let column = point.0.floor();
        let is_same = |few: &&mut Few| !is_gap && few.column.total_cmp(&column).is_eq();
        if let Some(few) = now.as_mut().filter(is_same) {
            if point.1 < few.low.1.1 {
                few.low = one;
            }
            if point.1 > few.high.1.1 {
                few.high = one;
            }
            (few.last, few.count) = (one, few.count.saturating_add(1));
        } else {
            out(&mut now);
            let column = if is_gap { f64::NAN } else { column };
            now = Some(Few { column, first: one, low: one, high: one, last: one, count: 1 });
        }
    }
    out(&mut now);
    all
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn points_are_kept_in_order_and_old_ones_go() {
        let mut series = Series::new("a").points([(3.0, 1.0), (f64::NAN, 2.0), (1.0, 5.0)]);
        series.push((2.0, 7.0));
        series.push((f64::INFINITY, 7.0));
        assert_eq!(series.all(), [(1.0, 5.0), (2.0, 7.0), (3.0, 1.0)]);
        assert_eq!(
            [0.0, 1.4, 1.6, 9.0].map(|at| series.nearest(at)),
            [1.0, 1.0, 2.0, 3.0].map(Some)
        );
        assert_eq!((series.at(2.0), series.at(2.5)), (Some(7.0), None));
        assert_eq!(series.within(2.5, 2.6), [(2.0, 7.0), (3.0, 1.0)], "a line goes through");
        assert_eq!(series.within(5.0, 6.0), [(3.0, 1.0)]);
        series.cut(2.5, 9);
        assert_eq!(series.all(), [(2.0, 7.0), (3.0, 1.0)]);
        series.cut(0.0, 1);
        assert_eq!(series.all(), [(3.0, 1.0)]);
        series.cut(0.0, 0);
        assert_eq!((series.all().len(), series.nearest(1.0)), (0, None));
        assert_eq!(extent(&[(0.0, f64::NAN), (1.0, 4.0), (2.0, -1.0)]), Some((-1.0, 4.0)));
    }

    proptest! {
        #[test]
        fn a_peak_is_never_lost(values in prop::collection::vec(-100.0..100.0_f64, 1..2000)) {
            let points = (0..u32::MAX).map(|n| f64::from(n) / 50.0).zip(values.iter().copied());
            let points: Vec<_> = points.collect();
            let thin = thinned(points.iter().copied());
            let columns = points.len().div_ceil(50);
            prop_assert!(thin.len() <= columns.saturating_mul(4) && thin.is_sorted());
            prop_assert!(thin.iter().all(|point| points.contains(point)));
            for column in points.chunks(50) {
                let inside = |point: &&(f64, f64)| (column[0].0.floor() - point.0.floor()).abs() < 0.5;
                let few: Vec<_> = thin.iter().filter(inside).copied().collect();
                prop_assert_eq!(extent(&few), extent(column));
                let ends = (few.first(), few.last()) == (column.first(), column.last());
                prop_assert!(ends || column.len() > 8);
            }
        }
    }
}
