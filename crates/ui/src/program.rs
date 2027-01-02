//! A program and its windows: which there are, what belongs to what, who hears of what, and when it
//! all ends. `docs/windows.md` says why it is as it is. It knows no window system: it gives orders,
//! and is told what happened, so a test needs no display.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use paranoid_ui_base::{Action, Desktop, DragEnd, DragOver, Event, Got, Size, Want};

use crate::clipboard::ClipboardAsk;
use paranoid_ui_guest::{Guest, limits};

use crate::drag::{Drag, DragPlan, Source, Wanted};
use crate::embed::moving::ViewDoor;
use crate::embed::{Embed, EmbedFile};
use crate::embeds::{Closings, EmbedsClosed};
use crate::fonts::{Fonts, SharedFonts, Typefaces};
use crate::launch::{Launch, LaunchToken};
use crate::menu::PopupId;
use crate::served::{HostNews, ViewAsked};
use crate::theme::Theme;
use crate::tray::{Hung, Tray, TrayPlan};
use crate::tree::{Id, Raw, UiError};
use crate::ui::{Habits, Ui};
use crate::writing::{WriteSpot, Written};
use paranoid_ui_x11::FilmNews;

/// Messages of other threads handled between two frames, so that a flood of them cannot keep the
/// windows from drawing.
const MESSAGES_PER_FRAME: usize = 256;

/// An application: its state, and what each message does to it.
pub trait App {
    /// What a click or another thread can ask for. Usually an enum.
    type Message: Clone + 'static;

    /// Handles one message. `from` is the window whose widget sent it, or that has closed when it is
    /// the message of `Window::on_closed`. For what another thread sent it is `None`.
    ///
    /// # Errors
    /// An error ends the program: `run` returns it.
    fn update(
        &mut self,
        program: &mut Program<Self::Message>,
        from: Option<WindowId>,
        message: Self::Message,
    ) -> Result<(), UiError>;
}

/// Names a window. No two windows of a program ever have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowId(u64);

#[cfg(test)]
impl WindowId {
    pub(crate) const fn for_tests(number: u64) -> Self {
        Self(number)
    }
}

/// Something the user did, for the window system to tell a window they are waiting for from one that
/// pushes itself forward.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Moment {
    /// By the display's clock. `None` is just now.
    time: Option<u32>,
}

impl Moment {
    /// Whenever the display is told of it.
    pub(crate) const JUST_NOW: Self = Self { time: None };

    pub(crate) const fn new(time: u32) -> Self {
        Self { time: Some(time) }
    }

    /// One for a test, which has no window system to get it from. In a program it means nothing.
    #[must_use]
    pub const fn for_tests(time: u32) -> Self {
        Self::new(time)
    }

    pub(crate) const fn time(self) -> Option<u32> {
        self.time
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bond {
    Follows,
    Belongs,
}

/// A window to open.
#[derive(Clone, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each is a wish of its own")]
pub struct Window<M> {
    title: String,
    size: Size,
    resizable: bool,
    bond: Option<(WindowId, Bond)>,
    modal: bool,
    popup: bool,
    fits: bool,
    on_close: Option<M>,
    on_closed: Option<M>,
    on_focused: Option<M>,
    on_moved: Option<M>,
    on_no_hold: Option<M>,
    moment: Option<Moment>,
    host: Option<u64>,
}

impl<M> Window<M> {
    #[must_use]
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            size: Size::default(),
            resizable: true,
            bond: None,
            modal: false,
            popup: false,
            fits: false,
            on_close: None,
            on_closed: None,
            on_focused: None,
            on_moved: None,
            on_no_hold: None,
            moment: None,
            host: None,
        }
    }

    /// The first size. Each side is at least what the widgets need, which is also the smallest the
    /// window may become.
    #[must_use]
    pub const fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    /// Opens smaller than the first size, in the same shape, if that has no room on the monitor where the pointer is:
    /// for a film larger than the screen. What panels take is left free, and something for the window's frame,
    /// whose size nobody knows before.
    #[must_use]
    pub const fn fitting(mut self) -> Self {
        self.fits = true;
        self
    }

    /// The user cannot change the size. It still grows and shrinks with what the widgets need.
    #[must_use]
    pub const fn fixed(mut self) -> Self {
        self.resizable = false;
        self
    }

    /// Stays above another window, and closes with it. If that one is closed already, this one does
    /// not open.
    #[must_use]
    pub const fn follows(mut self, window: WindowId) -> Self {
        self.bond = Some((window, Bond::Follows));
        self
    }

    /// Stays above another window, but stays open without it.
    #[must_use]
    pub const fn belongs_to(mut self, window: WindowId) -> Self {
        self.bond = Some((window, Bond::Belongs));
        self
    }

    /// The window that this one follows takes no input meanwhile. Without `follows` it does nothing.
    #[must_use]
    pub const fn modal(mut self) -> Self {
        self.modal = true;
        self
    }

    /// Opens at the pointer without a frame, and has the mouse and keyboard until it closes: what a
    /// key shows from anywhere, to choose from and be gone. A press outside it closes it, and so do
    /// Escape, another window that this program opens, and another program that will not give up the
    /// keyboard. It is as large as `size` and its widgets say, and follows nobody.
    #[must_use]
    pub const fn popup(mut self) -> Self {
        self.popup = true;
        self.resizable = false;
        self
    }

    /// The message each time that the window has become one of the program's own, as the host that showed it is gone, or the user has taken it out of there. Give it then what only such a window has: a
    /// bar of tabs, say. `Program::is_in_host` says how it is now.
    #[must_use]
    pub fn on_moved(mut self, message: M) -> Self {
        self.on_moved = Some(message);
        self
    }

    /// Shows it in the window of the program that asked, and not as one of its own. It has no frame, and no size that it could choose. What only a window
    /// of its own can do, such as having all of the monitor, does nothing there. If that program is gone, `open` returns `None`.
    #[must_use]
    pub const fn in_host(mut self, asked: &ViewAsked) -> Self {
        self.host = Some(asked.number);
        self
    }

    /// The message when the user asks to close it. Without one, it closes.
    #[must_use]
    pub fn on_close(mut self, message: M) -> Self {
        self.on_close = Some(message);
        self
    }

    /// The message each time the window gets the keyboard, the first time included: to look again at what may have changed meanwhile, such as a file on a
    /// network drive, of which no watch hears. A menu or popup that closes is no such time, and a dialog is.
    #[must_use]
    pub fn on_focused(mut self, message: M) -> Self {
        self.on_focused = Some(message);
        self
    }

    /// The message once it is gone, whoever closed it. It comes exactly once, unless the program
    /// quits first.
    #[must_use]
    pub fn on_closed(mut self, message: M) -> Self {
        self.on_closed = Some(message);
        self
    }

    /// The message when a popup window did not get the mouse and keyboard, as another program would not let go
    /// of them for a second. It then stays open, and hears only of the mouse over it: closing it is up to
    /// the application. Without a message it closes.
    #[must_use]
    pub fn on_no_hold(mut self, message: M) -> Self {
        self.on_no_hold = Some(message);
        self
    }

    /// Says what the user did that this window is the answer to, so that it gets the keyboard. Only
    /// needed when the answer took another thread: see `Program::moment`.
    #[must_use]
    pub const fn answers(mut self, moment: Option<Moment>) -> Self {
        self.moment = moment;
        self
    }
}

/// Something for the window system to do.
#[derive(Debug)]
pub enum Order {
    Open(WindowId, Opening),
    Close(WindowId),
    /// Its parent is gone.
    Orphan(WindowId),
    /// Bring it to the front, with the keyboard.
    Raise(WindowId, Option<Moment>),
    /// Tell the user that something waits there.
    Attention(WindowId),
    Clipboard(WindowId, ClipboardAsk),
    /// Drag something out of a window, under this number.
    Drag(WindowId, u64, DragPlan),
    /// Listen to a host on this line, under this number.
    Serve(u64, Guest),
    /// The file that was asked for there is shown elsewhere, or for this reason not at all.
    Refuse(u64, Option<String>),
    /// Tell this to the program that the window is shown in, if it is in one.
    Tell(WindowId, HostNews),
    /// Ask the same program, under this number, to open another file.
    OpenOther(WindowId, u32, EmbedFile),
    /// Answer a request for data of a drag.
    Give(u64, Option<Vec<u8>>),
    /// Show an icon in the panel's tray in place of any before, or take it away.
    Tray(Option<TrayPlan>),
    /// Make a token for a program to be started, under this number.
    Launch(u64, Launch),
    /// What was to start with this token does not.
    NotLaunched(String),
    /// What another process was started for with this token is done here: the desktop is not to wait for that any more.
    Appeared(String),
}

