//! The bar to find and replace in an editor.

use std::fmt;

use super::{Editor, Find};
use crate::icons::Icon;
use crate::tree::{Id, UiError};
use crate::ui::Ui;
use crate::view::Response;
use crate::widget::{Button, Column, Container, Entry, Label, Row, Toggle};

/// What the user did with a `FindBar`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finding {
    /// Something else is looked for, or in another way.
    Changed,
    Previous,
    Next,
    Replace,
    ReplaceAll,
    Close,
}

/// A bar to find in an `Editor`, and to replace what was found, with how often it is there. It is closed at first.
///
/// ```ignore
/// let bar = FindBar::add(ui, column, Message::Find)?;
/// // For Ctrl+F, and for Escape:
/// self.bar.open(ui, self.editor)?;
/// self.bar.close(ui, self.editor)?;
/// // In `update`:
/// Message::Find(what) => self.bar.act(ui, self.editor, what)?,
/// ```
pub struct FindBar<M> {
    all: Id<Column>,
    text: Id<Entry<M>>,
    matches_case: Id<Toggle<M>>,
    whole_words: Id<Toggle<M>>,
    count: Id<Label>,
    replacing: Id<Row>,
    new: Id<Entry<M>>,
}

impl<M> Clone for FindBar<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for FindBar<M> {}

impl<M> fmt::Debug for FindBar<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FindBar").finish_non_exhaustive()
    }
}

