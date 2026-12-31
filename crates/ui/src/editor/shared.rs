//! The text of an editor as the application has it: it belongs to no window, and any number of editors show it.

use std::cell::{Ref, RefCell, RefMut};
use std::fmt;
use std::io::{self, Write};
use std::ops::Range;
use std::rc::Rc;

use super::follow::{Edit, Edits, Log, Shift};
use super::history::{History, Kind, Step, Swap, Version};
use super::text::Text;

/// How the lines of a text end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LineEnds {
    /// With `\n`. If only some have a `\r` before it, those stay where they are, unseen.
    #[default]
    Unix,
    /// All of them with `\r\n`.
    Dos,
}

impl LineEnds {
    /// How the lines of a text end, and the text as an editor has it: with `\n` for the end of each line. All places in it count so.
    #[must_use]
    pub fn read(text: &str) -> (Self, std::borrow::Cow<'_, str>) {
        let ends = text.matches('\n').count();
        if ends > 0 && text.matches("\r\n").count() == ends {
            (Self::Dos, text.replace("\r\n", "\n").into())
        } else {
            (Self::Unix, text.into())
        }
    }

    /// Text that comes into one with these line ends.
    pub(super) fn fit(self, new: &str) -> std::borrow::Cow<'_, str> {
        match self {
            Self::Dos => new.replace("\r\n", "\n").into(),
            Self::Unix => new.into(),
        }
    }

    const fn sign(self) -> &'static str {
        match self {
            Self::Unix => "\n",
            Self::Dos => "\r\n",
        }
    }
}

/// A text as it was at one moment. To make one costs nothing, however long the text is, and it can go to a thread: to be saved, searched, or
/// compared, while the user goes on typing.
#[derive(Clone)]
pub struct TextCopy {
    text: Text,
    ends: LineEnds,
    version: Version,
    number: u64,
}

impl fmt::Debug for TextCopy {
    /// Without the text, which is nobody else's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TextCopy").field("bytes", &self.text.len()).finish_non_exhaustive()
    }
}

impl fmt::Display for TextCopy {
    /// All of it, with the line ends that it has in a file.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.chunks().try_for_each(|chunk| f.write_str(chunk))
    }
}

impl TextCopy {
    /// Makes one of a text, which may take long: on a thread, for `EditorText::from_copy`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let (ends, text) = LineEnds::read(text);
        Self { text: Text::new(&text), ends, version: Version::default(), number: 0 }
    }

    /// Which text it is: give it to `EditorText::saved` once it was written.
    #[must_use]
    pub const fn version(&self) -> Version {
        self.version
    }

    /// The number that `EditorText::edits_since` counts by.
    #[must_use]
    pub const fn number(&self) -> u64 {
        self.number
    }

    #[must_use]
    pub const fn line_ends(&self) -> LineEnds {
        self.ends
    }

    /// Bytes, with one for the end of each line, as all places in an editor count.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.text.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.text.len() == 0
    }

    /// How many lines there are: at least one.
    #[must_use]
    pub const fn lines(&self) -> usize {
        self.text.lines()
    }

    /// Some of it, with lines that end in `\n`.
    #[must_use]
    pub fn part(&self, bytes: Range<usize>) -> String {
        self.text.part(bytes)
    }

    /// The bytes of a line, without its end. After the last comes the last again.
    #[must_use]
    pub fn line(&self, number: usize) -> Range<usize> {
        self.text.line_around(self.text.line_start(number))
    }

    /// The line and the column of a byte, both from 0. A column is what a reader sees as a character. Quick in a line of any length, too.
    #[must_use]
    pub fn line_and_column(&self, byte: usize) -> (usize, usize) {
        (self.text.line(byte), self.text.column(byte))
    }

    pub(super) const fn text(&self) -> &Text {
        &self.text
    }

    /// All of it piece by piece, as in a file: put together it is the text.
    pub fn chunks(&self) -> impl Iterator<Item = &str> {
        let sign = self.ends.sign();
        self.text
            .all_pieces()
            .flat_map(move |piece| [&*piece.text, if piece.ends { sign } else { "" }])
    }

    /// Writes all of it, as UTF-8.
    ///
    /// # Errors
    /// Those of the writer.
    pub fn write_to(&self, writer: impl Write) -> io::Result<()> {
        let mut writer = io::BufWriter::with_capacity(1 << 16, writer);
        self.chunks().try_for_each(|chunk| writer.write_all(chunk.as_bytes()))?;
        writer.flush()
    }
}

