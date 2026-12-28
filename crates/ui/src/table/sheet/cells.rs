//! Which cells of a sheet are selected.

use std::ops::Range;

/// The most ranges at once. Nobody makes so many by hand, and each is looked through for every cell drawn.
const MOST: usize = 1000;

/// Cells that form a rectangle.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellRange {
    pub rows: Range<usize>,
    pub columns: Range<usize>,
}

/// A row and a column.
pub(super) type Cell = (usize, usize);

impl CellRange {
    #[must_use]
    pub fn new(rows: Range<usize>, columns: Range<usize>) -> Self {
        Self { rows, columns }
    }

    /// That between two cells, whichever way they lie, with both.
    #[must_use]
    pub fn between(one: (usize, usize), other: (usize, usize)) -> Self {
        let both = |one: usize, other: usize| one.min(other)..one.max(other).saturating_add(1);
        Self::new(both(one.0, other.0), both(one.1, other.1))
    }

    #[must_use]
    pub fn has(&self, row: usize, column: usize) -> bool {
        self.rows.contains(&row) && self.columns.contains(&column)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty() || self.columns.is_empty()
    }

    /// How many cells it has.
    #[must_use]
    pub fn count(&self) -> usize {
        self.rows.len().saturating_mul(self.columns.len())
    }

    fn cut(&self, (rows, columns): Cell) -> Self {
        let within = |range: &Range<usize>, end: usize| range.start.min(end)..range.end.min(end);
        Self::new(within(&self.rows, rows), within(&self.columns, columns))
    }
}

/// What the newest range is made of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum By {
    #[default]
    Cells,
    Rows,
    Columns,
    /// Every cell there is, wherever the keyboard is.
    All,
}

/// The selected cells, and the one that is typed in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Selected {
    /// All but the newest.
    older: Vec<CellRange>,
    /// Where the newest began, and its other end. The keyboard types in the first.
    cursor: Cell,
    head: Cell,
    by: By,
    /// How many rows and columns there are.
    size: Cell,
}

impl Selected {
    pub(super) const fn cursor(&self) -> Cell {
        self.cursor
    }

    /// The end that Shift and an arrow move.
    pub(super) const fn head(&self) -> Cell {
        self.head
    }

    pub(super) fn newest(&self) -> CellRange {
        let range = CellRange::between(self.cursor, self.head);
        match self.by {
            By::Cells => range,
            By::Rows => CellRange::new(range.rows, 0..self.size.1),
            By::Columns => CellRange::new(0..self.size.0, range.columns),
            By::All => CellRange::new(0..self.size.0, 0..self.size.1),
        }
        .cut(self.size)
    }

    pub(super) fn ranges(&self) -> impl Iterator<Item = CellRange> {
        self.older.iter().cloned().chain([self.newest()]).filter(|range| !range.is_empty())
    }

    /// Whether it is one cell and no more.
    pub(super) fn is_single(&self) -> bool {
        self.older.is_empty() && self.newest().count() <= 1
    }

    pub(super) fn is_one_range(&self) -> bool {
        self.older.is_empty()
    }

    /// Whether every cell of a row is selected.
    pub(super) fn has_row(&self, row: usize) -> bool {
        self.ranges().any(|range| range.rows.contains(&row) && range.columns == (0..self.size.1))
    }

    pub(super) fn has_column(&self, column: usize) -> bool {
        self.ranges().any(|range| range.columns.contains(&column) && range.rows == (0..self.size.0))
    }

    fn within(&self, (row, column): Cell) -> Cell {
        let (rows, columns) = self.size;
        (row.min(rows.saturating_sub(1)), column.min(columns.saturating_sub(1)))
    }

    /// Selects a cell, or the row or the column that it is in, and nothing else.
    pub(super) fn go(&mut self, cell: Cell, by: By) {
        self.older.clear();
        self.begin(cell, by);
    }

    fn begin(&mut self, cell: Cell, by: By) {
        let cell = self.within(cell);
        (self.cursor, self.head, self.by) = (cell, cell, by);
    }

    /// Selects it beside what is selected.
    pub(super) fn add(&mut self, cell: Cell, by: By) {
        if self.older.len() < MOST {
            self.older.push(self.newest());
        }
        self.begin(cell, by);
    }

    /// The same for whole rows or columns, whatever the newest was made of.
    pub(super) fn extend_by(&mut self, cell: Cell, by: By) {
        self.by = by;
        self.extend(cell);
    }

    /// Moves the other end of the newest there.
    pub(super) fn extend(&mut self, cell: Cell) {
        if self.by == By::All {
            self.by = By::Cells;
        }
        self.head = self.within(cell);
    }

