//! What to do to one copy of a text to have another. Two copies share all that no change has touched between them, so only the rest is looked at: of a gigabyte in which a
//! letter was typed, that is a line.

use std::collections::HashMap;
use std::ops::Range;

use super::shared::TextCopy;
use super::text::{Counted, Piece, Run};

/// More new text than this is not put together: all of the text is written then.
const MOST_NEW: usize = 16 << 20;

/// A part that two texts can share.
trait Shared {
    fn key(&self) -> *const ();
    /// Whether it is the very same: a line can lose its end and keep its text.
    fn is(&self, other: &Self) -> bool;
}

impl<T> Shared for Run<T> {
    fn key(&self) -> *const () {
        self.key()
    }

    fn is(&self, other: &Self) -> bool {
        self.is(other)
    }
}

impl Shared for Piece {
    fn key(&self) -> *const () {
        self.key()
    }

    fn is(&self, other: &Self) -> bool {
        self.key() == other.key() && self.ends == other.ends
    }
}

/// Parts of the old text, from a byte of its file on, and those that are in their place now.
struct Gap<'a, T> {
    at: usize,
    old: Vec<&'a T>,
    new: Vec<&'a T>,
}

/// How many bytes some parts take in a file where a line's end is so long.
fn length<T: Counted>(parts: &[&T], end: usize) -> usize {
    let one = |part: &&T| {
        part.bytes().saturating_sub(part.lines()).saturating_add(part.lines().saturating_mul(end))
    };
    parts.iter().map(one).fold(0, usize::saturating_add)
}

impl<T: Counted + Shared> Gap<'_, T> {
    /// What is left of it without the parts that both have.
    fn narrow(&self, end: usize) -> Vec<Self> {
        let known: HashMap<_, _> =
            self.old.iter().enumerate().map(|(number, part)| (part.key(), number)).collect();
        let (mut all, mut at) = (Vec::new(), self.at);
        // How many of the old ones are gone through, and which new ones came since.
        let (mut passed, mut new) = (0, Vec::new());
        let old = |from: usize, to: usize| self.old.get(from..to).unwrap_or_default().to_vec();
        for part in &self.new {
            let same = known.get(&part.key()).copied().filter(|number| {
                *number >= passed && self.old.get(*number).is_some_and(|old| old.is(part))
            });
            let Some(number) = same else {
                new.push(*part);
                continue;
            };
            let gone = old(passed, number);
            let next = at.saturating_add(length(&gone, end)).saturating_add(length(&[*part], end));
            if !gone.is_empty() || !new.is_empty() {
                all.push(Self { at, old: gone, new: std::mem::take(&mut new) });
            }
            (at, passed) = (next, number.saturating_add(1));
        }
        let gone = old(passed, self.old.len());
        if !gone.is_empty() || !new.is_empty() {
            all.push(Self { at, old: gone, new });
        }
        all
    }
}

impl<'a, T> Gap<'a, Run<T>> {
    /// The same by the parts of its parts.
    fn open(&self) -> Gap<'a, T> {
        let parts = |all: &[&'a Run<T>]| all.iter().flat_map(|run| run.parts()).collect();
        Gap { at: self.at, old: parts(&self.old), new: parts(&self.new) }
    }
}

fn put_together(pieces: &[&Piece], sign: &str) -> String {
    pieces.iter().flat_map(|piece| [&*piece.text, if piece.ends { sign } else { "" }]).collect()
}

/// How many bytes two texts have in common at the start, in whole characters.
fn common(one: impl Iterator<Item = char>, other: impl Iterator<Item = char>) -> usize {
    one.zip(other)
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .fold(0, usize::saturating_add)
}

impl Gap<'_, Piece> {
    /// The bytes that are others, and what they are now, or nothing if both say the same.
    fn change(&self, sign: &str) -> Option<(Range<usize>, String)> {
        let end = sign.len();
        let gone = length(&self.old, end);
        let new = put_together(&self.new, sign);
        if gone > MOST_NEW {
            return Some((self.at..self.at.saturating_add(gone), new));
        }
        let old = put_together(&self.old, sign);
        let start = common(old.chars(), new.chars());
        let (old, new) = (old.get(start..)?, new.get(start..)?);
        let tail = common(old.chars().rev(), new.chars().rev());
        let at = self.at.saturating_add(start);
        let gone = old.len().saturating_sub(tail);
        let new = new.get(..new.len().saturating_sub(tail))?;
        (gone > 0 || !new.is_empty()).then(|| (at..at.saturating_add(gone), new.to_owned()))
    }
}