/// Why nothing was changed: the places were not in the order of the text, or lay over each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotInOrder;

impl fmt::Display for NotInOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("changes of a text have to be in its order, and none over another")
    }
}

impl std::error::Error for NotInOrder {}

struct Inner {
    text: Text,
    ends: LineEnds,
    history: History,
    log: Log,
    /// The mark of the step that was taken back last, if nothing was done since.
    undone: Option<u64>,
}

/// More places than this are changed as one, with all that is between them: whoever follows a text is not told of each.
const MOST_PLACES: usize = 10_000;

impl Inner {
    /// The same as one change, from the first place to the last.
    fn in_one(&self, swaps: &[Swap]) -> Swap {
        let at = swaps.first().map_or(0, |swap| swap.at);
        let (mut removed, mut inserted, mut last) = (String::new(), String::new(), at);
        for swap in swaps {
            let between = self.text.part(last..swap.at);
            removed.extend([between.as_str(), &swap.removed]);
            inserted.extend([between.as_str(), &swap.inserted]);
            last = swap.at.saturating_add(swap.removed.len());
        }
        Swap { at, removed, inserted }
    }

    fn put_in(&mut self, bytes: Range<usize>, new: &str) {
        self.text.replace(bytes.clone(), new);
        self.log.add(bytes, new);
    }

    /// Lines end otherwise now. That is a change even if it is all there is, and whoever follows the text has to hear of it.
    fn end_lines(&mut self, ends: LineEnds, step: &Step) {
        self.ends = ends;
        if step.swaps.is_empty() {
            self.log.add(0..0, "");
        }
    }

    fn add(&mut self, step: Step, kind: Kind) {
        for (bytes, new) in step.forward() {
            self.put_in(bytes, new);
        }
        if let Some((_, after)) = step.ends {
            self.end_lines(after, &step);
        }
        self.history.add(step, kind);
        self.undone = None;
    }
}

/// A text that editors show, with its line ends and what can be undone. It belongs to the application and to no window: a window that
/// goes takes nothing of it along. Its clones are the same text. It stays on the thread of the windows; for others there is `copy`.
///
/// ```
/// # use paranoid_ui::{Editor, EditorText};
/// let text = EditorText::new("Milk\nBread\n");
/// // In one window, or in two at once:
/// let editor: Editor<()> = Editor::showing(&text);
/// let copy = text.copy();
/// std::thread::spawn(move || copy.to_string());
/// ```
#[derive(Clone)]
pub struct EditorText(Rc<RefCell<Inner>>);

impl fmt::Debug for EditorText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EditorText").field("bytes", &self.len()).finish_non_exhaustive()
    }
}

/// The very same text, and not one that says the same.
impl PartialEq for EditorText {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for EditorText {}

impl Default for EditorText {
    fn default() -> Self {
        Self::new("")
    }
}

impl EditorText {
    #[must_use]
    pub fn new(text: &str) -> Self {
        Self::from_copy(TextCopy::new(text))
    }

    /// One with this text, which nobody has changed yet. What takes long was done when the copy was made.
    #[must_use]
    pub fn from_copy(copy: TextCopy) -> Self {
        let TextCopy { text, ends, .. } = copy;
        let mut history = History::default();
        history.restart();
        Self(Rc::new(RefCell::new(Inner {
            text,
            ends,
            history,
            log: Log::default(),
            undone: None,
        })))
    }

    // Nothing that is called while it is borrowed calls back, so neither of these can fail.
    fn get(&self) -> Ref<'_, Inner> {
        self.0.borrow()
    }

