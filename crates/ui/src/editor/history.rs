//! What an editor can undo, in the steps that people think in: a word typed, a run of characters deleted, a paste.

use std::collections::VecDeque;
use std::ops::Range;

use super::shared::LineEnds;

/// Which of all texts that an editor has had: that after a change, or before the first. Undoing back to a text gives the same one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u64);

/// The bytes that all steps may hold. Beyond them the oldest are forgotten, but never the last.
const MOST_BYTES: usize = 16 << 20;

/// What was done, which says what can be one step with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Typed,
    /// By Backspace, or by Delete.
    Erased,
    /// A step by itself.
    Other,
}

/// Some bytes in the place of others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Swap {
    /// Where, in the text before the step.
    pub(super) at: usize,
    pub(super) removed: String,
    pub(super) inserted: String,
}

impl Swap {
    fn end(&self) -> usize {
        self.at.saturating_add(self.inserted.len())
    }
}

/// What is taken back at once.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Step {
    /// In the order of the text, none of them over another.
    pub(super) swaps: Vec<Swap>,
    /// What was selected before: from where, and to where the caret was. Nothing if nobody did it with a caret.
    pub(super) before: Option<(usize, usize)>,
    /// The same afterwards, if the caret does not go to the end of its first place.
    pub(super) after: Option<(usize, usize)>,
    /// How lines ended before it, and after, if that is another.
    pub(super) ends: Option<(LineEnds, LineEnds)>,
    /// What the application calls it.
    pub(super) mark: Option<u64>,
}

impl Step {
    fn bytes(&self) -> usize {
        let bytes = |swap: &Swap| swap.removed.len().saturating_add(swap.inserted.len());
        self.swaps.iter().map(bytes).fold(0, usize::saturating_add)
    }

    /// What it does, one after the other: from the last place to the first, so that none moves those that are still to come.
    pub(super) fn forward(&self) -> impl Iterator<Item = (Range<usize>, &str)> {
        let one = |swap: &Swap| swap.at..swap.at.saturating_add(swap.removed.len());
        self.swaps.iter().rev().map(move |swap| (one(swap), swap.inserted.as_str()))
    }

    /// The same for taking it back.
    pub(super) fn backward(&self) -> Vec<(Range<usize>, &str)> {
        let (mut removed, mut inserted) = (0_usize, 0_usize);
        let one = |swap| {
            let Swap { at, removed: old, inserted: new }: &Swap = swap;
            let start = at.saturating_sub(removed).saturating_add(inserted);
            removed = removed.saturating_add(old.len());
            inserted = inserted.saturating_add(new.len());
            (start..start.saturating_add(new.len()), old.as_str())
        };
        let mut all: Vec<_> = self.swaps.iter().map(one).collect();
        all.reverse();
        all
    }

    /// The end of what the first of its places has now, for the caret.
    pub(super) fn end(&self) -> usize {
        self.swaps.first().map_or(0, Swap::end)
    }

    /// Makes another part of this one, if it goes on where this stopped and begins no new word.
    fn takes(&mut self, next: &Self, kind: Kind) -> bool {
        let ([own], [next]) = (self.swaps.as_mut_slice(), next.swaps.as_slice()) else {
            return false;
        };
        match kind {
            Kind::Typed if next.removed.is_empty() && own.end() == next.at => {
                let was_space = own.inserted.ends_with(char::is_whitespace);
                let is_space = next.inserted.starts_with(char::is_whitespace);
                let is_new = was_space && !is_space || next.inserted.contains('\n');
                if !is_new {
                    own.inserted.push_str(&next.inserted);
                }
                !is_new
            }
            Kind::Erased if next.inserted.is_empty() && own.inserted.is_empty() => {
                if next.at.saturating_add(next.removed.len()) == own.at {
                    own.removed.insert_str(0, &next.removed);
                    own.at = next.at;
                } else if next.at == own.at {
                    own.removed.push_str(&next.removed);
                } else {
                    return false;
                }
                true
            }
            Kind::Typed | Kind::Erased | Kind::Other => false,
        }
    }
}

/// A step between two texts.
#[derive(Clone, Debug)]
struct Done {
    step: Step,
    from: Version,
    to: Version,
}

/// Steps done, and those undone that can be done again.
#[derive(Clone, Debug, Default)]
pub(super) struct History {
    done: VecDeque<Done>,
    undone: Vec<Done>,
    bytes: usize,
    /// What the last step was, while another may become part of it.
    open: Option<Kind>,
    /// The text that was set, the one there is, and the last one made.
    first: Version,
    now: Version,
    last: Version,
    /// The one that was saved.
    saved: Version,
}

impl History {
    fn next(&mut self) -> Version {
        self.last = Version(self.last.0.saturating_add(1));
        self.last
    }

    /// Begins anew with another text, which is as it is saved. What was told of those before it means nothing any more.
    pub(super) fn restart(&mut self) {
        let last = self.last;
        *self = Self { last, ..Self::default() };
        self.first = self.next();
        (self.now, self.saved) = (self.first, self.first);
    }

