//! One of many, or some of them: the list that opens by a `Dropdown`, or by an `Entry` that suggests what to type. What can be
//! chosen is given at once, or fetched when it is wanted.

use std::collections::BTreeSet;
use std::sync::Arc;

use paranoid_ui_base::Image;

pub use self::dropdown::Dropdown;
pub(crate) use self::popup::{ListAsk, OpenList};

mod dropdown;
mod popup;
mod suggest;

/// Something that can be chosen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub(crate) key: u64,
    pub(crate) text: String,
    pub(crate) detail: String,
    pub(crate) picture: Option<Arc<Image>>,
}

impl Choice {
    /// `key` is what the application knows it by. No two may have the same.
    #[must_use]
    pub fn new(key: u64, text: impl Into<String>) -> Self {
        Self { key, text: text.into(), ..Self::default() }
    }

    /// Something short at the right, dimmed.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Before the text.
    #[must_use]
    pub fn picture(mut self, picture: impl Into<Arc<Image>>) -> Self {
        self.picture = Some(picture.into());
        self
    }

    /// Several, whose keys are their places from 0 on.
    #[must_use]
    pub fn numbered<T: Into<String>>(texts: impl IntoIterator<Item = T>) -> Vec<Self> {
        (0..).zip(texts).map(|(key, text)| Self::new(key, text)).collect()
    }

    #[must_use]
    pub const fn key(&self) -> u64 {
        self.key
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }
}

/// Which choices are wanted: those for what the user has typed, from the nth of them on. Hand it back with the answer. One
/// that comes too late, after something else was typed, is dropped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChoiceQuery {
    number: u64,
    pub text: String,
    /// How many of them are there already.
    pub from: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    Waiting,
    Failed(String),
}

/// Where the choices come from.
pub(crate) struct Source<M> {
    all: Vec<Choice>,
    on_want: Option<Box<dyn Fn(ChoiceQuery) -> M>>,
    /// What those that are here were asked for with. `None` before the first question.
    text: Option<String>,
    has_more: bool,
    state: State,
    /// The number of the last question.
    last: u64,
}

impl<M> Source<M> {
    pub(crate) const fn new(all: Vec<Choice>) -> Self {
        Self { all, on_want: None, text: None, has_more: false, state: State::Idle, last: 0 }
    }

    pub(crate) fn fetch(&mut self, message: impl Fn(ChoiceQuery) -> M + 'static) {
        self.on_want = Some(Box::new(message));
    }

    pub(crate) const fn is_fetched(&self) -> bool {
        self.on_want.is_some()
    }

    pub(crate) fn get(&self, at: usize) -> Option<&Choice> {
        self.all.get(at)
    }

    pub(crate) fn find(&self, key: u64) -> Option<&Choice> {
        self.all.iter().find(|choice| choice.key == key)
    }

    pub(crate) fn replace(&mut self, all: Vec<Choice>) {
        *self = Self { on_want: self.on_want.take(), last: self.last, ..Self::new(all) };
        // A question that is under way is not about these.
        self.last = self.last.saturating_add(1);
    }

    /// Which to show for what was typed: those that have every word of it, and first those that begin with it. Whoever
    /// fetches them has seen to that.
    pub(crate) fn matching(&self, typed: &str) -> Vec<usize> {
        let typed = typed.trim().to_lowercase();
        if self.is_fetched() || typed.is_empty() {
            return (0..self.all.len()).collect();
        }
        let words: Vec<&str> = typed.split_whitespace().collect();
        let mut found: Vec<(bool, usize)> = Vec::new();
        for (at, choice) in self.all.iter().enumerate() {
            let text = choice.text.to_lowercase();
            if words.iter().all(|word| text.contains(word)) {
                found.push((!text.starts_with(&typed), at));
            }
        }
        found.sort_unstable();
        found.into_iter().map(|(_, at)| at).collect()
    }

    /// Whether what is here is not what was asked for with this text, and has to be fetched.
    pub(crate) fn is_other(&self, typed: &str) -> bool {
        self.is_fetched()
            && (self.text.as_deref() != Some(typed) || matches!(self.state, State::Failed(_)))
    }

    /// Asks for the choices for another text, or again.
    pub(crate) fn ask(&mut self, typed: &str) -> Option<M> {
        self.all.clear();
        self.want(typed)
    }

    /// Asks for those that follow, if there are more and nothing is under way.
    pub(crate) fn ask_more(&mut self) -> Option<M> {
        if !self.has_more || self.state != State::Idle {
            return None;
        }
        let text = self.text.clone()?;
        self.want(&text)
    }

