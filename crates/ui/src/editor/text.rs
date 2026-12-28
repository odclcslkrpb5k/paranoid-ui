//! The text of an editor, in pieces: a letter typed in the middle of ten megabytes costs what it does in an empty text. No drawing here.

use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

/// The longest piece, in bytes. A longer line is several, which are laid out by themselves: then no line is too much to lay out
/// again at each letter.
pub(super) const LONGEST: usize = 8192;

/// How far before the end of the longest piece a place between two characters is looked for.
const LOOK_BACK: usize = 256;

/// Pieces in a block, at most and at least, unless it is the last.
const MOST: usize = 128;
const LEAST: usize = 32;

/// How high a piece will be that was not laid out yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Guess {
    /// The height of a line.
    pub(super) line: i32,
    /// How many bytes have room in one.
    pub(super) bytes: usize,
}

impl Guess {
    fn height(self, length: usize) -> i32 {
        let lines = length.div_ceil(self.bytes.max(1)).max(1);
        i32::try_from(lines).unwrap_or(i32::MAX).saturating_mul(self.line)
    }
}

/// A line, or a part of a long one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Piece {
    text: String,
    /// The line ends after it.
    ends: bool,
    /// As it was laid out, or as was guessed.
    height: i32,
}

impl Piece {
    /// With the end of the line.
    const fn length(&self) -> usize {
        self.text.len().saturating_add(if self.ends { 1 } else { 0 })
    }
}

/// Some pieces, and what they come to.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Block {
    pieces: Vec<Piece>,
    bytes: usize,
    lines: usize,
    height: i64,
}

impl Block {
    fn new(pieces: Vec<Piece>) -> Self {
        let mut block = Self { pieces, ..Self::default() };
        for piece in &block.pieces {
            block.bytes = block.bytes.saturating_add(piece.length());
            block.lines = block.lines.saturating_add(piece.ends.into());
            block.height = block.height.saturating_add(piece.height.into());
        }
        block
    }
}

/// Which piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct At {
    block: usize,
    piece: usize,
}

/// A piece with where it is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found<'a> {
    pub(super) at: At,
    pub(super) text: &'a str,
    /// The byte of the whole text that it starts at.
    pub(super) start: usize,
    /// How far down its top is.
    pub(super) top: i64,
    pub(super) height: i32,
    /// The line ends after it.
    pub(super) ends: bool,
}

impl Found<'_> {
    /// The byte after its last, which is where its line ends if it does.
    pub(super) const fn end(&self) -> usize {
        self.start.saturating_add(self.text.len())
    }
}

/// The text. Lines end with `\n`.
#[derive(Clone, Debug)]
pub(super) struct Text {
    /// At least one, each with at least one piece. Only the last piece of all ends no line.
    blocks: Vec<Block>,
    guess: Guess,
    bytes: usize,
    lines: usize,
    height: i64,
}

impl Text {
    pub(super) fn new(text: &str, guess: Guess) -> Self {
        let blocks = blocks(pieces(text, false, guess));
        let mut new = Self { blocks, guess, bytes: 0, lines: 0, height: 0 };
        new.count();
        new
    }

    /// Adds up what the blocks come to.
    fn count(&mut self) {
        (self.bytes, self.lines, self.height) = (0, 0, 0);
        for block in &self.blocks {
            self.bytes = self.bytes.saturating_add(block.bytes);
            self.lines = self.lines.saturating_add(block.lines);
            self.height = self.height.saturating_add(block.height);
        }
    }

    pub(super) const fn len(&self) -> usize {
        self.bytes
    }

    /// Lines, of which an empty text has one.
    pub(super) const fn lines(&self) -> usize {
        self.lines.saturating_add(1)
    }

    pub(super) const fn height(&self) -> i64 {
        self.height
    }

    /// Forgets how high the pieces are, for another width or font.
    pub(super) fn forget_heights(&mut self, guess: Guess) {
        self.guess = guess;
        for block in &mut self.blocks {
            block.height = 0;
            for piece in &mut block.pieces {
                piece.height = guess.height(piece.text.len());
                block.height = block.height.saturating_add(piece.height.into());
            }
        }
        self.count();
    }

    /// Notes how high a piece turned out.
    pub(super) fn set_height(&mut self, at: At, height: i32) {
        let Some(block) = self.blocks.get_mut(at.block) else {
            return;
        };
        if let Some(piece) = block.pieces.get_mut(at.piece) {
            let more = i64::from(height).saturating_sub(piece.height.into());
            piece.height = height;
            block.height = block.height.saturating_add(more);
            self.height = self.height.saturating_add(more);
        }
    }

