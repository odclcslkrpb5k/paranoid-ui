//! A whole application in a window of ours (docs/embedding.md): the host's side. The application draws, keeps its document and does with it what
//! it always does. This starts it, hands it what the user does in its room, and shows what it has drawn. Nothing here knows any application.

pub(crate) mod help;
mod installed;
pub(crate) mod moving;
mod popups;
mod queue;
mod start;
mod typing;
mod words;

use std::fmt;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Button, Canvas, Color, Key, Modifiers, Point, Pointer, Rect, Size};
use paranoid_ui_guest::{Answer, Heard, Host, Question, Said, Text, Why, in_sight, limits};

use rustix::process::{Signal, pidfd_send_signal};

use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::view::{Context, Measure, Painter, Response, View, ViewEvent};
use crate::widget::{Column, Container, Kind};
use crate::writing::{Composed, Written};
pub use installed::{AllInstalled, Installed, Refused};
use popups::Popup;
use queue::Queue;
pub use start::{Application, EmbedFile};
use typing::Writes;
pub(crate) use words::{button_from, held_from, key_from, shape_of, side, size_of, written_of};
use words::{button_of, held_of, key_of, pointer_of};

/// A question without an answer for so long means that the application hangs.
const PATIENCE: Duration = Duration::from_secs(5);
/// It is asked what it has to say no more often than this, however much it knocks: 60 times a second, and ten when nobody sees it.
const BETWEEN: Duration = Duration::from_millis(16);
const BETWEEN_HIDDEN: Duration = Duration::from_millis(100);
/// The view's timers.
const HANGS: u32 = 1;
const ASK_AGAIN: u32 = 2;
const LEAVES: u32 = 3;
const NEVER_CAME: u32 = 4;

/// So long it has to hear that it is closed. Otherwise the line ends, and what it takes for unsaved gets a window.
const LEAVING: Duration = Duration::from_secs(2);
/// A program that has not said so long that it is there knows nothing of lines. It may have much to read first, though.
const COMING: Duration = Duration::from_secs(20);

/// What an application says of its view. The names of files and all texts are its own: a stranger's, for whoever shows them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EmbedNews {
    Title(String),
    /// For the status line.
    Status(String),
    /// How far a long work is. `of` is 0 when nobody knows, and both are 0 at its end.
    Progress {
        done: u64,
        of: u64,
    },
    /// Whether something would be lost.
    Unsaved(bool),
    /// It shows this file from now on. What the host does to a file it does to the one that it opened, or to what the user has seen.
    File(PathBuf),
    /// The file was open already, and was brought forward there: there is nothing to show here.
    Elsewhere,
    /// It cannot show the file, for this reason.
    Refused(String),
    /// The user has asked it to be closed, as with `q` in a player.
    CloseMe,
    /// The file was opened from elsewhere, and is here: bring the view and its window to the front.
    BringForward,
    /// Open this other file, as if the user had: where it is opened, and never run. Say what came of it with `Embed::opened`.
    OpenOther {
        ask: u32,
        file: EmbedFile,
    },
    /// It is to be closed, and asks the user about that: bring the view to the front.
    Asking,
    /// It had no use for this key. **Never do something to a file for it:** the user was in the view.
    Unused(Key, Modifiers),
    /// It has not answered for five seconds, or does so again. Meanwhile all keys are this window's, Tab too.
    Hangs(bool),
    /// It is in another view now, of this program or another, as `Program::move_embed` or the ticket wanted, or in a window of its own, as `Program::send_home`
    /// did: take this one away.
    Moved,
    /// It does not become a window of its own, as `Program::send_home` wanted, and goes on here. **Don't open its file a second time.**
    Stays {
        /// It was built before that was possible, and has to be updated first. Otherwise it is busy: it reads its file, or asks the user whether it may be closed.
        is_too_old: bool,
    },
    /// It was started again, as the user wanted after `Ended`: what was known of it is known no longer.
    OpenedAgain,
    /// It is gone, for this reason. The view stays, and can show something anew. **Keys come to this window as its own now,** as nothing takes them: what
    /// Delete does to files must not happen here.
    Ended(String),
}

/// How far a view is with being closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Closing {
    #[default]
    No,
    /// It was asked under this number.
    Asked(u32),
    /// It may be closed. Nothing has been thrown away, and it gets no more input.
    Ready,
    Stays,
    /// It is being told that it is closed.
    Leaving,
}

/// What the application had no use for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Returned {
    Key(Key, Modifiers),
    Button(Button),
}

