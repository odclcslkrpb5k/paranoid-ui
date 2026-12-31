//! How high the pieces of a text are in one view of it: as they were laid out, or as is guessed until then.

use std::collections::HashMap;

use super::text::{At, Block, Chunk, Piece, Text};

/// How high a piece will be that was not laid out yet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Guess {
    /// The height of a line.
    pub(super) line: i32,
    /// How many bytes have room in one.
    pub(super) bytes: usize,
}

impl Guess {
    fn height(self, piece: &Piece) -> i32 {
        let lines = piece.text.len().div_ceil(self.bytes.max(1)).max(1);
        i32::try_from(lines).unwrap_or(i32::MAX).saturating_mul(self.line)
    }

    fn block(self, block: &Block) -> i64 {
        // If no line is broken there is nothing to look at.
        if self.bytes == usize::MAX {
            let pieces = i64::try_from(block.parts().len()).unwrap_or(i64::MAX);
            return pieces.saturating_mul(self.line.into());
        }
        total(block.parts().iter().map(|piece| self.height(piece).into()))
    }
}

fn total(heights: impl Iterator<Item = i64>) -> i64 {
    heights.fold(0, i64::saturating_add)
}

/// Those of a block.
#[derive(Clone, Debug, Default)]
struct Tall {
    height: i64,
    /// Of each piece, once one of them was laid out. Until then all are as guessed.
    pieces: Option<Box<[i32]>>,
}

impl Tall {
    fn guessed(block: &Block, guess: Guess) -> Self {
        Self { height: guess.block(block), pieces: None }
    }

    fn piece(&self, number: usize, piece: &Piece, guess: Guess) -> i32 {
        let known = self.pieces.as_ref().and_then(|pieces| pieces.get(number));
        known.copied().unwrap_or_else(|| guess.height(piece))
    }
}

/// Those of a chunk.
#[derive(Clone, Debug)]
struct Taller {
    height: i64,
    blocks: Vec<Tall>,
}

impl Taller {
    fn new(blocks: Vec<Tall>) -> Self {
        Self { height: total(blocks.iter().map(|block| block.height)), blocks }
    }
}

/// The heights of a text. Each call is told the text that they are of.
#[derive(Clone, Debug)]
pub(super) struct Heights {
    guess: Guess,
    chunks: Vec<Taller>,
    all: i64,
    /// Room for something that is no part of the text, before what, and how high.
    gap: Option<(Before, i64)>,
}

/// What something is before that is between two lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Before {
    Piece(At),
    /// After the last.
    End,
}

/// How many of two lists are the same at the start, and of what is left at the end.
fn shared<A, B>(old: &[A], new: &[B], is_same: impl Fn(&A, &B) -> bool) -> (usize, usize) {
    let start = old.iter().zip(new).take_while(|(a, b)| is_same(a, b)).count();
    let most = old.len().min(new.len()).saturating_sub(start);
    let end = old.iter().rev().zip(new.iter().rev()).take(most);
    (start, end.take_while(|(a, b)| is_same(a, b)).count())
}

/// Those between what is shared.
fn between<T>(all: &[T], (start, end): (usize, usize)) -> &[T] {
    all.get(start..all.len().saturating_sub(end)).unwrap_or_default()
}

impl Heights {
    pub(super) fn new(text: &Text, guess: Guess) -> Self {
        let chunk = |chunk: &Chunk| {
            Taller::new(chunk.parts().iter().map(|block| Tall::guessed(block, guess)).collect())
        };
        let chunks = text.chunks().iter().map(chunk).collect();
        let mut new = Self { guess, chunks, all: 0, gap: None };
        new.count();
        new
    }

    fn count(&mut self) {
        self.all = total(self.chunks.iter().map(|chunk| chunk.height));
    }

    pub(super) fn all(&self) -> i64 {
        self.all.saturating_add(self.gap.map_or(0, |(_, height)| height))
    }

