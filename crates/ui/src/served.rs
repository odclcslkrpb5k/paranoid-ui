//! A window of ours in another program's (docs/embedding.md): the guest's side. Its widgets are a `Ui` like any other. Only where its pictures go,
//! and where its input comes from, is another: a line in the place of the X server.

use std::collections::VecDeque;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Canvas, Color, Pointer, Rect, Size};
use paranoid_ui_guest::memory::Drawn;
use paranoid_ui_guest::{
    self as line, Asked, Bytes, Guest, NotSaid, Question, Rectangle, Said, Spot, Text,
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};

use crate::embed::{shape_of, side};
use crate::menu::PopupId;
use crate::program::{Leave, WindowId};
use crate::ui::{FrameNews, Ui};
use crate::writing::WriteSpot;

/// Memory is made in steps of so many bytes, so that a window that is being made larger doesn't need a new one each time.
const STEP: u64 = 1 << 20;

/// A host wants a file to be shown in its window. Answer with a window, `Window::in_host`, or with `Program::refuse` or `Program::shown_elsewhere`; now
/// or later.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewAsked {
    pub(crate) number: u64,
    /// The program that asks, by its own word.
    pub host: String,
    pub path: PathBuf,
    /// Its type, as the host sees it.
    pub media: String,
    /// A heading to begin at.
    pub heading: Option<String>,
    /// A line and a column to begin at. Both count from 1.
    pub line: Option<(u32, u32)>,
    /// Of the user's click, for `Program::asked_by`.
    pub token: Option<String>,
}

/// What a window tells the program that it is shown in. For a window of its own all of this means nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostNews {
    /// For the host's status line.
    Status(String),
    /// How far a long work is. `of` is 0 when nobody knows, and both are 0 at its end.
    Progress { done: u64, of: u64 },
    /// Whether something would be lost. Say it at each change.
    Unsaved(bool),
    /// Another file is shown from now on: after "Save as", say.
    File(PathBuf),
    /// Pictures of another size than the room are held in the middle, and this is around them.
    Around(Color),
}

/// What is drawn: the view, or a popup on it.
#[derive(Debug, Default)]
struct Surface {
    /// None while nothing changes. What was drawn is in the memory.
    canvas: Option<Canvas>,
    /// All of it was drawn since it was made. Otherwise there is nothing in it beside what changed.
    is_whole: bool,
    /// Of what is in the memory.
    size: Size,
    memory: Option<(u32, Drawn)>,
}

#[derive(Debug)]
struct Popup {
    number: u32,
    /// 0 for the view, or another popup.
    on: u32,
    id: PopupId,
    /// What the host had room for, once it has said so.
    size: Option<Size>,
    surface: Surface,
}

/// One line, and the window that is shown there.
#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub(crate) struct Served {
    guest: Guest,
    pub(crate) window: Option<WindowId>,
    /// The name of the host's window.
    above: String,
    host: String,
    size: Size,
    is_seen: bool,
    view: Surface,
    popups: Vec<Popup>,
    last_popup: u32,
    last_memory: u32,
    to_say: VecDeque<(Said, Option<OwnedFd>)>,
    title: String,
    pointer: Pointer,
    /// Where the user writes, as the host knows it, and the number of that place.
    spot: Option<WriteSpot>,
    field: u32,
    least: Size,
    others: (u32, u32),
    /// The last of each kind, for another host.
    told: Vec<HostNews>,
    pub(crate) is_unsaved: bool,
    /// The number of the question whether it may be closed, until that is answered.
    ask: Option<u32>,
    has_said_asking: bool,
    /// The host has not read the last picture yet, as far as is known.
    is_unread: bool,
    /// There was a use for what the last question brought.
    pub(crate) used: bool,
}

/// What a question is for.
#[derive(Debug)]
pub(crate) enum Work {
    Nothing,
    /// The application is to show this.
    Show(ViewAsked),
    /// This window gets it.
    Input(Input),
    /// The host wants to close it, and asks.
    MayClose,
    /// It is not closed after all.
    GoOn,
    /// Whether it has opened the file that was asked for under this number.
    Opened(u32, bool),
    /// It goes to the host at the other end of this line.
    MoveTo(OwnedFd),
    /// It becomes a window of our own. With this token of the user's, if there is one.
    GoHome(String),
    /// It is closed by the host.
    Close,
    /// The host is gone without a word.
    Lost,
}