/// The view of another application. Made by `Ui::add_embed`.
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct Embed<M> {
    host: Option<Host>,
    tell: Box<dyn Fn(EmbedNews) -> M>,
    /// The name of the window that it is in, for dialogs to be above it.
    window: String,
    queue: Queue,
    /// Until the room is known, and it can be asked for.
    file: Option<EmbedFile>,
    has_greeted: bool,
    has_asked_who: bool,
    /// What the last question was about, if it may come back.
    asked: Option<Returned>,
    returned: Vec<Returned>,
    size: Size,
    is_seen: bool,
    has_knocked: bool,
    /// When it was last asked what it has to say.
    spoke: Option<Instant>,
    picture: Option<Canvas>,
    is_centred: bool,
    around: Option<Color>,
    shape: Pointer,
    least: Size,
    popups: Vec<Popup>,
    /// Where the user writes in it.
    writes: Option<Writes>,
    /// What an input method is making there.
    composed: Option<Composed>,
    /// What it was asked last may move the keyboard, and it has not answered.
    is_moving: bool,
    /// A press or a key that allows one menu.
    has_acted: bool,
    is_under_pointer: bool,
    is_focused: bool,
    /// When a button went down, by the display's clock.
    pub(crate) pressed_at: u32,
    last_ask: u32,
    /// How far it is with being closed.
    pub(crate) closing: Closing,
    /// The program that was started, until it says that it is there.
    started: Option<OwnedFd>,
    has_said_close: bool,
    hangs: bool,
    others: (u32, u32),
    over: Option<String>,
    /// What was opened last, to open it again: the file is the one that it showed in the end.
    last: Option<(Application, EmbedFile)>,
    /// The same of one that is to come from another view, until it is here.
    coming: Option<(Application, EmbedFile)>,
    /// It is, and has not said that it is here.
    is_coming: bool,
    /// The room is not known yet for one that comes from another view.
    is_expected: bool,
    /// It goes to another view, on this line, until it has been told.
    goes_to: Option<OwnedFd>,
    /// It has been sent to another view. What the user does here meanwhile waits, in case it stays.
    is_leaving: bool,
    /// Not to another view, but to a window of its own.
    goes_home: bool,
    /// The user has asked for the program to be ended, and not yet said so after hearing what goes with it.
    wants_end: bool,
}

impl<M> fmt::Debug for Embed<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Embed").field("host", &self.host).finish_non_exhaustive()
    }
}

/// Whether a key is never heard by what is embedded. The one list there is: tabs, windows and the address are the host's.
fn is_hosts(key: Key, held: Modifiers) -> bool {
    if held.logo {
        return true;
    }
    if !held.ctrl || held.alt {
        return false;
    }
    match key {
        Key::Char(letter) => match letter.to_ascii_lowercase() {
            't' | 'w' | 'n' => true,
            'q' | 'l' => !held.shift,
            _ => false,
        },
        Key::PageUp | Key::PageDown => true,
        Key::Tab
        | Key::Enter
        | Key::Escape
        | Key::Backspace
        | Key::Delete
        | Key::Left
        | Key::Right
        | Key::Up
        | Key::Down
        | Key::Home
        | Key::End
        | Key::Menu
        | Key::F(_) => false,
    }
}

/// For an application's own use.
impl<M: 'static> Embed<M> {
    /// Leaves the application, without asking and without a word: whatever is unsaved there gets a window of its own. For one that hangs, when the user does
    /// not want to wait. Otherwise use `Program::close_embeds`. `EmbedNews::Ended` comes of it, also while the view is being closed with others.
    pub fn abandon(&mut self) -> Response<M> {
        if self.host.is_none() {
            return Response::none();
        }
        self.end(String::from("You have left it."), Response::none())
    }

    /// What came of `EmbedNews::OpenOther`.
    pub fn opened(&mut self, ask: u32, is_open: bool) -> Response<M> {
        self.queue.push(Question::Opened { ask, is_open }, None);
        self.pump(Response::none())
    }

    /// Whether `end_program` can be offered.
    #[must_use]
    pub fn can_end_program(&self) -> bool {
        self.started.is_some() || self.host.as_ref().is_some_and(Host::knows_program)
    }

    /// How many other windows and views its program has, and how many of them have something unsaved, as it last said.
    #[must_use]
    pub const fn others(&self) -> (u32, u32) {
        self.others
    }

    /// Ends its program at once, with all that is unsaved in any of its windows. **Only when the user has said so,** and was told of `others`.
    #[must_use]
    pub fn end_program(&self) -> bool {
        // One that has never said that it is there is known as it was started here.
        let is_ended = |process| pidfd_send_signal(process, Signal::KILL).is_ok();
        self.started.as_ref().is_some_and(is_ended)
            || self.host.as_ref().is_some_and(Host::end_program)
    }

    /// Whether it is being closed, by `Program::close_embeds`.
    #[must_use]
    pub fn is_closing(&self) -> bool {
        self.closing != Closing::No
    }

    /// Whether an application is there, or starting.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.host.is_some()
    }
}

