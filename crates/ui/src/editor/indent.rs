//! What Tab does in an editor for code: to the next stop, and whole lines in and out.

use std::num::NonZeroU8;

use super::Editor;
use super::history::{Kind, Swap};
use crate::view::{Context, Measure, Response};

/// So many bytes before the caret are looked at for its column, which in a longer line is counted from there. A place that is a tab too far then is no harm.
const LOOKED_AT: usize = 1 << 16;

/// What a line of code is put in with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    Tab,
    /// So many spaces.
    Spaces(NonZeroU8),
}

/// How many letters a text goes to the right from a column, with tabs that go to the next stop.
fn column(text: &str, stop: usize) -> usize {
    text.chars().fold(0_usize, |column, letter| {
        column.saturating_add(if letter == '\t' { to_stop(column, stop) } else { 1 })
    })
}

/// How far it is from a column to the next stop.
fn to_stop(column: usize, stop: usize) -> usize {
    stop.saturating_sub(column.checked_rem(stop).unwrap_or(0))
}

/// How many bytes at the start of a line are one step in.
fn one_step(line: &str, step: usize) -> usize {
    let mut spaces = 0_usize;
    for letter in line.chars() {
        if letter == '\t' {
            return spaces.saturating_add(1);
        }
        if letter != ' ' {
            break;
        }
        spaces = spaces.saturating_add(1);
        if spaces >= step {
            break;
        }
    }
    spaces
}

impl<M: 'static> Editor<M> {
    /// How wide a step is, in letters.
    fn step(&self, indent: Indent) -> usize {
        match indent {
            Indent::Tab => self.tab_width.max(1).into(),
            Indent::Spaces(spaces) => spaces.get().into(),
        }
    }

    /// Tab, or Shift and Tab.
    pub(super) fn tab(
        &mut self,
        is_out: bool,
        indent: Indent,
        cx: &Context<'_>,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        if self.is_read_only {
            return Response::unused();
        }
        let selection = self.selection();
        let (first, last) = (self.text.line(selection.start), self.text.line(selection.end));
        if !is_out && first == last {
            let new = match indent {
                Indent::Tab => "\t".to_owned(),
                Indent::Spaces(_) => {
                    let line = self.text.line_start(first);
                    let from = line.max(selection.start.saturating_sub(LOOKED_AT));
                    let before = self.text.part(from..selection.start);
                    let column = column(&before, self.tab_width.max(1).into());
                    " ".repeat(to_stop(column, self.step(indent)))
                }
            };
            return self.typed(cx, &new, Kind::Typed, text);
        }
        // A line at whose start the selection ends is not selected.
        let is_before = last > first && self.text.line_start(last) == selection.end;
        let lines = first..=last.saturating_sub(is_before.into());
        let unit = match indent {
            Indent::Tab => "\t".to_owned(),
            Indent::Spaces(spaces) => " ".repeat(spaces.get().into()),
        };
        let mut swaps = Vec::new();
        for line in lines {
            let found = self.text.find(self.text.line_start(line));
            let (at, out) = (found.start, one_step(found.text, self.step(indent)));
            let removed = found.text.get(..out).unwrap_or_default();
            if is_out && !removed.is_empty() {
                swaps.push(Swap { at, removed: removed.to_owned(), inserted: String::new() });
            } else if !is_out && !found.text.is_empty() {
                swaps.push(Swap { at, removed: String::new(), inserted: unit.clone() });
            }
        }
        if swaps.is_empty() {
            return Response::none();
        }
        let more = swaps.iter().map(|swap| swap.inserted.len()).fold(0, usize::saturating_add);
        if !is_out && self.text.len().saturating_add(more) > self.max {
            return Response::none().bell();
        }
        let before = self.before();
        self.change_places(swaps);
        self.changed(cx, &before, text)
    }

    /// Backspace among the spaces that a line begins with: where it goes to, if that is a stop.
    pub(super) fn stop_before(&self) -> Option<usize> {
        let Some(Indent::Spaces(spaces)) = self.indent else {
            return None;
        };
        let start = self.text.line_start(self.text.line(self.caret.byte));
        let own = self.caret.byte.checked_sub(start).filter(|&own| own > 0 && own <= LOOKED_AT)?;
        if !self.text.part(start..self.caret.byte).bytes().all(|byte| byte == b' ') {
            return None;
        }
        let step = usize::from(spaces.get());
        let past = own.checked_rem(step).filter(|&past| past > 0).unwrap_or(step);
        Some(self.caret.byte.saturating_sub(past))
    }
}

impl<M> Editor<M> {
    /// Changes several places as one step. What is selected stays so: what is new at its start is in it.
    fn change_places(&mut self, swaps: Vec<Swap>) {
        let before = (self.anchor, self.caret.byte);
        let goes = |byte: usize| {
            let own = swaps.iter().take_while(|swap| swap.at < byte);
            own.fold(byte, |to, swap| {
                let gone = swap.removed.len().min(byte.saturating_sub(swap.at));
                to.saturating_sub(gone).saturating_add(swap.inserted.len())
            })
        };
        let after = (goes(before.0), goes(before.1));
        self.shared.swap_places(swaps, before, after);
        self.follow();
        self.select_as(after);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_as_wide_as_it_looks() {
        assert_eq!([0, 1, 3, 4].map(|column| to_stop(column, 4)), [4, 3, 1, 4]);
        assert_eq!(["", "ab", "\t", "a\tb", "abcd\t"].map(|text| column(text, 4)), [0, 2, 4, 5, 8]);
        let steps = ["", "a", "  a", "    a", "      ", "\t\ta", "  \ta", " a\t"];
        assert_eq!(steps.map(|line| one_step(line, 4)), [0, 0, 2, 4, 4, 1, 3, 1]);
    }
}
