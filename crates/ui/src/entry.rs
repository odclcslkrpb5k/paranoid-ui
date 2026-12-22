//! One line of text being edited. No drawing and no window here.

use paranoid_ui_base::{Key, Modifiers};
use unicode_segmentation::UnicodeSegmentation;

/// Longest text, in bytes, unless `Entry::max_bytes` says otherwise: far past anything typed.
pub(crate) const MAX_BYTES: usize = 4096;

/// Text with a caret and a selection. Both ends of the selection are byte positions between two
/// user-perceived characters, or are moved to one.
#[derive(Clone, Default)]
pub(crate) struct Line {
    text: String,
    caret: usize,
    anchor: usize,
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Not a key for a line of text.
    Ignored,
    Moved,
    Changed,
}

impl Line {
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    pub(crate) const fn caret(&self) -> usize {
        self.caret
    }

    /// The selected bytes, empty at the caret when nothing is.
    pub(crate) fn selection(&self) -> std::ops::Range<usize> {
        self.caret.min(self.anchor)..self.caret.max(self.anchor)
    }

    /// Replaces the whole text, cleaned and cut to `max` bytes; the caret goes to its end.
    pub(crate) fn set(&mut self, text: &str, max: usize) {
        self.text.clear();
        self.place(0, false);
        self.insert(text, max);
    }

    /// Takes a text as it is, for one that is not edited. The selection stays if nothing changed.
    pub(crate) fn hold(&mut self, text: &str) {
        if self.text != text {
            text.clone_into(&mut self.text);
            (self.caret, self.anchor) = (0, 0);
        }
    }

    /// Selects the word at the caret, or what lies between two.
    pub(crate) fn select_word(&mut self) {
        let words = self.text.split_word_bound_indices();
        let words = words.map(|(at, word)| at..at.saturating_add(word.len()));
        // The last one that starts at the caret or before it: at the end that is the last of all.
        if let Some(word) = words.take_while(|word| word.start <= self.caret).last() {
            self.select(word);
        }
    }

    /// Puts the caret at the character boundary at or before `at`.
    pub(crate) fn place(&mut self, at: usize, select: bool) {
        let stop = self.stops().take_while(|&stop| stop <= at).last();
        self.caret = stop.unwrap_or(0);
        if !select {
            self.anchor = self.caret;
        }
    }

    /// Selects between the character boundaries at or before both ends; the caret goes to the end.
    pub(crate) fn select(&mut self, part: std::ops::Range<usize>) {
        self.place(part.start, false);
        self.place(part.end, true);
    }