/// For `Program::close_embeds`.
impl<M: 'static> Embed<M> {
    /// The line ends, and nobody is told: who closes it knows.
    pub(crate) fn part(&mut self) -> Response<M> {
        self.leave();
        self.over = None;
        Response::none()
            .stop_timer(HANGS)
            .stop_timer(ASK_AGAIN)
            .stop_timer(LEAVES)
            .stop_timer(NEVER_CAME)
            .redraw()
    }

    /// Asks whether it may be closed.
    pub(crate) fn may_close(&mut self) -> Response<M> {
        self.last_ask = self.last_ask.saturating_add(1);
        self.closing = Closing::Asked(self.last_ask);
        self.queue.push(Question::MayClose { ask: self.last_ask }, None);
        self.pump(Response::none())
    }

    /// Whether its program has said that it is there.
    pub(crate) fn has_come(&self) -> bool {
        self.host.as_ref().is_some_and(Host::is_there)
    }

    /// It is not closed after all.
    pub(crate) fn go_on(&mut self) -> Response<M> {
        if self.closing != Closing::No {
            self.closing = Closing::No;
            self.queue.push_first(Question::GoOn {});
        }
        self.pump(Response::none())
    }

    fn said_of_closing(&mut self, ask: u32, is_ready: bool) {
        if self.closing != Closing::Asked(ask) {
            return;
        }
        if is_ready {
            self.closing = Closing::Ready;
            self.dismiss();
        } else {
            self.closing = Closing::Stays;
        }
    }

    /// Tells it that it is closed. Only if it is ready: another one would lose what is unsaved, and is only left.
    pub(crate) fn say_close(&mut self) -> Response<M> {
        if self.closing != Closing::Ready {
            return self.part();
        }
        self.closing = Closing::Leaving;
        self.queue = Queue::default();
        self.queue.push(Question::Close {}, None);
        self.pump(Response::none().timer(LEAVES, LEAVING))
    }
}

