//! The widget, and what a forme may have done for it. Each thing that it asks for has a rule here (docs/forme.md, "Who decides").

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use paranoid_sandbox::memfd::create_sealed;
use paranoid_ui::{
    Axis, Canvas, Color, Context, Family, GivenFont, Key, Measure, Menu, MenuItem, Modifiers,
    MouseButton, Offer, Painter, Point, Pointer, Rect, Response, Scroll, Size, TextStyle, Theme,
    Typefaces, View, ViewEvent,
};
use paranoid_ui_forme::{
    Action, Address, Board, Button, Bytes, Done, Face, FontFamily, Granted, Held, Look, Place,
    Problem, Rectangle, Request, Said, Shape, Side, Text, Times120, What, Where, Whose,
    fonts_to_bytes, limits,
};

use crate::beside::Beside;
use crate::ends::{Ends, Life};
use crate::finder::{Allowance, Finder};
use crate::line::{End, Heard, Patch, Start, Stop, serve};
use crate::queue::{Allowed, Press, Queue};

/// How long a link must have been shown before a click opens it.
const SHOWN_FOR: Duration = Duration::from_millis(300);
/// The timer for a forme that wants to be asked again.
const WAKE: u32 = 1;
/// How often that is, at most: once a refresh of a usual screen. And when the user has done nothing here for a while.
const WAKE_LEAST: Duration = Duration::from_millis(16);
const IDLE: Duration = Duration::from_secs(20);
const WAKE_IDLE: Duration = Duration::from_millis(100);
const LONG_IDLE: Duration = Duration::from_secs(60);
const WAKE_LONG_IDLE: Duration = Duration::from_secs(1);
/// The heap of a forme in MiB, and its processor time in seconds.
const HEAP: u32 = 1024;
const SECONDS: u32 = 3600;
/// The least that a picture has room for.
const LEAST: Size = Size::new(1920, 1080);
/// All that a forme gets for what it wants, for one text.
const MOST_GRANTED: usize = 256 << 20;

/// What all formes of a program need. Its clones are the same.
#[derive(Clone, Debug)]
pub struct Formes {
    fonts: Arc<OwnedFd>,
    /// The bytes of a picture.
    picture: usize,
    refresh: u32,
}

impl Formes {
    /// With these fonts, of which the first is the plain one: `Typefaces::all` has the desktop's. `most` is the size of all
    /// monitors together.
    ///
    /// # Errors
    /// When the system has no such memory.
    pub fn new(fonts: &[GivenFont], most: Size) -> io::Result<Self> {
        let family = |family| match family {
            Family::Interface => FontFamily::Interface,
            Family::Sans => FontFamily::Sans,
            Family::Mono => FontFamily::Mono,
        };
        let faces: Vec<_> = fonts
            .iter()
            .map(|font| Face {
                data: &font.data,
                index: font.index,
                family: family(font.family),
                bold: font.bold,
                italic: font.italic,
            })
            .collect();
        let bytes = fonts_to_bytes(&faces).ok_or(io::ErrorKind::FileTooLarge)?;
        let fonts = create_sealed(b"fonts\0", &bytes);
        let fonts = fonts.map_err(|why| io::Error::other(format!("{why:?}")))?;
        let side = |most: i32, least: i32| usize::try_from(most.max(least)).unwrap_or(0);
        let picture = side(most.w(), LEAST.w()).saturating_mul(side(most.h(), LEAST.h()));
        Ok(Self { fonts: Arc::new(fonts), picture: picture.saturating_mul(4), refresh: 0 })
    }

    /// From one refresh of the screen to the next, if that is known.
    #[must_use]
    pub fn refresh(mut self, time: Duration) -> Self {
        self.refresh = u32::try_from(time.as_micros()).unwrap_or(0);
        self
    }
}

/// A program that can be a forme. `AllInstalled` has those that are installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    /// What the user knows it by. It stands above its menus.
    pub name: String,
    pub path: PathBuf,
    /// The root of the system in which it is installed. Then it is checked again before each start.
    pub(crate) installed: Option<PathBuf>,
}

impl Program {
    /// One that the user or the developer names, and that nobody checks.
    #[must_use]
    pub fn new(name: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self { name: name.into(), path: path.into(), installed: None }
    }
}

/// A file to show.
#[derive(Clone, PartialEq, Eq)]
pub struct Shown {
    pub name: String,
    /// Its type, such as `text/markdown`.
    pub media: String,
    /// A heading to go to, or empty.
    pub place: String,
    /// What a forme said of this file at another time with `Told::State`, or empty.
    pub state: Vec<u8>,
    /// At most 64 MiB.
    pub contents: Arc<Vec<u8>>,
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let bytes = self.contents.len();
        f.debug_struct("Shown")
            .field("name", &self.name)
            .field("bytes", &bytes)
            .finish_non_exhaustive()
    }
}

