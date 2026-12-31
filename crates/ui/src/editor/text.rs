//! The text of an editor, in pieces: a letter typed in the middle of a hundred megabytes costs what it does in an empty text. No drawing
//! here, and nothing that depends on where it is seen.
//!
//! Pieces lie in blocks, and blocks in chunks. None of them is ever changed: a change makes new ones of those that it touches, and shares all others
//! with the text before it. So a clone costs nothing, whatever is done to the other one, and can go to a thread.

use std::ops::Range;
use std::sync::Arc;

use unicode_segmentation::UnicodeSegmentation;

/// The longest piece, in bytes. A longer line is several, which are laid out by themselves: then no line is too much to lay out
/// again at each letter.
pub(super) const LONGEST: usize = 8192;

/// How far before the end of the longest piece a place between two characters is looked for.
const LOOK_BACK: usize = 256;

/// Pieces in a block, at most and at least, unless it is the last of its chunk. And blocks in a chunk, unless that is the last.
const MOST: usize = 128;
const LEAST: usize = 32;

/// What there is in some of a text.
pub(super) trait Counted {
    fn bytes(&self) -> usize;
    /// The ends of lines.
    fn lines(&self) -> usize;
    /// The characters after the last end of a line, or all if there is none.
    fn tail(&self) -> usize;
}

/// The characters that a reader sees.
fn letters(text: &str) -> usize {
    // Of these no two are ever one, but for the end of a line, which is not in here.
    if text.is_ascii() { text.len() } else { text.graphemes(true).count() }
}

/// The characters after the last end of a line in some parts, and whether there is one.
fn tail<T: Counted>(parts: &[T]) -> (usize, bool) {
    let mut all = 0_usize;
    for part in parts.iter().rev() {
        all = all.saturating_add(part.tail());
        if part.lines() > 0 {
            return (all, true);
        }
    }
    (all, false)
}

/// A line, or a part of a long one.
#[derive(Clone, Debug)]
pub(super) struct Piece {
    pub(super) text: Arc<str>,
    /// The line ends after it.
    pub(super) ends: bool,
    /// If not, how many characters it has.
    tail: usize,
}

impl Piece {
    /// By which it is known among those that there are.
    pub(super) fn key(&self) -> *const () {
        Arc::as_ptr(&self.text).cast()
    }
}

impl Counted for Piece {
    fn bytes(&self) -> usize {
        self.text.len().saturating_add(self.ends.into())
    }

    fn lines(&self) -> usize {
        self.ends.into()
    }

    fn tail(&self) -> usize {
        self.tail
    }
}

/// Some of the text, and what it comes to.
#[derive(Clone, Debug)]
pub(super) struct Run<T> {
    parts: Arc<[T]>,
    bytes: usize,
    lines: usize,
    tail: usize,
}

impl<T: Counted> Run<T> {
    fn new(parts: Vec<T>) -> Self {
        let bytes = parts.iter().map(T::bytes).fold(0, usize::saturating_add);
        let lines = parts.iter().map(T::lines).fold(0, usize::saturating_add);
        let tail = tail(&parts).0;
        Self { parts: parts.into(), bytes, lines, tail }
    }
}

impl<T> Run<T> {
    pub(super) fn parts(&self) -> &[T] {
        &self.parts
    }

    /// Whether it is the very same, and not only one that says the same.
    pub(super) fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.parts, &other.parts)
    }

    /// By which it is known among those that there are.
    pub(super) fn key(&self) -> *const () {
        Arc::as_ptr(&self.parts).cast()
    }
}

impl Block {
    fn ends_a_line(&self) -> bool {
        self.parts.last().is_none_or(|piece| piece.ends)
    }
}

impl Chunk {
    fn ends_a_line(&self) -> bool {
        self.parts.last().is_none_or(Block::ends_a_line)
    }
}

impl<T> Counted for Run<T> {
    fn bytes(&self) -> usize {
        self.bytes
    }

    fn lines(&self) -> usize {
        self.lines
    }

    fn tail(&self) -> usize {
        self.tail
    }
}

/// What the text is made of, from the inside to the outside.
pub(super) type Block = Run<Piece>;
pub(super) type Chunk = Run<Block>;

