//! The order in which a table that sorts by itself shows its rows.

use std::borrow::Cow;
use std::cmp::Ordering;

use super::TableData;

/// What a row is sorted by in a column: `TableData::sort_key`. Rows without anything come last, whichever way round.
#[derive(Clone, Debug, PartialEq)]
pub enum SortKey<'a> {
    /// As people sort: large letters are as small ones, and numbers in a text count as numbers, so that "File 9" comes
    /// before "File 10".
    Text(Cow<'a, str>),
    Integer(i64),
    /// One that is not a number is as nothing.
    Number(f64),
    Nothing,
}

/// The same, ready to be compared. A column should have one kind; if it has several, each is on its own.
#[derive(Clone, Debug)]
enum Ready {
    Integer(i64),
    Number(f64),
    Text(Vec<u8>),
}

impl Ready {
    fn new(key: SortKey<'_>) -> Option<Self> {
        match key {
            SortKey::Text(text) => Some(Self::Text(as_people_sort(&text))),
            SortKey::Integer(number) => Some(Self::Integer(number)),
            SortKey::Number(number) => (!number.is_nan()).then_some(Self::Number(number)),
            SortKey::Nothing => None,
        }
    }

    const fn kind(&self) -> u8 {
        match self {
            Self::Integer(_) => 0,
            Self::Number(_) => 1,
            Self::Text(_) => 2,
        }
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Integer(a), Self::Integer(b)) => a.cmp(b),
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            _ => self.kind().cmp(&other.kind()),
        }
    }
}

/// Bytes whose order is the one in which people sort the texts. Letters are in the order of Unicode, whose UTF-8 has it too.
fn as_people_sort(text: &str) -> Vec<u8> {
    /// Before a number, which comes before all else: then how many digits it has, and these.
    const NUMBER: u8 = 0;
    /// Before a character that could be taken for one of these two signs.
    const ESCAPE: u8 = 1;
    let mut bytes = Vec::with_capacity(text.len().saturating_add(8));
    let mut rest = text;
    while let Some(first) = rest.chars().next() {
        if first.is_ascii_digit() {
            let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
            let (number, after) = rest.split_at_checked(end).unwrap_or((rest, ""));
            let digits = number.trim_start_matches('0');
            bytes.push(NUMBER);
            bytes.extend(u32::try_from(digits.len()).unwrap_or(u32::MAX).to_be_bytes());
            bytes.extend(digits.as_bytes());
            rest = after;
            continue;
        }
        for small in first.to_lowercase() {
            if small <= char::from(ESCAPE) {
                bytes.push(ESCAPE);
            }
            bytes.extend(small.encode_utf8(&mut [0; 4]).as_bytes());
        }
        rest = rest.get(first.len_utf8()..).unwrap_or_default();
    }
    bytes
}

/// Things in the order of their keys, from the largest down if that is said. Those that are alike stay as they were.
pub(super) fn sorted<'a, T>(
    things: impl Iterator<Item = (T, SortKey<'a>)>,
    is_down: bool,
) -> Vec<T> {
    let mut all: Vec<(T, Option<Ready>)> =
        things.map(|(thing, key)| (thing, Ready::new(key))).collect();
    all.sort_by(|(_, a), (_, b)| match (a, b) {
        (Some(a), Some(b)) if is_down => b.compare(a),
        (Some(a), Some(b)) => a.compare(b),
        // Nothing comes last.
        (a, b) => a.is_none().cmp(&b.is_none()),
    });
    all.into_iter().map(|(thing, _)| thing).collect()
}

/// Which row is in which place, and the other way round.
#[derive(Clone, Debug, Default)]
pub(super) struct Order {
    rows: Vec<usize>,
    places: Vec<usize>,
}

impl Order {
    /// Sorts by a column. Rows that are alike in it stay in the order in which the data has them.
    pub(super) fn new(data: &impl TableData, column: usize, is_down: bool) -> Self {
        let keys = (0..data.rows()).map(|row| (row, data.sort_key(row, column)));
        let rows: Vec<usize> = sorted(keys, is_down);
        let mut places = vec![0; rows.len()];
        for (place, &row) in rows.iter().enumerate() {
            if let Some(slot) = places.get_mut(row) {
                *slot = place;
            }
        }
        Self { rows, places }
    }

