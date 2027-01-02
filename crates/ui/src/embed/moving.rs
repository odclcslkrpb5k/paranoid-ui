//! A view goes to another window, of this program or of another: its application changes the line, and keeps all that it has (docs/embedding.md, "Moving a
//! view").

use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use paranoid_ui_guest::{Door, Host, Question, Ticket, limits};

use super::{Application, COMING, Embed, EmbedFile, EmbedNews, HANGS, NEVER_CAME, PATIENCE};
use crate::program::WindowId;
use crate::tree::{Id, Raw, UiError};
use crate::ui::Ui;
use crate::view::Response;

/// Where one view of this program can be asked for, after it was dropped.
pub(crate) struct ViewDoor {
    pub(crate) window: WindowId,
    pub(crate) raw: Raw,
    door: Door,
    opened: Instant,
}

impl ViewDoor {
    /// Without a door nothing can be taken over, and the view stays.
    pub(crate) fn open(window: WindowId, raw: Raw) -> Option<Self> {
        Some(Self { window, raw, door: Door::open().ok()?, opened: Instant::now() })
    }

    pub(crate) fn ticket(&self) -> String {
        self.door.ticket().to_text()
    }

    pub(crate) fn came(&mut self) -> Option<OwnedFd> {
        self.door.came()
    }

    /// Whoever took the drop has had time enough.
    pub(crate) fn is_old(&self) -> bool {
        /// As long as an offer lives on after a drop.
        const OPEN: Duration = Duration::from_mins(1);
        self.opened.elapsed() > OPEN
    }

    pub(crate) fn sockets(&self) -> impl Iterator<Item = BorrowedFd<'_>> {
        self.door.sockets()
    }
}

impl<M: 'static> Embed<M> {
    /// Sends the application to another line. If that is not possible now the line ends, and whoever is at its other end says so.
    pub(crate) fn go_to(&mut self, line: OwnedFd) -> Response<M> {
        // One that was built before views could move stays too.
        let can_move = self.host.as_ref().is_some_and(Host::can_move);
        if !self.has_come()
            || !can_move
            || self.is_closing()
            || self.goes_to.is_some()
            || self.is_leaving
        {
            return Response::none();
        }
        self.dismiss();
        // A button that is down there is let go without a click.
        self.input(Question::Cancel {}, None);
        (self.goes_to, self.is_leaving) = (Some(line), true);
        self.queue.push(Question::MoveTo {}, None);
        self.pump(Response::none())
    }

    /// It is at the other line, or has not gone.
    pub(super) fn has_moved(&mut self, has: bool, response: Response<M>) -> Response<M> {
        if !std::mem::replace(&mut self.is_leaving, false) || !has {
            return response;
        }
        self.picture = None;
        self.part().message((self.tell)(EmbedNews::Moved))
    }

    /// What it shows: for another view that it goes to.
    pub(crate) fn shown(&self) -> Option<(Application, EmbedFile)> {
        self.last.clone()
    }

    /// The application of another view will come here.
    fn expect(&mut self, host: Host, shown: Option<(Application, EmbedFile)>) -> Response<M> {
        self.leave();
        (self.over, self.picture, self.last) = (None, None, None);
        (self.host, self.coming, self.is_coming) = (Some(host), shown, true);
        self.ask_for_file();
        let response = Response::none().redraw();
        response.timer(HANGS, PATIENCE).timer(NEVER_CAME, COMING)
    }
}

impl<M: Clone + 'static> Ui<M> {
    /// Takes an application over that is in a view of another program, with all that it has there: its text, what is unsaved, and what can be undone. `ticket` is
    /// what `Program::embed_ticket` gave there, and came with the drop. What is known of the file came with that too. If the application doesn't come,
    /// `EmbedNews::Ended` says so, and it has stayed where it was.
    ///
    /// # Errors
    /// When the view was removed.
    pub fn take_embed(
        &mut self,
        id: Id<Embed<M>>,
        ticket: &str,
        application: &Application,
        file: EmbedFile,
    ) -> Result<(), UiError> {
        let shown = Some((application.clone(), file.token("")));
        let host = Ticket::from_text(ticket).and_then(|ticket| {
            let (host, line) = Host::for_moving(limits::PICTURES).ok()?;
            ticket.hand_in(&line).ok().map(|()| host)
        });
        self.update_view(id, |embed| {
            if let Some(host) = host {
                return embed.expect(host, shown);
            }
            embed.last = None;
            embed.end(String::from("It is no longer there to be moved."), Response::none())
        })
    }

    /// Makes a view ready for the application of another one. Gives the line for that.
    pub(crate) fn expect_embed(
        &mut self,
        id: Id<Embed<M>>,
        shown: Option<(Application, EmbedFile)>,
    ) -> Result<Option<OwnedFd>, UiError> {
        let Ok((host, line)) = Host::for_moving(limits::PICTURES) else { return Ok(None) };
        self.update_view(id, |embed| embed.expect(host, shown))?;
        Ok(Some(line))
    }
}