    /// The first piece for which this is false, or the last there is. `is_before` is told the bytes and the height up to
    /// and with a block or a piece, and may not become true again once it was false.
    fn search(&self, is_before: impl Fn(usize, i64) -> bool) -> Found<'_> {
        let (mut start, mut top) = (0_usize, 0_i64);
        let last = self.blocks.len().saturating_sub(1);
        for (number, block) in self.blocks.iter().enumerate() {
            let (end, bottom) =
                (start.saturating_add(block.bytes), top.saturating_add(block.height));
            if number < last && is_before(end, bottom) {
                (start, top) = (end, bottom);
                continue;
            }
            let last = block.pieces.len().saturating_sub(1);
            for (piece, own) in block.pieces.iter().enumerate() {
                let end = start.saturating_add(own.length());
                let bottom = top.saturating_add(own.height.into());
                if piece < last && is_before(end, bottom) {
                    (start, top) = (end, bottom);
                    continue;
                }
                let (at, ends) = (At { block: number, piece }, own.ends);
                return Found { at, text: &own.text, start, top, height: own.height, ends };
            }
        }
        let at = At { block: 0, piece: 0 };
        Found { at, text: "", start, top, height: 0, ends: false }
    }

    /// The piece that a byte is in. That after the end of a line is in the next.
    pub(super) fn find(&self, byte: usize) -> Found<'_> {
        self.search(|end, _| end <= byte)
    }

    /// The piece that is so far down.
    pub(super) fn find_down(&self, y: i64) -> Found<'_> {
        self.search(|_, bottom| bottom <= y)
    }

    pub(super) fn next(&self, found: &Found<'_>) -> Option<Found<'_>> {
        let next = At { piece: found.at.piece.saturating_add(1), ..found.at };
        let after = At { block: found.at.block.saturating_add(1), piece: 0 };
        let (at, piece) = [next, after].into_iter().find_map(|at| Some((at, self.piece(at)?)))?;
        Some(Found {
            at,
            text: &piece.text,
            start: found.end().saturating_add(found.ends.into()),
            top: found.top.saturating_add(found.height.into()),
            height: piece.height,
            ends: piece.ends,
        })
    }

    fn piece(&self, at: At) -> Option<&Piece> {
        self.blocks.get(at.block)?.pieces.get(at.piece)
    }

    /// Puts another text in the place of some bytes, which are moved to the start of the characters they are in.
    pub(super) fn replace(&mut self, bytes: Range<usize>, new: &str) {
        let first = self.find(bytes.start.min(self.bytes));
        let last = self.find(bytes.end.clamp(bytes.start, usize::MAX).min(self.bytes));
        let before = bytes.start.min(self.bytes).saturating_sub(first.start);
        let before = first.text.floor_char_boundary(before);
        let after = bytes.end.max(bytes.start).min(self.bytes).saturating_sub(last.start);
        let after = last.text.floor_char_boundary(after);
        let mut text = String::with_capacity(
            before.saturating_add(new.len()).saturating_add(last.text.len().saturating_sub(after)),
        );
        let (mut from, mut to, mut ends) = (first.at, last.at, last.ends);
        // What is at the start of a part of a long line may have room in the part before, or belong to its last letter, as an accent
        // does. They are parted again below if need be.
        if before == 0
            && let Some(at) = first.start.checked_sub(1)
        {
            let part = self.find(at);
            if !part.ends {
                text.push_str(part.text);
                from = part.at;
            }
        }
        text.push_str(first.text.get(..before).unwrap_or_default());
        text.push_str(new);
        text.push_str(last.text.get(after..).unwrap_or_default());
        // A long line that got shorter is fewer pieces again.
        if !ends
            && let Some(next) = self.next(&last)
            && text.len().saturating_add(next.text.len()) <= LONGEST
        {
            text.push_str(next.text);
            (to, ends) = (next.at, next.ends);
        }
        let new = pieces(&text, ends, self.guess);
        self.splice(from, to, new);
    }

    /// Puts pieces in the place of those from one to another, both of which go.
    fn splice(&mut self, from: At, to: At, new: Vec<Piece>) {
        let mut tail = match self.blocks.get_mut(to.block) {
            Some(block) => {
                let after = to.piece.saturating_add(1).min(block.pieces.len());
                block.pieces.split_off(after)
            }
            None => Vec::new(),
        };
        let mut all = match self.blocks.get_mut(from.block) {
            Some(block) => std::mem::take(&mut block.pieces),
            None => Vec::new(),
        };
        all.truncate(from.piece);
        all.extend(new);
        all.append(&mut tail);
        let mut end = to.block.saturating_add(1).min(self.blocks.len());
        // Few are put together with those of the next.
        if all.len() < LEAST
            && let Some(next) = self.blocks.get_mut(end)
        {
            all.append(&mut next.pieces);
            end = end.saturating_add(1);
        }
        self.blocks.splice(from.block.min(end)..end, blocks(all));
        self.count();
    }

    /// Some of the text, from the start of a character to that of another.
    pub(super) fn part(&self, bytes: Range<usize>) -> String {
        let mut part = String::with_capacity(bytes.len().min(self.bytes));
        let mut found = Some(self.find(bytes.start));
        while let Some(piece) = found.filter(|piece| piece.start < bytes.end) {
            let own =
                |byte: usize| piece.text.floor_char_boundary(byte.saturating_sub(piece.start));
            part.push_str(piece.text.get(own(bytes.start)..own(bytes.end)).unwrap_or_default());
            if piece.ends && (bytes.start..bytes.end).contains(&piece.end()) {
                part.push('\n');
            }
            found = self.next(&piece);
        }
        part
    }

    /// The number of the line that a byte is in, from 0.
    pub(super) fn line(&self, byte: usize) -> usize {
        let at = self.find(byte).at;
        let before = self.blocks.iter().take(at.block).map(|block| block.lines);
        let own = self.blocks.get(at.block).into_iter().flat_map(|block| &block.pieces);
        let own = own.take(at.piece).filter(|piece| piece.ends).count();
        before.fold(own, usize::saturating_add)
    }

    /// The byte that a line starts at, or the last does.
    pub(super) fn line_start(&self, line: usize) -> usize {
        let (mut start, mut left) = (0_usize, line.min(self.lines));
        for block in &self.blocks {
            if left > block.lines {
                left = left.saturating_sub(block.lines);
                start = start.saturating_add(block.bytes);
                continue;
            }
            for piece in &block.pieces {
                if left == 0 {
                    return start;
                }
                start = start.saturating_add(piece.length());
                left = left.saturating_sub(piece.ends.into());
            }
            if left == 0 {
                return start;
            }
        }
        start
    }

    /// Where the line of a byte starts and ends, without its end.
    pub(super) fn line_around(&self, byte: usize) -> Range<usize> {
        let start = self.line_start(self.line(byte));
        let mut found = self.find(byte);
        while !found.ends {
            let Some(next) = self.next(&found) else {
                break;
            };
            found = next;
        }
        start..found.end()
    }

    /// The place between two characters at or before a byte.
    pub(super) fn stop_at(&self, byte: usize) -> usize {
        let found = self.find(byte.min(self.bytes));
        let own = byte.min(self.bytes).saturating_sub(found.start);
        found.start.saturating_add(stop_before(found.text, own.saturating_add(1)))
    }

    /// The place between two characters that is next after a byte, or before it.
    pub(super) fn step(&self, byte: usize, is_forward: bool) -> usize {
        let found = self.find(byte.min(self.bytes));
        let own = byte.min(self.bytes).saturating_sub(found.start);
        if is_forward {
            if own >= found.text.len() {
                return found.end().saturating_add(1).min(self.bytes);
            }
            let rest = found.text.get(own..).unwrap_or_default();
            let next = rest.graphemes(true).next().map_or(1, str::len);
            return byte.saturating_add(next).min(self.bytes);
        }
        if own > 0 {
            return found.start.saturating_add(stop_before(found.text, own));
        }
        let Some(before) = byte.checked_sub(1) else {
            return 0;
        };
        // The end of the line before, or the last character of a piece of the same.
        let found = self.find(before);
        if found.ends && found.end() == before {
            return before;
        }
        found.start.saturating_add(stop_before(found.text, found.text.len()))
    }

    /// Where the word that a byte is in or next to starts or ends, or the next one over: what Ctrl and an arrow go to.
    pub(super) fn word_step(&self, byte: usize, is_forward: bool) -> usize {
        let found = self.find(byte.min(self.bytes));
        let own = byte.min(self.bytes).saturating_sub(found.start);
        let words = found.text.unicode_word_indices();
        let to = if is_forward {
            let mut ends = words.map(|(at, word)| at.saturating_add(word.len()));
            ends.find(|&end| end > own)
        } else {
            words.map(|(at, _)| at).take_while(|&at| at < own).last()
        };
        match to {
            Some(to) => found.start.saturating_add(to),
            // Over the end of the line, and the rest of what is no word before it.
            None if is_forward && own < found.text.len() => found.end(),
            None if !is_forward && own > 0 => found.start,
            None => self.step(byte, is_forward),
        }
    }

    /// The word around a byte, or the spaces, or a sign: what a double click selects.
    pub(super) fn word_at(&self, byte: usize) -> Range<usize> {
        let found = self.find(byte.min(self.bytes));
        let own = byte.min(self.bytes).saturating_sub(found.start);
        let words = found.text.split_word_bound_indices();
        let mut words = words.map(|(at, word)| at..at.saturating_add(word.len()));
        // At the end of a line that is the last of it.
        let last = words.clone().next_back();
        let word = words.find(|word| word.end > own).or(last).unwrap_or(own..own);
        found.start.saturating_add(word.start)..found.start.saturating_add(word.end)
    }
}