/// Which piece.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct At {
    pub(super) chunk: usize,
    pub(super) block: usize,
    pub(super) piece: usize,
}

/// A piece with where it is.
#[derive(Clone, Copy, Debug)]
pub(super) struct Found<'a> {
    pub(super) at: At,
    pub(super) text: &'a str,
    /// The byte of the whole text that it starts at.
    pub(super) start: usize,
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
    /// At least one chunk, with at least one block, with at least one piece. Only the last piece of all ends no line, but for parts of long ones.
    all: Run<Chunk>,
}

/// The first of some parts that ends after a byte, or the last there is, and the byte that it starts at.
fn part_at<T: Counted>(parts: &[T], mut start: usize, byte: usize) -> Option<(usize, &T, usize)> {
    let last = parts.len().checked_sub(1)?;
    for (number, part) in parts.iter().enumerate() {
        let end = start.saturating_add(part.bytes());
        if number == last || byte < end {
            return Some((number, part, start));
        }
        start = end;
    }
    None
}

/// What some parts come to.
fn sum<T>(parts: &[T], before: usize, count: impl Fn(&T) -> usize) -> usize {
    parts.iter().take(before).map(count).fold(0, usize::saturating_add)
}

impl Text {
    pub(super) fn new(text: &str) -> Self {
        Self { all: Run::new(grouped(grouped(pieces(text, false)))) }
    }

    pub(super) fn chunks(&self) -> &[Chunk] {
        &self.all.parts
    }

    pub(super) const fn len(&self) -> usize {
        self.all.bytes
    }

    /// Lines, of which an empty text has one.
    pub(super) const fn lines(&self) -> usize {
        self.all.lines.saturating_add(1)
    }

    fn blocks(&self, chunk: usize) -> &[Block] {
        self.all.parts.get(chunk).map_or(&[], Run::parts)
    }

    fn pieces(&self, at: At) -> &[Piece] {
        self.blocks(at.chunk).get(at.block).map_or(&[], Run::parts)
    }

    /// All pieces in their order.
    pub(super) fn all_pieces(&self) -> impl Iterator<Item = &Piece> {
        let blocks = self.all.parts.iter().flat_map(|chunk| chunk.parts.iter());
        blocks.flat_map(|block| block.parts.iter())
    }