#[derive(Debug)]
pub(crate) enum Input {
    Question(Question),
    /// The popup of this number, as the window knows it.
    Popup(PopupId, Question),
}

impl Served {
    pub(crate) fn new(guest: Guest) -> Self {
        Self {
            guest,
            window: None,
            above: String::new(),
            host: String::new(),
            size: Size::default(),
            is_seen: true,
            view: Surface::default(),
            popups: Vec::new(),
            last_popup: 0,
            last_memory: 0,
            to_say: VecDeque::new(),
            title: String::new(),
            pointer: Pointer::Arrow,
            spot: None,
            field: 0,
            least: Size::default(),
            others: (0, 0),
            told: Vec::new(),
            is_unsaved: false,
            ask: None,
            has_said_asking: false,
            is_unread: false,
            used: true,
        }
    }

    /// The name of the host's window, for dialogs.
    pub(crate) fn above(&self) -> &str {
        &self.above
    }

    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    pub(crate) const fn size(&self) -> Size {
        self.size
    }

    /// The line to wait for, and whether something waits for room in it.
    pub(crate) fn line(&self) -> Option<(BorrowedFd<'_>, bool)> {
        Some((self.guest.socket().ok()?, self.guest.has_unsent()))
    }

    pub(crate) fn say(&mut self, said: Said) {
        self.to_say.push_back((said, None));
    }

    pub(crate) fn tell(&mut self, news: HostNews) {
        use std::os::unix::ffi::OsStrExt as _;
        let kind = std::mem::discriminant(&news);
        self.told.retain(|old| std::mem::discriminant(old) != kind);
        self.told.push(news.clone());
        let said = match news {
            HostNews::Status(status) => Said::Status { status: Text::cut(&status) },
            HostNews::Progress { done, of } => Said::Progress { done, of },
            HostNews::Unsaved(is_unsaved) => {
                self.is_unsaved = is_unsaved;
                Said::Unsaved { is_unsaved }
            }
            HostNews::File(path) => match Bytes::new(path.as_os_str().as_bytes()) {
                Some(path) => Said::File { path },
                None => return,
            },
            HostNews::Around(color) => {
                let (red, green, blue) = color.parts();
                let color = line::Color { red, green, blue, opacity: u8::MAX };
                Said::Around { is_centred: true, color }
            }
        };
        self.say(said);
    }

    /// The window is there, or will be.
    pub(crate) fn open(&mut self, window: WindowId, title: String) {
        self.window = Some(window);
        self.say(Said::Here {});
        self.say(Said::Title { title: Text::cut(&title) });
        self.title = title;
    }

    /// The window goes to the host at the end of another line, which hears all that this one has heard.
    pub(crate) fn moved_to(&mut self, line: OwnedFd) -> Self {
        let mut new = Self::new(Guest::new(line));
        new.size = self.size;
        if let Some(window) = self.window.take() {
            new.open(window, std::mem::take(&mut self.title));
        }
        for news in std::mem::take(&mut self.told) {
            new.tell(news);
        }
        self.left();
        new
    }

    /// The window is not shown here any more, and goes on elsewhere.
    pub(crate) fn left(&mut self) {
        self.window = None;
        (self.view, self.popups, self.spot) = (Surface::default(), Vec::new(), None);
        self.say(Said::Moved {});
    }

    /// The application has closed its window.
    pub(crate) fn closed(&mut self) {
        if self.window.take().is_some() {
            self.say(Said::CloseMe {});
        }
        (self.view, self.popups) = (Surface::default(), Vec::new());
    }

    /// Answers whether it may be closed, as far as the application has said so.
    pub(crate) fn answer_close(&mut self, leave: Leave) {
        let Some(ask) = self.ask else { return };
        match leave {
            Leave::Asked if !self.has_said_asking => {
                self.has_said_asking = true;
                self.say(Said::Asking { ask });
            }
            Leave::Asked => {}
            Leave::Allowed => {
                self.ask = None;
                self.say(Said::Ready { ask });
            }
            Leave::Kept | Leave::No => {
                self.ask = None;
                self.say(Said::Stays { ask });
            }
        }
    }