/// The start of the last character that starts before a byte.
fn stop_before(text: &str, byte: usize) -> usize {
    // From a place that is near, and between two characters as far as anyone can tell: two letters of ASCII are never one.
    let from = byte.saturating_sub(LOOK_BACK);
    let bytes = text.as_bytes();
    let is_apart = |&at: &usize| {
        let pair = at.checked_sub(1).and_then(|before| bytes.get(before)).zip(bytes.get(at));
        at == 0 || pair.is_some_and(|(a, b)| a.is_ascii() && b.is_ascii())
    };
    let start = (0..=from).rev().find(is_apart).unwrap_or(0);
    let rest = text.get(start..).unwrap_or_default();
    let stops = rest.grapheme_indices(true).map(|(at, _)| start.saturating_add(at));
    stops.chain([text.len()]).take_while(|&at| at < byte).last().unwrap_or(0)
}

/// A text as pieces, the last of which ends a line if `ends` says so.
fn pieces(text: &str, ends: bool, guess: Guess) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut add = |text: &str, ends| {
        pieces.push(Piece { text: text.to_owned(), ends, height: guess.height(text.len()) });
    };
    let mut lines = text.split('\n').peekable();
    while let Some(mut line) = lines.next() {
        let ends = lines.peek().is_some() || ends;
        while line.len() > LONGEST {
            let cut = stop_before(line, line.floor_char_boundary(LONGEST).saturating_add(1));
            let cut = if cut == 0 { line.floor_char_boundary(LONGEST) } else { cut };
            let (first, rest) = line.split_at_checked(cut).unwrap_or((line, ""));
            add(first, false);
            line = rest;
        }
        add(line, ends);
    }
    pieces
}

