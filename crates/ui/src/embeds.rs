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
    /// The number that this one was asked under. If the view is asked under another, or no longer, somebody has said no meanwhile: another closing of the same
    /// view, as when the user presses the button at the top twice.
    waits_for: Option<u32>,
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
        let (waits_for, message) = (None, Box::new(message));
        Self { views, at: 0, waits_for, is_leaving: false, message }
    }

    /// Goes as far as it can. Gives the message at the end, or itself to go on with. `with` does something in a window, and says what that said; `false` if
    /// there is no such window.
    pub(crate) fn go(mut self, with: &mut InWindow<'_, M>) -> Result<M, Self> {
        while !self.is_leaving {
            let Some(&(id, raw)) = self.views.get(self.at) else {
                // One that is no longer ready was told to go on by another closing.
                let unready = |view: &&(WindowId, Raw)| {
                    with(view.0, &mut |ui| {
                        let embed = ui.embed(view.1).filter(|embed| embed.is_open());
                        embed.is_some_and(|embed| {
                            !matches!(embed.closing, Closing::Ready | Closing::Leaving)
                        })
                    })
                };
                if let Some(&(id, raw)) = self.views.iter().find(unready) {
                    return Ok(self.stays(with, id, raw));
                }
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
            let (mut closing, mut asked) = (Closing::Ready, None);
            let waits_for = self.waits_for;
            with(id, &mut |ui| {
                let Some(embed) = ui.embed(raw).filter(|embed| embed.is_open()) else {
                    return true;
                };
                closing = embed.closing;
                if !embed.has_come() {
                    // It has shown nothing yet, so there is nothing to ask.
                    ui.with_embed(raw, |embed, _| embed.part());
                    closing = Closing::Ready;
                } else if closing == Closing::No && waits_for.is_none() {
                    ui.with_embed(raw, |embed, _| embed.may_close());
                    closing = ui.embed(raw).map_or(Closing::Ready, |embed| embed.closing);
                }
                true
            });
            if let Closing::Asked(ask) = closing {
                asked = Some(ask);
            }
            match closing {
                Closing::Asked(_) if waits_for.is_none() || waits_for == asked => {
                    self.waits_for = asked;
                    return Err(self);
                }
                Closing::No | Closing::Asked(_) | Closing::Stays => {
                    return Ok(self.stays(with, id, raw));
                }
                Closing::Ready | Closing::Leaving => {
                    self.at = self.at.saturating_add(1);
                    self.waits_for = None;
                }
            }
        }
        if self.views.iter().any(|&(id, raw)| with(id, &mut |ui| is_open(ui, raw))) {
            return Err(self);
        }
        Ok((self.message)(EmbedsClosed::All))
    }
}

impl<M: Clone + 'static> Closings<M> {
    /// The user keeps this one, so all those before it go on too.
    fn stays(self, with: &mut InWindow<'_, M>, id: WindowId, raw: Raw) -> M {
        for &(id, raw) in &self.views {
            with(id, &mut |ui| {
                // A closing that has begun since has asked it anew: that is none of ours.
                if ui.embed(raw).is_some_and(|embed| !matches!(embed.closing, Closing::Asked(_))) {
                    ui.with_embed(raw, |embed, _| embed.go_on());
                }
                true
            });
        }
        (self.message)(EmbedsClosed::Stays(id, Id::new(raw)))
    }
}

fn is_open<M: Clone + 'static>(ui: &Ui<M>, raw: Raw) -> bool {
    ui.embed(raw).is_some_and(Embed::is_open)
}
