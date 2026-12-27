//! Which way each part of a text with paragraphs goes (Unicode's UAX 9).

use paranoid_unicode::{Bidi, bidi_class};
use unicode_segmentation::UnicodeSegmentation;

use crate::font::is_plain;
use crate::line::levels;
use crate::rich::ENDS;

/// Turns letters around whatever they are: only good for making a word look like another.
const OVERRIDES: [char; 2] = ['\u{202d}', '\u{202e}'];

/// The levels of a text: odd ones go from right to left.
#[derive(Debug)]
pub(crate) struct Sides {
    /// From each of these bytes on, the level of the paragraph and that of the text.
    parts: Vec<(usize, u8, u8)>,
}

impl Sides {
    pub(crate) fn of(text: &str) -> Self {
        let mut parts = vec![(0, 0, 0)];
        if !has_sides(text) {
            return Self { parts };
        }
        let mut start = 0_usize;
        for paragraph in text.split_inclusive(ENDS) {
            if has_sides(paragraph) {
                let signs = paragraph.chars().map(|c| match c {
                    c if OVERRIDES.contains(&c) => '\u{200b}',
                    c => c,
                });
                let (levels, base) = levels(&signs.collect::<Vec<char>>());
                let mut levels = levels.into_iter();
                // What a reader sees as one character goes one way, that of its letter.
                for (at, letter) in paragraph.grapheme_indices(true) {
                    let level = levels.next().unwrap_or(base);
                    add(&mut parts, (start.saturating_add(at), base, level));
                    levels.by_ref().take(letter.chars().count().saturating_sub(1)).for_each(drop);
                }
            } else {
                add(&mut parts, (start, 0, 0));
            }
            start = start.saturating_add(paragraph.len());
        }
        Self { parts }
    }

    /// Whether all of it goes from left to right.
    pub(crate) fn is_simple(&self) -> bool {
        self.parts.iter().all(|&(_, base, level)| (base, level) == (0, 0))
    }

    /// The level of the paragraph that a byte is in, that of the text there, and where the next begins.
    pub(crate) fn at(&self, byte: usize) -> (u8, u8, usize) {
        let after = self.parts.partition_point(|part| part.0 <= byte);
        let part = after.checked_sub(1).and_then(|at| self.parts.get(at));
        let (_, base, level) = part.copied().unwrap_or_default();
        (base, level, self.parts.get(after).map_or(usize::MAX, |next| next.0))
    }
}

fn add(parts: &mut Vec<(usize, u8, u8)>, (at, base, level): (usize, u8, u8)) {
    match parts.last_mut() {
        Some(last) if (last.1, last.2) == (base, level) => {}
        Some(last) if last.0 == at => *last = (at, base, level),
        _ => parts.push((at, base, level)),
    }
}

/// Whether anything in a text goes from right to left.
fn has_sides(text: &str) -> bool {
    let turns = |c: char| {
        matches!(bidi_class(c), Bidi::R | Bidi::AL | Bidi::AN | Bidi::RLE | Bidi::RLI | Bidi::FSI)
    };
    !is_plain(text) && text.chars().any(|c| c >= '\u{590}' && turns(c))
}
