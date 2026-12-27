//! Entries that suggest what to type: `Entry::choices`. Any other text will do as well.

use paranoid_ui_base::{Canvas, Point, Rect};

use super::dropdown::paint_arrow;
use super::{Choice, ChoiceQuery, Source};
use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::widget::{Entry, Kind};

impl<M> Entry<M> {
    /// Suggests what to type. The list opens while the user types, and shows what has every word that was typed. One that is chosen takes the place of the text, and is told as any other change. `on_change` hears
    /// of what is typed too: the user need choose nothing.
    ///
    /// The arrow, F4, Up and Down show all of them, whatever the text is.
    ///
    /// Where only what is in the list will do, use a `Dropdown`. A secret entry and one for numbers have no choices.
    #[must_use]
    pub fn choices(mut self, choices: Vec<Choice>) -> Self {
        match &mut self.choices {
            Some(source) => source.replace(choices),
            None => self.choices = Some(Box::new(Source::new(choices))),
        }
        self
    }

    /// Has the suggestions fetched, as `Dropdown::on_want` does. Answer with `Ui::supply_choices` or `Ui::refuse_choices`.
    #[must_use]
    pub fn on_want(mut self, message: impl Fn(ChoiceQuery) -> M + 'static) -> Self {
        let source = self.choices.get_or_insert_with(|| Box::new(Source::new(Vec::new())));
        source.fetch(message);
        self
    }

    /// What it suggests. A secret has no choices, and is sent nowhere to ask for some; a number has arrows of its own.
    pub(crate) fn suggestions(&self) -> Option<&Source<M>> {
        self.choices.as_deref().filter(|_| !self.secret && self.number.is_none())
    }

    /// Where the arrow is, in an entry of this size that has choices.
    pub(crate) fn drop_arrow(&self, theme: &Theme, rect: Rect) -> Option<Rect> {
        self.suggestions()?;
        let inside = rect.inset(theme.bevel.into());
        let width = i32::from(theme.scrollbar).min(inside.w());
        Some(inside.skip_left(inside.w().saturating_sub(width)))
    }

    pub(crate) fn paint_drop_arrow(
        &self,
        canvas: &mut Canvas,
        theme: &Theme,
        rect: Rect,
        is_open: bool,
        enabled: bool,
    ) {
        if let Some(place) = self.drop_arrow(theme, rect) {
            paint_arrow(canvas, theme, place, is_open, enabled);
        }
    }
}

/// Entries with choices.
impl<M: Clone + 'static> Ui<M> {
    fn suggestions(&mut self, id: Id<Entry<M>>) -> Result<&mut Source<M>, UiError> {
        let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(id.raw) else {
            return Err(UiError::Gone);
        };
        entry.choices.as_deref_mut().ok_or(UiError::Gone)
    }

    /// Gives an entry other choices to suggest.
    ///
    /// # Errors
    /// When the entry was removed, or never had any.
    pub fn set_choices(&mut self, id: Id<Entry<M>>, choices: Vec<Choice>) -> Result<(), UiError> {
        self.suggestions(id)?.replace(choices);
        self.refresh_if(id, true);
        Ok(())
    }

    /// Answers the message of `Entry::on_want`, and says whether there are more than these. An answer to an older question is
    /// dropped.
    ///
    /// # Errors
    /// When the entry was removed, or has no choices.
    pub fn supply_choices(
        &mut self,
        id: Id<Entry<M>>,
        query: &ChoiceQuery,
        choices: Vec<Choice>,
        has_more: bool,
    ) -> Result<(), UiError> {
        let is_news = self.suggestions(id)?.supply(query, choices, has_more);
        self.refresh_if(id, is_news);
        Ok(())
    }

    /// Says in the list why there is nothing.
    ///
    /// # Errors
    /// When the entry was removed, or has no choices.
    pub fn refuse_choices(
        &mut self,
        id: Id<Entry<M>>,
        query: &ChoiceQuery,
        why: &str,
    ) -> Result<(), UiError> {
        let is_news = self.suggestions(id)?.refuse(query, why);
        self.refresh_if(id, is_news);
        Ok(())
    }

    fn refresh_if(&mut self, id: Id<Entry<M>>, is_news: bool) {
        if is_news && self.list_is_of(id.raw) {
            self.refresh_list();
        }
    }

    /// Puts what was chosen in the place of the text.
    pub(super) fn take_suggestion(&mut self, raw: Raw, at: usize) {
        let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(raw) else {
            return;
        };
        let choice = entry.choices.as_ref().and_then(|source| source.get(at));
        let Some(text) = choice.map(|choice| choice.text.clone()) else {
            return;
        };
        if entry.line.text() != text {
            entry.line.set(&text, entry.max);
            let message = entry.on_change.as_ref().map(|message| message(entry.line.text()));
            self.messages.extend(message);
        }
        self.redraw(raw);
    }

    /// A press on the arrow of an entry with choices. False when it is not on one.
    pub(crate) fn press_drop_arrow(&mut self, raw: Raw, at: Point) -> bool {
        let Some(Node { kind: Kind::Entry(entry), rect, .. }) = self.tree.get(raw) else {
            return false;
        };
        let is_on = entry.drop_arrow(&self.theme, *rect).is_some_and(|arrow| arrow.contains(at));
        if is_on && self.list_is_of(raw) {
            self.close_list();
        } else if is_on {
            self.open_list(raw, None);
        }
        is_on
    }

    pub(crate) fn has_choices(&self, raw: Raw) -> bool {
        self.tree.get(raw).is_some_and(
            |node| matches!(&node.kind, Kind::Entry(entry) if entry.suggestions().is_some()),
        )
    }
}