/// How a window opens.
#[derive(Clone, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct Opening {
    pub title: String,
    /// The least size to open with: it is never smaller than `min_size`.
    pub size: Size,
    pub min_size: Size,
    pub resizable: bool,
    pub parent: Option<WindowId>,
    pub modal: bool,
    /// It has no frame, and opens at the pointer with the mouse and keyboard.
    pub popup: bool,
    /// It is to be made smaller, in its shape, if there is no room for it.
    pub fits: bool,
    /// It is shown in the window of the host with this number, and is none of the window system's.
    pub host: Option<u64>,
    /// What the user did that it answers.
    pub moment: Option<Moment>,
    /// It is one of the first windows of a program just started: those that it opens at once, or else the first, within a
    /// minute. Unless it is, or answers something,
    /// it is not to take the keyboard.
    pub at_start: bool,
    /// The user has put it where the pointer is, with its title bar there.
    pub at_pointer: bool,
}

/// Whether a program that runs for so long was started just now, as its user sees it: they still wait for its first window.
/// After that they are at something else, and a window that takes the keyboard would be in their way.
const fn is_new(age: Duration) -> bool {
    age.as_secs() < 60
}

struct Held {
    count: AtomicUsize,
    wake: UnixStream,
}

impl Held {
    /// A full pipe means that the program has not woken since the last byte: it will. A closed one
    /// means that it is ending.
    fn wake(&self) {
        match (&self.wake).write(&[0]) {
            Ok(_) | Err(_) => {}
        }
    }
}

/// Keeps the program running without a window for as long as it exists. A thread that panics drops
/// its own too.
pub struct KeepAlive(Arc<Held>);

impl fmt::Debug for KeepAlive {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("KeepAlive")
    }
}

impl KeepAlive {
    fn new(held: &Arc<Held>) -> Self {
        held.count.fetch_add(1, Ordering::Relaxed);
        Self(Arc::clone(held))
    }
}

impl Clone for KeepAlive {
    fn clone(&self) -> Self {
        Self::new(&self.0)
    }
}

impl Drop for KeepAlive {
    fn drop(&mut self) {
        // Release, for `finished` to see every message sent before this.
        self.0.count.fetch_sub(1, Ordering::Release);
        self.0.wake();
    }
}

/// What other threads have for the window system.
#[derive(Debug)]
pub(crate) enum Answer {
    /// To a request for data of a drag.
    Give(u64, Option<Vec<u8>>),
    /// What was to start with this token does not.
    NotLaunched(String),
}

/// Where they go.
#[derive(Clone)]
pub(crate) struct Answers {
    answers: Sender<Answer>,
    held: Arc<Held>,
}

impl Answers {
    pub(crate) fn send(&self, answer: Answer) {
        // Once the program has ended, nobody waits.
        if self.answers.send(answer).is_ok() {
            self.held.wake();
        }
    }
}

/// What an input method has to know.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Writing {
    pub(crate) spot: Option<(WindowId, WriteSpot)>,
    /// The user has put an end to a text that was being made.
    pub(crate) is_ended: bool,
    /// Where the next key goes is not known yet: an embedded application has yet to say so.
    pub(crate) is_unsettled: bool,
}

/// A drag of this program that is not over.
struct Dragged<M> {
    window: WindowId,
    drag: Drag<M>,
    /// Another program may still ask for data when no window is left.
    keep: KeepAlive,
}

/// Sends messages to the program from other threads. Work that waits, on a file or the network,
/// belongs on a thread that has one of these.
pub struct Proxy<M> {
    messages: Sender<M>,
    held: Arc<Held>,
}

impl<M> Clone for Proxy<M> {
    fn clone(&self) -> Self {
        Self { messages: self.messages.clone(), held: Arc::clone(&self.held) }
    }
}

impl<M> fmt::Debug for Proxy<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Proxy")
    }
}

/// The program has ended. It holds the message that was not delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ended<M>(pub M);

impl<M> Proxy<M> {
    /// Hands the application a message. `update` gets it with no window as its source.
    ///
    /// # Errors
    /// When the program has ended. The thread should end.
    pub fn send(&self, message: M) -> Result<(), Ended<M>> {
        self.messages.send(message).map_err(|back| Ended(back.0))?;
        self.held.wake();
        Ok(())
    }
}

struct Entry<M> {
    id: WindowId,
    ui: Ui<M>,
    bond: Option<(WindowId, Bond)>,
    modal: bool,
    on_closed: Option<M>,
    on_focused: Option<M>,
    on_moved: Option<M>,
    /// For a window in a host's: how far it is with being closed.
    leave: Leave,
}

/// What a window in a host's says to being closed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Leave {
    /// Nobody has asked.
    #[default]
    No,
    /// The application is asked, and asks its user.
    Asked,
    /// It may be closed. What the user wants thrown away is still there.
    Allowed,
    Kept,
}

/// Keeps the program running until the token is there.
type OnToken<M> = (KeepAlive, Box<dyn FnOnce(LaunchToken) -> M>);

/// The window that wants another file opened, and what is made of the answer.
type OnOpened<M> = (WindowId, Box<dyn FnOnce(bool) -> M>);

/// The same for as long as a host is there, and what is made of its question.
type OnAsked<M> = (KeepAlive, Rc<dyn Fn(ViewAsked) -> M>);

/// The windows of a program, and what it has of its own. `update` is given it.
pub struct Program<M> {
    /// Oldest first.
    windows: Vec<Entry<M>>,
    tray: Option<Hung<M>>,
    last: u64,
    /// The most recently used first. Some may be closed.
    used: Vec<WindowId>,
    focused: Option<WindowId>,
    fonts: SharedFonts,
    theme: Theme,
    habits: Habits,
    desktop: Desktop,
    on_desktop: Option<M>,
    orders: Vec<Order>,
    drags: BTreeMap<u64, Dragged<M>>,
    last_drag: u64,
    /// Who waits for a token, and why.
    launches: BTreeMap<u64, OnToken<M>>,
    last_launch: u64,
    /// The views that wait for a token to go home with.
    homeward: BTreeMap<u64, (WindowId, Raw)>,
    /// The hosts that are listened to.
    served: BTreeMap<u64, OnAsked<M>>,
    last_served: u64,
    /// Where views of other applications can be asked for.
    doors: Vec<ViewDoor>,
    /// Views of other applications that are being closed.
    closings: Vec<Closings<M>>,
    /// Who waits for a host's answer whether it has opened another file, and in which window.
    asks: BTreeMap<u32, OnOpened<M>>,
    last_ask: u32,
    answers: Answers,
    answered: Receiver<Answer>,
    /// Messages of no widget: of windows that have closed or got the keyboard, of drags and of launches.
    closed: VecDeque<(Option<WindowId>, M)>,
    /// What the user did that is being handled.
    now: Option<Moment>,
    /// What they did that a read of the clipboard answers.
    reads: BTreeMap<(WindowId, u64), Moment>,
    messages: Sender<M>,
    inbox: Receiver<M>,
    held: Arc<Held>,
    woken: UnixStream,
    /// Something has been handled already.
    started: bool,
    begun: Instant,
    quit: bool,
}

impl<M> fmt::Debug for Program<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let windows: Vec<_> = self.windows.iter().map(|entry| entry.id).collect();
        f.debug_struct("Program").field("windows", &windows).finish_non_exhaustive()
    }
}

