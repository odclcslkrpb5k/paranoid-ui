//! Copying and pasting. `Ui` only says what it wants done and is told what came of it, like
//! everything else that needs a window system.

use std::fmt;

use paranoid_ui_base::{Got, Key, Modifiers, Offer, Point, Selection, Want};

use crate::entry::Line;
use crate::menu::PopupId;
use crate::tree::{Node, Raw};
use crate::ui::{Edit, Ui};
use crate::view::{Measure, ViewEvent};
use crate::widget::Kind;

/// Something for the window system to do.
#[derive(Debug)]
pub enum ClipboardAsk {
    Offer(Selection, Offer),
    /// To be answered through `Ui::clipboard_answer`, with the same number.
    Read(u64, Selection, Want),
}

/// Who waits for something to paste.
pub(crate) enum Reader<M> {
    Application(Box<dyn FnOnce(Got) -> M>),
    Entry(Raw),
    View(Raw),
    /// With where it was dropped.
    Drop(Box<dyn FnOnce(Got) -> M>, Point),
    /// The list of choices in this popup, which knows it by this number.
    List(PopupId, u64),
}

impl<M> fmt::Debug for Reader<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Application(_) => "Application",
            Self::Entry(_) => "Entry",
            Self::View(_) => "View",
            Self::Drop(..) => "Drop",
            Self::List(..) => "List",
        })
    }
}

/// The clipboard.
impl<M: Clone + 'static> Ui<M> {
    /// Puts something on the clipboard, in every format it can be had in. Do it in answer to what
    /// the user did: a window system may refuse it at any other time.
    pub fn copy(&mut self, offer: Offer) {
        self.asks.push(ClipboardAsk::Offer(Selection::Clipboard, offer));
    }

    /// Offers what the user has just selected in a view, for the middle button to paste elsewhere: at the
    /// end of a drag over it, say. An entry or a label does so by itself.
    pub fn offer_selected_text(&mut self, text: impl Into<String>) {
        self.asks.push(ClipboardAsk::Offer(Selection::Primary, Offer::new().text(text)));
    }

    /// Reads the clipboard. The answer comes later, as the message made of it.
    pub fn paste(&mut self, want: Want, message: impl FnOnce(Got) -> M + 'static) {
        self.read(Selection::Clipboard, want, Reader::Application(Box::new(message)));
    }

    pub(crate) fn read(&mut self, selection: Selection, want: Want, reader: Reader<M>) {
        self.last_read = self.last_read.saturating_add(1);
        self.readers.insert(self.last_read, reader);
        self.asks.push(ClipboardAsk::Read(self.last_read, selection, want));
    }

    /// What the window system has to do, in order.
    #[must_use]
    pub fn take_clipboard_asks(&mut self) -> Vec<ClipboardAsk> {
        std::mem::take(&mut self.asks)
    }

    /// Hands over what a `ClipboardAsk::Read` brought.
    pub fn clipboard_answer(&mut self, number: u64, got: Got) {
        match self.readers.remove(&number) {
            Some(Reader::Application(message)) => self.messages.push(message(got)),
            Some(Reader::Drop(message, at)) => {
                self.menu_at = Some(at);
                self.messages.push(message(got));
            }
            Some(Reader::Entry(raw)) => {
                if let Some(text) = got.text() {
                    self.insert(raw, &text);
                }
            }
            Some(Reader::View(raw)) => {
                if self.tree.usable(raw) {
                    self.with_view(raw, |view, cx, fonts| {
                        view.pasted(cx, got, &mut Measure { fonts })
                    });
                }
            }
            Some(Reader::List(id, number)) => self.list_answer(id, number, got),
            None => {}
        }
    }

    /// Replaces the selection of an entry, as typing does.
    pub(crate) fn insert(&mut self, raw: Raw, text: &str) {
        if !self.tree.usable(raw) {
            return;
        }
        if let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(raw)
            && match &entry.number {
                Some(number) => {
                    let text: String = text.chars().filter(|&c| number.takes(c)).collect();
                    entry.line.insert(&text, entry.max)
                }
                None => entry.line.insert(text, entry.max),
            }
        {
            let message = entry.on_change.as_ref().map(|message| message(entry.line.text()));
            self.messages.extend(message);
            self.suggest(raw);
        }
        self.number_typed(raw);
        self.redraw(raw);
    }

    /// Does to an entry what its menu and shortcuts offer.
    pub(crate) fn edit(&mut self, raw: Raw, edit: Edit) {
        if self.is_view(raw) {
            // The view knows them as shortcuts.
            let (letter, shift) = match edit {
                Edit::Cut => ('x', false),
                Edit::Copy => ('c', false),
                Edit::Paste => ('v', false),
                Edit::All | Edit::Reveal => ('a', false),
                Edit::Undo => ('z', false),
                Edit::Redo => ('z', true),
            };
            let held = Modifiers { shift, ctrl: true, alt: false, logo: false };
            self.tell(raw, ViewEvent::Key(Key::Char(letter), held));
            return;
        }
        if edit == Edit::Paste {
            self.read(Selection::Clipboard, Want::text(), Reader::Entry(raw));
            return;
        }
        if edit == Edit::Reveal {
            self.turn_eye(raw);
            return;
        }
        if edit == Edit::All {
            if let Some(line) = self.line_of(raw) {
                line.select_all();
                self.redraw(raw);
            }
            self.offer_selected(raw);
            return;
        }
        if let Some(text) = self.selected(raw) {
            self.copy(Offer::new().text(text));
            if edit == Edit::Cut {
                self.insert(raw, "");
            }
        }
    }

    /// The line that is selected from in an entry or label.
    pub(crate) fn line_of(&mut self, raw: Raw) -> Option<&mut Line> {
        let kind = &mut self.tree.get_mut(raw)?.kind;
        if let Kind::Entry(entry) = kind {
            Some(&mut entry.line)
        } else if let Kind::Label(label) = kind {
            label.line.as_mut()
        } else {
            None
        }
    }

    /// The selected text of an entry or label. A secret is never given away.
    fn selected(&self, raw: Raw) -> Option<String> {
        let kind = &self.tree.get(raw)?.kind;
        let line = if let Kind::Entry(entry) = kind {
            (!entry.secret).then_some(&entry.line)?
        } else if let Kind::Label(label) = kind {
            label.line.as_ref()?
        } else {
            return None;
        };
        let text = line.text().get(line.selection())?;
        (!text.is_empty()).then(|| text.to_owned())
    }

    /// What is selected in an entry goes to the primary selection.
    pub(crate) fn offer_selected(&mut self, raw: Raw) {
        if let Some(text) = self.selected(raw) {
            self.asks.push(ClipboardAsk::Offer(Selection::Primary, Offer::new().text(text)));
        }
    }

    /// The middle button pastes what was last selected anywhere.
    pub(crate) fn paste_primary(&mut self, raw: Raw) {
        self.read(Selection::Primary, Want::text(), Reader::Entry(raw));
    }
}