/// What a forme says, as far as the application has to do with it. Texts are a stranger's: signs that nobody sees, or that turn
/// the direction of writing, are replaced by one that is seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// Empty: the file's name.
    Title(String),
    Status(String),
    /// To be shown above it until the user closes it. Empty: no longer.
    Notice(String),
    /// It cannot show this file.
    Problem(Problem),
    /// What the user can do. Choose one with `Chase::act`.
    Actions(Vec<Action>),
    /// Where the user is, for Back and for the next time. `jumped`: a new step.
    State {
        state: Vec<u8>,
        jumped: bool,
    },
    /// The link to be shown now, in a place that nothing of the forme's looks like. The server's name must be in sight: `server` has it.
    Link(Option<String>),
    /// The user clicked the link that was shown. Judge the address before anything is opened.
    Follow {
        address: String,
        place: Where,
    },
    /// It wants a file beside this one, by the name as written. Answer with `Chase::answer`, and only with a picture.
    WantFile {
        ask: u32,
        name: String,
    },
    /// It wants an image from the network. One that `was_early` was wanted before it was told anything of the files beside this one:
    /// the user is asked once for all of these. Each other is asked for by itself, with all of its address.
    WantImage {
        ask: u32,
        address: String,
        was_early: bool,
    },
    /// A key that it has no use for. It may never be a command on files.
    Unused(Key, Modifiers),
    /// It ended, and another was started: how, and what was in its log.
    Restarted {
        why: String,
        log: String,
    },
    /// It ended too often. Nothing more comes until `Chase::retry`, which a click does too.
    GivenUp {
        why: String,
        log: String,
    },
}

/// Something for `Chase::hear`.
#[derive(Clone)]
pub struct ChaseNews {
    /// Which forme it is of: one that ended may still have some on its way.
    forme: u64,
    what: News,
}

#[derive(Clone)]
enum News {
    Heard(Arc<Mutex<Option<Heard>>>),
    /// What a thread has found for it.
    Found(u32, Arc<Option<Vec<u8>>>),
    /// Chosen from a menu, and whether that said that it copies.
    Act(u32, bool),
    Open(String),
    CopyAddress(String),
}

impl fmt::Debug for ChaseNews {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChaseNews").field("forme", &self.forme).finish_non_exhaustive()
    }
}

type Wrap<M> = Arc<dyn Fn(ChaseNews) -> M + Send + Sync>;
type Hand<M> = Arc<dyn Fn(M) -> bool + Send + Sync>;

/// A link of the mouse or of the keyboard.
#[derive(Debug, Default)]
struct Link {
    address: Option<String>,
    since: Option<Instant>,
}

impl Link {
    /// It, if the user had time to see it.
    fn seen(&self) -> Option<String> {
        let is_seen = self.since.is_some_and(|since| since.elapsed() >= SHOWN_FOR);
        self.address.clone().filter(|_| is_seen)
    }
}

/// One process, and what is known of it.
#[expect(clippy::struct_excessive_bools, reason = "independent facts, each asked for by itself")]
struct Forme {
    requests: Sender<Request>,
    began: Instant,
    under_way: Option<Allowed>,
    /// It has been told of a file, and has answered that.
    has_file: bool,
    is_open: bool,
    had_picture: bool,
    /// It was given a state with the file.
    had_state: bool,
    /// How many fonts it wanted.
    fonts: usize,
    stop: Arc<Stop>,
}

/// Its thread may be waiting for it.
impl Drop for Forme {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

/// What is counted for one file, over all the formes that it has.
#[derive(Debug)]
struct Wants {
    /// For this text of it.
    files: usize,
    allowance: Allowance,
    /// For the file.
    images: Vec<String>,
    is_late: bool,
    /// Those that the application or a thread still answers, and whether they are for files.
    open: Vec<(u32, bool)>,
}

impl Default for Wants {
    fn default() -> Self {
        Self {
            files: 0,
            allowance: Allowance::new(MOST_GRANTED),
            images: Vec::new(),
            is_late: false,
            open: Vec::new(),
        }
    }
}

impl Wants {
    fn of(file: &Shown) -> Self {
        // A state may hold what was read beside the file at another time.
        Self { is_late: !file.state.is_empty(), ..Self::default() }
    }
}

/// Shows a file by a forme.
pub struct Chase<M> {
    wrap: Wrap<M>,
    send: Hand<M>,
    on_told: Option<Box<dyn Fn(Told) -> M>>,
    formes: Option<Formes>,
    program: Option<Program>,
    forme: Option<Forme>,
    /// The number of the last forme.
    number: u64,
    queue: Queue,
    ends: Ends,
    started: Instant,
    file: Option<Shown>,
    /// Another text of the file was not told yet.
    wants: Wants,
    finder: Finder,
    /// What this file's formes have said of where the user is, the last of it.
    states: VecDeque<Vec<u8>>,
    look: Option<Look>,
    room: Size,
    picture: Option<Canvas>,
    background: Option<Color>,
    actions: Vec<Action>,
    tip: Option<(Rect, String)>,
    shape: Pointer,
    mouse_link: Link,
    key_link: Link,
    /// The button that is down.
    pressed: Option<Press>,
    has_keyboard: bool,
    /// When the user last did something here.
    used: Instant,
    is_hidden: bool,
    failed: Option<String>,
}

impl<M> fmt::Debug for Chase<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chase").field("program", &self.program).finish_non_exhaustive()
    }
}

/// A text of a stranger's, with a sign for what nobody would see and what turns the writing around.
fn plain(text: &str) -> String {
    let is_hidden = |c: char| {
        c.is_control() && c != '\n'
            || matches!(
                c,
                '\u{ad}'
                    | '\u{61c}'
                    | '\u{115f}'
                    | '\u{1160}'
                    | '\u{180e}'
                    | '\u{200b}'
                    | '\u{200e}'
                    | '\u{200f}'
                    | '\u{3164}'
                    | '\u{feff}'
                    | '\u{ffa0}'
            )
            || matches!(
                c,
                '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fff9}'..='\u{fffb}'
                    | '\u{e0000}'..='\u{e007f}'
            )
    };
    text.chars().map(|c| if is_hidden(c) { '\u{fffd}' } else { c }).collect()
}