/// What an application does with it.
impl<M: Clone + 'static> Program<M> {
    /// Opens a window that `build` fills, and returns its name with what `build` returned. `None`
    /// when it follows a window that has closed: an answer that came too late.
    ///
    /// It gets the keyboard if it answers something the user did: a message from a widget, or from
    /// what was pasted. For the answer of another thread, see `Window::answers`.
    ///
    /// # Errors
    /// Those of `build`. There is no window then.
    pub fn open<T>(
        &mut self,
        window: Window<M>,
        build: impl FnOnce(&mut Ui<M>) -> Result<T, UiError>,
    ) -> Result<Option<(WindowId, T)>, UiError> {
        let Window {
            title,
            size,
            resizable,
            bond,
            modal,
            popup,
            fits,
            on_close,
            on_closed,
            on_focused,
            on_moved,
            on_no_hold,
            moment,
            host,
        } = window;
        if host.is_some_and(|host| !self.served.contains_key(&host)) {
            // The host has gone meanwhile.
            return Ok(None);
        }
        let bond = bond.filter(|_| !popup && host.is_none());
        let bond = match bond {
            Some((parent, Bond::Follows)) if !self.is_open(parent) => return Ok(None),
            Some((parent, Bond::Belongs)) if !self.is_open(parent) => None,
            bond => bond,
        };
        let mut ui = Ui::with_shared(self.fonts.clone(), self.theme)?;
        if let Some(message) = on_close {
            ui.on_close(message);
        }
        ui.escape_closes(bond.is_some() || popup);
        ui.is_popup = popup;
        ui.on_no_hold = on_no_hold;
        ui.habits = self.habits;
        ui.is_served = host.is_some();
        let made = build(&mut ui)?;
        let min_size = ui.natural_size();
        // It would lie over this one, and keep the keyboard from it.
        self.close_popups();
        self.last = self.last.saturating_add(1);
        let id = WindowId(self.last);
        let modal = modal && matches!(bond, Some((_, Bond::Follows)));
        let parent = bond.map(|(parent, _)| parent);
        if modal && let Some(parent) = parent.and_then(|parent| self.window(parent)) {
            parent.dismiss_menu();
            parent.end_presses();
        }
        let moment = moment.or(self.now);
        let at_start = !self.started || (self.last == 1 && is_new(self.begun.elapsed()));
        let opening = Opening {
            title,
            size,
            min_size,
            resizable,
            parent,
            modal,
            popup,
            fits,
            host,
            moment,
            at_start,
            at_pointer: false,
        };
        self.orders.push(Order::Open(id, opening));
        let leave = Leave::No;
        self.windows.push(Entry { id, ui, bond, modal, on_closed, on_focused, on_moved, leave });
        self.used.push(id);
        Ok(Some((id, made)))
    }

    /// Listens to another program that shows windows of this one in its own (docs/embedding.md). `line` is what `take_line` gave, here or in a process
    /// that handed it on. Each file that it wants to see comes as a message, which has no window as its source. The program runs at least as long
    /// as the host does.
    pub fn serve(&mut self, line: OwnedFd, message: impl Fn(ViewAsked) -> M + 'static) {
        self.last_served = self.last_served.saturating_add(1);
        self.served.insert(self.last_served, (KeepAlive::new(&self.held), Rc::new(message)));
        // The host hears at once that somebody is there, however long the program takes to begin.
        self.orders.push(Order::Serve(self.last_served, Guest::new(line)));
    }

    /// Answers a host that the file cannot be shown, and why.
    pub fn refuse(&mut self, asked: &ViewAsked, why: impl Into<String>) {
        self.orders.push(Order::Refuse(asked.number, Some(why.into())));
    }

    /// Answers a host that the file is open already, and was brought forward there. Raise that window yourself, after `asked_by`.
    pub fn shown_elsewhere(&mut self, asked: &ViewAsked) {
        self.orders.push(Order::Refuse(asked.number, None));
    }

    /// Tells the program that a window is shown in what it should know. For a window of its own this does nothing.
    pub fn tell_host(&mut self, id: WindowId, news: HostNews) {
        let entry = self.windows.iter_mut().find(|entry| entry.id == id);
        if let Some(entry) = entry.filter(|entry| entry.ui.is_served) {
            if news == HostNews::Unsaved(true) && entry.leave == Leave::Allowed {
                // What the user has said was not about this.
                entry.leave = Leave::No;
            }
            self.orders.push(Order::Tell(id, news));
        }
    }

    /// The answer to `Window::on_close`, when nothing stands against it: all is saved, or the user has said to throw it away. A window of its own closes
    /// with that. One in a host's waits for the host's word, as another view there may yet say no. **So throw nothing away before `Window::on_closed`.**
    pub fn allow_close(&mut self, id: WindowId) {
        match self.windows.iter_mut().find(|entry| entry.id == id) {
            Some(entry) if entry.ui.is_served && entry.leave != Leave::No => {
                entry.leave = Leave::Allowed;
            }
            Some(_) => self.close(id),
            None => {}
        }
    }

    /// The other answer: it stays, as the user wants, or as it could not be saved. Needed for a window in a host's, which waits for it; for one of its
    /// own it does nothing.
    pub fn keep_open(&mut self, id: WindowId) {
        let entry = self.windows.iter_mut().find(|entry| entry.id == id);
        if let Some(entry) = entry.filter(|entry| entry.leave != Leave::No) {
            entry.leave = Leave::Kept;
        }
    }

    /// Closes views of other applications, in this window or in several: a tab, all of a window, or every one that shows a file of a stick. **All of them, or
    /// none.** Each is asked, the next once the one before is ready, and with unsaved changes it asks its user; `EmbedNews::Asking` says so. At the end comes
    /// one message. Until then they stay as they are, and so should their tabs.
    pub fn close_embeds(
        &mut self,
        views: &[(WindowId, Id<Embed<M>>)],
        message: impl FnOnce(EmbedsClosed<M>) -> M + 'static,
    ) {
        self.closings.push(Closings::new(views, message));
        self.go_on_closing();
    }

    fn go_on_closing(&mut self) {
        for closing in std::mem::take(&mut self.closings) {
            match closing.go(&mut |id, act| {
                let entry = self.windows.iter_mut().find(|entry| entry.id == id);
                entry.is_some_and(|entry| act(&mut entry.ui))
            }) {
                Ok(message) => self.closed.push_back((None, message)),
                Err(closing) => self.closings.push(closing),
            }
        }
    }

    /// Asks the program that a window is shown in to open another file, as for a link or "Open Recent". The message says whether it did. If not, open it in a
    /// window of your own. Only in answer to something the user did in that window, and once for each: otherwise the answer is no. For a window of its
    /// own it is no at once.
    pub fn open_in_host(
        &mut self,
        id: WindowId,
        file: EmbedFile,
        message: impl FnOnce(bool) -> M + 'static,
    ) {
        if !self.is_in_host(id) || self.asks.len() >= limits::ASKS {
            self.closed.push_back((Some(id), message(false)));
            return;
        }
        self.last_ask = self.last_ask.saturating_add(1);
        self.asks.insert(self.last_ask, (id, Box::new(message)));
        self.orders.push(Order::OpenOther(id, self.last_ask, file));
    }

    /// Whether a window is shown in another program's.
    #[must_use]
    pub fn is_in_host(&self, id: WindowId) -> bool {
        self.windows.iter().any(|entry| entry.id == id && entry.ui.is_served)
    }

    /// Shows an icon in the panel's tray, or changes or takes away the one there is. Its messages have
    /// no window as their source. While no panel has a tray it waits for one.
    ///
    /// It does not keep the program running: hold a `KeepAlive` for that.
    ///
    /// # Errors
    /// Never in practice.
    pub fn set_tray(&mut self, tray: Option<Tray<M>>) -> Result<(), UiError> {
        let plan = tray.as_ref().map(|tray| {
            let (icons, shapes) = (tray.icons.clone(), tray.shapes.clone());
            TrayPlan { title: tray.title.clone(), icons, shapes }
        });
        match (tray, &mut self.tray) {
            (Some(tray), Some(hung)) => hung.change(tray),
            (Some(tray), None) => {
                let mut ui = Ui::with_shared(self.fonts.clone(), self.theme)?;
                ui.habits = self.habits;
                self.tray = Some(Hung::new(tray, ui));
            }
            (None, _) => self.tray = None,
        }
        self.orders.push(Order::Tray(plan));
        Ok(())
    }

    fn close_popups(&mut self) {
        let popups = self.windows.iter().filter(|entry| entry.ui.is_popup).map(|entry| entry.id);
        for popup in popups.collect::<Vec<_>>() {
            self.close(popup);
        }
    }

    /// The widgets of a window, or `None` once it is closed.
    pub fn window(&mut self, id: WindowId) -> Option<&mut Ui<M>> {
        self.windows.iter_mut().find(|entry| entry.id == id).map(|entry| &mut entry.ui)
    }

    /// Where the user writes. In a window that a host shows that is the host's business.
    pub(crate) fn write_spot(&mut self) -> Writing {
        let mut is_ended = false;
        for entry in self.windows.iter_mut().filter(|entry| !entry.ui.is_served) {
            is_ended |= entry.ui.take_composing_ended();
        }
        // The icon in the tray has menus, and they have the keyboard.
        let is_elsewhere = self.tray.as_ref().is_some_and(|tray| tray.ui.has_popup());
        let spot = |entry: &Entry<M>| Some((entry.id, entry.ui.write_spot()?));
        let own = || self.windows.iter().filter(|entry| !is_elsewhere && !entry.ui.is_served);
        let is_unsettled = own().any(|entry| entry.ui.is_unsettled());
        Writing { spot: own().find_map(spot), is_ended, is_unsettled }
    }

    /// Hands a window in a host's what the host's input method has made.
    pub(crate) fn write_hosted<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        what: Written,
    ) -> Result<(), UiError> {
        // Like a key: what the user has said may be thrown away was not this.
        if self.leave(id) == Leave::Allowed {
            self.set_leave(id, Leave::No);
        }
        if let Some(ui) = self.window(id) {
            ui.write(what);
        }
        self.settle(app, None)
    }

    /// Hands what an input method has made to whatever is written in. With `None` it makes nothing more of what it began.
    pub(crate) fn write<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        what: Option<Written>,
    ) -> Result<(), UiError> {
        let id = self.write_spot().spot.map(|spot| spot.0);
        if let Some(ui) = id.and_then(|id| self.window(id)) {
            match what {
                Some(what) => ui.write(what),
                None => ui.end_composing(),
            }
        }
        self.settle(app, None)
    }

    #[must_use]
    pub fn is_open(&self, id: WindowId) -> bool {
        self.windows.iter().any(|entry| entry.id == id)
    }

    /// The open windows, oldest first.
    #[must_use]
    pub fn windows(&self) -> Vec<WindowId> {
        self.windows.iter().map(|entry| entry.id).collect()
    }

    /// Closes a window, and before it every window that follows it. What it had asked of the
    /// clipboard is still done; messages of its widgets not yet handled are dropped.
    pub fn close(&mut self, id: WindowId) {
        // Those that follow a window opened after it, so none is met twice.
        let followers = self.windows.iter().filter(|e| e.bond == Some((id, Bond::Follows)));
        let followers: Vec<WindowId> = followers.map(|entry| entry.id).collect();
        for follower in followers.into_iter().rev() {
            self.close(follower);
        }
        let Some(at) = self.windows.iter().position(|entry| entry.id == id) else {
            return;
        };
        self.collect_asks();
        let entry = self.windows.remove(at);
        self.used.retain(|&used| used != id);
        self.focused = self.focused.filter(|&focused| focused != id);
        self.reads.retain(|(window, _), _| *window != id);
        self.asks.retain(|_, ask| ask.0 != id);
        for child in &mut self.windows {
            if child.bond == Some((id, Bond::Belongs)) {
                child.bond = None;
                child.ui.escape_closes(false);
                self.orders.push(Order::Orphan(child.id));
            }
        }
        self.orders.push(Order::Close(id));
        self.closed.extend(entry.on_closed.map(|message| (Some(id), message)));
    }

    /// The window with the keyboard, if one of this program's has it.
    #[must_use]
    pub const fn focused(&self) -> Option<WindowId> {
        self.focused
    }

    /// The open window that had the keyboard last, or else the oldest.
    #[must_use]
    pub fn last_used(&self) -> Option<WindowId> {
        self.used.first().copied()
    }

    /// What the user did that the message being handled comes from. Give it to a thread whose answer
    /// is to open a window: `Window::answers`.
    #[must_use]
    pub const fn moment(&self) -> Option<Moment> {
        self.now
    }

    /// Says that a message comes from another process that the user has started, and that has handed over what it wanted: a command that asks this
    /// program to open a file, say. Until the application has dealt with that message, windows that are raised or opened answer what the user did
    /// there, and get the keyboard. `token` is what `given_token` said in that process. If it had none, it was started from a terminal, say, and just now.
    ///
    /// Only for what was asked by such a command of the same user a moment ago. For all else a window should wait: `demand_attention`.
    pub fn asked_by(&mut self, token: Option<&str>) {
        let time = token.and_then(paranoid_ui_x11::time_of);
        self.now = Some(time.map_or(Moment::JUST_NOW, Moment::new));
        if let Some(token) = token {
            self.orders.push(Order::Appeared(token.to_owned()));
        }
    }

    /// Asks for a token to start another program with, so that it comes up in front. It comes in the
    /// message, which like one from another thread has no window as its source.
    ///
    /// It counts as the answer to what the user did just now. For one that took another thread, see
    /// `Launch::answers`; for one nobody asked for, the new window may stay behind.
    pub fn launch(&mut self, mut launch: Launch, message: impl FnOnce(LaunchToken) -> M + 'static) {
        launch.moment = launch.moment.or(self.now);
        self.last_launch = self.last_launch.saturating_add(1);
        self.launches.insert(self.last_launch, (KeepAlive::new(&self.held), Box::new(message)));
        self.orders.push(Order::Launch(self.last_launch, launch));
    }

    /// Brings a window to the front and gives it the keyboard, or one that is modal to it and has to be dealt with
    /// first. The window manager decides, by what the user did last: in answer to an event
    /// of this program that is known, and in answer to another program it is not.
    pub fn raise(&mut self, id: WindowId) {
        if self.is_open(id) {
            let front = self.blocked_by(id).unwrap_or(id);
            self.orders.push(Order::Raise(front, self.now));
        }
    }

    /// Tells the user that something waits in a window, without bringing it forward.
    pub fn demand_attention(&mut self, id: WindowId) {
        if self.is_open(id) {
            self.orders.push(Order::Attention(id));
        }
    }

    /// What the user has set for the desktop, as it is now. The toolkit follows most of it by itself;
    /// the icon theme is the application's to follow.
    #[must_use]
    pub const fn desktop(&self) -> &Desktop {
        &self.desktop
    }

    /// The message each time the user changes any of it. It has no window as its source.
    pub fn on_desktop(&mut self, message: M) {
        self.on_desktop = Some(message);
    }

    /// Changes the look of every window, and of those still to come.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
        for entry in &mut self.windows {
            entry.ui.set_theme(theme);
        }
        if let Some(tray) = &mut self.tray {
            tray.ui.set_theme(Hung::<M>::theme(theme));
        }
    }

    /// Changes the fonts of every window, and of those still to come.
    pub fn set_fonts(&mut self, fonts: Fonts) {
        self.fonts.replace(fonts);
        for entry in &mut self.windows {
            entry.ui.fonts_changed();
        }
        if let Some(tray) = &mut self.tray {
            tray.ui.fonts_changed();
        }
    }

    /// The font files, for the loop to check.
    pub(crate) fn typefaces(&self) -> Typefaces {
        self.fonts.get().typesetter.typefaces().clone()
    }

    /// Wakes the program from any thread.
    pub(crate) fn waker(&self) -> impl Fn() + Send + Sync + use<M> {
        let held = Arc::clone(&self.held);
        move || held.wake()
    }

    #[must_use]
    pub fn proxy(&self) -> Proxy<M> {
        Proxy { messages: self.messages.clone(), held: Arc::clone(&self.held) }
    }

    /// Keeps the program running without a window until the guard is dropped. It ends once there is
    /// neither a window nor a guard, and every message sent before the last guard went is handled.
    #[must_use]
    pub fn keep_alive(&self) -> KeepAlive {
        KeepAlive::new(&self.held)
    }

    /// Ends the program now, whatever is open. No more messages are handled, `on_closed` among them.
    pub const fn quit(&mut self) {
        self.quit = true;
    }
}