    fn get_mut(&self) -> RefMut<'_, Inner> {
        self.0.borrow_mut()
    }

    /// The text as it is now.
    #[must_use]
    pub fn copy(&self) -> TextCopy {
        let inner = self.get();
        let (version, number) = (inner.history.now(), inner.log.now());
        TextCopy { text: inner.text.clone(), ends: inner.ends, version, number }
    }

    pub(super) fn text(&self) -> Text {
        self.get().text.clone()
    }

    /// Bytes, with one for the end of each line.
    #[must_use]
    pub fn len(&self) -> usize {
        self.get().text.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    #[must_use]
    pub fn line_ends(&self) -> LineEnds {
        self.get().ends
    }

    /// The line and the column of a byte, both from 0. A column is what a reader sees as a character. Quick in a line of any length, too.
    #[must_use]
    pub fn line_and_column(&self, byte: usize) -> (usize, usize) {
        let inner = self.get();
        (inner.text.line(byte), inner.text.column(byte))
    }

    /// Which text this is. It is that of a copy made now.
    #[must_use]
    pub fn version(&self) -> Version {
        self.get().history.now()
    }

    /// Whether the text is another than it was at the start, or than the last one that was `saved`. Undoing back to that is as good.
    #[must_use]
    pub fn is_changed(&self) -> bool {
        !self.get().history.is_saved()
    }

    /// The text that had this version has been saved. What was typed while it was written is not, and `is_changed` says so.
    pub fn saved(&self, version: Version) {
        self.get_mut().history.save(version);
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.get().history.can_undo()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.get().history.can_redo()
    }

    /// Another text, with nothing to undo. The editors show its start.
    pub fn set(&self, text: &str) {
        self.set_copy(TextCopy::new(text));
    }

    /// The same with one that was made on a thread.
    pub fn set_copy(&self, copy: TextCopy) {
        let mut inner = self.get_mut();
        (inner.text, inner.ends, inner.undone) = (copy.text, copy.ends, None);
        inner.history.restart();
        inner.log.forget();
    }

    /// Puts texts in the place of some bytes, as one step to undo. The places are those of the text as it is, in its order, and none lies over
    /// another. Each editor keeps its caret, what is selected and what is in sight where it is in the text.
    ///
    /// Places and texts are as `LineEnds::read` gives a text: with `\n` for the end of each line, whatever that is in the file. With `ends`
    /// all lines end so afterwards; without, as before. A `mark` is a number of the application's for the step: see `undone`.
    ///
    /// # Errors
    /// When the places are not in order. Then nothing was changed.
    pub fn change(
        &self,
        edits: Vec<Edit>,
        ends: Option<LineEnds>,
        mark: Option<u64>,
    ) -> Result<(), NotInOrder> {
        let mut inner = self.get_mut();
        let after = ends.unwrap_or(inner.ends);
        let (mut swaps, mut last) = (Vec::with_capacity(edits.len()), 0);
        for Edit { bytes, text } in edits {
            let (start, end) = (inner.text.floor(bytes.start), inner.text.floor(bytes.end));
            if bytes.start > bytes.end || start < last {
                return Err(NotInOrder);
            }
            last = end;
            let removed = inner.text.part(start..end);
            if removed != text {
                swaps.push(Swap { at: start, removed, inserted: text });
            }
        }
        let is_other = after != inner.ends;
        if !swaps.is_empty() || is_other {
            let ends = is_other.then_some((inner.ends, after));
            inner.add(Step { swaps, ends, mark, ..Step::default() }, Kind::Other);
        }
        Ok(())
    }

    /// Makes this another text, line ends included, as one step to undo: what the two have in common at the start and at the end stays. For more
    /// than one place, compare them and use `change`.
    pub fn turn_into(&self, text: &str, mark: Option<u64>) {
        let (ends, new) = LineEnds::read(text);
        let old = self.copy().part(0..usize::MAX);
        let is_same = |(a, b): &(char, char)| a == b;
        let length = |(a, _): (char, char)| a.len_utf8();
        let start: usize = old.chars().zip(new.chars()).take_while(is_same).map(length).sum();
        let rest = |text: &str| text.get(start..).unwrap_or_default().to_owned();
        let (old_rest, new_rest) = (rest(&old), rest(&new));
        let back = old_rest.chars().rev().zip(new_rest.chars().rev());
        let end: usize = back.take_while(is_same).map(length).sum();
        let bytes = start..old.len().saturating_sub(end);
        let new = new_rest.get(..new_rest.len().saturating_sub(end)).unwrap_or_default();
        // One place is always in order.
        self.change(vec![Edit { bytes, text: new.to_owned() }], Some(ends), mark).unwrap_or(());
    }

    /// The mark of the step that was taken back last, by whichever editor, if nothing was done since: ask at the message of `on_change`.
    #[must_use]
    pub fn undone(&self) -> Option<u64> {
        self.get().undone
    }

    /// The number of the text now: each change counts one, and so does another text.
    #[must_use]
    pub fn number(&self) -> u64 {
        self.get().log.now()
    }

    /// The changes since the text had this number, whoever made them. Any number of followers can ask, each with the number that it was told last.
    #[must_use]
    pub fn edits_since(&self, number: u64) -> Edits {
        self.get().log.edits(number)
    }

    /// Calls this with each change since, or answers `false` if they are not known any more.
    pub(super) fn shifts_since(&self, number: u64, mut each: impl FnMut(&Shift)) -> bool {
        match self.get().log.since(number) {
            Some(shifts) => {
                shifts.for_each(&mut each);
                true
            }
            None => false,
        }
    }

    /// One change by an editor, with what was selected in it.
    pub(super) fn swap(&self, bytes: Range<usize>, new: &str, kind: Kind, before: (usize, usize)) {
        let mut inner = self.get_mut();
        let removed = inner.text.part(bytes.clone());
        let swap = Swap { at: bytes.start, removed, inserted: new.to_owned() };
        inner.add(Step { swaps: vec![swap], before: Some(before), ..Step::default() }, kind);
    }

    /// Several changes by an editor as one step, in the order of the text, with what is selected before and after.
    pub(super) fn swap_places(
        &self,
        swaps: Vec<Swap>,
        before: (usize, usize),
        after: (usize, usize),
    ) {
        let mut inner = self.get_mut();
        let swaps = if swaps.len() > MOST_PLACES { vec![inner.in_one(&swaps)] } else { swaps };
        let step = Step { swaps, before: Some(before), after: Some(after), ..Step::default() };
        inner.add(step, Kind::Other);
    }

    /// What is done next is a step of its own.
    pub(super) fn close_step(&self) {
        self.get_mut().history.close();
    }

    /// Takes the last step back, and says which that was.
    pub(super) fn turn_back(&self) -> Option<Step> {
        let mut inner = self.get_mut();
        let step = inner.history.undo()?;
        for (bytes, old) in step.backward() {
            inner.put_in(bytes, old);
        }
        if let Some((before, _)) = step.ends {
            inner.end_lines(before, &step);
        }
        inner.undone = step.mark;
        Some(step)
    }

    /// Does again what was taken back last.
    pub(super) fn turn_forward(&self) -> Option<Step> {
        let mut inner = self.get_mut();
        let step = inner.history.redo()?;
        for (bytes, new) in step.forward() {
            inner.put_in(bytes, new);
        }
        if let Some((_, after)) = step.ends {
            inner.end_lines(after, &step);
        }
        inner.undone = None;
        Some(step)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::super::text::tests::check;
    use super::*;

    #[test]
    fn a_copy_stays_as_it_was_and_goes_to_a_thread() {
        let text = EditorText::new("a\r\nb\r\n");
        let copy = text.copy();
        text.turn_into("other", None);
        let thread = std::thread::spawn(move || (copy.to_string(), copy.len(), copy.version()));
        let (said, length, version) = thread.join().unwrap();
        assert_eq!((said.as_str(), length), ("a\r\nb\r\n", 4));
        assert!(text.is_changed() && version != text.version());
        text.saved(version);
        assert!(text.is_changed(), "what was saved is another");
        let mut bytes = Vec::new();
        text.copy().write_to(&mut bytes).unwrap();
        assert_eq!(bytes, b"other");
    }

    #[test]
    fn places_out_of_order_change_nothing() {
        let text = EditorText::new("abcdef");
        let edit = |bytes: Range<usize>| Edit { bytes, text: "x".into() };
        for places in [vec![edit(3..4), edit(0..1)], vec![edit(0..3), edit(2..4)]] {
            assert_eq!(text.change(places, None, None), Err(NotInOrder));
        }
        #[expect(clippy::reversed_empty_ranges, reason = "that is what is tried")]
        let backwards = vec![edit(4..2)];
        assert_eq!(text.change(backwards, None, None), Err(NotInOrder));
        assert!(!text.is_changed() && !text.can_undo());
        // What is as it was is no step.
        text.change(vec![Edit { bytes: 1..2, text: "b".into() }], None, None).unwrap();
        assert!(!text.can_undo());
    }

    #[test]
    fn other_line_ends_are_a_change_like_any_other() {
        let text = EditorText::new("a\nb");
        let start = text.number();
        text.change(Vec::new(), Some(LineEnds::Dos), None).unwrap();
        let changed = text.number();
        assert!(changed > start && text.is_changed());
        assert_eq!(text.edits_since(start).edits.map(|edits| edits.len()), Some(1));
        text.turn_back().unwrap();
        let back = text.number();
        assert_eq!((back > changed, text.line_ends()), (true, LineEnds::Unix));
        text.turn_forward().unwrap();
        assert_eq!((text.number() > back, text.line_ends()), (true, LineEnds::Dos));
    }

    #[test]
    fn the_log_says_what_it_still_knows() {
        let text = EditorText::new("");
        let start = text.number();
        let put = |new: &str| {
            text.change(vec![Edit { bytes: 0..0, text: new.into() }], None, None).unwrap();
        };
        put("a");
        let after = text.number();
        assert_eq!(text.edits_since(start).edits.unwrap().len(), 1);
        put(&"x".repeat(1 << 20));
        assert_eq!(text.edits_since(after).edits.unwrap().len(), 1);
        let later = text.number();
        put("b");
        assert_eq!(text.edits_since(start).edits, None, "over the megabyte");
        let last = text.edits_since(later);
        assert_eq!((last.edits.map(|edits| edits.len()), last.to), (Some(1), text.number()));
        // Where they were is known all the same.
        let mut place = 5;
        assert!(text.shifts_since(start, |shift| place = shift.moves(place)));
        assert_eq!(place, 5 + 1 + (1 << 20) + 1);
        text.set("new");
        assert_eq!(text.edits_since(after).edits, None);
        assert!(!text.shifts_since(after, |_| {}));
    }

    proptest! {
        /// Whatever another program wrote is what there is then, byte for byte, and one step goes back.
        #[test]
        fn it_becomes_another_text_and_goes_back(
            old in "([ab\u{e9}]|\r\n|\n|\r){0,20}",
            new in "([ab\u{e9}]|\r\n|\n|\r){0,20}",
            dos in any::<[bool; 2]>(),
        ) {
            let fit = |text: String, is_dos: bool| {
                if is_dos { text.replace('\r', "").replace('\n', "\r\n") } else { text }
            };
            let (old, new) = (fit(old, dos[0]), fit(new, dos[1]));
            let text = EditorText::new(&old);
            text.turn_into(&new, Some(7));
            prop_assert_eq!(text.copy().to_string(), new.clone());
            prop_assert_eq!(text.is_changed(), old != new);
            if old != new {
                prop_assert_eq!(text.undone(), None);
                prop_assert!(text.turn_back().is_some());
                prop_assert_eq!(text.undone(), Some(7));
                prop_assert_eq!(text.copy().to_string(), old);
                prop_assert!(!text.is_changed() && !text.can_undo());
                prop_assert!(text.turn_forward().is_some());
                prop_assert_eq!((text.copy().to_string(), text.undone()), (new, None));
            }
        }

        /// Several places at once, against a plain string, forward and back, and the log makes one of the other.
        #[test]
        fn several_places_are_one_step(
            old in "([a-c\u{e9}]|\n){0,400}",
            cuts in prop::collection::vec(any::<prop::sample::Index>(), 0..12),
            news in prop::collection::vec("([x-z\u{e8}]|\n){0,6}", 12),
        ) {
            let mut cuts: Vec<usize> = cuts
                .iter()
                .map(|cut| old.floor_char_boundary(cut.index(old.len().saturating_add(1))))
                .collect();
            cuts.sort_unstable();
            let places = cuts.as_chunks::<2>().0.iter().zip(news);
            let edits: Vec<Edit> =
                places.map(|(&[from, to], text)| Edit { bytes: from..to, text }).collect();
            let mut model = old.clone();
            for edit in edits.iter().rev() {
                model.replace_range(edit.bytes.clone(), &edit.text);
            }
            let text = EditorText::new(&old);
            let start = text.number();
            text.change(edits, None, None).unwrap();
            check(&text.text(), &model);
            let mut followed = old.clone();
            for edit in text.edits_since(start).edits.unwrap() {
                followed.replace_range(edit.bytes, &edit.text);
            }
            prop_assert_eq!(&followed, &model);
            if text.turn_back().is_some() {
                check(&text.text(), &old);
                prop_assert!(!text.can_undo());
                text.turn_forward();
                check(&text.text(), &model);
            }
        }
    }
}