    fn want(&mut self, typed: &str) -> Option<M> {
        let message = self.on_want.as_ref()?;
        self.last = self.last.saturating_add(1);
        let query = ChoiceQuery { number: self.last, text: typed.to_owned(), from: self.all.len() };
        let message = message(query);
        (self.text, self.state, self.has_more) = (Some(typed.to_owned()), State::Waiting, false);
        Some(message)
    }

    /// Takes the answer to the last question. False for any other.
    pub(crate) fn supply(
        &mut self,
        query: &ChoiceQuery,
        more: Vec<Choice>,
        has_more: bool,
    ) -> bool {
        if query.number != self.last || self.state != State::Waiting {
            return false;
        }
        // What moved to a later page since is here already.
        let mut here: BTreeSet<u64> = self.all.iter().map(Choice::key).collect();
        let new: Vec<Choice> = more.into_iter().filter(|choice| here.insert(choice.key)).collect();
        // Nothing new, and more to come, would be asked for without end.
        self.has_more = has_more && !new.is_empty();
        self.all.extend(new);
        self.state = State::Idle;
        true
    }

    pub(crate) fn refuse(&mut self, query: &ChoiceQuery, why: &str) -> bool {
        if query.number != self.last || self.state != State::Waiting {
            return false;
        }
        self.state = State::Failed(why.to_owned());
        true
    }

    /// What there is to say below the choices, or in place of them.
    pub(crate) fn note(&self) -> Option<&str> {
        match &self.state {
            State::Idle => None,
            State::Waiting => Some("Loading ..."),
            State::Failed(why) => Some(why),
        }
    }

    pub(crate) const fn has_failed(&self) -> bool {
        matches!(self.state, State::Failed(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(source: &Source<ChoiceQuery>) -> Vec<u64> {
        source.all.iter().map(|choice| choice.key).collect()
    }

    #[test]
    fn what_begins_so_comes_first_and_every_word_counts() {
        let texts = ["New Zealand", "Papua New Guinea", "Guinea", "\u{c4}gypten", "Guinea-Bissau"];
        let source: Source<()> = Source::new(Choice::numbered(texts));
        assert_eq!(source.matching(" "), [0, 1, 2, 3, 4]);
        assert_eq!(source.matching("guin"), [2, 4, 1]);
        assert_eq!(source.matching("GUINEA new"), [1]);
        assert_eq!(source.matching("\u{e4}g"), [3]);
        assert_eq!(source.matching("x"), []);
    }

    #[test]
    fn an_answer_that_comes_too_late_is_dropped() {
        let mut source: Source<ChoiceQuery> = Source::new(vec![]);
        source.fetch(|query| query);
        assert!(source.is_other(""));
        let first = source.ask("a").unwrap();
        let second = source.ask("ab").unwrap();
        assert_eq!((&*second.text, second.from), ("ab", 0));
        assert!(!source.supply(&first, vec![Choice::new(1, "a")], false));
        assert_eq!(source.note(), Some("Loading ..."));
        assert!(source.supply(&second, vec![Choice::new(2, "ab")], true));
        assert!(!source.supply(&second, vec![Choice::new(3, "abc")], true), "once is enough");
        assert!(!source.is_other("ab") && source.is_other("a"));
        // The next page, in which one that was there has slipped.
        let third = source.ask_more().unwrap();
        assert_eq!((&*third.text, third.from), ("ab", 1));
        assert!(source.ask_more().is_none(), "one at a time");
        assert!(source.supply(&third, vec![Choice::new(2, "ab"), Choice::new(5, "abd")], true));
        assert_eq!(keys(&source), [2, 5]);
        let fourth = source.ask_more().unwrap();
        assert!(source.supply(&fourth, vec![Choice::new(5, "abd"), Choice::new(5, "abd")], true));
        assert!(source.ask_more().is_none(), "nothing new: that is the end");
        // Given at once meanwhile, they are not overwritten.
        let fifth = source.ask("").unwrap();
        source.replace(vec![Choice::new(9, "z")]);
        assert!(!source.supply(&fifth, vec![Choice::new(1, "a")], false));
        assert_eq!(keys(&source), [9]);
    }

    #[test]
    fn what_failed_can_be_asked_for_again() {
        let mut source: Source<ChoiceQuery> = Source::new(vec![]);
        source.fetch(|query| query);
        let first = source.ask("").unwrap();
        assert!(source.refuse(&first, "No network"));
        assert_eq!((source.note(), source.has_failed()), (Some("No network"), true));
        assert!(source.is_other(""));
        assert!(!source.supply(&first, vec![], false));
        let again = source.ask("").unwrap();
        assert!(!source.refuse(&first, "late") && source.supply(&again, vec![], false));
        assert_eq!(source.note(), None);
    }
}