/// Driving it: `run` does this for a window system, and a test does it without one.
impl<M: Clone + 'static> Program<M> {
    /// # Errors
    /// When the system has no pipe to wake the program with.
    pub fn new(fonts: Fonts, theme: Theme) -> std::io::Result<Self> {
        let (wake, woken) = UnixStream::pair()?;
        for end in [&wake, &woken] {
            end.set_nonblocking(true)?;
        }
        let (messages, inbox) = channel();
        let (answers, answered) = channel();
        let held = Arc::new(Held { count: AtomicUsize::new(0), wake });
        let answers = Answers { answers, held: Arc::clone(&held) };
        Ok(Self {
            windows: Vec::new(),
            tray: None,
            last: 0,
            used: Vec::new(),
            focused: None,
            fonts: SharedFonts::new(fonts),
            theme,
            habits: Habits::default(),
            desktop: Desktop::default(),
            on_desktop: None,
            orders: Vec::new(),
            drags: BTreeMap::new(),
            last_drag: 0,
            launches: BTreeMap::new(),
            last_launch: 0,
            homeward: BTreeMap::new(),
            served: BTreeMap::new(),
            last_served: 0,
            doors: Vec::new(),
            closings: Vec::new(),
            asks: BTreeMap::new(),
            last_ask: 0,
            answers,
            answered,
            closed: VecDeque::new(),
            now: None,
            reads: BTreeMap::new(),
            messages,
            inbox,
            held,
            woken,
            started: false,
            begun: Instant::now(),
            quit: false,
        })
    }

    /// Follows what the user has set for the desktop, except for the font.
    pub fn set_desktop(&mut self, desktop: &Desktop) {
        if self.desktop == *desktop {
            return;
        }
        self.desktop = desktop.clone();
        self.closed.extend(self.on_desktop.clone().map(|message| (None, message)));
        let usual = Habits::default();
        self.habits = Habits {
            click_time: desktop.double_click_time.unwrap_or(usual.click_time),
            click_distance: desktop.double_click_distance.unwrap_or(usual.click_distance),
            drag_threshold: desktop.drag_threshold.unwrap_or(usual.drag_threshold),
        };
        for entry in &mut self.windows {
            entry.ui.habits = self.habits;
        }
    }

    /// Readable when another thread has something for the program.
    pub(crate) fn woken(&self) -> BorrowedFd<'_> {
        self.woken.as_fd()
    }

    /// Takes note of having been woken. What for is found out afterwards, so nothing is missed.
    pub(crate) fn drain(&self) -> std::io::Result<()> {
        let mut bytes = [0; 256];
        loop {
            match (&self.woken).read(&mut bytes) {
                Ok(0) => return Ok(()),
                Ok(_) => {}
                Err(why) if why.kind() == ErrorKind::Interrupted => {}
                Err(why) if why.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(why) => return Err(why),
            }
        }
    }

    /// The window that has to be dealt with before this one takes input: the newest that is modal
    /// to it, or what is modal to that.
    fn blocked_by(&self, id: WindowId) -> Option<WindowId> {
        let is_over = |entry: &&Entry<M>| entry.modal && entry.bond == Some((id, Bond::Follows));
        let over = self.windows.iter().rfind(is_over)?.id;
        Some(self.blocked_by(over).unwrap_or(over))
    }

    /// Takes one event of a window, and has the application handle all that comes of it. `moment` is
    /// given when the user did something.
    ///
    /// # Errors
    /// Those of the application.
    pub fn event<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        event: Event,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        if !self.is_open(id) {
            return Ok(());
        }
        match event {
            Event::Active(true) => {
                if self.focused != Some(id) {
                    let entry = self.windows.iter().find(|entry| entry.id == id);
                    let message = entry.and_then(|entry| entry.on_focused.clone());
                    self.closed.extend(message.map(|message| (Some(id), message)));
                }
                self.focused = Some(id);
                self.used.retain(|&used| used != id);
                self.used.insert(0, id);
            }
            Event::Active(false) => self.focused = self.focused.filter(|&focused| focused != id),
            Event::Pressed(..)
            | Event::Released(..)
            | Event::PointerMoved(_)
            | Event::PointerLeft
            | Event::Wheel(..)
            | Event::WheelAside(..)
            | Event::Key(..)
            | Event::KeyDown(_)
            | Event::KeyRepeats => {
                if self.menu_elsewhere(Some(id), event) {
                    return self.settle(app, moment);
                }
                let popup = self.windows.iter_mut().find(|entry| entry.ui.is_popup);
                if let Some(popup) = popup.filter(|popup| popup.id != id) {
                    // It has the mouse and keyboard, but windows of ours still hear of them.
                    if matches!(event, Event::Pressed(..)) {
                        popup.ui.close_requested();
                    }
                    return self.settle(app, moment);
                }
                if let Some(front) = self.blocked_by(id) {
                    if matches!(event, Event::Pressed(..)) {
                        self.orders.push(Order::Raise(front, moment));
                    }
                    return Ok(());
                }
            }
            // The window manager's button works all the same, and closes both.
            Event::CloseRequested
            | Event::Resized(_)
            | Event::Exposed(_)
            | Event::Fullscreen(_)
            | Event::Fingers(_)
            | Event::NoHold => {}
        }
        self.user_goes_on(id, event);
        if let Some(ui) = self.window(id) {
            ui.event(event);
        }
        self.settle(app, moment)
    }

    /// The user has said what may be thrown away, and does something after that: it was not about this. Whatever the host says now, they are asked again.
    fn user_goes_on(&mut self, id: WindowId, event: Event) {
        let is_work = matches!(
            event,
            Event::Key(..) | Event::Pressed(..) | Event::Wheel(..) | Event::WheelAside(..)
        );
        if is_work && self.leave(id) == Leave::Allowed {
            self.set_leave(id, Leave::No);
        }
    }

    /// Gives input to the menu that is open in another window than `id`, or than the tray for `None`.
    /// An open menu has the mouse and keyboard, but windows of ours still hear of them. False when
    /// there is no such menu.
    fn menu_elsewhere(&mut self, id: Option<WindowId>, event: Event) -> bool {
        let others = self.windows.iter_mut().filter(|entry| Some(entry.id) != id);
        let tray = self.tray.as_mut().filter(|_| id.is_some()).map(|tray| &mut tray.ui);
        let mut others = others.map(|entry| &mut entry.ui).chain(tray);
        let Some(ui) = others.find(|ui| ui.has_popup()) else {
            return false;
        };
        ui.event_beside_popup(event);
        true
    }

    /// Takes one event of the icon in the tray, which has this size.
    ///
    /// # Errors
    /// Those of the application.
    pub fn tray_event<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        event: Event,
        size: Size,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        let is_input = matches!(
            event,
            Event::Pressed(..) | Event::Released(..) | Event::Wheel(..) | Event::WheelAside(..)
        );
        if is_input && self.menu_elsewhere(None, event) {
            if let Some(tray) = &mut self.tray {
                tray.let_go();
            }
            return self.settle(app, moment);
        }
        let popup = self.windows.iter_mut().find(|entry| entry.ui.is_popup);
        if let Some(tray) = &mut self.tray {
            match popup {
                // A press elsewhere closes a popup window, and does nothing else.
                Some(popup) if matches!(event, Event::Pressed(..)) => {
                    tray.let_go();
                    popup.ui.close_requested();
                }
                _ => {
                    tray.ui.layout(size);
                    tray.event(event, size);
                }
            }
        }
        self.settle(app, moment)
    }

    /// Takes one event of the menu of the icon in the tray.
    ///
    /// # Errors
    /// Those of the application.
    pub fn tray_popup_event<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        popup: PopupId,
        event: Event,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        if let Some(tray) = &mut self.tray {
            tray.ui.popup_event(popup, event);
        }
        self.settle(app, moment)
    }

    /// What keeps the menu and the tip of the icon in the tray.
    pub fn tray(&mut self) -> Option<&mut Ui<M>> {
        self.tray.as_mut().map(|tray| &mut tray.ui)
    }

    /// A host wants to see a file.
    pub(crate) fn view_asked<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        asked: ViewAsked,
    ) -> Result<(), UiError> {
        if let Some((_, message)) = self.served.get(&asked.number) {
            let message = message(asked);
            self.closed.push_back((None, message));
        }
        self.settle(app, Some(Moment::JUST_NOW))
    }

    /// A host wants to close a window of ours: as with the button of a window manager.
    pub(crate) fn host_closes<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
    ) -> Result<(), UiError> {
        self.set_leave(id, Leave::Asked);
        self.event(app, id, Event::CloseRequested, Some(Moment::JUST_NOW))
    }

    pub(crate) fn set_leave(&mut self, id: WindowId, leave: Leave) {
        if let Some(entry) = self.windows.iter_mut().find(|entry| entry.id == id) {
            entry.leave = leave;
        }
    }

    pub(crate) fn leave(&self, id: WindowId) -> Leave {
        let entry = self.windows.iter().find(|entry| entry.id == id);
        entry.map_or(Leave::No, |entry| entry.leave)
    }

    /// The line to the host of a window is over. `is_told` if it said before that the window is closed. Gives whether that is still open, as one of our own.
    ///
    /// **Only what the user has said so of is thrown away, whatever the host says.** Otherwise it is as if the user closed the window: the application knows
    /// whether something would be lost, and asks.
    pub(crate) fn host_ended<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        is_told: bool,
    ) -> Result<bool, UiError> {
        self.forget_asks(id);
        if is_told && self.leave(id) == Leave::Allowed {
            self.close(id);
            self.settle(app, None)?;
            return Ok(false);
        }
        self.becomes_own(id);
        self.event(app, id, Event::CloseRequested, None)?;
        Ok(self.is_open(id))
    }

    /// A window that a host showed is one of this program's from now on.
    fn becomes_own(&mut self, id: WindowId) {
        self.set_leave(id, Leave::No);
        if let Some(ui) = self.window(id) {
            ui.is_served = false;
        }
        self.leave_place(id);
        let entry = self.windows.iter().find(|entry| entry.id == id);
        let moved = entry.and_then(|entry| entry.on_moved.clone());
        self.closed.extend(moved.map(|message| (Some(id), message)));
    }

    /// The user has taken a window out of its host's. Nothing is closed, and so nobody is asked. Gives what the user did, by the host's token.
    pub(crate) fn comes_home<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        token: &str,
    ) -> Result<Option<Moment>, UiError> {
        self.forget_asks(id);
        self.becomes_own(id);
        if !token.is_empty() {
            self.asked_by(Some(token));
        }
        let moment = self.now;
        // It has the keyboard only once it is there.
        self.event(app, id, Event::Active(false), moment)?;
        Ok(moment)
    }

    /// The windows that stay above this one.
    pub(crate) fn dialogs_of(&self, id: WindowId) -> Vec<WindowId> {
        let is_its = |entry: &&Entry<M>| entry.bond.is_some_and(|(parent, _)| parent == id);
        self.windows.iter().filter(is_its).map(|entry| entry.id).collect()
    }

    /// A host has answered whether it has opened another file.
    pub(crate) fn host_opened<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        ask: u32,
        is_open: bool,
    ) -> Result<(), UiError> {
        if let Some((id, message)) = self.asks.remove(&ask) {
            self.closed.push_back((Some(id), message(is_open)));
        }
        self.settle(app, Some(Moment::JUST_NOW))
    }

    /// A host is gone.
    pub(crate) fn host_gone(&mut self, number: u64) {
        self.served.remove(&number);
    }

    /// A window goes from one host to another, with all that it has. Gives the number of the new one.
    pub(crate) fn host_moves(&mut self, id: WindowId, number: u64) -> Option<u64> {
        let (_, message) = self.served.get(&number)?;
        let asked = (KeepAlive::new(&self.held), Rc::clone(message));
        self.last_served = self.last_served.saturating_add(1);
        self.served.insert(self.last_served, asked);
        self.forget_asks(id);
        self.leave_place(id);
        Some(self.last_served)
    }

    /// What a window asked of its host will have no answer.
    fn forget_asks(&mut self, id: WindowId) {
        let gone = self.asks.extract_if(.., |_, ask| ask.0 == id);
        let answers = gone.map(|(_, (id, message))| (Some(id), message(false)));
        self.closed.extend(answers);
    }

    /// Whatever belongs to the place on the screen is over.
    fn leave_place(&mut self, id: WindowId) {
        if let Some(ui) = self.window(id) {
            ui.dismiss_menu();
            ui.hide_tip();
            ui.end_presses();
        }
    }

    /// Moves an application from one view to another, in the same window or another of this program: with its text, what is unsaved, and what can be undone.
    /// `EmbedNews::Moved` tells the first view when it has gone. If it doesn't go, because it is still reading the file, say, or is being closed, the second
    /// one hears `EmbedNews::Ended`, and the first goes on.
    ///
    /// # Errors
    /// When a view was removed.
    pub fn move_embed(
        &mut self,
        from: (WindowId, Id<Embed<M>>),
        to: (WindowId, Id<Embed<M>>),
    ) -> Result<(), UiError> {
        let shown = self.window(from.0).ok_or(UiError::Gone)?.view(from.1)?.shown();
        let line = self.window(to.0).ok_or(UiError::Gone)?.expect_embed(to.1, shown)?;
        let ui = self.window(from.0).ok_or(UiError::Gone)?;
        line.map_or(Ok(()), |line| ui.update_view(from.1, |embed| embed.go_to(line)))
    }

    /// Makes a window of its own application's of a view: the user has taken its tab out of this program, and dropped it where no window takes it. All that it has
    /// goes along, as with `move_embed`, and nobody is asked about what is unsaved, as nothing is closed. The window opens at the pointer, as large as the view
    /// was, and in front if this answers something that the user did. It stays when this program ends.
    ///
    /// `EmbedNews::Moved` tells when it has gone, and `EmbedNews::Stays` that it has not, and why.
    ///
    /// # Errors
    /// When the view was removed.
    pub fn send_home(&mut self, id: WindowId, view: Id<Embed<M>>) -> Result<(), UiError> {
        if self.window(id).ok_or(UiError::Gone)?.may_go_home(view)? {
            let mut launch = Launch::new("");
            launch.moment = self.now;
            self.last_launch = self.last_launch.saturating_add(1);
            self.homeward.insert(self.last_launch, (id, view.raw));
            self.orders.push(Order::Launch(self.last_launch, launch));
        }
        Ok(())
    }

    /// A ticket for a view that was dropped on a window of another program, which takes it over with `Ui::take_embed`. `EmbedNews::Moved` tells when it has
    /// gone. It is good for one minute, once, and only the last of a view: **whoever has it can take the document over,** so make it only when
    /// what is dropped is asked for (`Wanted::is_dropped`), and give it to nobody else. `None` if there is nothing to be moved.
    pub fn embed_ticket(&mut self, id: WindowId, view: Id<Embed<M>>) -> Option<String> {
        self.doors.retain(|door| (door.window, door.raw) != (id, view.raw));
        self.window(id)?.view(view).ok().filter(|embed| embed.is_open())?;
        let door = ViewDoor::open(id, view.raw)?;
        let ticket = door.ticket();
        self.doors.push(door);
        Some(ticket)
    }

    /// Sends the views away that somebody has come for.
    fn hear_doors(&mut self) {
        let mut doors = std::mem::take(&mut self.doors);
        doors.retain_mut(|door| {
            let Some(ui) = self.window(door.window).filter(|ui| ui.embed(door.raw).is_some())
            else {
                return false;
            };
            if door.is_old() {
                return false;
            }
            let Some(line) = door.came() else { return true };
            ui.with_embed(door.raw, |embed, _| embed.go_to(line));
            false
        });
        self.doors = doors;
    }

    /// The lines to applications in windows of this program, and which of them wait for room.
    pub(crate) fn lines(&self) -> Vec<(BorrowedFd<'_>, bool)> {
        let doors = self.doors.iter().flat_map(|door| door.sockets().map(|socket| (socket, false)));
        self.windows.iter().flat_map(|entry| entry.ui.lines()).chain(doors).collect()
    }

    /// Hears what the applications in its windows say. `run` does it each time that one of their lines can be read.
    ///
    /// # Errors
    /// Those of the application.
    pub fn hear_embeds<A: App<Message = M>>(&mut self, app: &mut A) -> Result<(), UiError> {
        self.hear_doors();
        for entry in &mut self.windows {
            entry.ui.hear_embeds();
        }
        self.go_on_closing();
        self.settle(app, None)
    }

    /// What became of a picture of a film in a window.
    ///
    /// # Errors
    /// Those of the application.
    pub fn film_news<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        news: FilmNews,
    ) -> Result<(), UiError> {
        if let Some(ui) = self.window(id) {
            ui.film_news(news);
        }
        self.settle(app, None)
    }

    /// Takes one event of a menu of a window.
    ///
    /// # Errors
    /// Those of the application.
    pub fn popup_event<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        popup: PopupId,
        event: Event,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        self.user_goes_on(id, event);
        if let Some(ui) = self.window(id) {
            ui.popup_event(popup, event);
        }
        self.settle(app, moment)
    }

    /// Hands over what a window's `ClipboardAsk::Read` brought. It still answers what the user did.
    ///
    /// # Errors
    /// Those of the application.
    pub fn clipboard_answer<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        number: u64,
        got: Got,
    ) -> Result<(), UiError> {
        let moment = self.reads.remove(&(id, number));
        let is_blocked = self.blocked_by(id).is_some();
        if let Some(ui) = self.window(id) {
            if is_blocked && ui.is_drop(number) {
                // A menu would open behind the question that has to be answered first.
                ui.forget_read(number);
            } else {
                ui.clipboard_answer(number, got);
            }
        }
        self.settle(app, moment)
    }

    /// Something is dragged over a window. Returns what would become of it if it were dropped.
    ///
    /// # Errors
    /// Those of the application.
    pub fn drag_over<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        over: DragOver,
    ) -> Result<Option<Action>, UiError> {
        if self.blocked_by(id).is_some() {
            return Ok(None);
        }
        let verdict = self.window(id).and_then(|ui| ui.drag_over(over));
        self.settle(app, None)?;
        Ok(verdict)
    }

    /// What was dragged over a window has left it.
    ///
    /// # Errors
    /// Those of the application.
    pub fn drag_left<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
    ) -> Result<(), UiError> {
        if let Some(ui) = self.window(id) {
            ui.drag_left();
        }
        self.settle(app, None)
    }

    /// Something is dropped on a window. Returns the number to answer under, by `clipboard_answer`,
    /// and what to read; `None` refuses it.
    ///
    /// # Errors
    /// Those of the application.
    pub fn dropped<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        id: WindowId,
        over: &DragOver,
        moment: Option<Moment>,
    ) -> Result<Option<(u64, Want)>, UiError> {
        if self.blocked_by(id).is_some() {
            self.drag_left(app, id)?;
            return Ok(None);
        }
        let read = self.window(id).and_then(|ui| ui.dropped(over));
        if let (Some((number, _)), Some(moment)) = (&read, moment) {
            self.reads.insert((id, *number), moment);
        }
        self.settle(app, None)?;
        Ok(read)
    }

    /// Another program wants data of a drag. An `Order::Give` answers, now or later.
    ///
    /// # Errors
    /// Those of the application.
    pub fn drag_wanted<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        number: u64,
        request: u64,
        format: String,
        dropped: bool,
    ) -> Result<(), UiError> {
        let dragged = self.drags.get(&number);
        match dragged.and_then(|dragged| Some((dragged.window, dragged.drag.want(&format)?))) {
            None => self.orders.push(Order::Give(request, None)),
            Some((_, Source::Now(bytes))) => self.orders.push(Order::Give(request, Some(bytes))),
            Some((window, Source::Later(message))) => {
                let wanted = Wanted::new(request, format, dropped, self.answers.clone());
                self.closed.push_back((Some(window), message(wanted)));
            }
        }
        self.settle(app, None)
    }

    /// Hands over the token that an `Order::Launch` asked for.
    ///
    /// # Errors
    /// Those of the application.
    pub fn launched<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        number: u64,
        token: String,
    ) -> Result<(), UiError> {
        let token = LaunchToken::new(token, self.answers.clone());
        if let Some((id, raw)) = self.homeward.remove(&number) {
            if let Some(ui) = self.window(id).filter(|ui| ui.embed(raw).is_some()) {
                ui.with_embed(raw, |embed, _| embed.go_home(token.as_str()));
            }
            return self.settle(app, None);
        }
        let Some((keep, message)) = self.launches.remove(&number) else {
            return Ok(());
        };
        self.closed.push_back((None, message(token)));
        // The message counts as sent before this, so the program does not end without it.
        drop(keep);
        self.settle(app, None)
    }

    /// A drag of this program is over.
    ///
    /// # Errors
    /// Those of the application.
    pub fn drag_ended<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        number: u64,
        end: DragEnd,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        if let Some(Dragged { window, drag, keep }) = self.drags.remove(&number) {
            self.closed.extend(drag.end(end).map(|message| (Some(window), message)));
            // The message counts as sent before this, so the program does not end without it.
            drop(keep);
            let is_over = !self.drags.values().any(|other| other.window == window);
            if let Some(ui) = self.window(window).filter(|_| is_over) {
                ui.has_own_drag = false;
            }
        }
        self.settle(app, moment)
    }

    /// Moves the clock of every window on.
    ///
    /// # Errors
    /// Those of the application.
    pub fn advance<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        time: Duration,
    ) -> Result<(), UiError> {
        for entry in &mut self.windows {
            entry.ui.advance(time);
        }
        if let Some(tray) = &mut self.tray {
            tray.ui.advance(time);
        }
        self.settle(app, None)
    }

    /// How long until `advance` has something to do. `None` for never.
    #[must_use]
    pub fn next_due(&self) -> Option<Duration> {
        let tray = self.tray.as_ref().and_then(|tray| tray.ui.next_due());
        self.windows.iter().filter_map(|entry| entry.ui.next_due()).chain(tray).min()
    }

    /// Has the application handle what other threads sent. True when there may be more.
    ///
    /// # Errors
    /// Those of the application.
    pub fn take_inbox<A: App<Message = M>>(&mut self, app: &mut A) -> Result<bool, UiError> {
        for _ in 0..MESSAGES_PER_FRAME {
            if self.quit {
                return Ok(false);
            }
            let Ok(message) = self.inbox.try_recv() else {
                return Ok(false);
            };
            app.update(self, None, message)?;
            self.settle(app, None)?;
        }
        Ok(true)
    }

    /// Has the application handle every message there is, and closes what asked to be closed. What
    /// that causes is handled too.
    ///
    /// # Errors
    /// Those of the application.
    pub fn settle<A: App<Message = M>>(
        &mut self,
        app: &mut A,
        moment: Option<Moment>,
    ) -> Result<(), UiError> {
        self.started = true;
        self.now = moment;
        self.collect_asks();
        while !self.quit {
            if let Some(tray) = &mut self.tray {
                self.closed
                    .extend(tray.ui.take_messages().into_iter().map(|message| (None, message)));
            }
            if let Some((from, message)) = self.closed.pop_front() {
                self.now = moment;
                app.update(self, from, message)?;
            } else if let Some(entry) = self.windows.iter_mut().find(|e| e.ui.has_messages()) {
                let id = entry.id;
                for message in entry.ui.take_messages() {
                    // An earlier one may have closed it.
                    if self.is_open(id) && !self.quit {
                        self.now = moment;
                        app.update(self, Some(id), message)?;
                        self.collect_asks();
                    }
                }
            } else if let Some(entry) = self.windows.iter_mut().find(|entry| entry.ui.closing()) {
                let id = entry.id;
                if entry.leave == Leave::Asked {
                    // Nobody has anything against it, and the host has yet to say so.
                    entry.ui.stop_closing();
                    entry.leave = Leave::Allowed;
                } else {
                    self.close(id);
                }
            } else {
                break;
            }
            self.collect_asks();
        }
        self.now = None;
        for entry in &mut self.windows {
            entry.ui.menu_at = None;
        }
        Ok(())
    }

    /// Whether a window has messages for `settle`.
    pub(crate) fn has_messages(&self) -> bool {
        self.windows.iter().any(|entry| entry.ui.has_messages())
    }

    /// Takes what the windows want of the clipboard, and notes what the user did that it answers.
    fn collect_asks(&mut self) {
        for entry in &mut self.windows {
            for ask in entry.ui.take_clipboard_asks() {
                if let (ClipboardAsk::Read(number, ..), Some(moment)) = (&ask, self.now) {
                    self.reads.insert((entry.id, *number), moment);
                }
                self.orders.push(Order::Clipboard(entry.id, ask));
            }
            if let Some(drag) = entry.ui.take_drag() {
                self.last_drag = self.last_drag.saturating_add(1);
                entry.ui.has_own_drag = true;
                let plan = drag.plan(&mut self.fonts.get(), &self.theme);
                self.orders.push(Order::Drag(entry.id, self.last_drag, plan));
                let keep = KeepAlive::new(&self.held);
                self.drags.insert(self.last_drag, Dragged { window: entry.id, drag, keep });
            }
        }
    }

    /// What the window system has to do, in order.
    #[must_use]
    pub fn take_orders(&mut self) -> Vec<Order> {
        self.orders.extend(self.answered.try_iter().map(|answer| match answer {
            Answer::Give(request, bytes) => Order::Give(request, bytes),
            Answer::NotLaunched(id) => Order::NotLaunched(id),
        }));
        std::mem::take(&mut self.orders)
    }

    pub(crate) const fn has_orders(&self) -> bool {
        !self.orders.is_empty()
    }

    /// Whether anything keeps the program from ending: a window or a guard. Ask before `take_inbox`,
    /// and end only if that then finds nothing: what was sent before the last guard went is there.
    #[must_use]
    pub fn is_held(&self) -> bool {
        !self.windows.is_empty() || self.held.count.load(Ordering::Acquire) > 0
    }

    #[must_use]
    pub const fn quitting(&self) -> bool {
        self.quit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_is_new_for_a_minute() {
        assert!(is_new(Duration::from_millis(250)) && is_new(Duration::from_secs(59)));
        assert!(!is_new(Duration::from_secs(60)) && !is_new(Duration::MAX));
    }

    const FILES: crate::fonts::FontFiles<'_> = crate::fonts::FontFiles {
        regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
        bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
        italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
        bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    };

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum Message {
        Show(ViewAsked),
        Close,
        Closed,
        Moved,
        Opened(bool),
    }

    /// Opens a window in its host's, and writes down what it hears after that.
    #[derive(Default)]
    struct Heard(Option<WindowId>, Vec<Message>);

    impl App for Heard {
        type Message = Message;

        fn update(
            &mut self,
            program: &mut Program<Message>,
            _from: Option<WindowId>,
            message: Message,
        ) -> Result<(), UiError> {
            if let Message::Show(asked) = message {
                let window = Window::new("Here").on_close(Message::Close);
                let window = window.on_closed(Message::Closed).on_moved(Message::Moved);
                let window = window.in_host(&asked);
                self.0 = program.open(window, |_| Ok(()))?.map(|(id, ())| id);
            } else {
                self.1.push(message);
            }
            Ok(())
        }
    }

    /// A program with a window in a host's.
    fn hosted() -> (Program<Message>, Heard, WindowId) {
        let fonts = Fonts::from_files(FILES, paranoid_ui_text::TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, crate::theme::CLASSIC).unwrap();
        let mut app = Heard::default();
        program.serve(std::fs::File::open("/dev/null").unwrap().into(), Message::Show);
        let asked = ViewAsked {
            number: 1,
            host: String::new(),
            path: "/a/file".into(),
            media: String::new(),
            heading: None,
            line: None,
            token: None,
        };
        program.view_asked(&mut app, asked).unwrap();
        let id = app.0.unwrap();
        (program, app, id)
    }

    /// What may be closed is still there until the host says so, as another view may yet say no.
    #[test]
    fn a_window_in_a_hosts_closes_when_both_say_so() {
        let (mut program, mut app, id) = hosted();
        program.host_closes(&mut app, id).unwrap();
        assert_eq!((app.1.as_slice(), program.leave(id)), (&[Message::Close][..], Leave::Asked));
        program.allow_close(id);
        program.settle(&mut app, None).unwrap();
        assert!(program.is_open(id) && program.leave(id) == Leave::Allowed);
        assert!(!program.host_ended(&mut app, id, true).unwrap());
        assert_eq!(app.1, [Message::Close, Message::Closed]);
    }

    /// Nothing is closed, and so its application is not asked, as it is when a host has gone.
    #[test]
    fn a_window_that_is_taken_out_of_a_hosts_is_one_of_its_own_without_a_question() {
        for (token, moment) in [("a_TIME7", Some(Moment::new(7))), ("", None)] {
            let (mut program, mut app, id) = hosted();
            let dialog = Window::new("Dialog").follows(id);
            let (dialog, ()) = program.open(dialog, |_| Ok(())).unwrap().unwrap();
            program.event(&mut app, id, Event::Active(true), None).unwrap();
            assert_eq!(program.comes_home(&mut app, id, token).unwrap(), moment);
            assert_eq!(app.1, [Message::Moved]);
            assert!(program.is_open(id) && !program.is_in_host(id));
            assert_eq!((program.focused(), program.dialogs_of(id)), (None, vec![dialog]));
            // From now on it closes as any other.
            program.event(&mut app, id, Event::CloseRequested, None).unwrap();
            assert_eq!(app.1, [Message::Moved, Message::Close]);
            program.allow_close(id);
            assert!(!program.is_open(id));
        }
    }

    #[test]
    fn a_host_is_asked_to_open_another_file() {
        let (mut program, mut app, id) = hosted();
        let file = || EmbedFile::new(std::path::Path::new("/other"), "").unwrap();
        for _ in 0..2 {
            program.open_in_host(id, file(), Message::Opened);
        }
        program.settle(&mut app, None).unwrap();
        assert_eq!(app.1, [], "nobody has answered");
        program.host_opened(&mut app, 1, true).unwrap();
        program.host_opened(&mut app, 1, true).unwrap();
        assert_eq!(app.1, [Message::Opened(true)]);
        // The host goes, and with it the other answer.
        app.1.clear();
        assert!(program.host_ended(&mut app, id, false).unwrap());
        assert!(app.1.contains(&Message::Opened(false)), "{:?}", app.1);
        // A window of its own has nobody to ask.
        app.1.clear();
        program.open_in_host(id, file(), Message::Opened);
        program.settle(&mut app, None).unwrap();
        assert_eq!(app.1, [Message::Opened(false)]);
    }

    #[test]
    fn a_host_cannot_close_what_the_user_was_not_asked_about() {
        type Answer = fn(&mut Program<Message>, WindowId);
        let changed: Answer = |program, id| {
            program.allow_close(id);
            program.tell_host(id, HostNews::Unsaved(true));
        };
        let typed: Answer = |program, id| {
            program.allow_close(id);
            program
                .user_goes_on(id, Event::Key(crate::Key::Char('x'), crate::Modifiers::default()));
        };
        let asked: [(bool, Answer); 6] = [
            (true, |_, _| {}),
            (true, |program, id| program.keep_open(id)),
            (true, |program, id| program.set_leave(id, Leave::No)),
            (true, changed),
            // What is typed after "throw it away" was not meant by that.
            (true, typed),
            (false, |program, id| program.allow_close(id)),
        ];
        for (is_told, answer) in asked {
            let (mut program, mut app, id) = hosted();
            program.host_closes(&mut app, id).unwrap();
            answer(&mut program, id);
            app.1.clear();
            // It is one of its own now, and its application is asked as by the button of a window manager.
            assert!(program.host_ended(&mut app, id, is_told).unwrap());
            assert_eq!(app.1, [Message::Moved, Message::Close]);
            assert!(!program.is_in_host(id));
            program.allow_close(id);
            assert!(!program.is_open(id));
        }
    }
}
