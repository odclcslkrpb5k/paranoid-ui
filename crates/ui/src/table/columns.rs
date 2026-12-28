//! Where the columns of a table are: how wide, in which order, and which are shown. Distances are from the left edge
//! of the first, wherever the table is scrolled to.

/// The narrowest a column gets, and the widest.
const NARROWEST: i32 = 24;
const WIDEST: i32 = 4000;

/// The widest that a column gets by itself. A long text would push all others out of sight.
const FIT: i32 = 400;

/// This close to a border, the pointer takes hold of it.
const REACH: i64 = 4;

/// A column of a `Table`.
#[derive(Clone, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct TableColumn {
    pub(super) title: String,
    /// As given, dragged, or found to fit. `None` until then.
    width: Option<i32>,
    pub(super) is_right: bool,
    pub(super) sorts: bool,
    pub(super) grows: bool,
    is_hidden: bool,
}

impl TableColumn {
    /// As wide as its title and the first rows shown need, unless `width` says otherwise.
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            width: None,
            is_right: false,
            sorts: false,
            grows: false,
            is_hidden: false,
        }
    }

    /// So many, called A, B and so on to Z, and then AA: as the columns of a spreadsheet are.
    #[must_use]
    pub fn lettered(count: usize) -> Vec<Self> {
        let title = |at: usize| {
            let (mut letters, mut left) = (Vec::new(), at.saturating_add(1));
            while let Some(rest) = left.checked_sub(1) {
                letters.push(u8::try_from(rest % 26).unwrap_or(0).saturating_add(b'A'));
                left = rest / 26;
            }
            letters.iter().rev().copied().map(char::from).collect::<String>()
        };
        (0..count).map(|at| Self::new(title(at))).collect()
    }

    /// In pixels.
    #[must_use]
    pub fn width(mut self, width: i32) -> Self {
        self.width = Some(width.clamp(NARROWEST, WIDEST));
        self
    }

    /// Its cells stand at the right, as numbers should.
    #[must_use]
    pub const fn right(mut self) -> Self {
        self.is_right = true;
        self
    }

    /// A click on its heading sends the message of `Table::on_sort`.
    #[must_use]
    pub const fn sorts(mut self) -> Self {
        self.sorts = true;
        self
    }

    /// Takes the room that the others leave, until the user drags it to a width. Without `width` its title is all it has to
    /// have room for: what is in it is cut before the table scrolls to the side for it.
    #[must_use]
    pub const fn grows(mut self) -> Self {
        self.grows = true;
        self
    }

    /// Not shown, until `Table::show_column` or the user brings it.
    #[must_use]
    pub const fn hidden(mut self) -> Self {
        self.is_hidden = true;
        self
    }
}

/// How the user has arranged a column, to be kept for the next time: `Table::arrangement`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArrangedColumn {
    /// Its number, in the order in which they were given.
    pub column: usize,
    /// `None` where it follows from what is in it.
    pub width: Option<i32>,
    pub is_shown: bool,
}

/// One that is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Placed {
    pub(super) column: usize,
    pub(super) left: i64,
    pub(super) width: i32,
}