    /// Selects a range, which begins at its first cell.
    pub(super) fn set(&mut self, range: &CellRange) {
        self.go((range.rows.start, range.columns.start), By::Cells);
        let last = |range: &Range<usize>| range.end.saturating_sub(1).max(range.start);
        self.extend((last(&range.rows), last(&range.columns)));
    }

    /// Everything. The keyboard stays where it is.
    pub(super) fn all(&mut self) {
        self.go(self.cursor, By::All);
    }

    /// There are so many rows and columns now.
    pub(super) fn resize(&mut self, size: Cell) {
        if self.size == size {
            return;
        }
        // What was all of a row or a column still is.
        let old = self.size;
        self.size = size;
        let grown = |range: &CellRange| {
            let is_all = |part: &Range<usize>, count: usize| count > 0 && *part == (0..count);
            let rows = if is_all(&range.rows, old.0) { 0..size.0 } else { range.rows.clone() };
            let columns =
                if is_all(&range.columns, old.1) { 0..size.1 } else { range.columns.clone() };
            CellRange::new(rows, columns).cut(size)
        };
        self.older = self.older.iter().map(grown).filter(|range| !range.is_empty()).collect();
        (self.cursor, self.head) = (self.within(self.cursor), self.within(self.head));
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn selected(rows: usize, columns: usize) -> Selected {
        let mut selected = Selected::default();
        selected.resize((rows, columns));
        selected
    }

    fn all(selected: &Selected) -> Vec<CellRange> {
        selected.ranges().collect()
    }

    #[test]
    fn a_range_has_both_its_ends_and_the_keyboard_stays_at_the_first() {
        let mut s = selected(10, 5);
        s.go((4, 3), By::Cells);
        s.extend((2, 1));
        assert_eq!(all(&s), [CellRange::new(2..5, 1..4)]);
        assert_eq!((s.cursor(), s.head(), s.newest().count()), ((4, 3), (2, 1), 9));
        s.extend((99, 99));
        assert_eq!(all(&s), [CellRange::new(4..10, 3..5)], "no further than there are cells");
        s.add((0, 0), By::Cells);
        assert_eq!(all(&s), [CellRange::new(4..10, 3..5), CellRange::new(0..1, 0..1)]);
        assert!(!s.is_one_range() && !s.is_single());
        s.go((1, 1), By::Cells);
        assert!(s.is_single());
    }

    #[test]
    fn rows_and_columns_are_selected_as_wholes_and_stay_so() {
        let mut s = selected(10, 5);
        s.go((2, 1), By::Rows);
        s.extend((4, 3));
        assert_eq!(all(&s), [CellRange::new(2..5, 0..5)]);
        assert!(s.has_row(3) && !s.has_row(5) && !s.has_column(1));
        s.add((0, 1), By::Columns);
        assert!(s.has_column(1) && s.has_row(3));
        // Rows and columns come: they still are wholes.
        s.resize((20, 6));
        assert_eq!(all(&s), [CellRange::new(2..5, 0..6), CellRange::new(0..20, 1..2)]);
        s.resize((3, 1));
        assert_eq!(all(&s), [CellRange::new(2..3, 0..1), CellRange::new(0..3, 0..1)]);
        s.resize((0, 0));
        assert_eq!(all(&s), []);
        s.all();
        assert_eq!((all(&s), s.cursor()), (vec![], (0, 0)));
        s.resize((3, 3));
        s.go((1, 2), By::Cells);
        s.all();
        assert_eq!(s.cursor(), (1, 2), "nothing moves");
        assert!(s.has_row(2) && s.has_column(0) && s.is_one_range());
        s.extend((1, 1));
        assert_eq!(all(&s), [CellRange::new(1..2, 1..3)], "from the keyboard on");
    }

    proptest! {
        #[test]
        fn nothing_selected_is_outside(
            steps in prop::collection::vec((0..6_u8, 0..12_usize, 0..12_usize), 0..40),
        ) {
            let mut s = selected(7, 5);
            for (kind, a, b) in steps {
                match kind {
                    0 => s.go((a, b), By::Cells),
                    1 => s.add((a, b), By::Rows),
                    2 => s.add((a, b), By::Columns),
                    3 => s.extend((a, b)),
                    4 => s.all(),
                    _ => s.resize((a, b)),
                }
                let (rows, columns) = s.size;
                prop_assert!(s.cursor.0 < rows.max(1) && s.cursor.1 < columns.max(1));
                for range in s.ranges() {
                    prop_assert!(range.rows.end <= rows && range.columns.end <= columns);
                    prop_assert!(!range.is_empty());
                }
                prop_assert_eq!(s.ranges().count() == 0, rows == 0 || columns == 0);
            }
        }
    }
}