impl<M: 'static> Embed<M> {
    fn new(tell: impl Fn(EmbedNews) -> M + 'static) -> Self {
        Self {
            host: None,
            tell: Box::new(tell),
            window: String::new(),
            queue: Queue::default(),
            file: None,
            has_greeted: false,
            has_asked_who: false,
            asked: None,
            returned: Vec::new(),
            size: Size::default(),
            is_seen: true,
            has_knocked: false,
            spoke: None,
            picture: None,
            is_centred: false,
            around: None,
            shape: Pointer::Arrow,
            least: Size::default(),
            popups: Vec::new(),
            writes: None,
            composed: None,
            is_moving: false,
            has_acted: false,
            is_under_pointer: false,
            is_focused: false,
            pressed_at: 0,
            last_ask: 0,
            closing: Closing::No,
            started: None,
            has_said_close: false,
            hangs: false,
            others: (0, 0),
            over: None,
            last: None,
            coming: None,
            is_coming: false,
            is_expected: false,
            goes_to: None,
            is_leaving: false,
            goes_home: false,
            wants_end: false,
        }
    }

    /// Everything that belonged to the last application but its picture.
    fn leave(&mut self) {
        self.host = None;
        self.queue = Queue::default();
        (self.file, self.asked, self.spoke, self.started) = (None, None, None, None);
        self.closing = Closing::No;
        (self.coming, self.is_coming, self.is_expected) = (None, false, false);
        (self.goes_to, self.is_leaving, self.goes_home) = (None, false, false);
        (self.has_greeted, self.has_asked_who, self.has_knocked) = (false, false, false);
        (self.hangs, self.has_acted, self.has_said_close) = (false, false, false);
        self.wants_end = false;
        (self.shape, self.least, self.others) = (Pointer::Arrow, Size::default(), (0, 0));
        (self.writes, self.composed, self.is_moving) = (None, None, false);
        self.popups.clear();
        self.returned.clear();
    }

    /// Starts an application and has it show a file. What was here before is left.
    fn open(&mut self, application: &Application, file: EmbedFile) -> Response<M> {
        self.open_with(application, file, Response::none())
    }

    fn open_with(
        &mut self,
        application: &Application,
        file: EmbedFile,
        response: Response<M>,
    ) -> Response<M> {
        self.leave();
        (self.over, self.picture) = (None, None);
        // The token was for that one click.
        self.last = Some((application.clone(), file.clone().token("")));
        match application.start(limits::PICTURES) {
            Ok((host, started)) => {
                (self.host, self.started) = (Some(host), started);
                self.file = Some(file);
                self.ask_for_file();
                response.redraw().timer(HANGS, PATIENCE).timer(NEVER_CAME, COMING)
            }
            Err(why) => self.end(format!("It could not be started: {why}."), response),
        }
    }

    /// Asks for the file as soon as the room is known.
    fn ask_for_file(&mut self) {
        if let Some((width, height)) = side(self.size.w()).zip(side(self.size.h()))
            && self.is_waiting()
        {
            self.is_expected = false;
            // One from another view has its file.
            let question = self.file.take().map(|file| file.question(width, height));
            self.queue.push(question.unwrap_or(Question::Room { width, height }), None);
            self.push_focus();
            if !self.is_seen {
                self.queue.push(Question::Seen { is_seen: false }, None);
            }
        }
    }

    /// It was told of no room yet.
    const fn is_waiting(&self) -> bool {
        self.file.is_some() || self.is_expected
    }

    fn push_focus(&mut self) {
        let has = self.is_focused;
        self.queue.push(Question::Focus { has_keyboard: has, is_window_active: has }, None);
    }

    fn end(&mut self, why: String, response: Response<M>) -> Response<M> {
        self.leave();
        self.over = Some(why.clone());
        let response = response.stop_timer(HANGS).stop_timer(ASK_AGAIN);
        let response = response.stop_timer(LEAVES).stop_timer(NEVER_CAME);
        response.message((self.tell)(EmbedNews::Ended(why))).redraw()
    }

    /// Asks the next question, if it may be asked.
    fn pump(&mut self, response: Response<M>) -> Response<M> {
        let Some(host) = self.host.as_mut().filter(|host| host.can_ask()) else {
            return response;
        };
        if !self.has_greeted {
            self.has_greeted = true;
            let (host_name, above) = (Text::cut("paranoid-ui"), Text::cut(&self.window));
            let most = side(i32::MAX).unwrap_or(paranoid_ui_guest::Side::ONE);
            let hello = Question::Hello { host: host_name, above, most };
            return if host.ask(&hello).is_ok() {
                response.timer(HANGS, PATIENCE)
            } else {
                response
            };
        }
        if !self.has_asked_who {
            self.has_asked_who = true;
            if host.ask_who() == Ok(true) {
                return response.timer(HANGS, PATIENCE);
            }
        }
        // What the user did before it said that it may be closed waits: for going on, or for nothing.
        let is_shut = matches!(self.closing, Closing::Ready | Closing::Leaving);
        let (question, returned) = match self.queue.pop(is_shut) {
            Some(next) => next,
            None if self.has_knocked => {
                let between = if self.is_seen { BETWEEN } else { BETWEEN_HIDDEN };
                let since = self.spoke.map_or(between, |spoke| spoke.elapsed());
                if let Some(left) = between.checked_sub(since).filter(|left| !left.is_zero()) {
                    return response.timer(ASK_AGAIN, left);
                }
                self.spoke = Some(Instant::now());
                (Question::Speak {}, None)
            }
            None => return response,
        };
        let asked = match self.goes_to.take_if(|_| question == Question::MoveTo {}) {
            Some(line) => host.move_to(line),
            None => host.ask(&question),
        };
        if asked.is_err() {
            return response;
        }
        // Whatever it is asked, it may say all that it has to say.
        self.has_knocked = false;
        self.has_said_close = question == Question::Close {};
        self.asked = returned;
        self.note_asked(&question);
        response.timer(HANGS, PATIENCE)
    }

    /// Looks what has come, and answers it. `window` is the name of the window that this is in.
    fn hear(&mut self, cx: &Context<'_>, window: &str) -> Response<M> {
        /// So many answers between two pictures of ours.
        const AT_ONCE: usize = 16;
        if self.window != window {
            self.window = String::from(window);
        }
        let mut response = Response::none();
        for _ in 0..AT_ONCE {
            let Some(host) = &mut self.host else { break };
            if host.has_unsent() {
                host.flush();
            }
            match host.hear() {
                Heard::Nothing => break,
                Heard::There => {
                    (self.started, self.is_coming) = (None, false);
                    if let Some(coming) = self.coming.take() {
                        self.last = Some(coming);
                    }
                    response = self.goes_on(response.stop_timer(NEVER_CAME));
                }
                Heard::Knock => self.has_knocked = true,
                Heard::Answer(answer) => {
                    let has_picture = |said: &Said| matches!(said, Said::Picture { .. });
                    let is_enough = answer.said.iter().any(has_picture);
                    response = self.answer(cx, answer, response);
                    if is_enough {
                        // To copy a large one takes its time, and there is more in this window.
                        break;
                    }
                }
                Heard::End(_) if self.closing == Closing::Leaving => {
                    self.leave();
                    return response.stop_timer(HANGS).stop_timer(ASK_AGAIN).stop_timer(LEAVES);
                }
                Heard::End(_) if self.is_coming => {
                    return self.end(String::from("It could not be moved here now."), response);
                }
                Heard::End(why) => return self.end(sentence(why), response),
            }
            response = self.pump(response);
        }
        self.pump(response)
    }

    /// Something has come from it.
    fn goes_on(&mut self, response: Response<M>) -> Response<M> {
        let response = response.stop_timer(HANGS);
        if std::mem::replace(&mut self.hangs, false) {
            return response.message((self.tell)(EmbedNews::Hangs(false)));
        }
        response
    }

    fn answer(
        &mut self,
        cx: &Context<'_>,
        answer: Answer,
        mut response: Response<M>,
    ) -> Response<M> {
        response = self.goes_on(response);
        self.is_moving = false;
        if self.closing == Closing::Leaving && std::mem::replace(&mut self.has_said_close, false) {
            // It knows, and the line can go.
            self.leave();
            return response.stop_timer(ASK_AGAIN).stop_timer(LEAVES);
        }
        if let Some(returned) = self.asked.take().filter(|_| !answer.used) {
            self.returned.push(returned);
        }
        for said in answer.said {
            response = self.said(cx, said, response);
            if self.host.is_none() {
                break;
            }
        }
        response
    }

    fn said(&mut self, cx: &Context<'_>, said: Said, response: Response<M>) -> Response<M> {
        let path = |bytes: &[u8]| {
            use std::os::unix::ffi::OsStrExt as _;
            PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
        };
        let news = match said {
            // The host's end of the line keeps the last two to itself.
            Said::Here {} | Said::Memory { .. } | Said::Forget { .. } | Said::Me { .. } => {
                return response;
            }
            Said::Elsewhere {} => EmbedNews::Elsewhere,
            // With a sign for what nobody would see: a stranger's text may say one thing and look like another.
            Said::Refused { why } => EmbedNews::Refused(in_sight(why.as_str())),
            Said::Title { title } => EmbedNews::Title(in_sight(title.as_str())),
            Said::Status { status } => EmbedNews::Status(in_sight(status.as_str())),
            Said::Progress { done, of } => EmbedNews::Progress { done, of },
            Said::Unsaved { is_unsaved } => EmbedNews::Unsaved(is_unsaved),
            Said::File { path: bytes } => {
                if let Some((_, file)) = &mut self.last {
                    file.change_path(bytes.clone());
                }
                EmbedNews::File(path(bytes.as_slice()))
            }
            Said::Pointer { shape } => {
                self.shape = pointer_of(shape);
                return response;
            }
            Said::Least { width, height } => {
                self.least = size_of(width, height);
                return response.layout();
            }
            Said::Around { is_centred, color } => {
                self.is_centred = is_centred;
                self.around = Some(Color::rgb(color.red, color.green, color.blue));
                return response.redraw();
            }
            Said::Writes { on, field, caret } => {
                self.set_writes(on, field, caret);
                return response;
            }
            Said::WritesNot {} => {
                self.set_writes_not();
                return response;
            }
            Said::Picture { on, memory, width, height, changed } => {
                let changed = Rect::new(changed.x, changed.y, changed.width, changed.height);
                return self.draw(cx, on, memory, size_of(width, height), changed, response);
            }
            Said::Popup { number, on, at, is_beside, is_tip, width, height } => {
                let at = Rect::new(at.x, at.y, at.width, at.height);
                let popup = Popup::new(number, on, at, is_beside, is_tip, size_of(width, height));
                self.open_popup(cx, popup);
                return response;
            }
            Said::ClosePopup { number } => {
                self.close_popup(number);
                return response;
            }
            Said::CloseMe {} => EmbedNews::CloseMe,
            Said::BringForward { .. } => EmbedNews::BringForward,
            Said::OpenOther { ask, path, spot } => {
                // One for each press or key.
                if !std::mem::replace(&mut self.has_acted, false) {
                    self.queue.push(Question::Opened { ask, is_open: false }, None);
                    return response;
                }
                let Some(file) = EmbedFile::from_guest(path, spot) else {
                    self.queue.push(Question::Opened { ask, is_open: false }, None);
                    return response;
                };
                EmbedNews::OpenOther { ask, file }
            }
            Said::WantToken { ask } => {
                // Later: the desktop gives them to a program and not to a view.
                self.queue.push(Question::Token { ask, token: Text::default() }, None);
                return response;
            }
            Said::Ready { ask } | Said::Stays { ask } => {
                self.said_of_closing(ask, matches!(said, Said::Ready { .. }));
                return response;
            }
            Said::Asking { ask } if self.closing != Closing::Asked(ask) => return response,
            Said::Asking { .. } => EmbedNews::Asking,
            Said::Moved {} => return self.has_moved(true, response),
            Said::NotMoved {} => return self.has_moved(false, response),
            Said::Others { all, unsaved } => {
                self.others = (all, unsaved);
                return response;
            }
        };
        let ends = matches!(news, EmbedNews::Elsewhere | EmbedNews::Refused(_));
        let response = response.message((self.tell)(news));
        if ends {
            self.leave();
            return response.stop_timer(HANGS).stop_timer(ASK_AGAIN);
        }
        response
    }

    /// Takes a picture out of a memory of the application's, into one of ours.
    fn draw(
        &mut self,
        cx: &Context<'_>,
        on: u32,
        memory: u32,
        size: Size,
        changed: Rect,
        response: Response<M>,
    ) -> Response<M> {
        let Some(host) = &self.host else { return response };
        let picture = if on == 0 {
            &mut self.picture
        } else if let Some(popup) = self.popups.iter_mut().find(|popup| popup.number == on) {
            &mut popup.picture
        } else {
            return response;
        };
        let old = picture.as_ref().map(Canvas::size);
        let Some(part) = copy(host, memory, size, changed, picture) else { return response };
        if on != 0 {
            if let Some(popup) = self.popups.iter_mut().find(|popup| popup.number == on) {
                popup.damage = popup.damage.union(part);
            }
            return response;
        }
        if old != Some(size) {
            return response.redraw();
        }
        let origin = self.origin(cx.size, size);
        response.redraw_only(part.moved(origin.x, origin.y))
    }

    /// Where a picture of this size lies in the room.
    fn origin(&self, room: Size, picture: Size) -> Point {
        if !self.is_centred {
            return Point::default();
        }
        let middle = |room: i32, picture: i32| room.saturating_sub(picture) / 2;
        Point::new(middle(room.w(), picture.w()), middle(room.h(), picture.h()))
    }

    fn wheel(
        &mut self,
        at: Point,
        (across, down): (i32, i32),
        held: Modifiers,
        fingers: bool,
    ) -> Response<M> {
        let (place, held) = (words::place_of(at), held_of(held));
        self.input(Question::Wheel { on: 0, place, across, down, held, fingers }, None);
        self.pump(Response::none())
    }

    /// The one way for what the user does. Once the view may be closed there is none: it might be lost.
    fn input(&mut self, question: Question, returned: Option<Returned>) {
        if !self.is_shut() {
            self.queue.push(question, returned);
        }
    }

    /// It has said that it may be closed, or is being told that it is.
    const fn is_shut(&self) -> bool {
        matches!(self.closing, Closing::Ready | Closing::Leaving)
    }

    fn press(&mut self, on: u32, at: Point, button: Button, held: Modifiers) {
        self.has_acted = true;
        let question = Question::Press {
            on,
            place: words::place_of(at),
            button: button_of(button),
            held: held_of(held),
            time: self.pressed_at,
        };
        let is_at_side = matches!(button, Button::Back | Button::Forward);
        self.input(question, is_at_side.then_some(Returned::Button(button)));
    }

    fn press_key(&mut self, key: Key, held: Modifiers, repeats: bool) {
        self.has_acted = true;
        let Some(name) = key_of(key) else { return };
        let question = Question::Key { key: name, held: held_of(held), repeats };
        self.input(question, Some(Returned::Key(key, held)));
    }

    fn set_seen(&mut self, is_seen: bool) {
        if self.is_seen != is_seen {
            self.is_seen = is_seen;
            if !is_seen {
                self.dismiss();
            }
            // While the file waits to be asked for, `ask_for_file` says it.
            if self.host.is_some() && !self.is_waiting() {
                self.queue.push(Question::Seen { is_seen }, None);
            }
        }
    }

    /// The line to wait for, and whether something waits for room in it.
    fn line(&self) -> Option<(BorrowedFd<'_>, bool)> {
        let host = self.host.as_ref()?;
        Some((host.socket().ok()?, host.has_unsent()))
    }
}

