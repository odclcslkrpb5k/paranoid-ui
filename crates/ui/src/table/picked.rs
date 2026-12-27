//! Which of very many rows are selected: as ranges, so that all of a million are one.

use std::ops::Range;

/// Rows, as ranges in order that neither meet nor are empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Picked(Vec<Range<usize>>);

impl Picked {
    /// Those from one to another, whichever comes first.
    pub(super) fn between(one: usize, other: usize) -> Self {
        Self::of(one.min(other)..one.max(other).saturating_add(1))
    }

    pub(super) fn of(rows: Range<usize>) -> Self {
        Self(if rows.is_empty() { Vec::new() } else { vec![rows] })
    }

    /// Of rows in any order.
    pub(super) fn from_rows(mut rows: Vec<usize>) -> Self {
        rows.sort_unstable();
        let mut ranges: Vec<Range<usize>> = Vec::new();
        for row in rows {
            let end = row.saturating_add(1);
            match ranges.last_mut() {
                Some(last) if last.end >= row => last.end = last.end.max(end),
                _ => ranges.push(row..end),
            }
        }
        Self(ranges)
    }

    pub(super) fn has(&self, row: usize) -> bool {
        let after = self.0.partition_point(|range| range.end <= row);
        self.0.get(after).is_some_and(|range| range.contains(&row))
    }

    /// Takes a row in, or out if it is there.
    pub(super) fn turn(&mut self, row: usize) {
        let at = self.0.partition_point(|range| range.end <= row);
        let after = row.saturating_add(1);
        if let Some(range) = self.0.get(at).filter(|range| range.contains(&row)).cloned() {
            let parts = [range.start..row, after..range.end];
            self.0.splice(at..=at, parts.into_iter().filter(|part| !part.is_empty()));
            return;
        }
        let meets_before =
            at.checked_sub(1).filter(|&at| self.0.get(at).is_some_and(|range| range.end == row));
        let meets_after = self.0.get(at).filter(|range| range.start == after).map(|r| r.end);
        let start = meets_before.and_then(|at| self.0.get(at)).map_or(row, |range| range.start);
        let first = meets_before.unwrap_or(at);
        let last = if meets_after.is_some() { at.saturating_add(1) } else { at };
        self.0.splice(first..last, std::iter::once(start..meets_after.unwrap_or(after)));
    }

    /// Without those from this row on.
    pub(super) fn cut(&mut self, end: usize) {
        self.0.retain(|range| range.start < end);
        if let Some(last) = self.0.last_mut() {
            last.end = last.end.min(end);
        }
    }

    pub(super) fn ranges(&self) -> &[Range<usize>] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::*;

    fn rows(picked: &Picked) -> Vec<usize> {
        picked.0.iter().cloned().flatten().collect()
    }

    #[test]
    fn all_of_a_million_are_one_range() {
        let mut all = Picked::of(0..1_000_000);
        assert!(all.has(999_999) && !all.has(1_000_000));
        all.turn(5);
        assert_eq!(all.ranges(), [0..5, 6..1_000_000]);
        all.turn(5);
        assert_eq!(all, Picked::of(0..1_000_000));
        assert_eq!(Picked::between(7, 4), Picked::of(4..8));
        assert_eq!(Picked::of(3..3).ranges(), []);
    }

    proptest! {
        #[test]
        fn it_is_a_set_of_rows(turns in prop::collection::vec(0..12_usize, 0..40), end in 0..14_usize) {
            let (mut picked, mut wanted) = (Picked::default(), BTreeSet::new());
            for row in turns {
                picked.turn(row);
                if !wanted.remove(&row) {
                    wanted.insert(row);
                }
                prop_assert_eq!(rows(&picked), wanted.iter().copied().collect::<Vec<_>>());
                prop_assert!(picked.0.windows(2).all(|two| two[0].end < two[1].start));
                prop_assert!((0..12).all(|row| picked.has(row) == wanted.contains(&row)));
            }
            let mut twice: Vec<usize> = wanted.iter().chain(&wanted).copied().collect();
            twice.reverse();
            prop_assert_eq!(&Picked::from_rows(twice), &picked);
            picked.cut(end);
            prop_assert_eq!(rows(&picked), wanted.range(..end).copied().collect::<Vec<_>>());
        }
    }
}
