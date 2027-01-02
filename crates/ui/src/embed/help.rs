//! The row above a view in trouble: what is wrong with its application, and what can be done. Otherwise each host would write it.

use crate::embed::{Embed, EmbedNews};
use crate::tree::{Id, Raw, UiError};
use crate::ui::Ui;
use crate::view::Response;
use crate::widget::{Button, Container, Label, Panel, Row};

/// What the row says now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Trouble {
    /// Nothing is wrong, if it is empty.
    text: String,
    can_end: bool,
    /// The user wants it ended, and is told what goes with it.
    is_asked: bool,
    can_open: bool,
}

/// The row of one view.
#[derive(Debug)]
pub(crate) struct Help<M> {
    embed: Raw,
    row: Id<Panel>,
    text: Id<Label>,
    end: Id<Button<M>>,
    open: Id<Button<M>>,
    cancel: Id<Button<M>>,
    shown: Trouble,
}

impl<M: 'static> Embed<M> {
    fn trouble(&self) -> Trouble {
        let name = self.last.as_ref().map_or("The program", |(application, _)| application.name());
        let can_end = self.can_end_program();
        if self.wants_end && can_end {
            let (all, unsaved) = self.others();
            let also = match (all, unsaved) {
                (0, _) => String::from("What is unsaved here is lost."),
                (all, 0) => format!("Its other windows and views end too: {all}."),
                (all, unsaved) => format!(
                    "Its other windows and views end too: {all}, and {unsaved} of them have unsaved changes."
                ),
            };
            return Trouble {
                text: format!("End {name}? {also}"),
                can_end,
                is_asked: true,
                can_open: false,
            };
        }
        if let Some(why) = &self.over {
            let text = if self.last.is_some() {
                format!("{name} no longer shows this file. {why}")
            } else {
                why.clone()
            };
            return Trouble { text, can_end, is_asked: false, can_open: self.last.is_some() };
        }
        if self.hangs {
            let text = format!("{name} does not answer.");
            return Trouble { text, can_end, is_asked: false, can_open: false };
        }
        Trouble::default()
    }
}

#[cfg(test)]
impl<M> Help<M> {
    pub(super) fn is_for(&self, embed: Raw) -> bool {
        self.embed == embed
    }

    /// The row, its text, and its buttons.
    pub(super) const fn raws(&self) -> [Raw; 5] {
        [self.row.raw, self.text.raw, self.end.raw, self.open.raw, self.cancel.raw]
    }
}

impl<M: Clone + 'static> Ui<M> {
    /// The row, which is not there until there is something to tell.
    pub(super) fn add_help(&mut self, parent: Id<impl Container>) -> Result<Help<M>, UiError> {
        let row = self.add(parent, Panel::notice())?;
        let line = self.add(row, Row::new())?;
        let text = self.add_expanding(line, Label::default().wrap(WIDTH))?;
        let end = self.add(line, Button::silent("End Program…"))?;
        let open = self.add(line, Button::silent("Open Again"))?;
        let cancel = self.add(line, Button::silent("Cancel"))?;
        self.set_visible(row, false)?;
        Ok(Help { embed: text.raw, row, text, end, open, cancel, shown: Trouble::default() })
    }

    pub(super) fn help_for(&mut self, mut help: Help<M>, embed: Raw) {
        help.embed = embed;
        self.helps.push(help);
    }

    /// Shows what is wrong with each view now.
    pub(super) fn show_troubles(&mut self) {
        let mut all = std::mem::take(&mut self.helps);
        all.retain(|help| self.tree.get(help.embed).is_some());
        for help in &mut all {
            let Some(trouble) = self.embed(help.embed).map(Embed::trouble) else { continue };
            if trouble != help.shown {
                // The row goes with its view, and that is there.
                if self.show_trouble(help, &trouble).is_ok() {
                    help.shown = trouble;
                }
            }
        }
        self.helps = all;
    }

    fn show_trouble(&mut self, help: &Help<M>, trouble: &Trouble) -> Result<(), UiError> {
        self.set_text(help.text, &trouble.text)?;
        self.set_text(help.end, if trouble.is_asked { "End It" } else { "End Program…" })?;
        self.set_visible(help.end, trouble.can_end)?;
        self.set_visible(help.open, trouble.can_open)?;
        self.set_visible(help.cancel, trouble.is_asked)?;
        self.set_visible(help.row, !trouble.text.is_empty())
    }

    /// Does what a button of such a row is for. False if it is none of them.
    pub(crate) fn press_help(&mut self, button: Raw) -> bool {
        let is_its =
            |help: &&Help<M>| [help.end.raw, help.open.raw, help.cancel.raw].contains(&button);
        let Some(help) = self.helps.iter().find(is_its) else { return false };
        let (embed, end, open) = (help.embed, help.end.raw, help.open.raw);
        let (cancel, is_asked) = (help.cancel, help.shown.is_asked);
        self.with_embed(embed, |embed, _| {
            if button == open {
                return embed.open_again();
            }
            let is_end = button == end;
            if is_end && is_asked && !embed.end_program() {
                // It has ended meanwhile, and the line says so soon.
            }
            embed.wants_end = is_end && !is_asked;
            Response::none()
        });
        self.show_troubles();
        if button == end && !is_asked {
            // Whoever goes on typing ends nothing with the first space (Quoin). If it has ended meanwhile, there is no such button.
            self.focus(cancel).unwrap_or_default();
        } else if button != end {
            // The user wants to go on there, and the button is gone.
            self.focus(Id::<Embed<M>>::new(embed)).unwrap_or_default();
        }
        true
    }
}

/// The text wraps at this width, in pixels: a window with a view in it is hardly narrower, and is not to grow for this.
const WIDTH: u16 = 320;

impl<M: 'static> Embed<M> {
    /// Starts the application again, with the file that it showed last.
    pub fn open_again(&mut self) -> Response<M> {
        match self.last.clone() {
            Some((application, file)) => {
                let response = Response::none().message((self.tell)(EmbedNews::OpenedAgain));
                self.open_with(&application, file, response)
            }
            None => Response::none(),
        }
    }
}
