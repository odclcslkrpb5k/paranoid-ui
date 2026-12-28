//! Finding in the text of an editor. A match lies in one line.

use std::borrow::Cow;
use std::ops::Range;

use paranoid_ui_text::is_joined;

use super::text::Text;

/// What to look for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Find {
    text: String,
    matches_case: bool,
    whole_words: bool,
}

impl Find {
    /// This text, in small letters or capitals. One of several lines is not found.
    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// Only with the capitals that it has.
    #[must_use]
    pub const fn matches_case(mut self, only: bool) -> Self {
        self.matches_case = only;
        self
    }

    /// Only where no letter or digit is beside it.
    #[must_use]
    pub const fn whole_words(mut self, only: bool) -> Self {
        self.whole_words = only;
        self
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Where it is in a line, from left to right in the text, and never one over another.
    pub(super) fn in_line(&self, line: &str) -> Vec<Range<usize>> {
        if self.text.is_empty() || self.text.contains('\n') {
            return Vec::new();
        }
        let (small, places) =
            if self.matches_case { (Cow::Borrowed(line), None) } else { lowered(line) };
        let what = if self.matches_case { self.text.clone() } else { lowered(&self.text).0.into() };
        // Where a byte of the small letters is in the line: none if it is within what was one.
        let place = |at: usize| match &places {
            None => Some(at),
            Some(places) => {
                let found = places.binary_search_by_key(&at, |place| place.0).ok()?;
                places.get(found).map(|place| place.1)
            }
        };
        let found = small.match_indices(&*what).filter_map(|(at, found)| {
            let range = place(at)?..place(at.saturating_add(found.len()))?;
            let is_meant = is_whole(line, &range) && (!self.whole_words || is_word(line, &range));
            is_meant.then_some(range)
        });
        found.collect()
    }
}

/// A text in small letters, and where each of them is in it if that is somewhere else: its place there, then here, and
/// both ends.
fn lowered(text: &str) -> (Cow<'_, str>, Option<Vec<(usize, usize)>>) {
    if text.is_ascii() {
        return (text.to_ascii_lowercase().into(), None);
    }
    let mut small = String::with_capacity(text.len());
    let mut places = Vec::new();
    for (at, c) in text.char_indices() {
        places.push((small.len(), at));
        small.extend(c.to_lowercase());
    }
    places.push((small.len(), text.len()));
    let is_same = places.iter().all(|(there, here)| there == here);
    (small.into(), if is_same { None } else { Some(places) })
}

fn around(line: &str, range: &Range<usize>) -> (Option<char>, Option<char>) {
    let before = line.get(..range.start).and_then(|text| text.chars().next_back());
    (before, line.get(range.end..).and_then(|text| text.chars().next()))
}

/// Whether both ends are between what a reader sees as characters: an `e` is not found in one with an accent on it.
fn is_whole(line: &str, range: &Range<usize>) -> bool {
    let first = line.get(range.clone()).and_then(|found| found.chars().next());
    let after = around(line, range).1;
    !first.is_some_and(is_joined) && !after.is_some_and(is_joined)
}

fn is_word(line: &str, range: &Range<usize>) -> bool {
    let (before, after) = around(line, range);
    let is_in_word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    !is_in_word(before) && !is_in_word(after)
}

/// Lines that are looked through at a time on the way back.
const BACK: usize = 512;

impl Text {
    /// Where something is, line by line from one on, or back from it, until `take` has had enough and says false.
    pub(super) fn find_from(
        &self,
        find: &Find,
        line: usize,
        is_forward: bool,
        mut take: impl FnMut(Range<usize>) -> bool,
    ) {
        if is_forward {
            self.find_lines(find, self.line_start(line), &mut take);
            return;
        }
        // The lines before this one are not looked at.
        let mut end = Some(line.min(self.lines().saturating_sub(1)));
        while let Some(last) = end {
            let first = last.saturating_sub(BACK);
            let stop = self.line_around(self.line_start(last)).end;
            let mut found = Vec::new();
            self.find_lines(find, self.line_start(first), &mut |range| {
                let is_here = range.start <= stop;
                if is_here {
                    found.push(range);
                }
                is_here
            });
            if !found.into_iter().rev().all(&mut take) {
                return;
            }
            end = first.checked_sub(1);
        }
    }