/// The same for what is shown in one line.
pub(crate) fn line(text: &str) -> String {
    plain(text).replace('\n', "\u{fffd}")
}

/// Which server an address leads to, in at most 60 characters, for a place where the user looks before they open it. The end of a server's name is what
/// tells whose it is, so a long one loses its beginning. An address without a server is shown from its start.
#[must_use]
pub fn server(address: &str) -> String {
    /// As many characters as a menu shows without becoming very wide.
    const SHOWN: usize = 60;
    let Some((_, rest)) = address.split_once("://") else {
        return Text::<SHOWN>::cut(&line(address)).as_str().to_owned();
    };
    // A browser takes a backslash for a slash.
    let server = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    // What stands before the `@` is a name to log in with, and can look like a server.
    let server = line(server.rsplit('@').next().unwrap_or_default());
    let over = server.chars().count().saturating_sub(SHOWN);
    if over == 0 {
        return server;
    }
    std::iter::once('…').chain(server.chars().skip(over.saturating_add(1))).collect()
}

/// What may go on a clipboard: no signs that do something in a terminal, and no line end at the end.
fn for_clipboard(text: &str) -> String {
    let kept: String =
        text.chars().filter(|c| !c.is_control() || matches!(c, '\n' | '\t')).collect();
    kept.trim_end_matches('\n').to_owned()
}

/// The keys that a forme never hears of: tabs, windows, back and forward.
fn is_the_hosts(key: Key, held: Modifiers) -> bool {
    let letter = |c: char| c.to_ascii_lowercase();
    match key {
        _ if held.logo => true,
        Key::Char(c) if held.ctrl && !held.alt => {
            matches!((letter(c), held.shift), ('t', _) | ('w' | 'n' | 'q' | 'l', false))
        }
        Key::PageUp | Key::PageDown => held.ctrl,
        Key::Left | Key::Right | Key::Up | Key::Home => held.alt,
        Key::Char(_)
        | Key::Tab
        | Key::Enter
        | Key::Escape
        | Key::Backspace
        | Key::Delete
        | Key::Down
        | Key::End
        | Key::Menu
        | Key::F(_) => false,
    }
}

const fn place(at: Point) -> Place {
    Place { x: at.x, y: at.y }
}

const fn held(held: Modifiers) -> Held {
    let Modifiers { shift, ctrl, alt, logo } = held;
    Held { shift, ctrl, alt, logo }
}

const fn button(button: MouseButton) -> Option<Button> {
    match button {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        MouseButton::Back | MouseButton::Forward => None,
    }
}

const fn key(key: Key) -> Option<paranoid_ui_forme::Key> {
    use paranoid_ui_forme::Key as Said;
    Some(match key {
        Key::Char(c) if !c.is_control() => Said::Char(c),
        Key::Tab => Said::Tab,
        Key::Enter => Said::Enter,
        Key::Escape => Said::Escape,
        Key::Backspace => Said::Backspace,
        Key::Delete => Said::Delete,
        Key::Left => Said::Left,
        Key::Right => Said::Right,
        Key::Up => Said::Up,
        Key::Down => Said::Down,
        Key::Home => Said::Home,
        Key::End => Said::End,
        Key::PageUp => Said::PageUp,
        Key::PageDown => Said::PageDown,
        Key::Menu => Said::Menu,
        Key::F(number) if number >= 1 && number <= 35 => Said::F(number),
        Key::Char(_) | Key::F(_) => return None,
    })
}

const fn rect(area: Rectangle) -> Rect {
    Rect::new(area.x, area.y, area.width, area.height)
}

/// The theme's colours and the size of text, as a forme is told them.
fn look(theme: &Theme, typefaces: &Typefaces) -> Look {
    let color = |(name, color): (&str, Color)| {
        let (red, green, blue) = color.parts();
        let color = paranoid_ui_forme::Color { red, green, blue, opacity: 0xff };
        (Text::cut(name), color)
    };
    let colors: Vec<_> = theme.colors().into_iter().map(color).collect();
    let language = std::env::var("LC_ALL").or_else(|_| std::env::var("LANG")).unwrap_or_default();
    Look {
        colors: paranoid_ui_forme::List::new(colors).unwrap_or_default(),
        text_size: typefaces.size().to_parts().into(),
        scale: Times120::ONE,
        language: Text::cut(language.split('.').next().unwrap_or_default()),
    }
}

