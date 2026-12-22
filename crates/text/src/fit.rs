//! Making text fit: shortened in the middle, where a file name matters least, or wrapped.

use std::borrow::Cow;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use crate::Font;

/// Stands for what was left out.
pub const ELLIPSIS: &str = "\u{2026}";

/// Characters a long name may be broken after.
const BREAK_AFTER: [char; 6] = [' ', '-', '_', '.', ',', '/'];

impl Font {
    /// The text if it fits in `room` pixels, or its beginning and end around an ellipsis. Whole
    /// perceived characters are left out, and as few as will do. Where even the ellipsis is too
    /// wide, just that.
    pub fn shorten<'a>(&mut self, text: &'a str, room: i32) -> Cow<'a, str> {
        let Some(out) = self.left_out(text, room) else {
            return Cow::Borrowed(text);
        };
        let part = |part: Option<&'a str>| part.unwrap_or_default();
        let (start, end) = (part(text.get(..out.start)), part(text.get(out.end..)));
        Cow::Owned([start, ELLIPSIS, end].concat())
    }

    /// The bytes that `shorten` leaves out, or nothing if the text fits.
    pub fn left_out(&mut self, text: &str, room: i32) -> Option<Range<usize>> {
        if self.width(text) <= room {
            return None;
        }
        let mut left = room.saturating_sub(self.width(ELLIPSIS));
        let mut rest = text.graphemes(true);
        let (mut start_width, mut end_width) = (0_i32, 0_i32);
        let mut out = 0..text.len();
        // From whichever side is narrower, until the next one from there does not fit.
        loop {
            let from_start = start_width <= end_width;
            let next = if from_start { rest.next() } else { rest.next_back() };
            let Some(next) = next else { break };
            let width = self.width(next);
            if width > left {
                break;
            }
            left = left.saturating_sub(width);
            if from_start {
                start_width = start_width.saturating_add(width);
                out.start = out.start.saturating_add(next.len());
            } else {
                end_width = end_width.saturating_add(width);
                out.end = out.end.saturating_sub(next.len());
            }
        }
        Some(out)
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
        let mut width = 0_i32;
        let mut break_at = None;
        for (at, character) in text.grapheme_indices(true) {
            width = width.saturating_add(self.width(character));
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
}