    /// All of it, in order.
    pub(super) fn find_all(&self, find: &Find, mut take: impl FnMut(Range<usize>) -> bool) {
        self.find_lines(find, 0, &mut take);
    }

    fn find_lines(&self, find: &Find, start: usize, take: &mut impl FnMut(Range<usize>) -> bool) {
        // A line of several pieces, put together.
        let mut long: Option<(usize, String)> = None;
        let mut next = Some(self.find(start));
        while let Some(piece) = next {
            next = self.next(&piece);
            if !piece.ends && next.is_some() {
                long.get_or_insert_with(|| (piece.start, String::new())).1.push_str(piece.text);
                continue;
            }
            let (start, found) = match long.take() {
                Some((start, mut line)) => {
                    line.push_str(piece.text);
                    (start, find.in_line(&line))
                }
                None => (piece.start, find.in_line(piece.text)),
            };
            for range in found {
                let range = range.start.saturating_add(start)..range.end.saturating_add(start);
                if !take(range) {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::text::Guess;
    use super::*;

    const GUESS: Guess = Guess { line: 10, bytes: 7 };

    fn all(text: &str, find: &Find) -> Vec<Range<usize>> {
        let mut found = Vec::new();
        Text::new(text, GUESS).find_all(find, |range| {
            found.push(range);
            true
        });
        found
    }

    fn places(text: &str, find: &Find) -> Vec<(usize, usize)> {
        all(text, find).into_iter().map(|range| (range.start, range.end)).collect()
    }

    #[test]
    fn it_finds_what_a_reader_would() {
        let text = "One, none.\nTONE \u{c9}t\u{e9} \u{130}one";
        assert_eq!(places(text, &Find::new("one")), [(0, 3), (6, 9), (12, 15), (24, 27)]);
        assert_eq!(places(text, &Find::new("One").matches_case(true)), [(0, 3)]);
        assert_eq!(places(text, &Find::new("one").whole_words(true)), [(0, 3)]);
        assert_eq!(places(text, &Find::new("\u{e9}T\u{c9}")), [(16, 21)]);
        // No half of a character: not of one that is two small letters, and not an "e" with an accent after it.
        assert_eq!(places(text, &Find::new("i")), [(0, 0); 0]);
        assert_eq!(places("cafe\u{301} cafe", &Find::new("cafe")), [(7, 11)]);
        assert_eq!(places("aaaa", &Find::new("aa")), [(0, 2), (2, 4)]);
        for nothing in ["", "a\nb", "zz"] {
            assert_eq!(places("a\nb", &Find::new(nothing)), [(0, 0); 0], "{nothing:?}");
        }
    }

    #[test]
    fn a_line_of_several_pieces_is_one() {
        let text = ["x".repeat(8190), "needle".into(), "x".repeat(9000)].concat();
        assert_eq!(places(&text, &Find::new("Needle")), [(8190, 8196)]);
    }

    proptest! {
        #[test]
        fn forward_and_back_find_the_same(text in "([abAB\u{e9}\u{c9}]|\n){0,50}", what in "[ab\u{e9}]{1,3}", from in 0..9_usize) {
            let find = Find::new(what);
            let all = all(&text, &find);
            let own = Text::new(&text, GUESS);
            let line = from.min(own.lines().saturating_sub(1));
            let start = own.line_start(line);
            let walk = |is_forward| {
                let mut found = Vec::new();
                own.find_from(&find, line, is_forward, |range| {
                    found.push(range);
                    true
                });
                found
            };
            let after: Vec<_> = all.iter().filter(|range| range.start >= start).cloned().collect();
            prop_assert_eq!(walk(true), after);
            let end = own.line_around(start).end;
            let mut before: Vec<_> = all.iter().filter(|range| range.end <= end).cloned().collect();
            before.reverse();
            prop_assert_eq!(walk(false), before);
            for range in all {
                prop_assert_eq!(&own.part(range).to_lowercase(), &find.text);
            }
        }
    }
}