impl<M: Clone + 'static> FindBar<M> {
    /// Adds the bar to a container, above or below the editor.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add(
        ui: &mut Ui<M>,
        parent: Id<impl Container>,
        message: impl Fn(Finding) -> M,
    ) -> Result<Self, UiError> {
        let all = ui.add(parent, Column::new())?;
        let row = ui.add(all, Row::new())?;
        let button = |ui: &mut Ui<M>, icon: Icon, tip: &str, what| {
            let id = ui.add(row, Button::new("", message(what)).icon(icon).compact())?;
            ui.set_tip(id, tip)
        };
        let changed = message(Finding::Changed);
        let on_change = changed.clone();
        let text = Entry::new().hint("Find").on_submit(message(Finding::Next));
        let text = text.on_change(move |_| on_change.clone());
        let text = ui.add_expanding(row, text)?;
        button(ui, Icon::Back, "Previous (Shift+F3)", Finding::Previous)?;
        button(ui, Icon::Forward, "Next (Enter, F3)", Finding::Next)?;
        let toggle = |ui: &mut Ui<M>, label: &str| {
            let changed = changed.clone();
            ui.add(row, Toggle::check(label).on_change(move |_| changed.clone()))
        };
        let matches_case = toggle(ui, "Match case")?;
        let whole_words = toggle(ui, "Whole words")?;
        let count = ui.add(row, Label::new("").dim())?;
        button(ui, Icon::Cross, "Close", Finding::Close)?;
        let replacing = ui.add(all, Row::new())?;
        let new = Entry::new().hint("Replace with").on_submit(message(Finding::Replace));
        let new = ui.add_expanding(replacing, new)?;
        ui.add(replacing, Button::new("Replace", message(Finding::Replace)).compact())?;
        ui.add(replacing, Button::new("Replace All", message(Finding::ReplaceAll)).compact())?;
        ui.set_visible(all, false)?;
        Ok(Self { all, text, matches_case, whole_words, count, replacing, new })
    }

    /// Shows the bar, gives it the keyboard, and looks for what is selected if that is in one line. In a text for reading
    /// there is nothing to replace with.
    ///
    /// # Errors
    /// When the bar or the editor was removed.
    pub fn open(&self, ui: &mut Ui<M>, editor: Id<Editor<M>>) -> Result<(), UiError> {
        let view = ui.view(editor)?;
        let is_read_only = view.is_read_only;
        let selected = view.selected_in_line();
        ui.set_visible(self.all, true)?;
        ui.set_visible(self.replacing, !is_read_only)?;
        if let Some(selected) = selected {
            ui.set_text(self.text, &selected)?;
        }
        ui.focus(self.text)?;
        let length = ui.get(self.text)?.text().len();
        ui.select(self.text, 0..length)?;
        self.look(ui, editor)
    }

    /// Hides the bar, and gives the keyboard back to the editor.
    ///
    /// # Errors
    /// When the bar or the editor was removed.
    pub fn close(&self, ui: &mut Ui<M>, editor: Id<Editor<M>>) -> Result<(), UiError> {
        ui.set_visible(self.all, false)?;
        ui.update_view(editor, |editor| editor.look_for(None))?;
        ui.focus(editor)
    }

    /// Does what the user wants.
    ///
    /// # Errors
    /// When the bar or the editor was removed.
    pub fn act(&self, ui: &mut Ui<M>, editor: Id<Editor<M>>, what: Finding) -> Result<(), UiError> {
        match what {
            Finding::Changed => {
                self.look(ui, editor)?;
                ui.update_view(editor, Editor::find_here)?;
            }
            Finding::Previous | Finding::Next => {
                self.look(ui, editor)?;
                ui.update_view(editor, |editor| editor.find_next(what == Finding::Next))?;
            }
            Finding::Replace => {
                let new = ui.get(self.new)?.text().to_owned();
                ui.update_view(editor, |editor| editor.replace_found(&new))?;
            }
            Finding::ReplaceAll => {
                let new = ui.get(self.new)?.text().to_owned();
                ui.update_view(editor, |editor| editor.replace_all(&new))?;
            }
            Finding::Close => return self.close(ui, editor),
        }
        self.follow(ui, editor)
    }

    /// Shows which of how many is selected: at the message of `Editor::on_move`, if it is to be right after each
    /// change of the text.
    ///
    /// # Errors
    /// When the bar or the editor was removed.
    pub fn follow(&self, ui: &mut Ui<M>, editor: Id<Editor<M>>) -> Result<(), UiError> {
        let (at, count) = ui.view(editor)?.found();
        let has_text = !ui.get(self.text)?.text().is_empty();
        let more = if count >= Editor::<M>::MOST_COUNTED { "+" } else { "" };
        let text = match at {
            _ if !has_text => String::new(),
            _ if count == 0 => String::from("Not found"),
            Some(at) => format!("{} of {count}{more}", at.saturating_add(1)),
            None => format!("{count}{more} found"),
        };
        ui.set_text(self.count, &text)
    }

    /// Looks for what the bar says.
    fn look(&self, ui: &mut Ui<M>, editor: Id<Editor<M>>) -> Result<(), UiError> {
        let find = Find::new(ui.get(self.text)?.text())
            .matches_case(ui.get(self.matches_case)?.is_on())
            .whole_words(ui.get(self.whole_words)?.is_on());
        ui.update_view(editor, |editor| editor.look_for(Some(find)))?;
        self.follow(ui, editor)
    }
}

/// Finding, by the application or the bar.
impl<M> Editor<M> {
    /// More than so many are not counted.
    pub const MOST_COUNTED: usize = 10_000;

    /// What `find_next` finds, which is lit wherever it is in sight. `None` for nothing.
    pub fn look_for(&mut self, find: Option<Find>) -> Response<M> {
        if self.find == find {
            return Response::none();
        }
        self.find = find;
        self.is_stale = true;
        Response::none().layout()
    }

    /// Which of all that are found is selected, counted from 0, and how many there are, up to `MOST_COUNTED`. It looks
    /// through all of the text each time.
    #[must_use]
    pub fn found(&self) -> (Option<usize>, usize) {
        let (selection, mut at, mut count) = (self.selection(), None, 0_usize);
        if let Some(find) = &self.find {
            self.text.find_all(find, |range| {
                if range == selection {
                    at = Some(count);
                }
                count = count.saturating_add(1);
                count < Self::MOST_COUNTED
            });
        }
        (at, count)
    }

    /// The bytes of all that are found, in the order of the text, up to `MOST_COUNTED`. For a caret at each: `select_many`.
    #[must_use]
    pub fn found_all(&self) -> Vec<std::ops::Range<usize>> {
        let mut all = Vec::new();
        if let Some(find) = &self.find {
            self.text.find_all(find, |range| {
                all.push(range);
                all.len() < Self::MOST_COUNTED
            });
        }
        all
    }