    /// The next question, if the last one was answered.
    pub(crate) fn hear(&mut self, number: u64) -> Work {
        if self.guest.has_unsent() {
            self.guest.flush();
        }
        if self.guest.is_asked() {
            return Work::Nothing;
        }
        let question = match self.guest.hear() {
            Asked::Nothing => return Work::Nothing,
            Asked::End(_) => return Work::Lost,
            Asked::Question(question) => question,
        };
        self.used = true;
        match question {
            Question::Hello { host, above, .. } => {
                (self.host, self.above) = (host.as_str().to_owned(), above.as_str().to_owned());
                Work::Nothing
            }
            Question::Open { path, media, spot, token, width, height } => {
                self.size = crate::embed::size_of(width, height);
                let (heading, line) = match spot {
                    Spot::Anywhere => (None, None),
                    Spot::Heading(heading) => (Some(heading.as_str().to_owned()), None),
                    Spot::Line { line, column } => (None, Some((line, column))),
                };
                let token = Some(token.as_str().to_owned()).filter(|token| !token.is_empty());
                let host = self.host.clone();
                let (path, media) = (path_from(path.as_slice()), media.as_str().to_owned());
                self.told.push(HostNews::File(path.clone()));
                Work::Show(ViewAsked { number, host, path, media, heading, line, token })
            }
            Question::Room { width, height } => {
                self.size = crate::embed::size_of(width, height);
                Work::Nothing
            }
            Question::Seen { is_seen } => {
                self.is_seen = is_seen;
                if !is_seen {
                    // A whole picture is some megabytes, and nobody looks at it.
                    self.give_back();
                }
                Work::Nothing
            }
            Question::Who { number } => {
                self.say(Said::Me { number });
                Work::Nothing
            }
            Question::MayClose { ask } => {
                (self.ask, self.has_said_asking) = (Some(ask), false);
                Work::MayClose
            }
            Question::GoOn {} => {
                self.ask = None;
                Work::GoOn
            }
            Question::Close {} => Work::Close,
            Question::MoveTo {} => {
                let line = self.guest.take_other_line();
                self.leaves_for(line.map(Work::MoveTo))
            }
            Question::GoHome { token } => {
                self.leaves_for(Some(Work::GoHome(token.as_str().to_owned())))
            }
            Question::Opened { ask, is_open } => Work::Opened(ask, is_open),
            Question::Speak {} | Question::Token { .. } => Work::Nothing,
            Question::Key { .. } | Question::Focus { .. } | Question::Cancel {} => {
                Work::Input(Input::Question(question))
            }
            // For a place that the user has left it is nothing.
            Question::Composing { field, .. } | Question::Written { field, .. } => {
                if self.spot.is_some() && field == self.field {
                    Work::Input(Input::Question(question))
                } else {
                    Work::Nothing
                }
            }
            Question::Press { on, .. }
            | Question::Release { on, .. }
            | Question::Move { on, .. }
            | Question::Leave { on }
            | Question::Wheel { on, .. } => self.input(on, question),
            Question::Popup { number, width, height } => {
                let size = crate::embed::size_of(width, height);
                if let Some(popup) = self.popups.iter_mut().find(|popup| popup.number == number) {
                    popup.size = Some(size);
                }
                self.input(number, question)
            }
            Question::PopupGone { number } => {
                let input = self.input(number, question);
                // The host's end of the line has forgotten it, and so there is nothing to close. Each has a higher number than what it is on.
                let mut gone = vec![number];
                for popup in &self.popups {
                    if gone.contains(&popup.on) {
                        gone.push(popup.number);
                    }
                }
                self.forget_popups(|popup| gone.contains(&popup.number));
                input
            }
        }
    }

    /// Before it has a window there is nothing to be moved, and while the user is asked about closing it stays.
    fn leaves_for(&mut self, work: Option<Work>) -> Work {
        work.filter(|_| self.window.is_some() && self.ask.is_none()).unwrap_or_else(|| {
            self.say(Said::NotMoved {});
            Work::Nothing
        })
    }

    /// What happened on the view, or on a popup that is still there.
    fn input(&self, on: u32, question: Question) -> Work {
        if on == 0 {
            return Work::Input(Input::Question(question));
        }
        let popup = self.popups.iter().find(|popup| popup.number == on);
        popup.map_or(Work::Nothing, |popup| Work::Input(Input::Popup(popup.id, question)))
    }

