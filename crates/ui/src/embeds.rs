//! Closing views of other applications, of one window or of several: all of them, or none. Otherwise three of them would be gone when the fourth
//! says no (docs/embedding.md, "Closing").

use crate::embed::{Closing, Embed};
use crate::program::WindowId;
use crate::tree::{Id, Raw};
use crate::ui::Ui;

/// What came of `Program::close_embeds`.
#[derive(Debug)]
pub enum EmbedsClosed<M> {
    /// All are closed: their tabs can go.
    All,
    /// The user wants to keep this one, so none was closed.
    Stays(WindowId, Id<Embed<M>>),
}

/// Views that are to be closed together.
pub(crate) struct Closings<M> {
    views: Vec<(WindowId, Raw)>,
    /// The one that is asked now. Those before it are ready: one after the other, so that the user never has two dialogs at once.
    at: usize,
    /// All are ready, and are being told.
    is_leaving: bool,
    message: Box<dyn FnOnce(EmbedsClosed<M>) -> M>,
}

/// Does something in the window of this name.
type InWindow<'a, M> = dyn FnMut(WindowId, &mut dyn FnMut(&mut Ui<M>) -> bool) -> bool + 'a;

impl<M: Clone + 'static> Closings<M> {
    pub(crate) fn new(
        views: &[(WindowId, Id<Embed<M>>)],
        message: impl FnOnce(EmbedsClosed<M>) -> M + 'static,
    ) -> Self {
        let views = views.iter().map(|(window, id)| (*window, id.raw)).collect();
        Self { views, at: 0, is_leaving: false, message: Box::new(message) }
    }

    /// Goes as far as it can. Gives the message at the end, or itself to go on with. `with` does something in a window, and says what that said; `false` if
    /// there is no such window.
    pub(crate) fn go(mut self, with: &mut InWindow<'_, M>) -> Result<M, Self> {
        while !self.is_leaving {
            let Some(&(id, raw)) = self.views.get(self.at) else {
                self.is_leaving = true;
                for &(id, raw) in &self.views {
                    with(id, &mut |ui| {
                        if is_open(ui, raw) {
                            ui.with_embed(raw, |embed, _| embed.say_close());
                        }
                        true
                    });
                }
                break;
            };
            // One that has ended meanwhile has nothing against it.
            let mut closing = Closing::Ready;
            with(id, &mut |ui| {
                if let Some(embed) = ui.embed(raw).filter(|embed| embed.is_open()) {
                    closing = embed.closing;
                }
                if closing == Closing::No {
                    ui.with_embed(raw, |embed, _| embed.may_close());
                }
                true
            });
            match closing {
                Closing::No | Closing::Asked(_) => return Err(self),
                Closing::Stays => {
                    for &(id, raw) in self.views.iter().take(self.at.saturating_add(1)) {
                        with(id, &mut |ui| {
                            ui.with_embed(raw, |embed, _| embed.go_on());
                            true
                        });
                    }
                    return Ok((self.message)(EmbedsClosed::Stays(id, Id::new(raw))));
                }
                Closing::Ready | Closing::Leaving => self.at = self.at.saturating_add(1),
            }
        }
        if self.views.iter().any(|&(id, raw)| with(id, &mut |ui| is_open(ui, raw))) {
            return Err(self);
        }
        Ok((self.message)(EmbedsClosed::All))
    }
}

fn is_open<M: Clone + 'static>(ui: &Ui<M>, raw: Raw) -> bool {
    ui.embed(raw).is_some_and(Embed::is_open)
}