    pub(super) const fn set_gap(&mut self, gap: Option<(Before, i64)>) {
        self.gap = gap;
    }

    /// How far down the gap is.
    pub(super) fn gap_top(&self, text: &Text) -> i64 {
        match self.gap {
            Some((Before::Piece(at), _)) => self.own_top(text, at),
            Some((Before::End, _)) | None => self.all,
        }
    }

    /// How much of a gap is right before a piece.
    pub(super) fn gap_before(&self, at: At) -> i64 {
        match self.gap {
            Some((Before::Piece(before), height)) if before == at => height,
            Some(_) | None => 0,
        }
    }

    fn block(&self, at: At) -> Option<&Tall> {
        self.chunks.get(at.chunk)?.blocks.get(at.block)
    }

    /// The pieces of a block, with the height of each.
    fn pieces<'a>(&'a self, text: &'a Text, at: At) -> impl Iterator<Item = (&'a Piece, i32)> {
        let block = text.chunks().get(at.chunk).and_then(|chunk| chunk.parts().get(at.block));
        let tall = self.block(at);
        let pieces = block.map_or(&[][..], |block| block.parts()).iter().enumerate();
        pieces.map(move |(number, piece)| {
            let height = tall.map_or(0, |tall| tall.piece(number, piece, self.guess));
            (piece, height)
        })
    }

    pub(super) fn height(&self, text: &Text, at: At) -> i32 {
        self.pieces(text, at).nth(at.piece).map_or(0, |(_, height)| height)
    }

    /// How far down the top of a piece is.
    pub(super) fn top(&self, text: &Text, at: At) -> i64 {
        let gap = match self.gap {
            Some((Before::Piece(before), height)) if before <= at => height,
            Some(_) | None => 0,
        };
        self.own_top(text, at).saturating_add(gap)
    }

    /// The same without the gap.
    fn own_top(&self, text: &Text, at: At) -> i64 {
        let chunks = self.chunks.iter().take(at.chunk).map(|chunk| chunk.height);
        let own = self.chunks.get(at.chunk).into_iter();
        let blocks = own.flat_map(|chunk| chunk.blocks.iter().take(at.block)).map(|b| b.height);
        let pieces = self.pieces(text, at).take(at.piece).map(|(_, height)| height.into());
        total(chunks.chain(blocks).chain(pieces))
    }

    /// The piece that is so far down, or the last. In a gap it is the one after it.
    pub(super) fn find_down(&self, text: &Text, y: i64) -> At {
        match self.gap {
            Some((Before::Piece(at), height)) => {
                let top = self.own_top(text, at);
                if y < top {
                    self.own_down(text, y)
                } else {
                    self.own_down(text, y.saturating_sub(height).max(top))
                }
            }
            Some((Before::End, _)) | None => self.own_down(text, y),
        }
    }

    fn own_down(&self, text: &Text, y: i64) -> At {
        fn down(heights: impl ExactSizeIterator<Item = i64>, top: &mut i64, y: i64) -> usize {
            let last = heights.len().saturating_sub(1);
            for (number, height) in heights.enumerate().take(last) {
                let bottom = top.saturating_add(height);
                if y < bottom {
                    return number;
                }
                *top = bottom;
            }
            last
        }
        let mut top = 0;
        let chunk = down(self.chunks.iter().map(|chunk| chunk.height), &mut top, y);
        let blocks = self.chunks.get(chunk).map_or(&[][..], |chunk| &chunk.blocks);
        let block = down(blocks.iter().map(|block| block.height), &mut top, y);
        let at = At { chunk, block, piece: 0 };
        let pieces: Vec<i64> = self.pieces(text, at).map(|(_, height)| height.into()).collect();
        At { piece: down(pieces.into_iter(), &mut top, y), ..at }
    }

    /// Notes how high a piece turned out.
    pub(super) fn set(&mut self, text: &Text, at: At, height: i32) {
        let before = self.height(text, at);
        if before == height {
            return;
        }
        let mut pieces: Box<[i32]> = self.pieces(text, at).map(|(_, height)| height).collect();
        let more = i64::from(height).saturating_sub(before.into());
        let Some(chunk) = self.chunks.get_mut(at.chunk) else { return };
        let Some(block) = chunk.blocks.get_mut(at.block) else { return };
        if let Some(piece) = pieces.get_mut(at.piece) {
            *piece = height;
            block.pieces = Some(pieces);
            block.height = block.height.saturating_add(more);
            chunk.height = chunk.height.saturating_add(more);
            self.all = self.all.saturating_add(more);
        }
    }

    /// Goes over to another text that was made from the one they are of. What is in both keeps its height.
    pub(super) fn follow(&mut self, old: &Text, new: &Text) {
        let same = shared(old.chunks(), new.chunks(), Chunk::is);
        let old_chunks = between(old.chunks(), same);
        let old_blocks: Vec<&Block> = old_chunks.iter().flat_map(Chunk::parts).collect();
        let new_chunks = between(new.chunks(), same);
        let new_blocks: Vec<&Block> = new_chunks.iter().flat_map(Chunk::parts).collect();
        let first = same.0.min(self.chunks.len());
        let end = first.saturating_add(old_chunks.len()).min(self.chunks.len());
        let tall: Vec<Tall> =
            self.chunks.drain(first..end).flat_map(|chunk| chunk.blocks).collect();

        let blocks = shared(&old_blocks, &new_blocks, |old, new| old.is(new));
        let middle = self.between_blocks(
            (between(&old_blocks, blocks), between(&tall, blocks)),
            between(&new_blocks, blocks),
        );
        let last = tall.len().saturating_sub(blocks.1);
        let mut tall = tall.into_iter().enumerate();
        let start: Vec<Tall> = tall.by_ref().take(blocks.0).map(|(_, tall)| tall).collect();
        let rest = tall.skip_while(|(number, _)| *number < last).map(|(_, tall)| tall);
        let mut all = start.into_iter().chain(middle).chain(rest);
        let chunks: Vec<Taller> = new_chunks
            .iter()
            .map(|chunk| Taller::new(all.by_ref().take(chunk.parts().len()).collect()))
            .collect();
        drop(self.chunks.splice(first..first, chunks));
        self.count();
    }

    /// Blocks between the first that is another and the last. Those that are in both keep their heights, and so do the pieces of the others that are.
    fn between_blocks(&self, (old, tall): (&[&Block], &[Tall]), new: &[&Block]) -> Vec<Tall> {
        let mut blocks: HashMap<_, _> =
            old.iter().map(|block| block.key()).zip(old.iter().zip(tall)).collect();
        let same: Vec<Option<&Tall>> =
            new.iter().map(|block| Some(blocks.remove(&block.key())?.1)).collect();
        let mut pieces = HashMap::new();
        for (block, tall) in blocks.into_values() {
            let heights = tall.pieces.iter().flat_map(|pieces| pieces.iter());
            pieces.extend(block.parts().iter().map(Piece::key).zip(heights));
        }
        let of = |(block, same): (&&Block, Option<&Tall>)| {
            if let Some(same) = same {
                return same.clone();
            }
            let parts = block.parts();
            if pieces.is_empty() || !parts.iter().any(|piece| pieces.contains_key(&piece.key())) {
                return Tall::guessed(block, self.guess);
            }
            let height = |piece: &Piece| {
                let known = pieces.get(&piece.key());
                known.map_or_else(|| self.guess.height(piece), |height| **height)
            };
            let heights: Box<[i32]> = parts.iter().map(height).collect();
            let height = total(heights.iter().copied().map(i64::from));
            Tall { height, pieces: Some(heights) }
        };
        new.iter().zip(same).map(of).collect()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const GUESS: Guess = Guess { line: 10, bytes: 7 };

    /// Every piece with its height and its top, by going over all of them.
    fn all(heights: &Heights, text: &Text) -> Vec<(At, i32, i64)> {
        let (mut next, mut top, mut all) = (Some(text.find(0)), 0_i64, Vec::new());
        while let Some(found) = next {
            let height = heights.height(text, found.at);
            all.push((found.at, height, top));
            top = top.saturating_add(height.into());
            next = text.next(&found);
        }
        assert_eq!(heights.all(), top);
        all
    }

    #[test]
    fn a_gap_moves_what_is_after_it() {
        let text = Text::new(&"one line\n".repeat(300));
        let mut heights = Heights::new(&text, GUESS);
        let line = i64::from(heights.height(&text, At::default()));
        let (all, at) = (heights.all(), |line: usize| text.find(text.line_start(line)).at);
        heights.set_gap(Some((Before::Piece(at(200)), 55)));
        assert_eq!((heights.all(), heights.gap_top(&text)), (all + 55, 200 * line));
        assert_eq!(heights.top(&text, at(199)), 199 * line);
        assert_eq!(heights.top(&text, at(200)), 200 * line + 55);
        assert_eq!((heights.gap_before(at(200)), heights.gap_before(at(199))), (55, 0));
        // In the gap it is the piece after it.
        let top = 200 * line;
        for (y, number) in
            [(-1, 199), (0, 200), (54, 200), (55, 200), (54 + line, 200), (55 + line, 201)]
        {
            assert_eq!(heights.find_down(&text, top + y), at(number), "{y}");
        }
        heights.set_gap(Some((Before::End, 55)));
        assert_eq!((heights.gap_top(&text), heights.top(&text, at(299))), (all, 299 * line));
        assert_eq!(heights.find_down(&text, all + 9), text.find(usize::MAX).at);
    }

    proptest! {
        /// Any edits, with pieces laid out between them.
        #[test]
        fn heights_stay_with_their_pieces(
            lines in 1..700_usize,
            steps in prop::collection::vec(
                (any::<prop::sample::Index>(), 0..300_usize, 0..200_usize, any::<prop::sample::Index>(), 0..90_i32),
                1..12,
            ),
        ) {
            let mut text = Text::new(&"one line\n".repeat(lines));
            let mut heights = Heights::new(&text, GUESS);
            for (at, length, more, seen, height) in steps {
                let seen = text.find(seen.index(text.len().saturating_add(1))).at;
                heights.set(&text, seen, height);
                prop_assert_eq!(heights.height(&text, seen), height);
                let from = at.index(text.len().saturating_add(1));
                let bytes = from..from.saturating_add(length).min(text.len());
                let old = text.clone();
                let before = all(&heights, &old);
                text.replace(bytes.clone(), &"x\n".repeat(more));
                heights.follow(&old, &text);
                let after = all(&heights, &text);
                // What is before the piece of the change keeps its height, and what is after it.
                let first = old.find(bytes.start).at;
                let start = before.iter().take_while(|piece| piece.0 < first).count();
                let heights_of = |all: &[(At, i32, i64)]| all.iter().map(|piece| piece.1).collect::<Vec<_>>();
                prop_assert_eq!(heights_of(before.get(..start).unwrap()), heights_of(after.get(..start).unwrap()));
                let last = old.find(bytes.end).at;
                let end = before.iter().filter(|piece| piece.0 > last).count();
                prop_assert_eq!(
                    heights_of(before.get(before.len().saturating_sub(end)..).unwrap()),
                    heights_of(after.get(after.len().saturating_sub(end)..).unwrap())
                );
                for &(at, height, top) in after.iter().step_by(37) {
                    prop_assert_eq!(heights.top(&text, at), top);
                    if height > 0 {
                        prop_assert_eq!(heights.find_down(&text, top), at);
                    }
                }
            }
        }
    }
}