    /// The view's memory, when nobody looks at it. All of it is drawn again afterwards.
    fn give_back(&mut self) {
        let old = std::mem::take(&mut self.view);
        if let Some((number, _)) = old.memory {
            self.say(Said::Forget { number });
        }
    }

    fn forget_popups(&mut self, is_gone: impl Fn(&Popup) -> bool) {
        let (gone, stay) = std::mem::take(&mut self.popups).into_iter().partition(is_gone);
        self.popups = stay;
        let gone: Vec<Popup> = gone;
        let memories = gone.into_iter().filter_map(|popup| popup.surface.memory);
        for (number, _) in memories.collect::<Vec<_>>() {
            self.say(Said::Forget { number });
        }
    }

    /// Answers the question that waits, with all that there is to say. If none does, and there is something, it knocks.
    pub(crate) fn show<M: Clone + 'static>(&mut self, ui: Option<&mut Ui<M>>, others: (u32, u32)) {
        if self.others != others {
            self.others = others;
            self.say(Said::Others { all: others.0, unsaved: others.1 });
        }
        if let Some(ui) = ui.filter(|_| self.size != Size::default()) {
            // It asks the next question only once it has copied what was in the last answer.
            if self.guest.is_asked() && std::mem::replace(&mut self.is_unread, false) {
                ui.framed(FrameNews::Read { at: Instant::now() });
            }
            ui.layout(self.size);
            self.look(ui);
            // What is left from the last answer goes first: a memory must not be given back behind a picture.
            let is_due =
                self.guest.is_asked() && self.to_say.iter().all(|(said, _)| !is_heavy(said));
            if is_due {
                self.draw(ui);
            } else if self.is_seen && !ui.damage(self.size).is_empty() {
                self.guest.knock();
            }
        }
        while self.guest.is_asked()
            && let Some((said, handed)) = self.to_say.pop_front()
        {
            match self.guest.say(&said, handed) {
                // What makes no sense any more is about a popup that the host has closed meanwhile.
                Ok(()) | Err(NotSaid::NoSense) => {}
                // No room is left in this answer. There is always some in the next.
                Err(NotSaid::NotNow(handed)) => {
                    self.to_say.push_front((said, handed));
                    break;
                }
            }
        }
        if !self.to_say.is_empty() {
            self.guest.knock();
        }
        self.guest.done(self.used);
    }

    /// What is not a picture.
    fn look<M: Clone + 'static>(&mut self, ui: &mut Ui<M>) {
        if let Some(title) = ui.take_title() {
            self.say(Said::Title { title: Text::cut(&title) });
            self.title = title;
        }
        // A view has no frame to be taken away, and the bell is the display's.
        let _unused = (ui.take_fullscreen(), ui.take_bell());
        let pointer = ui.pointer_shape();
        if self.pointer != pointer {
            self.pointer = pointer;
            self.say(Said::Pointer { shape: shape_of(pointer) });
        }
        let least = ui.natural_size();
        if self.least != least
            && let Some((width, height)) = side(least.w()).zip(side(least.h()))
        {
            self.least = least;
            self.say(Said::Least { width, height });
        }
        let plans = ui.popups();
        let closed = |popup: &Popup| !plans.iter().any(|plan| plan.id == popup.id);
        for number in self
            .popups
            .iter()
            .filter(|popup| closed(popup))
            .map(|popup| popup.number)
            .collect::<Vec<_>>()
        {
            self.say(Said::ClosePopup { number });
        }
        self.forget_popups(closed);
        for plan in plans {
            if self.popups.iter().any(|popup| popup.id == plan.id) {
                continue;
            }
            let on = plan.parent.and_then(|id| self.popups.iter().find(|popup| popup.id == id));
            let on = on.map_or(0, |popup| popup.number);
            let Some((width, height)) = side(plan.size.w()).zip(side(plan.size.h())) else {
                continue;
            };
            self.last_popup = self.last_popup.saturating_add(1);
            let number = self.last_popup;
            let (is_beside, is_tip) = (plan.beside, plan.is_tip);
            let at = rectangle(plan.anchor);
            self.say(Said::Popup { number, on, at, is_beside, is_tip, width, height });
            self.popups.push(Popup {
                number,
                on,
                id: plan.id,
                size: None,
                surface: Surface::default(),
            });
        }
        self.look_where_is_written(ui);
    }

    /// For the host's input method.
    fn look_where_is_written<M: Clone + 'static>(&mut self, ui: &mut Ui<M>) {
        let is_ended = ui.take_composing_ended();
        let spot = ui.write_spot();
        if spot == self.spot && !is_ended {
            return;
        }
        let is_same =
            spot.as_ref().zip(self.spot.as_ref()).is_some_and(|(a, b)| a.is_same_widget(b));
        if !is_same || is_ended {
            self.field = self.field.wrapping_add(1);
        }
        self.spot = spot;
        let on = match spot.and_then(|spot| spot.popup()) {
            Some(id) => self.popups.iter().find(|popup| popup.id == id).map(|popup| popup.number),
            None => Some(0),
        };
        self.say(match spot.zip(on) {
            Some((spot, on)) => {
                Said::Writes { on, field: self.field, caret: rectangle(spot.caret()) }
            }
            None => Said::WritesNot {},
        });
    }

    /// Paints what changed, and hands it over.
    fn draw<M: Clone + 'static>(&mut self, ui: &mut Ui<M>) {
        let mut pictures = Vec::new();
        let (last, to_say) = (&mut self.last_memory, &mut self.to_say);
        if self.is_seen {
            let size = self.size;
            if self.view.size != size {
                ui.expose(Rect::of(size));
            }
            let damage = ui.damage(size);
            if damage.is_empty() {
                // It rests, and a canvas is as large as the window.
                self.view.canvas = None;
            } else {
                if self.view.canvas.is_none() {
                    self.view.is_whole = damage == Rect::of(size);
                }
                if !self.view.is_whole {
                    // Whole rows are copied.
                    ui.expose(Rect::new(0, damage.y(), size.w(), damage.h()));
                }
                let begun = Instant::now();
                pictures
                    .extend(hand(&mut self.view, 0, size, last, to_say, |canvas| ui.paint(canvas)));
                let at = Instant::now();
                let spent = at.saturating_duration_since(begun);
                ui.framed(FrameNews::Sent { at, spent });
                self.is_unread = true;
            }
        }
        for popup in &mut self.popups {
            // Before the host has said how much room there is, nothing would fit.
            let Some(size) = popup.size else { continue };
            let paint = |canvas: &mut Canvas| ui.paint_popup(popup.id, canvas);
            pictures.extend(hand(&mut popup.surface, popup.number, size, last, to_say, paint));
        }
        // Behind everything that is said of memories.
        self.to_say.extend(pictures.into_iter().map(|said| (said, None)));
    }
}