    pub(super) fn add(&mut self, step: Step, kind: Kind) {
        for done in self.undone.drain(..) {
            self.bytes = self.bytes.saturating_sub(done.step.bytes());
        }
        let from = self.now;
        let to = self.next();
        self.now = to;
        self.bytes = self.bytes.saturating_add(step.bytes());
        let is_open = self.open == Some(kind);
        self.open = Some(kind).filter(|&kind| kind != Kind::Other);
        if is_open
            && let Some(last) = self.done.back_mut()
            && last.step.takes(&step, kind)
        {
            last.to = to;
            return;
        }
        self.done.push_back(Done { step, from, to });
        while self.bytes > MOST_BYTES
            && self.done.len() > 1
            && let Some(done) = self.done.pop_front()
        {
            self.bytes = self.bytes.saturating_sub(done.step.bytes());
        }
    }

    /// What is done next is a step of its own: the caret has moved, say.
    pub(super) const fn close(&mut self) {
        self.open = None;
    }

    /// The step to take back now.
    pub(super) fn undo(&mut self) -> Option<Step> {
        self.close();
        let done = self.done.pop_back()?;
        self.now = done.from;
        let step = done.step.clone();
        self.undone.push(done);
        Some(step)
    }

    /// The step to do again now.
    pub(super) fn redo(&mut self) -> Option<Step> {
        self.close();
        let done = self.undone.pop()?;
        self.now = done.to;
        let step = done.step.clone();
        self.done.push_back(done);
        Some(step)
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.done.is_empty()
    }

    pub(super) const fn can_redo(&self) -> bool {
        !self.undone.is_empty()
    }

    pub(super) const fn now(&self) -> Version {
        self.now
    }

    /// This text was saved. One from before another was set says nothing of that.
    pub(super) fn save(&mut self, version: Version) {
        if version < self.first {
            return;
        }
        self.saved = version;
        if version == self.now {
            // Or it could not be gone back to.
            self.close();
        }
    }

    /// Whether it is as it was saved.
    pub(super) fn is_saved(&self) -> bool {
        self.saved == self.now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(at: usize, removed: &str, inserted: &str) -> Step {
        let swap = Swap { at, removed: removed.into(), inserted: inserted.into() };
        Step { swaps: vec![swap], before: Some((at, at)), ..Step::default() }
    }

    fn new(step: &Step) -> String {
        step.swaps.iter().map(|swap| swap.inserted.as_str()).collect()
    }

    fn typed(history: &mut History, text: &str) {
        for (at, c) in text.char_indices() {
            history.add(step(at, "", &c.to_string()), Kind::Typed);
        }
    }

    #[test]
    fn a_word_typed_is_a_step() {
        let mut history = History::default();
        typed(&mut history, "two words\nand");
        let mut undone = Vec::new();
        while let Some(step) = history.undo() {
            undone.push(new(&step));
        }
        assert_eq!(undone, ["and", "\n", "words", "two "]);
        assert_eq!(history.redo().map(|step| new(&step)), Some("two ".into()));
        // What is done now is instead of what was undone.
        history.add(step(4, "", "x"), Kind::Typed);
        assert!(!history.can_redo());
        history.close();
        history.add(step(5, "", "y"), Kind::Typed);
        assert_eq!(history.undo().map(|step| new(&step)), Some("y".into()));
    }

    #[test]
    fn a_run_of_deleted_characters_is_a_step() {
        let mut history = History::default();
        for (at, c) in [(2, "c"), (1, "b"), (1, "d"), (1, "e")] {
            history.add(step(at, c, ""), Kind::Erased);
        }
        assert_eq!(history.undo(), Some(Step { before: Some((2, 2)), ..step(1, "bcde", "") }));
        assert!(!history.can_undo());
    }

    #[test]
    fn it_knows_whether_the_text_is_as_it_was_saved() {
        let mut history = History::default();
        assert!(history.is_saved());
        typed(&mut history, "ab");
        assert!(!history.is_saved());
        history.save(history.now());
        // Not part of the step before, or that would be as it was saved.
        history.add(step(2, "", "c"), Kind::Typed);
        assert!(!history.is_saved());
        history.undo();
        assert!(history.is_saved());
        history.undo();
        assert!(!history.is_saved());
        history.redo();
        assert!(history.is_saved());
        history.undo();
        history.add(step(0, "", "z"), Kind::Typed);
        assert!(!history.is_saved(), "what was saved cannot be had again");
    }

    #[test]
    fn what_was_written_meanwhile_is_not_what_there_is() {
        let mut history = History::default();
        history.restart();
        typed(&mut history, "ab");
        let written = history.now();
        history.add(step(2, "", "c"), Kind::Typed);
        history.save(written);
        assert!(!history.is_saved(), "the last letter was never written");
        history.save(history.now());
        assert!(history.is_saved());
        // Another text is set while the last one is being written.
        let old = history.now();
        history.restart();
        assert!(history.is_saved());
        history.save(old);
        assert!(history.is_saved());
        history.add(step(0, "", "x"), Kind::Typed);
        assert!(!history.is_saved());
    }

    #[test]
    fn the_oldest_steps_are_forgotten_and_never_the_last() {
        let mut history = History::default();
        let large = "x".repeat(MOST_BYTES / 2);
        for _ in 0..4 {
            history.add(step(0, "", &large), Kind::Other);
        }
        assert_eq!((history.done.len(), history.bytes), (2, MOST_BYTES));
        history.add(step(0, "", &"x".repeat(MOST_BYTES + 1)), Kind::Other);
        assert_eq!(history.done.len(), 1);
        history.undo();
        assert!(!history.is_saved(), "that is not the start any more");
    }
}