    pub(super) fn row(&self, place: usize) -> Option<usize> {
        self.rows.get(place).copied()
    }

    pub(super) fn place(&self, row: usize) -> Option<usize> {
        self.places.get(row).copied()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::TableCell;
    use super::*;

    struct Texts(Vec<&'static str>);

    impl TableData for Texts {
        fn rows(&self) -> usize {
            self.0.len()
        }

        fn cell(&self, row: usize, _column: usize) -> TableCell<'_> {
            self.0.get(row).copied().unwrap_or_default().into()
        }
    }

    struct Keys(Vec<SortKey<'static>>);

    impl TableData for Keys {
        fn rows(&self) -> usize {
            self.0.len()
        }

        fn cell(&self, _row: usize, _column: usize) -> TableCell<'_> {
            TableCell::default()
        }

        fn sort_key(&self, row: usize, _column: usize) -> SortKey<'_> {
            self.0.get(row).cloned().unwrap_or(SortKey::Nothing)
        }
    }

    #[test]
    fn texts_are_sorted_as_people_do() {
        let texts = Texts(vec![
            "File 10",
            "file 9",
            "",
            "Zoo",
            "ant",
            "File 010",
            "9",
            "\u{c4}pfel",
            "File",
        ]);
        let sorted = |is_down| {
            let order = Order::new(&texts, 0, is_down);
            let rows = order.rows.iter().map(|&row| texts.0[row]).collect::<Vec<_>>();
            assert!((0..rows.len()).all(|row| order.row(order.place(row).unwrap()) == Some(row)));
            rows
        };
        // "File 10" and "File 010" are alike, and stay in the order of the data.
        let up = ["9", "ant", "File", "file 9", "File 10", "File 010", "Zoo", "\u{c4}pfel"];
        assert_eq!(sorted(false), [&up[..], &[""]].concat(), "an empty one is nothing");
        let down = ["\u{c4}pfel", "Zoo", "File 10", "File 010", "file 9", "File", "ant", "9", ""];
        assert_eq!(sorted(true), down, "and last this way too");
    }

    #[test]
    fn what_is_alike_stays_in_the_order_of_the_data() {
        use SortKey::{Integer, Nothing, Number, Text};
        let keys = Keys(vec![
            Number(1.5),
            Nothing,
            Number(-2.0),
            Number(1.5),
            Number(f64::NAN),
            Number(1e300),
        ]);
        assert_eq!(Order::new(&keys, 0, false).rows, [2, 0, 3, 5, 1, 4]);
        assert_eq!(Order::new(&keys, 0, true).rows, [5, 0, 3, 2, 1, 4]);
        let keys = Keys(vec![Text("1".into()), Integer(i64::MAX), Number(0.0), Integer(i64::MIN)]);
        assert_eq!(Order::new(&keys, 0, false).rows, [3, 1, 2, 0], "each kind on its own");
        assert_eq!(Order::new(&Keys(vec![]), 0, false).rows, []);
    }

    /// The slow way: parts of a text, where a number comes before all else.
    fn parts(text: &str) -> Vec<Result<u128, char>> {
        let mut parts: Vec<Result<u128, char>> = Vec::new();
        for c in text.chars() {
            match (c.to_digit(10), parts.last_mut()) {
                (Some(digit), Some(Ok(number))) => {
                    *number = number.saturating_mul(10).saturating_add(digit.into());
                }
                (Some(digit), _) => parts.push(Ok(digit.into())),
                (None, _) => parts.extend(c.to_lowercase().map(Err)),
            }
        }
        parts
    }

    proptest! {
        #[test]
        fn bytes_have_the_order_of_what_people_read(
            a in "[aAbB0019 .\u{0}\u{1}\u{2}\u{130}\u{df}\u{4e2d}-]{0,8}",
            b in "[aAbB0019 .\u{0}\u{1}\u{2}\u{130}\u{df}\u{4e2d}-]{0,8}",
        ) {
            prop_assert_eq!(as_people_sort(&a).cmp(&as_people_sort(&b)), parts(&a).cmp(&parts(&b)));
        }
    }
}