/// What has to be in the same answer as what it is about.
const fn is_heavy(said: &Said) -> bool {
    matches!(said, Said::Picture { .. } | Said::Memory { .. } | Said::Forget { .. })
}

/// Draws what changed, copies it into a memory that the host has, or gets now, and says which picture there is. None if nothing changed, or there is
/// no memory to be had.
fn hand(
    surface: &mut Surface,
    on: u32,
    size: Size,
    last: &mut u32,
    to_say: &mut VecDeque<(Said, Option<OwnedFd>)>,
    paint: impl FnOnce(&mut Canvas) -> Rect,
) -> Option<Said> {
    let (width, height) = side(size.w()).zip(side(size.h()))?;
    let old = surface.canvas.take().filter(|canvas| canvas.size() == size);
    let mut canvas = old.map_or_else(|| Canvas::new(size), Ok).ok()?;
    let changed = paint(&mut canvas).intersect(Rect::of(size));
    let canvas = surface.canvas.insert(canvas);
    if changed.is_empty() {
        return None;
    }
    let row = u64::from(width.pixels()).checked_mul(4)?;
    let needed = row.checked_mul(height.pixels().into())?;
    if surface.memory.as_ref().is_none_or(|memory| memory.1.bytes() < needed) {
        let drawn = Drawn::new(needed.checked_next_multiple_of(STEP)?).ok()?;
        let handed = drawn.to_hand().ok()?;
        if let Some((number, _)) = surface.memory.take() {
            to_say.push_back((Said::Forget { number }, None));
        }
        *last = last.saturating_add(1);
        to_say.push_back((Said::Memory { number: *last, bytes: drawn.bytes() }, Some(handed)));
        surface.memory = Some((*last, drawn));
    }
    let (number, drawn) = surface.memory.as_ref()?;
    let rows = Rect::new(0, changed.y(), size.w(), changed.h());
    let at = u64::try_from(changed.y()).ok()?.checked_mul(row)?;
    drawn.write(at, canvas.rows(rows)).ok()?;
    surface.size = size;
    Some(Said::Picture { on, memory: *number, width, height, changed: rectangle(changed) })
}