fn blocks(pieces: Vec<Piece>) -> Vec<Block> {
    if pieces.len() <= MOST {
        return vec![Block::new(pieces)];
    }
    // Half full, for more may come.
    let mut blocks = Vec::with_capacity(pieces.len().div_ceil(MOST / 2));
    let mut pieces = pieces.into_iter();
    while pieces.len() > 0 {
        blocks.push(Block::new(pieces.by_ref().take(MOST / 2).collect()));
    }
    blocks
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const GUESS: Guess = Guess { line: 10, bytes: 7 };

    /// All that has to be true of it, whatever was done.
    fn check(text: &Text, model: &str) {
        assert_eq!(text.part(0..text.len()), model);
        assert_eq!((text.len(), text.lines()), (model.len(), model.split('\n').count()));
        let pieces: Vec<&Piece> = text.blocks.iter().flat_map(|block| &block.pieces).collect();
        let (last, others) = pieces.split_last().unwrap();
        assert!(!last.ends);
        assert!(others.iter().all(|piece| piece.ends || !piece.text.is_empty()));
        assert!(pieces.iter().all(|piece| piece.text.len() <= LONGEST));
        assert!(text.blocks.iter().all(|block| (1..=MOST).contains(&block.pieces.len())));
        let height: i64 = pieces.iter().map(|piece| i64::from(piece.height)).sum();
        assert_eq!(text.height(), height);
    }

    #[test]
    fn a_long_line_is_several_pieces_and_one_again() {
        let long = "ab \u{e9}".repeat(5000);
        let mut text = Text::new(&long, GUESS);
        check(&text, &long);
        assert_eq!(text.lines(), 1);
        assert_eq!(text.line_around(12_000), 0..long.len());
        // Over the seam between two of them in both directions, as anywhere.
        let seam = text.find(LONGEST).start;
        assert!(seam > 0);
        let before = text.step(seam, false);
        assert_eq!(text.step(before, true), seam);
        text.replace(100..long.len(), "");
        check(&text, long.get(..100).unwrap());
        assert_eq!(text.blocks[0].pieces.len(), 1);
        // So it is when what is left has room in one.
        let mut text = Text::new(&"x".repeat(12_000), GUESS);
        text.replace(0..8000, "");
        assert_eq!(text.blocks[0].pieces.len(), 1);
        let mut text = Text::new(&"x".repeat(12_000), GUESS);
        text.replace(LONGEST..11_000, "");
        text.replace(5000..LONGEST, "");
        assert_eq!(text.blocks[0].pieces.len(), 1);
    }

    #[test]
    fn an_accent_at_a_seam_joins_its_letter() {
        let mut text = Text::new(&"x".repeat(12_000), GUESS);
        assert_eq!(text.find(LONGEST).start, LONGEST);
        text.replace(LONGEST..LONGEST, "\u{301}");
        assert_eq!(text.step(LONGEST - 1, true), LONGEST + 2);
        // So it does when what was between them is deleted.
        let mut text = Text::new(&["x".repeat(LONGEST), "y\u{301}".repeat(1000)].concat(), GUESS);
        text.replace(LONGEST..LONGEST + 1, "");
        assert_eq!(text.step(LONGEST - 1, true), LONGEST + 2);
    }

    #[test]
    fn many_lines_are_many_blocks_and_few_again() {
        let many: String = (0..5000).map(|n| [&n.to_string(), "\n"].concat()).collect();
        let mut text = Text::new(&many, GUESS);
        check(&text, &many);
        assert_eq!((text.lines(), text.line(text.line_start(4321))), (5001, 4321));
        assert_eq!(text.part(text.line_around(text.line_start(4321))), "4321");
        let (from, to) = (text.line_start(3), text.line_start(4990));
        text.replace(from..to, "");
        check(&text, &[many.get(..from).unwrap(), many.get(to..).unwrap()].concat());
        assert_eq!(text.blocks.len(), 1);
    }

    #[test]
    fn words_and_characters_are_gone_over_whole() {
        let model = "Cafe\u{301}, the \u{1f468}\u{200d}\u{1f4bb}.\n\n  end";
        let text = Text::new(model, GUESS);
        let walk = |from: usize, step: &dyn Fn(usize) -> usize| {
            let mut stops = vec![from];
            loop {
                let last = stops[stops.len() - 1];
                let next = step(last);
                if next == last {
                    break stops;
                }
                stops.push(next);
            }
        };
        let forward = walk(0, &|at| text.step(at, true));
        let mut back = walk(model.len(), &|at| text.step(at, false));
        back.reverse();
        assert_eq!(forward, back);
        let own: Vec<usize> =
            model.grapheme_indices(true).map(|(at, _)| at).chain([model.len()]).collect();
        assert_eq!(forward, own);
        let end = model.len();
        assert_eq!(walk(0, &|at| text.word_step(at, true)), [0, 6, 11, 24, 25, 26, end]);
        assert_eq!(
            walk(end, &|at| text.word_step(at, false)),
            [end, end - 3, end - 5, 25, 24, 8, 0]
        );
        assert_eq!((text.word_at(2), text.word_at(24)), (0..6, 23..24));
        assert_eq!(text.word_at(25), 25..25);
    }

    proptest! {
        /// Any edits, against a plain string.
        #[test]
        fn it_is_what_a_plain_string_would_be(
            start in "([a-c \u{e9}\u{301}]|\n){0,60}",
            edits in prop::collection::vec(
                (any::<prop::sample::Index>(), 0..40_usize, "([a-c \u{e9}\u{1f600}]|\n){0,9}", 1..400_usize),
                0..30,
            ),
        ) {
            let mut model = start;
            let mut text = Text::new(&model, GUESS);
            for (at, length, new, times) in edits {
                let from = model.floor_char_boundary(at.index(model.len().saturating_add(1)));
                let to = from.saturating_add(length).min(model.len());
                let to = model.floor_char_boundary(to);
                // Now and then much at once.
                let new = if times > 370 { new.repeat(times.saturating_mul(4)) } else { new };
                text.replace(from..to, &new);
                model.replace_range(from..to, &new);
                check(&text, &model);
                let (before, after) = model.split_at(from);
                let line = text.line(from);
                prop_assert_eq!(line, before.matches('\n').count());
                let around = text.line_around(from);
                prop_assert_eq!(around.start, before.rfind('\n').map_or(0, |at| at.saturating_add(1)));
                let rest = after.split('\n').next().unwrap_or_default();
                prop_assert_eq!(around.end, from.saturating_add(rest.len()));
                prop_assert_eq!(text.line_start(line), around.start);
                prop_assert_eq!(text.part(from..around.end), rest);
                let found = text.find(from);
                prop_assert_eq!(text.find_down(found.top).at, found.at);
            }
        }
    }
}