/// Copies what changed of a picture, or all of it if it has another size than the last. `None` if it cannot be.
fn copy(
    host: &Host,
    memory: u32,
    size: Size,
    changed: Rect,
    into: &mut Option<Canvas>,
) -> Option<Rect> {
    let all = Rect::of(size);
    let part = if into.as_ref().is_some_and(|old| old.size() == size) {
        changed.intersect(all)
    } else {
        *into = Some(Canvas::new(size).ok()?);
        all
    };
    let (top, rows) = (u32::try_from(part.y()).ok()?, usize::try_from(part.h()).ok()?);
    let row = usize::try_from(size.w()).ok()?.checked_mul(4)?;
    let mut bytes = vec![0; row.checked_mul(rows)?];
    let at = u64::from(top).checked_mul(u64::try_from(row).ok()?)?;
    host.read(memory, at, &mut bytes).ok()?;
    into.as_mut()?.set_rows(top, &bytes);
    Some(part)
}

fn sentence(why: Why) -> String {
    match why {
        Why::Closed => String::from("The program has ended."),
        Why::Nonsense => {
            String::from("The program said something that this one does not understand.")
        }
        Why::OtherVersion(_) => {
            String::from("The program and this one were built for different versions of embedding.")
        }
        Why::Failed(why) => format!("The connection to the program failed: {why}"),
    }
}

