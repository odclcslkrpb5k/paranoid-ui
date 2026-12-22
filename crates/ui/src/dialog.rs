//! The common kind of dialog: something said, and a few buttons.

use crate::program::{Program, Window, WindowId};
use crate::tree::UiError;
use crate::ui::Ui;
use crate::widget::{Button, Label, Row};

/// The width text is wrapped to, in pixels: about 60 letters.
const TEXT_WIDTH: u16 = 420;

/// A heading, a text and buttons. Each button sends its message and closes the dialog.
#[derive(Debug)]
pub struct Dialog<M> {
    window: Window<M>,
    heading: String,
    text: String,
    buttons: Vec<(String, M, Option<char>)>,
    default: usize,
}

impl<M: Clone + 'static> Dialog<M> {
    /// `window` says how it opens: whom it follows, whether it is modal, and what happens when it is
    /// closed without an answer.
    #[must_use]
    pub fn new(window: Window<M>, heading: impl Into<String>, text: impl Into<String>) -> Self {
        let (heading, text) = (heading.into(), text.into());
        Self { window: window.fixed(), heading, text, buttons: Vec::new(), default: 0 }
    }

    /// Adds a button at the right.
    #[must_use]
    pub fn button(mut self, label: impl Into<String>, message: M) -> Self {
        self.buttons.push((label.into(), message, None));
        self
    }

    /// Alt with this letter presses the button added last. The letter is underlined in it.
    #[must_use]
    pub fn letter(mut self, letter: char) -> Self {
        if let Some((.., of_last)) = self.buttons.last_mut() {
            *of_last = Some(letter);
        }
        self
    }

    /// Adds a button at the right that Enter presses too.
    #[must_use]
    pub fn default_button(mut self, label: impl Into<String>, message: M) -> Self {
        self.default = self.buttons.len();
        self.button(label, message)
    }

    /// Opens it. `None` when it follows a window that has closed.
    ///
    /// # Errors
    /// Never in practice: there is room for its widgets.
    pub fn open(self, program: &mut Program<M>) -> Result<Option<WindowId>, UiError> {
        let Self { window, heading, text, buttons, default } = self;
        let opened = program.open(window, |ui: &mut Ui<M>| {
            let root = ui.root();
            ui.add(root, Label::new(heading).bold().wrap(TEXT_WIDTH))?;
            ui.add(root, Label::new(text).wrap(TEXT_WIDTH))?;
            let row = ui.add(root, Row::new())?;
            ui.add_expanding(row, Label::default())?;
            for (at, (label, message, letter)) in buttons.into_iter().enumerate() {
                let mut button = Button::new(label, message).closes();
                button.letter = letter;
                let button = ui.add(row, button)?;
                if at == default {
                    ui.set_default(button)?;
                    ui.focus(button)?;
                }
            }
            Ok(())
        })?;
        Ok(opened.map(|(id, ())| id))
    }
}