const fn rectangle(rect: Rect) -> Rectangle {
    Rectangle { x: rect.x(), y: rect.y(), width: rect.w(), height: rect.h() }
}

fn path_from(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt as _;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

/// The program ends by its own will, and not by accident: its hosts are told, so that they don't say that it has died. All of them together have a moment to
/// ask.
pub(crate) fn farewell<'a>(all: impl Iterator<Item = &'a mut Served>) {
    /// Long for a program that answers, and short for the user.
    const MOMENT: Duration = Duration::from_millis(200);
    let begun = Instant::now();
    let mut left: Vec<&mut Guest> = all.map(|served| &mut served.guest).collect();
    for guest in &mut left {
        guest.knock();
    }
    loop {
        left.retain_mut(|guest| {
            let is_over = !guest.is_asked() && matches!(guest.hear(), Asked::End(_));
            if guest.is_asked() && guest.say(&Said::CloseMe {}, None).is_ok() {
                guest.done(true);
                return false;
            }
            !is_over
        });
        let Some(time) = MOMENT.checked_sub(begun.elapsed()).filter(|_| !left.is_empty()) else {
            return;
        };
        let sockets: Vec<_> = left.iter().filter_map(|guest| guest.socket().ok()).collect();
        let mut wait: Vec<_> =
            sockets.iter().map(|socket| PollFd::new(socket, PollFlags::IN)).collect();
        let time = Timespec { tv_sec: 0, tv_nsec: time.subsec_nanos().into() };
        if poll(&mut wait, Some(&time)).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The next host hears all that the last one has: nobody would tell it again that something is unsaved.
    #[test]
    fn another_host_hears_what_the_last_one_knows() {
        let (mut old, line) = line::Host::new(line::limits::PICTURES).unwrap();
        let mut served = Served::new(Guest::new(line));
        served.open(WindowId::for_tests(1), String::from("Notes"));
        served.tell(HostNews::File("/a".into()));
        served.tell(HostNews::File("/b".into()));
        served.tell(HostNews::Unsaved(true));
        let (mut new, line) = line::Host::new(line::limits::PICTURES).unwrap();
        let mut moved = served.moved_to(line);
        assert_eq!((served.window, moved.window), (None, Some(WindowId::for_tests(1))));
        assert!(moved.is_unsaved);
        let all = |host: &mut line::Host, served: &mut Served| {
            assert!(matches!(host.hear(), line::Heard::There));
            host.ask(&Question::Speak {}).unwrap();
            assert!(matches!(served.hear(1), Work::Nothing));
            served.show::<()>(None, (0, 0));
            loop {
                match host.hear() {
                    line::Heard::Answer(answer) => return answer.said,
                    line::Heard::Knock | line::Heard::Nothing => {}
                    other @ (line::Heard::There | line::Heard::End(_)) => panic!("{other:?}"),
                }
            }
        };
        let said = all(&mut new, &mut moved);
        let path = Bytes::new(*b"/b").unwrap();
        let title = Text::cut("Notes");
        for one in [
            Said::Here {},
            Said::Title { title },
            Said::File { path },
            Said::Unsaved { is_unsaved: true },
        ] {
            assert!(said.contains(&one), "{one:?} in {said:?}");
        }
        assert!(all(&mut old, &mut served).contains(&Said::Moved {}));
        // Whatever the old one says now is about nothing (Mainsheet).
        old.ask(&Question::Close {}).unwrap();
        assert!(matches!(served.hear(1), Work::Close) && served.window.is_none());
    }

    /// Before it has a window there is none to go home with, and while the user is asked about closing it stays where that is asked.
    #[test]
    fn a_window_goes_home_unless_it_is_being_closed() {
        let (mut host, line) = line::Host::new(line::limits::PICTURES).unwrap();
        let mut served = Served::new(Guest::new(line));
        assert!(matches!(host.hear(), line::Heard::There));
        let mut ask = |served: &mut Served, question: Question| {
            host.ask(&question).unwrap();
            let work = served.hear(1);
            if matches!(work, Work::GoHome(_)) {
                served.left();
            }
            served.show::<()>(None, (0, 0));
            let line::Heard::Answer(answer) = host.hear() else { panic!("no answer") };
            (matches!(work, Work::GoHome(token) if token == "a"), answer.said)
        };
        let home = || Question::GoHome { token: Text::cut("a") };
        assert_eq!(ask(&mut served, home()), (false, vec![Said::NotMoved {}]));
        served.open(WindowId::for_tests(1), String::from("Notes"));
        ask(&mut served, Question::MayClose { ask: 1 });
        assert_eq!(ask(&mut served, home()), (false, vec![Said::NotMoved {}]));
        ask(&mut served, Question::GoOn {});
        assert_eq!(ask(&mut served, home()), (true, vec![Said::Moved {}]));
        assert_eq!((served.window, served.title()), (None, "Notes"));
    }

    /// The host's input method hears where the user writes, and never of a password. What it made for a place that the user has left is nothing.
    #[test]
    fn the_host_hears_where_is_written_and_not_of_a_secret() {
        use paranoid_ui_base::{Event, Key, Modifiers};

        use crate::{Entry, FontFiles, Fonts, TextSize};
        const FILES: FontFiles<'_> = FontFiles {
            regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
            bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
            italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
            bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
        };
        let mut ui: Ui<()> =
            Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        for is_secret in [false, false, true] {
            let entry = if is_secret { Entry::new().secret() } else { Entry::new() };
            ui.add(ui.root(), entry).unwrap();
        }
        let (mut host, line) = line::Host::new(line::limits::PICTURES).unwrap();
        let mut served = Served::new(Guest::new(line));
        assert!(matches!(host.hear(), line::Heard::There));
        ui.event(Event::Active(true));
        // What it says to one question of where the user writes, and whether it had a use for that.
        let mut ask = |ui: &mut Ui<()>, question: Question| {
            host.ask(&question).unwrap();
            let work = served.hear(1);
            served.show(Some(ui), (0, 0));
            let line::Heard::Answer(answer) = host.hear() else { panic!("no answer") };
            let fields = answer.said.iter().filter_map(|said| {
                if let Said::Writes { on: 0, field, caret } = said {
                    assert!(caret.height > 0);
                    return Some(Some(*field));
                }
                matches!(said, Said::WritesNot {}).then_some(None)
            });
            (fields.collect::<Vec<_>>(), matches!(work, Work::Input(_)))
        };
        let room = || Question::Room { width: side(200).unwrap(), height: side(200).unwrap() };
        let tab = Event::Key(Key::Tab, Modifiers::default());
        let made = |field| Question::Written { field, text: Text::cut("a") };
        ask(&mut ui, room());
        ui.event(tab);
        assert_eq!(ask(&mut ui, room()).0, [Some(1)]);
        assert_eq!(ask(&mut ui, made(1)), (vec![], true));
        ui.event(tab);
        assert_eq!(ask(&mut ui, room()).0, [Some(2)]);
        assert_eq!(ask(&mut ui, made(1)), (vec![], false), "of the first");
        ui.event(tab);
        assert_eq!(ask(&mut ui, room()).0, [None]);
        assert_eq!(ask(&mut ui, made(2)), (vec![], false));
    }

    /// A list and a tip are both on the view: that the host has closed one says nothing of the other.
    #[test]
    fn a_popup_that_has_gone_takes_only_those_along_that_were_on_it() {
        let (mut host, line) = line::Host::new(line::limits::PICTURES).unwrap();
        let mut served = Served::new(Guest::new(line));
        assert!(matches!(host.hear(), line::Heard::There));
        let popup = |number, on| {
            let id = PopupId::new(u64::from(number));
            Popup { number, on, id, size: None, surface: Surface::default() }
        };
        served.popups = vec![popup(1, 0), popup(2, 0), popup(3, 1), popup(4, 3), popup(5, 2)];
        host.ask(&Question::PopupGone { number: 1 }).unwrap();
        assert!(matches!(served.hear(1), Work::Input(Input::Popup(..))));
        let left: Vec<_> = served.popups.iter().map(|popup| popup.number).collect();
        assert_eq!(left, [2, 5]);
    }
}