impl<M: 'static> View<M> for Embed<M> {
    fn layout(&mut self, cx: &Context<'_>, _text: &mut Measure<'_>) -> Response<M> {
        if self.size != cx.size {
            self.size = cx.size;
            if self.is_waiting() {
                self.ask_for_file();
            } else if let Some((width, height)) = side(cx.size.w()).zip(side(cx.size.h())) {
                self.queue.push(Question::Room { width, height }, None);
            }
        }
        self.pump(Response::none())
    }

    fn width(&mut self, _theme: &Theme, _text: &mut Measure<'_>) -> i32 {
        self.least.w()
    }

    fn height(&self, _theme: &Theme, _text: &mut Measure<'_>) -> i32 {
        self.least.h()
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        if let ViewEvent::Focus(has) = event {
            // Also before anything is shown.
            self.is_focused = has;
        }
        if self.host.is_none() {
            return Response::unused();
        }
        if self.hangs && matches!(event, ViewEvent::Key(..)) {
            // Otherwise nobody could get at the buttons that help, without a mouse (Quoin).
            return Response::unused();
        }
        match event {
            ViewEvent::Key(key, held) if is_hosts(key, held) => return Response::unused(),
            ViewEvent::Key(key, held) => self.press_key(key, held, cx.is_repeat),
            ViewEvent::Pressed { at, button, held, .. } => self.press(0, at, button, held),
            ViewEvent::Released { at, button } => {
                let (place, button) = (words::place_of(at), button_of(button));
                self.input(Question::Release { on: 0, place, button }, None);
            }
            ViewEvent::Moved { at, .. } | ViewEvent::Hover(Some(at)) => {
                self.is_under_pointer = true;
                self.input(Question::Move { on: 0, place: words::place_of(at) }, None);
            }
            ViewEvent::Hover(None) => {
                self.is_under_pointer = false;
                self.input(Question::Leave { on: 0 }, None);
            }
            ViewEvent::Cancelled => self.input(Question::Cancel {}, None),
            ViewEvent::Focus(_) => {
                if !self.is_waiting() {
                    self.push_focus();
                }
            }
            ViewEvent::Timer(HANGS) => {
                self.hangs = true;
                return Response::none().message((self.tell)(EmbedNews::Hangs(true)));
            }
            ViewEvent::Timer(LEAVES) => return self.part(),
            ViewEvent::Timer(NEVER_CAME) => {
                // It may be one that ignores the line and has opened a window of its own: whoever has typed there can say whether it is to end.
                let started = self.started.take();
                let why = String::from("It does not say that it can be shown here.");
                let response = self.end(why, Response::none());
                self.started = started;
                return response;
            }
            // The wheel comes by `wheel`, unrounded and both ways.
            ViewEvent::Timer(_)
            | ViewEvent::Wheel { .. }
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::ScrollAsideTo(_) => {}
        }
        self.pump(Response::none())
    }

    fn pointer(&self, _at: Point) -> Pointer {
        self.shape
    }

    fn write(&mut self, _cx: &Context<'_>, what: Written, _text: &mut Measure<'_>) -> Response<M> {
        self.written(what)
    }

    fn composed(&self) -> Option<Composed> {
        self.composed_here()
    }

    fn hovers(&self) -> bool {
        true
    }

    fn takes_tab(&self) -> bool {
        self.host.is_some() && !self.hangs
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let all = Rect::of(cx.size);
        if let Some(color) = self.around {
            painter.fill(all, color);
        }
        // Of another size while a new one is drawn: never stretched.
        if let Some(picture) = &self.picture {
            let origin = self.origin(cx.size, picture.size());
            painter.clipped(all, |painter| painter.canvas(origin, picture));
        }
    }
}