    /// The piece that a byte is in, or the last. That after the end of a line is in the next.
    pub(super) fn find(&self, byte: usize) -> Found<'_> {
        let find = || {
            let (chunk, blocks, start) = part_at(&self.all.parts, 0, byte)?;
            let (block, pieces, start) = part_at(&blocks.parts, start, byte)?;
            let (piece, found, start) = part_at(&pieces.parts, start, byte)?;
            let at = At { chunk, block, piece };
            Some(Found { at, text: &found.text, start, ends: found.ends })
        };
        find().unwrap_or(Found { at: At::default(), text: "", start: 0, ends: false })
    }

    /// The piece at a place, or the last there is.
    pub(super) fn get(&self, at: At) -> Found<'_> {
        let start = sum(&self.all.parts, at.chunk, Run::bytes)
            .saturating_add(sum(self.blocks(at.chunk), at.block, Run::bytes))
            .saturating_add(sum(self.pieces(at), at.piece, Piece::bytes));
        match self.pieces(at).get(at.piece) {
            Some(piece) => Found { at, text: &piece.text, start, ends: piece.ends },
            None => self.find(usize::MAX),
        }
    }

    pub(super) fn next(&self, found: &Found<'_>) -> Option<Found<'_>> {
        let At { chunk, block, piece } = found.at;
        let next = At { piece: piece.saturating_add(1), ..found.at };
        let after = At { chunk, block: block.saturating_add(1), piece: 0 };
        let beyond = At { chunk: chunk.saturating_add(1), ..At::default() };
        let find = |at: At| Some((at, self.pieces(at).get(at.piece)?));
        let (at, piece) = [next, after, beyond].into_iter().find_map(find)?;
        let start = found.end().saturating_add(found.ends.into());
        Some(Found { at, text: &piece.text, start, ends: piece.ends })
    }

    /// Puts another text in the place of some bytes, which are moved to the start of the characters they are in.
    pub(super) fn replace(&mut self, bytes: Range<usize>, new: &str) {
        let first = self.find(bytes.start.min(self.len()));
        let last = self.find(bytes.end.clamp(bytes.start, usize::MAX).min(self.len()));
        let before = bytes.start.min(self.len()).saturating_sub(first.start);
        let before = first.text.floor_char_boundary(before);
        let after = bytes.end.max(bytes.start).min(self.len()).saturating_sub(last.start);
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
        let new = pieces(&text, ends);
        self.splice(from, to, new);
    }

    /// Puts texts in the place of several parts, which are in order and none over another, between two characters each. All in one pass over the blocks.
    pub(super) fn replace_all(&mut self, edits: &[(Range<usize>, &str)]) {
        if let [(bytes, new)] = edits {
            return self.replace(bytes.clone(), new);
        }
        let last = self.chunks().last().map(Run::key);
        let mut edits = edits.iter().peekable();
        let (mut chunks, mut later) = (Vec::new(), Vec::new());
        // How many bytes there are more now, before the place that it is at, as two numbers.
        let (mut gone, mut come) = (0_usize, 0_usize);
        let (mut start, mut is_after_end) = (0_usize, true);
        for chunk in self.all.parts.iter() {
            let end = start.saturating_add(chunk.bytes);
            let is_last_chunk = Some(chunk.key()) == last;
            if edits.peek().is_none_or(|edit| edit.0.start >= end && !is_last_chunk) {
                is_after_end = chunk.ends_a_line();
                chunks.push(chunk.clone());
                start = end;
                continue;
            }
            let mut blocks = Vec::new();
            for (number, block) in (1_usize..).zip(chunk.parts.iter()) {
                let end = start.saturating_add(block.bytes);
                // It may have no byte, after a line that ends the one before.
                let is_last = is_last_chunk && number == chunk.parts.len();
                // Long lines have seams, which `replace` knows how to deal with. Only the last piece of all may end no line.
                let is_simple =
                    is_after_end && block.lines.saturating_add(is_last.into()) >= block.parts.len();
                let mut own = Vec::new();
                while let Some((bytes, new)) = edits.next_if(|edit| edit.0.start < end || is_last) {
                    if is_simple && (bytes.end < end || is_last) {
                        own.push((bytes.clone(), *new));
                        gone = gone.saturating_add(bytes.len());
                        come = come.saturating_add(new.len());
                    } else {
                        let now = |byte: usize| byte.saturating_sub(gone).saturating_add(come);
                        later.push((now(bytes.start)..now(bytes.end), *new));
                    }
                }
                if own.is_empty() {
                    blocks.push(block.clone());
                } else {
                    blocks.extend(grouped(changed(&block.parts, start, &own)));
                }
                is_after_end = block.ends_a_line();
                start = end;
            }
            chunks.extend(grouped(blocks));
        }
        self.all = Run::new(chunks);
        for (bytes, new) in later.into_iter().rev() {
            self.replace(bytes, new);
        }
    }

    /// Puts pieces in the place of those from one to another, both of which go.
    fn splice(&mut self, from: At, to: At, new: Vec<Piece>) {
        let before = |parts: usize| parts.saturating_add(1);
        let mut pieces: Vec<Piece> = self.pieces(from).iter().take(from.piece).cloned().collect();
        pieces.extend(new);
        pieces.extend(self.pieces(to).iter().skip(before(to.piece)).cloned());
        // Few are put together with those of the next.
        let mut rest = self.blocks(to.chunk).iter().skip(before(to.block));
        if pieces.len() < LEAST
            && let Some(next) = rest.next()
        {
            pieces.extend(next.parts.iter().cloned());
        }
        let mut blocks: Vec<Block> =
            self.blocks(from.chunk).iter().take(from.block).cloned().collect();
        blocks.extend(grouped(pieces));
        blocks.extend(rest.cloned());
        let mut rest = self.all.parts.iter().skip(before(to.chunk));
        if blocks.len() < LEAST
            && let Some(next) = rest.next()
        {
            blocks.extend(next.parts.iter().cloned());
        }
        let mut chunks: Vec<Chunk> = self.all.parts.iter().take(from.chunk).cloned().collect();
        chunks.extend(grouped(blocks));
        chunks.extend(rest.cloned());
        self.all = Run::new(chunks);
    }

    /// The start of the character that a byte is in, or the end of all.
    pub(super) fn floor(&self, byte: usize) -> usize {
        let found = self.find(byte.min(self.len()));
        let own = byte.min(self.len()).saturating_sub(found.start);
        found.start.saturating_add(found.text.floor_char_boundary(own))
    }

    /// Some of the text, from the start of a character to that of another.
    pub(super) fn part(&self, bytes: Range<usize>) -> String {
        let mut part = String::with_capacity(bytes.len().min(self.len()));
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
        sum(&self.all.parts, at.chunk, Run::lines)
            .saturating_add(sum(self.blocks(at.chunk), at.block, Run::lines))
            .saturating_add(sum(self.pieces(at), at.piece, Piece::lines))
    }

    /// How many characters are before a byte in its line.
    pub(super) fn column(&self, byte: usize) -> usize {
        let found = self.find(byte.min(self.len()));
        let own = found.text.floor_char_boundary(byte.min(self.len()).saturating_sub(found.start));
        let own = letters(found.text.get(..own).unwrap_or_default());
        let At { chunk, block, piece } = found.at;
        let (pieces, is_all) = tail(self.pieces(found.at).get(..piece).unwrap_or_default());
        let own = own.saturating_add(pieces);
        if is_all {
            return own;
        }
        let (blocks, is_all) = tail(self.blocks(chunk).get(..block).unwrap_or_default());
        let own = own.saturating_add(blocks);
        if is_all {
            return own;
        }
        own.saturating_add(tail(self.chunks().get(..chunk).unwrap_or_default()).0)
    }

    /// The byte that a line starts at, or the last does.
    pub(super) fn line_start(&self, line: usize) -> usize {
        /// The part that so many ends of lines are in, the last of them at its end at the latest. Counts down what is before it.
        fn after<'a, T: Counted>(
            parts: &'a [T],
            left: &mut usize,
            start: &mut usize,
        ) -> Option<&'a T> {
            parts.iter().find(|part| {
                let is_before = *left > part.lines();
                if is_before {
                    *left = left.saturating_sub(part.lines());
                    *start = start.saturating_add(part.bytes());
                }
                !is_before
            })
        }
        let (mut start, mut left) = (0_usize, line.min(self.all.lines));
        if left == 0 {
            return 0;
        }
        let chunk = after(&self.all.parts, &mut left, &mut start);
        let block = chunk.and_then(|chunk| after(&chunk.parts, &mut left, &mut start));
        let piece = block.and_then(|block| after(&block.parts, &mut left, &mut start));
        start.saturating_add(piece.map_or(0, Piece::bytes))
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
        let found = self.find(byte.min(self.len()));
        let own = byte.min(self.len()).saturating_sub(found.start);
        found.start.saturating_add(stop_before(found.text, own.saturating_add(1)))
    }

    /// The place between two characters that is next after a byte, or before it.
    pub(super) fn step(&self, byte: usize, is_forward: bool) -> usize {
        let found = self.find(byte.min(self.len()));
        let own = byte.min(self.len()).saturating_sub(found.start);
        if is_forward {
            if own >= found.text.len() {
                return found.end().saturating_add(1).min(self.len());
            }
            let rest = found.text.get(own..).unwrap_or_default();
            let next = rest.graphemes(true).next().map_or(1, str::len);
            return byte.saturating_add(next).min(self.len());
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
        let found = self.find(byte.min(self.len()));
        let own = byte.min(self.len()).saturating_sub(found.start);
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
        let found = self.find(byte.min(self.len()));
        let own = byte.min(self.len()).saturating_sub(found.start);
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
fn pieces(text: &str, ends: bool) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut add = |text: &str, ends| {
        let tail = if ends { 0 } else { letters(text) };
        pieces.push(Piece { text: text.into(), ends, tail });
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

/// The pieces of a block, the first of which starts at a byte, with other texts in the place of some of its bytes. Each piece ends a line, or is the last of all.
fn changed(old: &[Piece], start: usize, edits: &[(Range<usize>, &str)]) -> Vec<Piece> {
    let mut all = Vec::with_capacity(old.len());
    let mut edits = edits.iter().peekable();
    let mut old = old.iter().peekable();
    let mut start = start;
    while let Some(first) = old.next() {
        let mut piece = first;
        let mut end = start.saturating_add(piece.bytes());
        let is_here =
            |edit: &&(Range<usize>, &str), end: usize, is_last: bool| edit.0.start < end || is_last;
        let is_last = old.peek().is_none();
        if edits.peek().is_none_or(|edit| !is_here(edit, end, is_last)) {
            all.push(piece.clone());
            start = end;
            continue;
        }
        let (mut text, mut from) = (String::with_capacity(piece.bytes()), 0_usize);
        loop {
            let is_last = old.peek().is_none();
            let Some((bytes, new)) = edits.next_if(|edit| is_here(edit, end, is_last)) else {
                break;
            };
            let to = bytes.start.saturating_sub(start);
            text.push_str(piece.text.get(from..to).unwrap_or_default());
            text.push_str(new);
            // To the piece that it ends in, which is another if the end of a line goes.
            while bytes.end >= end
                && let Some(next) = old.next()
            {
                (start, piece) = (end, next);
                end = start.saturating_add(piece.bytes());
            }
            from = bytes.end.saturating_sub(start);
        }
        text.push_str(piece.text.get(from..).unwrap_or_default());
        all.extend(pieces(&text, piece.ends));
        start = end;
    }
    all
}

/// Puts parts together, no more than there may be.
fn grouped<T: Counted>(parts: Vec<T>) -> Vec<Run<T>> {
    if parts.len() <= MOST {
        return vec![Run::new(parts)];
    }
    // Half full, for more may come.
    let mut runs = Vec::with_capacity(parts.len().div_ceil(MOST / 2));
    let mut parts = parts.into_iter();
    while parts.len() > 0 {
        runs.push(Run::new(parts.by_ref().take(MOST / 2).collect()));
    }
    runs
}

#[cfg(test)]
pub(super) mod tests {
    use proptest::prelude::*;

    use super::*;

    /// All that has to be true of it, whatever was done.
    pub(in crate::editor) fn check(text: &Text, model: &str) {
        assert_eq!(text.part(0..text.len()), model);
        assert_eq!((text.len(), text.lines()), (model.len(), model.split('\n').count()));
        let pieces: Vec<&Piece> = text.all_pieces().collect();
        let (last, others) = pieces.split_last().unwrap();
        assert!(!last.ends);
        assert!(others.iter().all(|piece| piece.ends || !piece.text.is_empty()));
        assert!(pieces.iter().all(|piece| piece.text.len() <= LONGEST));
        assert!((1..=MOST).contains(&text.chunks().len()) || model.len() > 1 << 20);
        for chunk in text.chunks() {
            assert!((1..=MOST).contains(&chunk.parts.len()));
            assert!(chunk.parts.iter().all(|block| (1..=MOST).contains(&block.parts.len())));
        }
    }

    fn first_block(text: &Text) -> usize {
        text.pieces(At::default()).len()
    }

    #[test]
    fn a_long_line_is_several_pieces_and_one_again() {
        let long = "ab \u{e9}".repeat(5000);
        let mut text = Text::new(&long);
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
        assert_eq!(first_block(&text), 1);
        // So it is when what is left has room in one.
        let mut text = Text::new(&"x".repeat(12_000));
        text.replace(0..8000, "");
        assert_eq!(first_block(&text), 1);
        let mut text = Text::new(&"x".repeat(12_000));
        text.replace(LONGEST..11_000, "");
        text.replace(5000..LONGEST, "");
        assert_eq!(first_block(&text), 1);
    }

    #[test]
    fn an_accent_at_a_seam_joins_its_letter() {
        let mut text = Text::new(&"x".repeat(12_000));
        assert_eq!(text.find(LONGEST).start, LONGEST);
        text.replace(LONGEST..LONGEST, "\u{301}");
        assert_eq!(text.step(LONGEST - 1, true), LONGEST + 2);
        // So it does when what was between them is deleted.
        let mut text = Text::new(&["x".repeat(LONGEST), "y\u{301}".repeat(1000)].concat());
        text.replace(LONGEST..LONGEST + 1, "");
        assert_eq!(text.step(LONGEST - 1, true), LONGEST + 2);
    }

    #[test]
    fn many_lines_are_many_blocks_and_few_again() {
        let many: String = (0..5000).map(|n| [&n.to_string(), "\n"].concat()).collect();
        let mut text = Text::new(&many);
        check(&text, &many);
        assert_eq!((text.lines(), text.line(text.line_start(4321))), (5001, 4321));
        assert_eq!(text.part(text.line_around(text.line_start(4321))), "4321");
        let (from, to) = (text.line_start(3), text.line_start(4990));
        text.replace(from..to, "");
        check(&text, &[many.get(..from).unwrap(), many.get(to..).unwrap()].concat());
        assert_eq!(text.blocks(0).len(), 1);
    }

    #[test]
    fn words_and_characters_are_gone_over_whole() {
        let model = "Cafe\u{301}, the \u{1f468}\u{200d}\u{1f4bb}.\n\n  end";
        let text = Text::new(model);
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
        /// Many places at once, as one after the other.
        #[test]
        fn all_at_once_is_as_good_as_one_by_one(
            words in prop::collection::vec("[a-c \u{e9}]{0,9}|\n", 1..9),
            times in 1..4000_usize,
            places in prop::collection::vec((any::<prop::sample::Index>(), 0..300_usize), 0..60),
            new in prop::collection::vec("([ab\u{e9}\u{301}]|\n){0,4}", 60),
            long in any::<bool>(),
        ) {
            let start = [words.concat().as_str(), if long { "" } else { "\n" }].concat().repeat(times);
            let mut model = start.clone();
            let mut text = Text::new(&start);
            let mut places: Vec<_> = places.iter().map(|(at, length)| {
                let from = start.floor_char_boundary(at.index(start.len().saturating_add(1)));
                from..start.floor_char_boundary(from.saturating_add(*length).min(start.len()))
            }).collect();
            places.sort_by_key(|bytes| (bytes.start, bytes.end));
            let mut last = 0;
            places.retain(|bytes| {
                let is_free = bytes.start >= last;
                last = if is_free { bytes.end } else { last };
                is_free
            });
            let edits: Vec<_> = places.into_iter().zip(new.iter().map(String::as_str)).collect();
            for (bytes, new) in edits.iter().rev() {
                model.replace_range(bytes.clone(), new);
            }
            text.replace_all(&edits);
            check(&text, &model);
        }

        /// In lines of many pieces and blocks, and between others.
        #[test]
        fn a_column_is_what_one_would_count(
            words in prop::collection::vec("[a-c \u{e9}\u{301}\u{1f600}]{1,9}|\n", 1..9),
            times in 1..9000_usize,
            edits in prop::collection::vec((any::<prop::sample::Index>(), 0..9000_usize, "[ab\u{e9}]{0,3}\n?"), 0..4),
            at in any::<prop::sample::Index>(),
        ) {
            // An accent alone at the start of a piece would be one for some and none for others.
            let start = ["a", &words.concat().replace("\n\u{301}", "\n")].concat().repeat(times);
            let mut text = Text::new(&start);
            for (at, length, new) in edits {
                let from = text.stop_at(at.index(text.len().saturating_add(1)));
                let to = text.stop_at(from.saturating_add(length));
                text.replace(from..to, &new);
            }
            let byte = text.stop_at(at.index(text.len().saturating_add(1)));
            let line = text.line_around(byte).start;
            let before = text.part(line..byte);
            prop_assert_eq!(text.column(byte), before.graphemes(true).count());
        }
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
            let mut text = Text::new(&model);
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
                prop_assert_eq!(text.get(found.at).start, found.start);
                prop_assert_eq!(text.floor(from.saturating_add(1)), model.floor_char_boundary(from.saturating_add(1)));
            }
        }
    }
}