impl<M: Send + 'static> Chase<M> {
    /// `wrap` makes a message of its news, and `send` hands one to the program from any thread, as `Proxy::send` does.
    #[must_use]
    pub fn new(
        wrap: impl Fn(ChaseNews) -> M + Send + Sync + 'static,
        send: impl Fn(M) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            wrap: Arc::new(wrap),
            send: Arc::new(send),
            on_told: None,
            formes: None,
            program: None,
            forme: None,
            number: 0,
            queue: Queue::default(),
            ends: Ends::default(),
            started: Instant::now(),
            file: None,
            wants: Wants::default(),
            finder: Finder::default(),
            states: VecDeque::new(),
            look: None,
            room: Size::default(),
            picture: None,
            background: None,
            actions: Vec::new(),
            tip: None,
            shape: Pointer::Arrow,
            mouse_link: Link::default(),
            key_link: Link::default(),
            pressed: None,
            has_keyboard: false,
            used: Instant::now(),
            is_hidden: false,
            failed: None,
        }
    }

    /// The message with what the forme says.
    #[must_use]
    pub fn on_told(mut self, message: impl Fn(Told) -> M + 'static) -> Self {
        self.on_told = Some(Box::new(message));
        self
    }

    /// Starts a forme of this program without a file, so that the first file comes sooner. It has seen nothing, and
    /// waits.
    pub fn prepare(&mut self, formes: &Formes, program: &Program) {
        self.close();
        self.formes = Some(formes.clone());
        self.program = Some(program.clone());
        self.start();
        self.pump();
    }

    /// Shows a file. **Each gets a process of its own:** only one that has not been told of a file yet is used.
    pub fn open(&mut self, formes: &Formes, program: &Program, file: Shown) -> Response<M> {
        let is_ready = self.program.as_ref() == Some(program)
            && self.forme.as_ref().is_some_and(|forme| !forme.has_file);
        if !is_ready {
            self.prepare(formes, program);
        }
        (self.wants, self.ends) = (Wants::of(&file), Ends::default());
        self.states.clear();
        self.file = Some(file);
        self.tell_file();
        self.pump();
        Response::none().redraw()
    }

    /// Another text of the same file, after somebody saved it.
    pub fn renew(&mut self, contents: Arc<Vec<u8>>) -> Response<M> {
        if let Some(file) = &mut self.file {
            file.contents = contents;
            file.place.clear();
            (self.wants.files, self.wants.allowance) = (0, Allowance::new(MOST_GRANTED));
            if self.forme.is_none() {
                return self.retry();
            }
            self.tell_file();
            self.pump();
        }
        Response::none()
    }

    /// Ends the forme. The widget is empty then.
    pub fn close(&mut self) {
        self.forme = None;
        self.queue.clear();
        (self.file, self.picture, self.background, self.tip) = (None, None, None, None);
        (self.mouse_link, self.key_link) = (Link::default(), Link::default());
        (self.shape, self.pressed, self.failed) = (Pointer::Arrow, None, None);
        self.actions.clear();
    }

    /// Whether nobody can see it now, as in a tab at the back. A hidden forme is asked nothing, and costs no processor time.
    pub fn set_hidden(&mut self, is_hidden: bool) {
        self.is_hidden = is_hidden;
        self.pump();
    }

    /// Does what the forme offered under this number.
    pub fn act(&mut self, number: u32) {
        let is_it = |action: &&Action| action.number == number && action.is_usable;
        if let Some(action) = self.actions.iter().find(is_it) {
            self.choose(number, action.copies);
        }
    }

    /// The user chose this, and was told whether it copies.
    fn choose(&mut self, number: u32, may_copy: bool) {
        let allowed = Allowed { may_copy, may_open_menu: true, ..Allowed::default() };
        self.ask(Request::Action { number }, allowed);
    }

    /// Reads a file beside the shown one, on a thread, and answers `Told::WantFile` with it. See `Beside` for which it gives.
    pub fn answer_from(&mut self, ask: u32, beside: &Beside, name: &str) {
        let (beside, name) = (beside.clone(), name.to_owned());
        self.find(ask, move |most| beside.read_most(&name, most));
    }

    /// Goes to a state of this file, as `Told::State` had it.
    pub fn go(&mut self, state: &[u8]) {
        // One that its formes have not said since it was opened is of another day, and may hold what was read then.
        self.wants.is_late |= !self.states.iter().any(|said| said == state);
        if let Some(state) = Bytes::new(state) {
            self.ask(Request::Return { state }, Allowed::default());
        }
    }

    /// Answers what the forme wanted. `None`: there is none, or it is not allowed; which of these is not told.
    pub fn answer(&mut self, ask: u32, bytes: Option<Vec<u8>>) {
        let bytes = bytes.filter(|bytes| self.wants.allowance.take(bytes.len()));
        self.grant(ask, bytes);
    }

    /// Passes on what was counted already.
    fn grant(&mut self, ask: u32, bytes: Option<Vec<u8>>) {
        let Some(place) = self.wants.open.iter().position(|open| open.0 == ask) else { return };
        let (_, is_file) = self.wants.open.swap_remove(place);
        // From now on it knows something of what lies there, and could tell that in an address.
        self.wants.is_late |= is_file;
        let granted = bytes.and_then(Bytes::new).map_or(Granted::None, Granted::Here);
        self.queue.push(Request::Answer { ask, bytes: granted }, Allowed::default());
        self.pump();
    }

    /// Tries once more after `Told::GivenUp`.
    pub fn retry(&mut self) -> Response<M> {
        if self.forme.is_none() && self.program.is_some() {
            (self.ends, self.failed) = (Ends::default(), None);
            self.start();
            self.tell_file();
            self.pump();
        }
        Response::none().redraw()
    }

    /// Something that the user did.
    fn ask(&mut self, request: Request, allowed: Allowed) -> bool {
        self.used = Instant::now();
        self.ends.used();
        // What is done before the file is there was meant for something else.
        if !self.forme.as_ref().is_some_and(|forme| forme.is_open) {
            return false;
        }
        let has_room = self.queue.push(request, allowed);
        self.pump();
        has_room
    }

    fn start(&mut self) {
        let (Some(formes), Some(program)) = (&self.formes, &self.program) else { return };
        self.number = self.number.saturating_add(1);
        self.finder.set_current(self.number);
        let start = Start {
            program: program.clone(),
            fonts: Arc::clone(&formes.fonts),
            picture: formes.picture,
            heap: HEAP,
            seconds: SECONDS,
            refresh: formes.refresh,
            stop: Arc::default(),
        };
        let stop = Arc::clone(&start.stop);
        let (requests, taken) = channel();
        let (wrap, send, forme) = (Arc::clone(&self.wrap), Arc::clone(&self.send), self.number);
        let tell = move |heard| {
            let what = News::Heard(Arc::new(Mutex::new(Some(heard))));
            send(wrap(ChaseNews { forme, what }))
        };
        let work = move || serve(&start, &taken, tell);
        self.queue.clear();
        self.wants.open.clear();
        // Without a thread the first request finds nobody.
        drop(thread::Builder::new().name("forme".to_owned()).spawn(work));
        self.forme = Some(Forme {
            requests,
            began: Instant::now(),
            under_way: None,
            has_file: false,
            is_open: false,
            had_picture: false,
            had_state: false,
            fonts: 0,
            stop,
        });
        if let Some(look) = self.look.clone() {
            self.queue.push(Request::Look { look }, Allowed::default());
            self.tell_room();
        }
    }

    fn tell_room(&mut self) {
        let side = |side: i32| Side::new(u32::try_from(side).ok()?);
        if let (Some(width), Some(height)) = (side(self.room.w()), side(self.room.h())) {
            self.queue.push(Request::Room { width, height }, Allowed::default());
        }
    }

    fn tell_file(&mut self) {
        let Some(file) = &self.file else { return };
        // Before the first layout nobody knows how it is to look, and `layout` does this then.
        let (Some(forme), Some(_)) = (&mut self.forme, &self.look) else { return };
        let is_anew = !file.state.is_empty();
        let Some(contents) = Bytes::new(file.contents.as_slice()) else {
            self.failed = Some(String::from("The file is too large to be shown here."));
            return;
        };
        (forme.has_file, forme.had_state) = (true, is_anew);
        let place = if is_anew { "" } else { &file.place };
        let request = Request::File {
            name: Text::cut(&file.name),
            media: Text::cut(&file.media),
            place: Address::new(place).unwrap_or_default(),
            state: Bytes::new(file.state.as_slice()).unwrap_or_default(),
            contents,
        };
        self.queue.push(request, Allowed { is_file: true, ..Allowed::default() });
        let has_keyboard = self.has_keyboard;
        let focus = Request::Focus { has_keyboard, is_window_active: has_keyboard };
        self.queue.push(focus, Allowed::default());
    }

    /// Asks what waits, if the forme has answered all before it.
    fn pump(&mut self) {
        let Some(forme) = &mut self.forme else { return };
        if forme.under_way.is_some() || self.is_hidden {
            return;
        }
        let Some((request, allowed)) = self.queue.pop() else { return };
        if let (Request::Return { state }, Some(file)) = (&request, &mut self.file) {
            // From here on it is there, also if it ends now. Not sooner: what was asked before says its own.
            state.as_slice().clone_into(&mut file.state);
        }
        forme.under_way = Some(allowed);
        // If the thread has gone, its last word is on its way.
        drop(forme.requests.send(request));
    }

    fn told(&self, response: Response<M>, told: Told) -> Response<M> {
        match &self.on_told {
            Some(message) => response.message(message(told)),
            None => response,
        }
    }

    /// Takes what came from the forme, or from its menu. Pass everything here that `wrap` was given.
    pub fn hear(&mut self, news: ChaseNews) -> Response<M> {
        let ChaseNews { forme, what } = news;
        if forme != self.number || self.forme.is_none() {
            return Response::none();
        }
        match what {
            News::Heard(heard) => {
                let heard = heard.lock().unwrap_or_else(PoisonError::into_inner).take();
                match heard {
                    Some(Heard::Answer { said, done, patch, wake, is_working }) => {
                        self.answered(said, &done, patch, wake, is_working)
                    }
                    Some(Heard::Ended(end, log)) => self.ended(&end, &log),
                    None => Response::none(),
                }
            }
            News::Found(ask, bytes) => {
                self.grant(ask, Arc::unwrap_or_clone(bytes));
                Response::none()
            }
            News::Act(number, may_copy) => {
                self.choose(number, may_copy);
                Response::none()
            }
            News::Open(address) => {
                self.told(Response::none(), Told::Follow { address, place: Where::NewTab })
            }
            News::CopyAddress(address) => Response::none().copy(Offer::new().text(address)),
        }
    }

    fn answered(
        &mut self,
        said: Vec<Said>,
        done: &Done,
        patch: Option<Patch>,
        wake: Option<Duration>,
        is_working: bool,
    ) -> Response<M> {
        let mut response = Response::none();
        let allowed = self.forme.as_mut().and_then(|forme| {
            let allowed = forme.under_way.take();
            // The empty page before there is a file is no sign of life.
            let has_file = allowed.as_ref().is_some_and(|allowed| allowed.is_file);
            forme.had_picture |= patch.is_some() && (has_file || forme.is_open);
            allowed
        });
        let mut allowed = allowed.unwrap_or_default();
        if allowed.is_file
            && let Some(forme) = &mut self.forme
        {
            forme.is_open = true;
            self.failed = None;
        }
        if let Some(patch) = patch {
            response = self.put(&patch, response);
        }
        for one in said {
            response = self.said(one, &mut allowed, response);
        }
        if let Some((key, held)) = allowed.key
            && !done.used
            // The user may be elsewhere by now.
            && self.has_keyboard
        {
            response = self.told(response, Told::Unused(key, held));
        }
        response = match wake {
            Some(after) => response.timer(WAKE, self.patience(after, is_working)),
            None => response.stop_timer(WAKE),
        };
        self.pump();
        response
    }

    /// When a forme is asked again that wants it so soon.
    fn patience(&self, after: Duration, is_working: bool) -> Duration {
        let idle = self.used.elapsed();
        let least = if idle >= LONG_IDLE {
            WAKE_LONG_IDLE
        } else if idle >= IDLE && !is_working {
            WAKE_IDLE
        } else {
            WAKE_LEAST
        };
        after.max(least)
    }

    /// Takes the rows that changed.
    fn put(&mut self, patch: &Patch, response: Response<M>) -> Response<M> {
        let pixels = |side: Side| i32::try_from(side.pixels()).unwrap_or(0);
        let size = Size::new(pixels(patch.frame.width), pixels(patch.frame.height));
        let is_other = self.picture.as_ref().is_none_or(|picture| picture.size() != size);
        if is_other {
            self.picture = Canvas::new(size).ok();
        }
        if let Some(picture) = &mut self.picture {
            picture.set_rows(patch.top, &patch.bytes);
        }
        if is_other { response.redraw() } else { response.redraw_only(rect(patch.frame.changed)) }
    }

    /// One thing that a forme says, with what the request allows it.
    fn said(&mut self, said: Said, allowed: &mut Allowed, response: Response<M>) -> Response<M> {
        match said {
            Said::Title { text } => self.told(response, Told::Title(line(text.as_str()))),
            Said::Status { text } => self.told(response, Told::Status(line(text.as_str()))),
            Said::Notice { text } => self.told(response, Told::Notice(plain(text.as_str()))),
            Said::Problem { which } => self.told(response, Told::Problem(which)),
            Said::Actions { actions } => {
                let actions = actions.as_slice().iter().map(|action| Action {
                    label: Text::cut(&line(action.label.as_str())),
                    shortcut: Text::cut(&line(action.shortcut.as_str())),
                    ..action.clone()
                });
                self.actions = actions.collect();
                self.told(response, Told::Actions(self.actions.clone()))
            }
            Said::Menu { place, actions } => {
                // It takes the keyboard, so only the user opens one.
                if !std::mem::take(&mut allowed.may_open_menu) {
                    return response;
                }
                let menu = self.menu(actions.as_slice(), allowed.menu_link.take());
                response.menu(Rect::new(place.x, place.y, 1, 1), menu)
            }
            Said::Tip { area, text } => {
                let text = plain(text.as_str());
                self.tip = (!text.is_empty()).then(|| (rect(area), text));
                response
            }
            Said::Pointer { shape } => {
                self.shape = match shape {
                    Shape::Arrow => Pointer::Arrow,
                    Shape::Text => Pointer::Text,
                    Shape::Link => Pointer::Link,
                };
                response
            }
            Said::State { state, jumped } => {
                /// How many of them are known again when the user goes back.
                const STATES: usize = 256;
                let state = state.into_vec();
                if self.states.len() >= STATES {
                    self.states.pop_front();
                }
                self.states.push_back(state.clone());
                if let Some(file) = &mut self.file {
                    file.state.clone_from(&state);
                }
                self.told(response, Told::State { state, jumped })
            }
            Said::Copy { to, text } => {
                let text = for_clipboard(text.as_str());
                match to {
                    Board::Clipboard if allowed.may_copy => response.copy(Offer::new().text(text)),
                    Board::Primary if allowed.may_select => response.offer_selected_text(text),
                    Board::Clipboard | Board::Primary => response,
                }
            }
            // What the user saw, and nothing else, and once.
            Said::Follow { address, place } => match allowed.link.take() {
                Some(link) if link == address.as_str() => {
                    self.told(response, Told::Follow { address: link, place })
                }
                Some(_) | None => response,
            },
            Said::Want { ask, what } => self.wanted(ask, what, response),
            Said::Background { color } => {
                self.background = Some(Color::rgb(color.red, color.green, color.blue));
                response.redraw()
            }
            // Told at once, by the thread.
            Said::Working { .. } => response,
            Said::Link { whose, address } => {
                let address = Some(address.as_str().to_owned()).filter(|link| !link.is_empty());
                let shown = address.as_deref().map(line);
                let link = Link { address, since: Some(Instant::now()) };
                match whose {
                    Whose::Mouse => self.mouse_link = link,
                    Whose::Keyboard => self.key_link = link,
                }
                self.told(response, Told::Link(shown))
            }
        }
    }

    fn wanted(&mut self, ask: u32, what: What, response: Response<M>) -> Response<M> {
        let is_new = !self.wants.open.iter().any(|open| open.0 == ask);
        let has_room = is_new && self.wants.open.len() < limits::UNDER_WAY;
        self.wants.open.push((ask, matches!(what, What::File(_))));
        let told = match what {
            What::File(name) => {
                self.wants.files = self.wants.files.saturating_add(1);
                let is_one = has_room && self.wants.files <= limits::FILES;
                is_one.then(|| Told::WantFile { ask, name: name.as_str().to_owned() })
            }
            What::Image(address) => {
                let address = address.as_str();
                let images = &mut self.wants.images;
                let is_known = images.iter().any(|image| image == address);
                let bytes =
                    images.iter().fold(address.len(), |sum, image| sum.saturating_add(image.len()));
                let is_one =
                    is_known || images.len() < limits::IMAGES && bytes <= limits::IMAGE_BYTES;
                if is_one && !is_known {
                    images.push(address.to_owned());
                }
                let was_early = !self.wants.is_late;
                (has_room && is_one).then(|| Told::WantImage {
                    ask,
                    address: address.to_owned(),
                    was_early,
                })
            }
            What::Font(characters) => {
                let count = self.forme.as_mut().map_or(usize::MAX, |forme| {
                    forme.fonts = forme.fonts.saturating_add(1);
                    forme.fonts
                });
                if has_room && count <= limits::FONTS {
                    let characters = characters.as_str().to_owned();
                    self.find(ask, move |most| Typefaces::with_characters(&characters, most));
                    return response;
                }
                None
            }
        };
        match told {
            Some(told) if self.on_told.is_some() => self.told(response, told),
            Some(_) | None => {
                self.answer(ask, None);
                response
            }
        }
    }

    /// Has the thread find what was asked for, within what may still be granted.
    fn find(&self, ask: u32, find: impl FnOnce(usize) -> Option<Vec<u8>> + Send + 'static) {
        let (wrap, send, forme) = (Arc::clone(&self.wrap), Arc::clone(&self.send), self.number);
        let tell = move |found| {
            send(wrap(ChaseNews { forme, what: News::Found(ask, Arc::new(found)) }));
        };
        self.finder.find(forme, self.wants.allowance.clone(), find, tell);
    }

    /// With the link that the user saw when they opened it.
    fn menu(&self, numbers: &[u32], link: Option<String>) -> Menu<M> {
        let news = |what| (self.wrap)(ChaseNews { forme: self.number, what });
        let mut menu = Menu::new();
        // Whose words these are.
        if let Some(program) = &self.program {
            let name = MenuItem::new(program.name.clone(), news(News::Act(0, false)));
            menu = menu.item(name.enabled(false));
            menu = menu.separator();
        }
        if let Some(address) = link {
            let shown = MenuItem::new(server(&address), news(News::Act(0, false)));
            menu = menu
                .item(shown.enabled(false))
                .item(MenuItem::new("Open in a new tab", news(News::Open(address.clone()))))
                .item(MenuItem::new("Copy the address", news(News::CopyAddress(address))))
                .separator();
        }
        for number in numbers {
            let Some(action) = self.actions.iter().find(|action| action.number == *number) else {
                continue;
            };
            let label = action.label.as_str();
            if label.is_empty() && !action.copies {
                menu = menu.separator();
                continue;
            }
            let label = match (action.copies, label) {
                (true, "") => String::from("Copy"),
                (true, what) => format!("Copy: {what}"),
                (false, label) => label.to_owned(),
            };
            let mut item = MenuItem::new(label, news(News::Act(*number, action.copies)))
                .shortcut(action.shortcut.as_str())
                .enabled(action.is_usable);
            if let Some(is_on) = action.check {
                item = item.check(is_on);
            }
            menu = menu.item(item);
        }
        menu
    }

    fn ended(&mut self, end: &End, log: &str) -> Response<M> {
        let Some(forme) = self.forme.take() else { return Response::none() };
        let is_going_on = self.ends.ended(Life {
            at: self.started.elapsed(),
            lived: forme.began.elapsed(),
            had_picture: forme.had_picture,
            is_used_up: end.is_used_up(),
        });
        // It may be its own state that ended it.
        if forme.had_state
            && !forme.is_open
            && let Some(file) = &mut self.file
        {
            file.state.clear();
        }
        (self.mouse_link, self.key_link, self.pressed) = (Link::default(), Link::default(), None);
        let (why, log) = (end.to_string(), plain(log));
        let is_for_nothing = matches!(end, End::NotStarted(_) | End::NotLocked);
        if is_going_on && !is_for_nothing {
            self.start();
            self.tell_file();
            self.pump();
            return self.told(Response::none().stop_timer(WAKE), Told::Restarted { why, log });
        }
        self.failed = Some(format!("This cannot be shown, as {why}. Click here to try again."));
        self.told(Response::none().stop_timer(WAKE).redraw(), Told::GivenUp { why, log })
    }
}