    /// Selects the next that is found after what is selected, or the one before. After the last comes the first. A beep if
    /// there is none.
    pub fn find_next(&mut self, is_forward: bool) -> Response<M> {
        self.follow_others();
        let selection = self.selection();
        let is_there = |range: &std::ops::Range<usize>| {
            if is_forward {
                range.start >= selection.end && *range != selection
            } else {
                range.end <= selection.start && *range != selection
            }
        };
        self.go_to(if is_forward { selection.end } else { selection.start }, is_forward, is_there)
    }

    /// Selects the first that is found from the start of what is selected on: while it is typed what to look for.
    pub(super) fn find_here(&mut self) -> Response<M> {
        self.follow_others();
        let start = self.selection().start;
        if self.find.as_ref().is_none_or(Find::is_empty) {
            return Response::none();
        }
        self.go_to(start, true, |range| range.start >= start)
    }

    fn go_to(
        &mut self,
        byte: usize,
        is_forward: bool,
        is_there: impl Fn(&std::ops::Range<usize>) -> bool,
    ) -> Response<M> {
        let Some(find) = &self.find else {
            return Response::none();
        };
        let mut found = None;
        self.text.find_from(find, self.text.line(byte), is_forward, |range| {
            found = Some(range).filter(&is_there);
            found.is_none()
        });
        if found.is_none() {
            // On from the other end.
            let edge = if is_forward { 0 } else { self.text.lines().saturating_sub(1) };
            self.text.find_from(find, edge, is_forward, |range| {
                found = Some(range);
                false
            });
        }
        match found {
            Some(range) => {
                self.note_sight();
                self.select(range)
            }
            None => Response::none().bell(),
        }
    }

    /// Puts a text in the place of what is selected, if that is what is looked for, and goes on to the next.
    pub fn replace_found(&mut self, new: &str) -> Response<M> {
        self.follow_others();
        let selection = self.selection();
        let mut is_found = false;
        if let Some(find) = &self.find {
            self.text.find_from(find, self.text.line(selection.start), true, |range| {
                is_found |= range == selection;
                range.start < selection.start
            });
        }
        let rest = self.text.len().saturating_sub(selection.len());
        if is_found && rest.saturating_add(new.len()) > self.max {
            return Response::none().bell();
        }
        if !is_found {
            return self.find_next(true);
        }
        self.note_sight();
        let response = self.replace(selection, new);
        let response = self.on_change.iter().fold(response, |r, message| r.message(message()));
        let next = self.find_next(true);
        // The last one being replaced is no reason to beep.
        if self.found().1 == 0 { response } else { response.and(next) }
    }

    /// Puts a text in the place of all that are found, as one step to undo. Nothing is done if the text would be too long.
    pub fn replace_all(&mut self, new: &str) -> Response<M> {
        self.follow_others();
        let (mut all, mut last, mut first) = (String::new(), 0, None);
        if let Some(find) = &self.find {
            self.text.find_all(find, |range| {
                match first {
                    None => first = Some(range.start),
                    Some(_) => all.push_str(&self.text.part(last..range.start)),
                }
                all.push_str(new);
                last = range.end;
                all.len() <= self.max
            });
        }
        let Some(first) = first else {
            return Response::none().bell();
        };
        let rest = self.text.len().saturating_sub(last.saturating_sub(first));
        if rest.saturating_add(all.len()) > self.max {
            return Response::none().bell();
        }
        self.note_sight();
        let response = self.replace(first..last, &all);
        self.on_change.iter().fold(response, |response, message| response.message(message()))
    }

    /// What is selected, if it is something in one line.
    pub(super) fn selected_in_line(&self) -> Option<String> {
        let selection = self.selection();
        // Nobody looks for more.
        let is_short = (1..=1000).contains(&selection.len());
        let selected = is_short.then(|| self.text.part(selection))?;
        (!selected.contains('\n')).then_some(selected)
    }
}
