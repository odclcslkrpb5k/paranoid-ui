//! Making text fit: shortened in the middle, where a file name matters least, or wrapped.

use std::borrow::Cow;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::Font;
use crate::font::is_plain;
use crate::line::Way;

/// Stands for what was left out.
pub const ELLIPSIS: &str = "\u{2026}";

/// Characters a long name may be broken after.
const BREAK_AFTER: [char; 6] = [' ', '-', '_', '.', ',', '/'];

/// Cutting a text may make its last letter wider. So often the room is made smaller by what is too much, before all is
/// left out.
const TRIES: usize = 8;

impl Font {
    /// What a reader sees as the characters of a text that is set as a line: where each starts, and its width.
    fn letters(&mut self, text: &str) -> Vec<(usize, i32)> {
        let mut widths = Vec::with_capacity(text.len());
        self.advances(text, Way::Found, |_, width| widths.push(width));
        let mut widths = widths.into_iter();
        let mut letters = Vec::new();
        for (at, letter) in text.grapheme_indices(true) {
            let width = widths.by_ref().take(letter.chars().count()).fold(0, i32::saturating_add);
            letters.push((at, width));
        }
        letters
    }

    /// `left_out` for a line that is too wide, and is set as one.
    fn set_left_out(&mut self, text: &str, room: i32) -> Range<usize> {
        let letters = self.letters(text);
        let mut left = room.saturating_sub(self.width(ELLIPSIS));
        for _ in 0..TRIES {
            let out = middle(&letters, text.len(), left);
            let excess = self.width(&around(text, &out)).saturating_sub(room);
            if excess <= 0 {
                return out;
            }
            left = left.saturating_sub(excess);
        }
        0..text.len()
    }

    /// `cut` for a line that is set as one.
    fn set_cut<'a>(&mut self, text: &'a str, room: i32) -> Cow<'a, str> {
        let near = beginning(text, room);
        if near.len() == text.len() && self.width(text) <= room {
            return Cow::Borrowed(text);
        }
        let letters = self.letters(near);
        let mut left = room.saturating_sub(self.width(ELLIPSIS));
        for _ in 0..TRIES {
            let mut rest = left;
            let end = letters.iter().find(|&&(_, width)| {
                rest = rest.saturating_sub(width);
                rest < 0
            });
            let kept = near.get(..end.map_or(near.len(), |&(at, _)| at)).unwrap_or_default();
            let line = [kept.trim_end(), ELLIPSIS].concat();
            let excess = self.width(&line).saturating_sub(room);
            if excess <= 0 {
                return Cow::Owned(line);
            }
            left = left.saturating_sub(excess);
        }
        Cow::Borrowed(ELLIPSIS)
    }

    /// The text if it fits in `room` pixels, or its beginning and end around an ellipsis. Whole
    /// perceived characters are left out, and as few as will do. Where even the ellipsis is too
    /// wide, just that.
    pub fn shorten<'a>(&mut self, text: &'a str, room: i32) -> Cow<'a, str> {
        self.left_out(text, room).map_or(Cow::Borrowed(text), |out| Cow::Owned(around(text, &out)))
    }

    /// The bytes that `shorten` leaves out, or nothing if the text fits.
    pub fn left_out(&mut self, text: &str, room: i32) -> Option<Range<usize>> {
        if self.width(text) <= room {
            return None;
        }
        if !is_plain(text) {
            return Some(self.set_left_out(text, room));
        }
        let mut left = room.saturating_sub(self.width(ELLIPSIS));
        let mut rest = text.graphemes(true);
        let (mut start_width, mut end_width) = (0_i32, 0_i32);
        let mut out = 0..text.len();
        let (mut before, mut after) = (None, None);
        // What the sign for what is left out takes beside the text on both sides.
        let (mut at_start, mut at_end) = (0_i32, 0_i32);
        // From whichever side is narrower, until the next one from there does not fit.
        loop {
            let from_start = start_width <= end_width;
            let next = if from_start { rest.next() } else { rest.next_back() };
            let Some(next) = next else { break };
            // With what is between it and its neighbour here, and beside the sign.
            let (first, last) = (next.chars().next(), next.chars().next_back());
            let pair = if from_start { before.zip(first) } else { last.zip(after) };
            let sign = ELLIPSIS.chars().next();
            let joint = if from_start { last.zip(sign) } else { sign.zip(first) };
            let mut kern = |pair: Option<(char, char)>| pair.map_or(0, |(a, b)| self.kern(a, b));
            let (between, beside) = (kern(pair), kern(joint).max(0));
            let beside_both = beside.saturating_add(if from_start { at_end } else { at_start });
            let width = self.width(next).saturating_add(between);
            if width.saturating_add(beside_both) > left {
                break;
            }
            left = left.saturating_sub(width);
            if from_start {
                start_width = start_width.saturating_add(width);
                out.start = out.start.saturating_add(next.len());
                (before, at_start) = (last, beside);
            } else {
                end_width = end_width.saturating_add(width);
                out.end = out.end.saturating_sub(next.len());
                (after, at_end) = (first, beside);
            }
        }
        Some(out)
    }

    /// The text if it fits in `room` pixels, or as much of its beginning as does, with an ellipsis after it. Of
    /// a long text no more is looked at than that.
    pub fn cut<'a>(&mut self, text: &'a str, room: i32) -> Cow<'a, str> {
        if !is_plain(text) {
            return self.set_cut(text, room);
        }
        let sign = ELLIPSIS.chars().next();
        let sign_width = self.width(ELLIPSIS);
        let (mut width, mut before, mut kept) = (0_i32, None, 0_usize);
        for (at, character) in text.grapheme_indices(true) {
            let mut kern = |pair: Option<(char, char)>| pair.map_or(0, |(a, b)| self.kern(a, b));
            let between = kern(Option::zip(before, character.chars().next()));
            before = character.chars().next_back();
            let beside = kern(before.zip(sign)).max(0);
            width = width.saturating_add(between).saturating_add(self.width(character));
            if width > room {
                let start = text.get(..kept).unwrap_or_default().trim_end();
                return Cow::Owned([start, ELLIPSIS].concat());
            }
            if width.saturating_add(beside).saturating_add(sign_width) <= room {
                kept = at.saturating_add(character.len());
            }
        }
        Cow::Borrowed(text)
    }

    /// The text in at most `lines` lines of `room` pixels. Lines break at a line end, after a
    /// space or punctuation, or within a word that is too long for one; the last is shortened to
    /// hold what is left.
    pub fn wrap(&mut self, text: &str, room: i32, lines: usize) -> Vec<String> {
        let mut wrapped = Vec::new();
        let mut rest = text;
        while (wrapped.is_empty() || !rest.is_empty()) && wrapped.len() < lines {
            let paragraph = rest.split('\n').next().unwrap_or(rest);
            let is_last = wrapped.len().saturating_add(1) == lines;
            let line = if is_last { rest } else { self.first_line(paragraph, room) };
            rest = rest.get(line.len()..).unwrap_or_default();
            rest = rest.strip_prefix('\n').unwrap_or(rest);
            wrapped.push(if is_last {
                self.shorten(&line.replace('\n', " "), room).into_owned()
            } else {
                line.trim_end().to_owned()
            });
        }
        wrapped
    }

    /// As much of the start of `text` as belongs on one line: at least one perceived character.
    fn first_line<'a>(&mut self, text: &'a str, room: i32) -> &'a str {
        if is_plain(text) {
            let mut before = None;
            return line(text, room, |character| {
                let pair = before.zip(character.chars().next());
                let kern = pair.map_or(0, |(a, b)| self.kern(a, b));
                before = character.chars().next_back();
                self.width(character).saturating_add(kern)
            });
        }
        let text = beginning(text, room);
        let letters = self.letters(text);
        let (mut left, mut first) = (room, text);
        for _ in 0..TRIES {
            let mut widths = letters.iter();
            first = line(text, left, |_| widths.next().map_or(0, |&(_, width)| width));
            let excess = self.width(first.trim_end()).saturating_sub(room);
            if excess <= 0 {
                break;
            }
            left = left.saturating_sub(excess);
        }
        first
    }
}

