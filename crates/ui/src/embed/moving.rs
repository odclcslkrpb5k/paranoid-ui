//! A view goes to another window, of this program or of another: its application changes the line, and keeps all that it has (docs/embedding.md, "Moving a
//! view").

use std::os::fd::{BorrowedFd, OwnedFd};
use std::time::{Duration, Instant};

use paranoid_ui_guest::{Door, Host, Question, Text, Ticket, limits};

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
        if !can_move || !self.is_free() {
            return Response::none();
        }
        self.goes_to = Some(line);
        self.go(Question::MoveTo {})
    }

    /// It is there, and at nothing that keeps it here.
    fn is_free(&self) -> bool {
        self.has_come() && !self.is_closing() && !self.is_leaving
    }

    fn go(&mut self, question: Question) -> Response<M> {
        self.dismiss();
        // A button that is down there is let go without a click.
        self.input(Question::Cancel {}, None);
        self.is_leaving = true;
        self.queue.push(question, None);
        self.pump(Response::none())
    }

    /// Whether it could become a window of its own now. If not, this is to be said.
    fn may_go_home(&self) -> Result<(), Option<EmbedNews>> {
        if self.goes_home || self.host.is_none() {
            // It has been told already, or there is nothing.
            return Err(None);
        }
        let is_too_old = self.has_come() && !self.host.as_ref().is_some_and(Host::can_go_home);
        if is_too_old || !self.is_free() {
            return Err(Some(EmbedNews::Stays { is_too_old }));
        }
        Ok(())
    }

    fn say_why(&self, stays: Option<EmbedNews>) -> Response<M> {
        stays.map_or_else(Response::none, |stays| Response::none().message((self.tell)(stays)))
    }

    /// Has the application make a window of its own of this.
    pub(crate) fn go_home(&mut self, token: &str) -> Response<M> {
        if let Err(stays) = self.may_go_home() {
            return self.say_why(stays);
        }
        self.goes_home = true;
        self.go(Question::GoHome { token: Text::cut(token) })
    }

    /// It is at the other line, or has not gone.
    pub(super) fn has_moved(&mut self, has: bool, response: Response<M>) -> Response<M> {
        let goes_home = std::mem::replace(&mut self.goes_home, false);
        if !std::mem::replace(&mut self.is_leaving, false) {
            return response;
        }
        if !has {
            // Otherwise the view where it was to go says so.
            let stays = || (self.tell)(EmbedNews::Stays { is_too_old: false });
            return if goes_home { response.message(stays()) } else { response };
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

    /// Whether the application there can become a window of its own now. If not, a message says why.
    pub(crate) fn may_go_home(&mut self, id: Id<Embed<M>>) -> Result<bool, UiError> {
        let mut may = false;
        self.update_view(id, |embed| {
            let stays = embed.may_go_home();
            may = stays.is_ok();
            embed.say_why(stays.err().flatten())
        })?;
        Ok(may)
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