/// Other applications in this window.
impl<M: Clone + 'static> Ui<M> {
    /// Adds a view that shows another application, once `show_in` has started one. When that hangs or ends, a row above it says so, with what can be done. `tell` makes a message of what that says.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add_embed(
        &mut self,
        parent: Id<impl Container>,
        min: Size,
        tell: impl Fn(EmbedNews) -> M + 'static,
    ) -> Result<Id<Embed<M>>, UiError> {
        let column = self.add_expanding(parent, Column::new())?;
        let help = self.add_help(column)?;
        let id = self.add_view(column, Embed::new(tell), min)?;
        self.help_for(help, id.raw);
        if let Some(Node { kind: Kind::View(host), .. }) = self.tree.get_mut(id.raw) {
            host.has_no_edge = true;
        }
        self.embeds.push(id.raw);
        Ok(id)
    }

    /// Starts an application in a view, and has it show this file. **Only when the user opens the file,** and never for passing over one. What the view
    /// showed before is left: whatever is unsaved there gets a window of its own application's.
    ///
    /// # Errors
    /// When the view was removed. If the application cannot be started, `EmbedNews::Ended` says so.
    pub fn show_in(
        &mut self,
        id: Id<Embed<M>>,
        application: &Application,
        file: EmbedFile,
    ) -> Result<(), UiError> {
        self.update_view(id, |embed| embed.open(application, file))
    }

    pub(crate) fn embed_mut(&mut self, raw: Raw) -> Option<&mut Embed<M>> {
        let Kind::View(host) = &mut self.tree.get_mut(raw)?.kind else { return None };
        let view: &mut dyn std::any::Any = host.view_mut();
        view.downcast_mut()
    }

    pub(crate) fn embed(&self, raw: Raw) -> Option<&Embed<M>> {
        self.view(Id::<Embed<M>>::new(raw)).ok()
    }

    pub(crate) fn with_embed(
        &mut self,
        raw: Raw,
        call: impl FnOnce(&mut Embed<M>, &Context<'_>) -> Response<M>,
    ) {
        self.with_view(raw, |view, cx, _| {
            let view: &mut dyn std::any::Any = view;
            view.downcast_mut().map_or_else(Response::none, |embed| call(embed, cx))
        });
    }

    /// The lines to wait for, and which of them have something that waits for room.
    pub(crate) fn lines(&self) -> Vec<(BorrowedFd<'_>, bool)> {
        self.embeds.iter().filter_map(|&raw| self.embed(raw)?.line()).collect()
    }

    /// Hears what the applications in this window say. Call it before each frame.
    pub(crate) fn hear_embeds(&mut self) {
        if self.embeds.is_empty() {
            return;
        }
        let mut all = std::mem::take(&mut self.embeds);
        all.retain(|&raw| self.tree.get(raw).is_some());
        let seen = self.tree.walk(self.root);
        let name = self.window_name.clone();
        for &raw in &all {
            let is_seen = seen.contains(&raw);
            self.with_embed(raw, |embed, cx| {
                embed.set_seen(is_seen);
                embed.hear(cx, &name)
            });
            self.take_returned(raw);
        }
        self.embeds = all;
        self.show_troubles();
    }

    /// What comes back unused is ours, if the keyboard is still there: it may be five seconds later, and the user elsewhere.
    fn take_returned(&mut self, raw: Raw) {
        let Some(embed) = self.embed_mut(raw) else { return };
        for returned in std::mem::take(&mut embed.returned) {
            match returned {
                Returned::Key(..) if self.focus != Some(raw) => {}
                Returned::Key(Key::Tab, held) => self.step_focus(held.shift),
                Returned::Key(key, held) => {
                    self.with_embed(raw, |embed, _| {
                        Response::none().message((embed.tell)(EmbedNews::Unused(key, held)))
                    });
                }
                Returned::Button(button) => self.tell_button(button),
            }
        }
    }

    /// The embedded application under this point, which takes the buttons at the side of the mouse and the wheel in full.
    pub(crate) fn embed_under(&self, at: Point) -> Option<(Raw, Point)> {
        if self.embeds.is_empty() {
            return None;
        }
        let raw = self.under(at).filter(|raw| self.embeds.contains(raw))?;
        let inside = self.view_room(raw)?;
        let at = Point::new(at.x.saturating_sub(inside.x()), at.y.saturating_sub(inside.y()));
        self.embed(raw)?.is_open().then_some((raw, at))
    }

    pub(crate) fn press_side(&mut self, raw: Raw, at: Point, button: Button, held: Modifiers) {
        self.with_embed(raw, |embed, _| {
            embed.press(0, at, button, held);
            embed.pump(Response::none())
        });
    }

    pub(crate) fn turn_embed(&mut self, raw: Raw, at: Point, turn: (i32, i32), held: Modifiers) {
        let fingers = self.by_fingers;
        self.with_embed(raw, |embed, _| embed.wheel(at, turn, held, fingers));
    }
}

#[cfg(test)]
mod tests;