/// As much of the start of a text as fits by the width of each of its characters, up to where it may break.
fn line(text: &str, room: i32, mut width_of: impl FnMut(&str) -> i32) -> &str {
    let mut width = 0_i32;
    let mut break_at = None;
    for (at, character) in text.grapheme_indices(true) {
        width = width.saturating_add(width_of(character));
        let is_space = character == " ";
        // A space that ends a line needs no room.
        if width > room && at > 0 && !is_space {
            return text.get(..break_at.unwrap_or(at)).unwrap_or(text);
        }
        if character.ends_with(BREAK_AFTER) {
            break_at = Some(at.saturating_add(character.len()));
        }
    }
    text
}

/// A text without a part of it, which the ellipsis stands for.
fn around(text: &str, out: &Range<usize>) -> String {
    let part = |part: Option<&str>| part.unwrap_or_default().to_owned();
    [part(text.get(..out.start)), ELLIPSIS.to_owned(), part(text.get(out.end..))].concat()
}

/// More of the start of a text than this much room holds, unless some of it has no width.
fn beginning(text: &str, room: i32) -> &str {
    let most = usize::try_from(room).unwrap_or(0).saturating_add(1);
    let end = text.grapheme_indices(true).nth(most).map_or(text.len(), |(at, _)| at);
    text.get(..end).unwrap_or(text)
}

/// What is left out of the middle for the rest to fit in this much room, by the width of each character.
fn middle(letters: &[(usize, i32)], length: usize, mut left: i32) -> Range<usize> {
    let mut rest = letters.iter();
    let (mut start_width, mut end_width) = (0_i32, 0_i32);
    let mut out = 0..length;
    loop {
        let from_start = start_width <= end_width;
        let next = if from_start { rest.next() } else { rest.next_back() };
        let Some(&(at, width)) = next.filter(|&&(_, width)| width <= left) else {
            break;
        };
        left = left.saturating_sub(width);
        if from_start {
            start_width = start_width.saturating_add(width);
            out.start = rest.as_slice().first().map_or(out.end, |&(next, _)| next);
        } else {
            end_width = end_width.saturating_add(width);
            out.end = at;
        }
    }
    out
}