impl TextCopy {
    /// What to do to an earlier copy of the same text to have this one, in its order: the texts to put in the place of which bytes. The bytes are those of a file, so with both
    /// of a line end that has two there. It costs what was changed, and next to nothing for the rest, however long that is; and it is right for copies of two texts that have nothing to do with
    /// each other, too.
    ///
    /// `None` if there is so much that all of the text is no more, or lines end otherwise now.
    #[must_use]
    pub fn changes_since(&self, before: &Self) -> Option<Vec<(Range<usize>, String)>> {
        if self.line_ends() != before.line_ends() {
            return None;
        }
        let sign = self.line_ends().sign();
        let end = sign.len();
        let all = |copy: &'_ Self| copy.text().chunks().len();
        let mut chunks =
            Gap { at: 0, old: Vec::with_capacity(all(before)), new: Vec::with_capacity(all(self)) };
        chunks.old.extend(before.text().chunks());
        chunks.new.extend(self.text().chunks());
        let blocks = chunks.narrow(end).into_iter().flat_map(|gap| gap.open().narrow(end));
        let pieces: Vec<_> = blocks.flat_map(|gap| gap.open().narrow(end)).collect();
        let new = pieces.iter().map(|gap| length(&gap.new, end)).fold(0, usize::saturating_add);
        (new <= MOST_NEW).then(|| pieces.iter().filter_map(|gap| gap.change(sign)).collect())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::follow::Edit;
    use super::super::shared::{EditorText, LineEnds};
    use super::*;

    fn done(old: &TextCopy, changes: &[(Range<usize>, String)]) -> String {
        let mut text = old.to_string();
        for (bytes, new) in changes.iter().rev() {
            text.replace_range(bytes.clone(), new);
        }
        text
    }

    #[test]
    fn a_letter_in_a_long_text_is_a_letter() {
        let line = "a line that is as long as others are\r\n";
        let text = EditorText::new(&line.repeat(100_000));
        let before = text.copy();
        assert_eq!(before.changes_since(&before), Some(Vec::new()));
        let edit = |at: usize, text: &str| Edit { bytes: at..at, text: text.into() };
        // Line 50,000 and the end of the text; an end of a line has two bytes in the file.
        let (middle, last) = (37 * 50_000 + 3, 37 * 100_000);
        text.change(vec![edit(middle, "x\u{e9}"), edit(last, "end")], None, None).unwrap();
        let (middle, last) = (38 * 50_000 + 3, 38 * 100_000);
        let wanted = vec![(middle..middle, "x\u{e9}".to_owned()), (last..last, "end".to_owned())];
        assert_eq!(text.copy().changes_since(&before), Some(wanted));
        // Back again there is nothing, though the pieces are others.
        text.turn_into(&before.to_string(), None);
        assert_eq!(text.copy().changes_since(&before), Some(Vec::new()));
        text.change(Vec::new(), Some(LineEnds::Unix), None).unwrap();
        assert_eq!(text.copy().changes_since(&before), None);
    }

    #[test]
    fn what_is_more_than_all_is_not_put_together() {
        let text = EditorText::new("a");
        let before = text.copy();
        text.set(&"long ".repeat(4 << 20));
        assert_eq!(text.copy().changes_since(&before), None);
        // The other way round it is only gone.
        let wanted = vec![(0..20 << 20, "a".to_owned())];
        assert_eq!(before.changes_since(&text.copy()), Some(wanted));
    }

    proptest! {
        #[test]
        fn the_changes_make_the_one_text_of_the_other(
            lines in proptest::collection::vec("[ab\u{e9}]{0,3}", 1..600),
            is_dos in any::<bool>(),
            steps in proptest::collection::vec(
                proptest::collection::vec((any::<prop::sample::Index>(), 0..40_usize, "[ab\u{e9}\n]{0,5}"), 1..5),
                1..5,
            ),
        ) {
            let text = EditorText::new(&lines.join(if is_dos { "\r\n" } else { "\n" }));
            let mut copies = vec![text.copy()];
            for step in steps {
                let mut places: Vec<_> =
                    step.into_iter().map(|(at, length, new)| (at.index(text.len().saturating_add(1)), length, new)).collect();
                places.sort();
                let mut last = 0;
                let edits = places.into_iter().map(|(at, length, text)| {
                    let start = at.max(last);
                    last = start.saturating_add(length);
                    Edit { bytes: start..last, text }
                });
                let _in_order = text.change(edits.collect(), None, None);
                copies.push(text.copy());
            }
            // Later from earlier, and the other way round.
            for (one, other) in copies.iter().flat_map(|one| copies.iter().map(move |other| (one, other))) {
                if one.line_ends() == other.line_ends() {
                    let changes = one.changes_since(other).unwrap();
                    prop_assert!(changes.is_sorted_by(|a, b| a.0.end <= b.0.start));
                    prop_assert_eq!(done(other, &changes), one.to_string());
                }
            }
        }
    }
}