impl Placed {
    pub(super) fn right(&self) -> i64 {
        self.left.saturating_add(self.width.into())
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Columns {
    all: Vec<TableColumn>,
    /// Their numbers, as the user has them.
    order: Vec<usize>,
    /// Those shown, from left to right.
    placed: Vec<Placed>,
}

impl Columns {
    pub(super) fn new(all: Vec<TableColumn>) -> Self {
        Self { order: (0..all.len()).collect(), all, placed: Vec::new() }
    }

    pub(super) fn get(&self, column: usize) -> Option<&TableColumn> {
        self.all.get(column)
    }

    pub(super) fn placed(&self) -> &[Placed] {
        &self.placed
    }

    /// Those shown whose width is not known yet.
    pub(super) fn to_fit(&self) -> Vec<usize> {
        let shown = self.order.iter().copied();
        shown
            .filter(|&at| self.get(at).is_some_and(|c| c.width.is_none() && !c.is_hidden))
            .collect()
    }

    /// What is in a column needs this much.
    pub(super) fn fit(&mut self, column: usize, width: i32) {
        self.set_width(column, Some(width.min(FIT)));
    }

    pub(super) fn set_width(&mut self, column: usize, width: Option<i32>) {
        if let Some(column) = self.all.get_mut(column) {
            column.width = width.map(|width| width.clamp(NARROWEST, WIDEST));
        }
    }

    /// The user gives a column a width, or has it found anew with `None`.
    pub(super) fn drag(&mut self, column: usize, width: Option<i32>) {
        self.set_width(column, width);
        if let Some(column) = self.all.get_mut(column) {
            column.grows = false;
        }
    }

    /// Works out where they are, with this much room for all.
    pub(super) fn place(&mut self, room: i32) {
        let shown = |&at: &usize| self.all.get(at).filter(|c| !c.is_hidden).map(|c| (at, c));
        let shown: Vec<_> = self.order.iter().filter_map(shown).collect();
        let widths = shown.iter().map(|(_, column)| i64::from(column.width.unwrap_or(NARROWEST)));
        let mut free = i64::from(room).saturating_sub(widths.sum()).max(0);
        let mut growing = shown.iter().filter(|(_, column)| column.grows).count();
        let mut left = 0_i64;
        let mut placed = Vec::with_capacity(shown.len());
        for (at, column) in shown {
            let mut width = column.width.unwrap_or(NARROWEST);
            if column.grows {
                // Rounded down, so that the last of them takes what is left over.
                let count = i64::try_from(growing).unwrap_or(1);
                let share = free.checked_div(count).unwrap_or(0);
                width = width.saturating_add(i32::try_from(share).unwrap_or(0));
                (free, growing) = (free.saturating_sub(share), growing.saturating_sub(1));
            }
            placed.push(Placed { column: at, left, width });
            left = left.saturating_add(width.into());
        }
        self.placed = placed;
    }

    /// How wide all of them are.
    pub(super) fn length(&self) -> i64 {
        self.placed.last().map_or(0, Placed::right)
    }

    /// The width that it has been given.
    pub(super) fn width(&self, column: usize) -> Option<i32> {
        self.get(column).and_then(|column| column.width)
    }

    /// Those that meet this part.
    pub(super) fn within(&self, from: i64, to: i64) -> impl Iterator<Item = Placed> {
        let meets = move |placed: &Placed| placed.right() > from && placed.left < to;
        self.placed.iter().copied().filter(meets)
    }

    pub(super) fn at(&self, x: i64) -> Option<Placed> {
        self.within(x, x.saturating_add(1)).next()
    }

    /// The column whose right border is there to be taken hold of.
    pub(super) fn border(&self, x: i64) -> Option<Placed> {
        // Of two borders as close as that, the one of the last: a narrow column can be made wide again.
        let is_near = |placed: &&Placed| placed.right().abs_diff(x) <= REACH.unsigned_abs();
        self.placed.iter().rev().find(is_near).copied()
    }

    /// Before which of those shown something let go here would stand.
    pub(super) fn slot(&self, x: i64) -> usize {
        let is_left =
            |placed: &Placed| placed.left.saturating_add(i64::from(placed.width) / 2) <= x;
        self.placed.partition_point(is_left)
    }

    /// Where the line for a slot is.
    pub(super) fn line(&self, slot: usize) -> i64 {
        self.placed.get(slot).map_or_else(|| self.length(), |placed| placed.left)
    }

    /// Puts a column before what is now in that slot. False if that is where it is.
    pub(super) fn bring(&mut self, column: usize, slot: usize) -> bool {
        let now = self.placed.iter().position(|placed| placed.column == column);
        if now.is_none_or(|now| slot == now || slot == now.saturating_add(1)) {
            return false;
        }
        let before = self.placed.get(slot).map(|placed| placed.column);
        self.order.retain(|&at| at != column);
        let shown = before.and_then(|before| self.order.iter().position(|&at| at == before));
        // After the last that is shown, and not after those hidden behind it.
        let last = self.placed.iter().rev().map(|p| p.column).find(|&at| at != column);
        let end = last.and_then(|last| self.order.iter().position(|&at| at == last));
        let end = end.map_or(0, |last| last.saturating_add(1));
        let to = shown.unwrap_or(end).min(self.order.len());
        self.order.splice(to..to, [column]);
        true
    }

    /// Shows a column or hides it, but never the last.
    pub(super) fn show(&mut self, column: usize, is_shown: bool) {
        let others = self.all.iter().enumerate().filter(|(at, c)| *at != column && !c.is_hidden);
        let is_last = others.count() == 0;
        if let Some(column) = self.all.get_mut(column) {
            column.is_hidden = !is_shown && !is_last;
        }
    }

    pub(super) fn is_shown(&self, column: usize) -> bool {
        self.get(column).is_some_and(|column| !column.is_hidden)
    }

    pub(super) fn arrangement(&self) -> Vec<ArrangedColumn> {
        let arranged = |&column: &usize| {
            let of = self.get(column)?;
            Some(ArrangedColumn { column, width: of.width, is_shown: !of.is_hidden })
        };
        self.order.iter().filter_map(arranged).collect()
    }

    /// Those it does not name keep their place after the others: a later version of a program may have more.
    pub(super) fn arrange(&mut self, arranged: &[ArrangedColumn]) {
        let mut order: Vec<usize> = Vec::new();
        for one in arranged {
            if one.column < self.all.len() && !order.contains(&one.column) {
                order.push(one.column);
                self.set_width(one.column, one.width);
            }
        }
        let rest: Vec<usize> =
            self.order.iter().copied().filter(|at| !order.contains(at)).collect();
        order.extend(rest);
        self.order = order;
        for one in arranged {
            self.show(one.column, one.is_shown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn columns(widths: &[i32]) -> Columns {
        let one = |(at, &width): (usize, &i32)| TableColumn::new(at.to_string()).width(width);
        let mut columns = Columns::new(widths.iter().enumerate().map(one).collect());
        columns.place(0);
        columns
    }

    fn shown(columns: &mut Columns) -> Vec<usize> {
        columns.place(0);
        columns.placed().iter().map(|placed| placed.column).collect()
    }

    #[test]
    fn the_room_left_over_goes_to_those_that_grow() {
        let one = |width| TableColumn::new("").width(width);
        let mut all = Columns::new(vec![one(100).grows(), one(50), one(60).grows()]);
        let widths = |all: &mut Columns, room| {
            all.place(room);
            all.placed().iter().map(|placed| placed.width).collect::<Vec<_>>()
        };
        assert_eq!(widths(&mut all, 200), [100, 50, 60], "none is made narrower");
        assert_eq!(widths(&mut all, 311), [150, 50, 111]);
        all.drag(0, Some(120));
        assert_eq!(widths(&mut all, 311), [120, 50, 141], "one that was dragged stays as it is");
        all.drag(1, Some(1));
        assert_eq!(widths(&mut all, 0), [120, NARROWEST, 60]);
    }

    #[test]
    fn letters_go_on_after_z() {
        let all = TableColumn::lettered(703);
        let title = |at: usize| all[at].title.as_str();
        assert_eq!(
            [0, 25, 26, 51, 52, 701, 702].map(title),
            ["A", "Z", "AA", "AZ", "BA", "ZZ", "AAA"]
        );
    }

    #[test]
    fn borders_and_places_are_found() {
        let all = columns(&[100, 24, 60]);
        assert_eq!(all.length(), 184);
        let at = |x| all.at(x).map(|placed| placed.column);
        assert_eq!(
            [-1, 0, 99, 100, 183, 184].map(at),
            [None, Some(0), Some(0), Some(1), Some(2), None]
        );
        let border = |x| all.border(x).map(|placed| placed.column);
        assert_eq!([0, 95, 96, 104, 105].map(border), [None, None, Some(0), Some(0), None]);
        assert_eq!([120, 188, 189].map(border), [Some(1), Some(2), None]);
        assert_eq!([0, 49, 50, 111, 112, 999].map(|x| all.slot(x)), [0, 0, 1, 1, 2, 3]);
        assert_eq!([0, 1, 3].map(|slot| all.line(slot)), [0, 100, 184]);
    }

    #[test]
    fn columns_are_moved_and_hidden_ones_stay_where_they_were() {
        let mut all = columns(&[50, 50, 50, 50]);
        all.show(1, false);
        assert_eq!(shown(&mut all), [0, 2, 3]);
        assert!(all.bring(3, 0));
        assert_eq!(shown(&mut all), [3, 0, 2]);
        assert!(!all.bring(0, 1), "it is there");
        assert!(!all.bring(0, 2), "before the one after it");
        assert!(all.bring(3, 3), "to the end");
        assert_eq!(shown(&mut all), [0, 2, 3]);
        all.show(1, true);
        assert_eq!(shown(&mut all), [0, 1, 2, 3]);
        for column in 0..4 {
            all.show(column, false);
        }
        assert_eq!(shown(&mut all), [3], "one is always there");
    }

    #[test]
    fn what_was_kept_is_as_it_was_and_nonsense_does_no_harm() {
        let mut all = columns(&[50, 60, 70]);
        all.bring(2, 0);
        all.show(0, false);
        let kept = all.arrangement();
        let mut new = columns(&[50, 50, 50, 50]);
        new.arrange(&kept);
        assert_eq!(shown(&mut new), [2, 1, 3], "one that is new comes last");
        assert_eq!(new.width(2), Some(70));
        let wrong = |column, width| ArrangedColumn { column, width: Some(width), is_shown: false };
        new.arrange(&[
            wrong(99, 5),
            wrong(1, i32::MIN),
            wrong(1, 9),
            wrong(0, i32::MAX),
            wrong(2, 0),
            wrong(3, 0),
        ]);
        assert_eq!(shown(&mut new), [3]);
    }
}