    /// Everywhere a caret may stand, both ends included.
    pub(crate) fn stops(&self) -> impl Iterator<Item = usize> + '_ {
        self.text.grapheme_indices(true).map(|(at, _)| at).chain([self.text.len()])
    }

    /// Replaces the selection. Control characters are dropped, line ends included, and so is what
    /// goes over `max` bytes. False when nothing changed.
    pub(crate) fn insert(&mut self, new: &str, max: usize) -> bool {
        let selection = self.selection();
        let (Some(before), Some(after)) =
            (self.text.get(..selection.start), self.text.get(selection.end..))
        else {
            return false;
        };
        let mut room = max.saturating_sub(before.len().saturating_add(after.len()));
        let mut text = String::from(before);
        for c in new.chars().filter(|c| !c.is_control()) {
            let Some(left) = room.checked_sub(c.len_utf8()) else {
                break;
            };
            room = left;
            text.push(c);
        }
        let caret = text.len();
        text.push_str(after);
        let changed = text != self.text;
        self.text = text;
        // What was typed may join its neighbours, as an accent does: the caret goes after both.
        let stop = self.stops().find(|&stop| stop >= caret);
        self.caret = stop.unwrap_or(caret);
        self.anchor = self.caret;
        changed
    }

    fn previous(&self) -> usize {
        self.stops().take_while(|&stop| stop < self.caret).last().unwrap_or(0)
    }

    fn next(&self) -> usize {
        self.stops().find(|&stop| stop > self.caret).unwrap_or(self.text.len())
    }

    /// Deletes the selection, or from the caret to `to`.
    fn delete_to(&mut self, to: usize) -> Outcome {
        if self.caret == self.anchor {
            self.caret = to;
        }
        if self.insert("", usize::MAX) { Outcome::Changed } else { Outcome::Moved }
    }

    pub(crate) const fn select_all(&mut self) -> Outcome {
        (self.anchor, self.caret) = (0, self.text.len());
        Outcome::Moved
    }

    pub(crate) fn key(&mut self, key: Key, held: Modifiers, max: usize) -> Outcome {
        if held.ctrl && !held.alt && !held.logo && key == Key::Char('a') {
            return self.select_all();
        }
        if !held.types() {
            return Outcome::Ignored;
        }
        let selection = self.selection();
        let leave = !held.shift && !selection.is_empty();
        let to = match key {
            Key::Char(c) => {
                let typed = self.insert(c.encode_utf8(&mut [0; 4]), max);
                return if typed { Outcome::Changed } else { Outcome::Moved };
            }
            Key::Backspace => return self.delete_to(self.previous()),
            Key::Delete => return self.delete_to(self.next()),
            Key::Left if leave => selection.start,
            Key::Right if leave => selection.end,
            Key::Left => self.previous(),
            Key::Right => self.next(),
            Key::Home => 0,
            Key::End => self.text.len(),
            Key::Tab
            | Key::Enter
            | Key::Escape
            | Key::Up
            | Key::Down
            | Key::PageUp
            | Key::PageDown
            | Key::Menu
            | Key::F(_) => return Outcome::Ignored,
        };
        self.place(to, held.shift);
        Outcome::Moved
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
    const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false, logo: false };

    fn line(text: &str) -> Line {
        let mut line = Line::default();
        line.set(text, MAX_BYTES);
        line
    }

    fn press(line: &mut Line, keys: &[(Key, Modifiers)]) {
        for &(key, held) in keys {
            line.key(key, held, MAX_BYTES);
        }
    }

    #[test]
    fn typing_goes_in_at_the_caret_and_over_a_selection() {
        let mut l = line("ac");
        press(&mut l, &[(Key::Left, PLAIN), (Key::Char('b'), PLAIN)]);
        assert_eq!((l.text(), l.caret()), ("abc", 2));
        press(&mut l, &[(Key::Home, SHIFT), (Key::Char('x'), PLAIN)]);
        assert_eq!((l.text(), l.caret()), ("xc", 1));
    }

    #[test]
    fn arrows_leave_a_selection_at_its_ends() {
        let mut l = line("abcd");
        press(&mut l, &[(Key::Left, SHIFT), (Key::Left, SHIFT)]);
        assert_eq!(l.selection(), 2..4);
        press(&mut l, &[(Key::Right, PLAIN)]);
        assert_eq!((l.selection(), l.caret()), (4..4, 4));
        press(&mut l, &[(Key::Home, SHIFT), (Key::Left, PLAIN)]);
        assert_eq!(l.selection(), 0..0);
    }

    #[test]
    fn one_key_deletes_one_perceived_character() {
        let mut l = line("e\u{301}🇫🇷x");
        press(&mut l, &[(Key::Left, PLAIN), (Key::Backspace, PLAIN)]);
        assert_eq!(l.text(), "e\u{301}x");
        press(&mut l, &[(Key::Home, PLAIN), (Key::Delete, PLAIN)]);
        assert_eq!(l.text(), "x");
        assert_eq!(l.key(Key::Backspace, PLAIN, MAX_BYTES), Outcome::Moved);
    }

    #[test]
    fn control_characters_and_what_is_too_long_stay_out() {
        assert_eq!(line("a\nb\u{1b}[31m\0").text(), "ab[31m");
        let mut l = Line::default();
        l.set("ab€d", 5);
        assert_eq!(l.text(), "ab€");
        assert_eq!(l.key(Key::Char('x'), PLAIN, 5), Outcome::Moved);
        assert_eq!(l.text(), "ab€");
    }

    #[test]
    fn select_all_takes_all_and_other_shortcuts_are_left_alone() {
        let ctrl = Modifiers { ctrl: true, ..PLAIN };
        let mut l = line("abc");
        assert_eq!(l.key(Key::Char('a'), ctrl, MAX_BYTES), Outcome::Moved);
        assert_eq!(l.selection(), 0..3);
        assert_eq!(l.key(Key::Char('s'), ctrl, MAX_BYTES), Outcome::Ignored);
        assert_eq!(l.text(), "abc");
    }

    fn any_key() -> impl Strategy<Value = Key> {
        prop_oneof![
            4 => any::<char>().prop_map(Key::Char),
            2 => prop::sample::select(vec!['e', '\u{301}', '\u{200d}', '🇫', '👩', 'x']).prop_map(Key::Char),
            4 => prop::sample::select(vec![
                Key::Left, Key::Right, Key::Home, Key::End, Key::Backspace, Key::Delete
            ]),
        ]
    }

    proptest! {
        #[test]
        fn the_caret_always_stands_between_characters(
            keys in prop::collection::vec((any_key(), any::<bool>()), 0..60),
            clicks in prop::collection::vec(any::<u8>(), 0..5),
        ) {
            let mut l = Line::default();
            for (key, shift) in keys {
                l.key(key, Modifiers { shift, ..PLAIN }, 40);
                let stops: Vec<_> = l.stops().collect();
                prop_assert!(stops.contains(&l.caret), "{:?} {}", l.text, l.caret);
                prop_assert!(l.text.is_char_boundary(l.anchor));
                prop_assert!(l.text.len() <= 40);
            }
            for click in clicks {
                l.place(click.into(), false);
                prop_assert!(l.stops().any(|stop| stop == l.caret));
            }
        }
    }
}