impl<M: Send + 'static> View<M> for Chase<M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        let look = look(cx.theme, &text.typefaces());
        let is_first = self.look.is_none();
        let is_other_look = self.look.as_ref() != Some(&look);
        let is_other_room = self.room != cx.size;
        self.room = cx.size;
        if is_other_look {
            self.look = Some(look.clone());
            self.queue.push(Request::Look { look }, Allowed::default());
        }
        if is_other_look || is_other_room {
            self.tell_room();
        }
        if is_first {
            self.tell_file();
        }
        self.pump();
        Response::none()
    }

    /// A forme has scrollbars of its own, if it needs any.
    fn scroll(&self) -> Scroll {
        Scroll { axis: Axis::Vertical, position: 0, page: 1, length: 1, step: 1 }
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        let at_pointer = cx.pointer.map_or(Place { x: 0, y: 0 }, place);
        match event {
            ViewEvent::Key(which, how) => {
                let Some(said) = key(which).filter(|_| !is_the_hosts(which, how)) else {
                    return Response::unused();
                };
                let request = Request::Key { key: said, held: held(how), repeats: cx.is_repeat };
                let opens_menu = which == Key::Menu || which == Key::F(10) && how.shift;
                let link = self.key_link.seen();
                let is_enter = which == Key::Enter && !cx.is_repeat;
                let allowed = Allowed {
                    key: Some((which, how)),
                    // One that is held would open it again and again.
                    link: link.clone().filter(|_| is_enter),
                    may_copy: how.ctrl
                        && !how.alt
                        && matches!(which, Key::Char('c' | 'C' | 'x' | 'X')),
                    may_open_menu: opens_menu,
                    menu_link: link.filter(|_| opens_menu),
                    ..Allowed::default()
                };
                if self.ask(request, allowed) { Response::none() } else { Response::unused() }
            }
            ViewEvent::Pressed { .. } if self.failed.is_some() => self.retry(),
            ViewEvent::Pressed { at, button: which, held: how, count } => {
                let Some(button) = button(which) else { return Response::unused() };
                let link = self.mouse_link.seen();
                let is_right = button == Button::Right;
                let allowed = Allowed {
                    may_open_menu: is_right,
                    menu_link: link.clone().filter(|_| is_right),
                    ..Allowed::default()
                };
                self.pressed = Some(Press { at, count, link });
                let request = Request::Press { place: place(at), button, held: held(how), count };
                self.ask(request, allowed);
                Response::none()
            }
            ViewEvent::Released { at, button: which } => {
                if let Some(button) = button(which) {
                    let allowed = self.released(at, button);
                    self.ask(Request::Release { place: place(at), button }, allowed);
                }
                Response::none()
            }
            ViewEvent::Moved { at, .. } => {
                self.ask(Request::Move { place: place(at) }, Allowed::default());
                Response::none()
            }
            ViewEvent::Hover(at) => {
                let hover = |at| Request::Move { place: place(at) };
                self.ask(at.map_or(Request::Leave {}, hover), Allowed::default());
                Response::none()
            }
            // No release follows, and a forme must not wait for one.
            ViewEvent::Cancelled => {
                if self.pressed.take().is_some() {
                    let release = Request::Release { place: at_pointer, button: Button::Left };
                    self.ask(release, Allowed::default());
                }
                Response::none()
            }
            ViewEvent::Wheel { amount, held: how } => {
                self.wheel(at_pointer, (0, amount), how);
                Response::none()
            }
            ViewEvent::WheelAside { amount, held: how } => {
                self.wheel(at_pointer, (amount, 0), how);
                Response::none()
            }
            ViewEvent::Focus(has_keyboard) => {
                self.has_keyboard = has_keyboard;
                let focus = Request::Focus { has_keyboard, is_window_active: has_keyboard };
                self.ask(focus, Allowed::default());
                Response::none()
            }
            ViewEvent::Timer(_) => {
                if self.queue.is_empty() && self.forme.is_some() {
                    self.queue.push(Request::Wake {}, Allowed::default());
                    self.pump();
                }
                Response::none()
            }
            ViewEvent::ScrollTo(_) | ViewEvent::ScrollAsideTo(_) => Response::none(),
            _ => Response::unused(),
        }
    }

    fn pointer(&self, _at: Point) -> Pointer {
        self.shape
    }

    fn hovers(&self) -> bool {
        true
    }

    fn tip(&self, at: Point) -> Option<(Rect, String)> {
        self.tip.clone().filter(|(area, _)| area.contains(at))
    }

    fn takes_tab(&self) -> bool {
        true
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let all = Rect::of(cx.size);
        if let Some(why) = &self.failed {
            /// The room around the sentence.
            const GAP: i32 = 12;
            let room = cx.size.w().saturating_sub(GAP.saturating_mul(2));
            let lines = painter.measure().wrap(TextStyle::Regular, why, room, 6);
            let high = painter.measure().line_height(TextStyle::Regular);
            let mut at = Point::new(GAP, GAP);
            for line in lines {
                painter.text(at, TextStyle::Regular, &line, cx.theme.text_on_view);
                at.y = at.y.saturating_add(high);
            }
            return;
        }
        if let Some(color) = self.background {
            painter.fill(all, color);
        }
        // Of another size while a new one is drawn: held at the top left, and never stretched.
        if let Some(picture) = &self.picture {
            painter.clipped(all, |painter| painter.canvas(Point::default(), picture));
        }
    }
}

impl<M: Send + 'static> Chase<M> {
    fn wheel(&mut self, place: Place, (across, down): (i32, i32), how: Modifiers) {
        let request = Request::Wheel { place, across, down, held: held(how), fingers: false };
        self.ask(request, Allowed::default());
    }

    /// What the end of a press allows.
    fn released(&mut self, at: Point, button: Button) -> Allowed {
        /// How far the mouse may have moved, in pixels, to be still a click.
        const STILL: u32 = 2;
        let Some(Press { at: from, count, link }) = self.pressed.take() else {
            return Allowed::default();
        };
        let far = from.x.abs_diff(at.x).max(from.y.abs_diff(at.y));
        let is_right = button == Button::Right;
        Allowed {
            may_select: button == Button::Left && (count > 1 || far > STILL),
            // Whoever marks text from a link on does not mean to open it.
            link: link.clone().filter(|_| !is_right && far <= STILL),
            may_open_menu: is_right,
            menu_link: link.filter(|_| is_right),
            ..Allowed::default()
        }
    }
}

#[cfg(test)]
mod tests;
