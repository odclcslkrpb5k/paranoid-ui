//! Measures what it costs to type in a part of a window that another process draws. An editor is typed in by itself, in three ways one after
//! the other: as a widget of the window (`usual`), drawn by this program into the memory of a `Surface` (`within`), and
//! drawn there by a process of its own (`apart`). The last two differ in nothing but the process.
//!
//! `forme` does all three with 200 letters each. `forme WAY LETTERS` does one of them, and `full` as a third word goes to the whole
//! monitor half way: that is a change of size. With `wait` as well, pictures wait for a refresh of the screen, as a film's do.
//!
//! What it says of each letter is the time from the key to the picture being handed to the X server (`ready`), and to its
//! being on the screen by the server's word (`shown`; without `wait` that is when its word comes, and a compositor needs one refresh more): the median, the time that 95 of 100 stay under, and the longest.

use std::fs::File;
use std::io::{Read as _, Write as _};
use std::os::fd::AsRawFd as _;
use std::os::unix::fs::FileExt as _;
use std::process::{Child, ChildStdin, Command, ExitCode, Stdio};
use std::sync::mpsc::channel;
use std::thread;
use std::time::Duration;

use paranoid_ui::{
    App, Buffer, Buffers, Canvas, Editor, Event, FilmNews, Fonts, FrameNews, Id, Key, Modifiers,
    Options, Program, Proxy, Rect, Showing, Size, Surface, TextSize, Time, Ui, UiError, Window,
    WindowId, run,
};

type Failure = Box<dyn std::error::Error>;

/// How large the window is at first.
const WINDOW: Size = Size::new(800, 600);

/// From one letter to the next. The screen's own time does not go into it, so letters come at every moment of a refresh.
const EVERY: Duration = Duration::from_millis(63);

/// The bytes of a message between the two processes: what it is, the buffer, two numbers.
const MESSAGE: usize = 12;

/// The word that the other process is started with.
const FORME: &str = "is-the-forme";

/// What there is to read in the editor at first.
const LINE: &str = "The quick brown fox jumps over the lazy dog, and nobody at the harbour believes a word of it.\n";

/// What the host wants: another picture in this buffer.
#[derive(Clone, Copy, Debug)]
enum Order {
    /// With a letter typed.
    Key(Buffer),
    /// As large as this, which there is room for.
    Room(Buffer, Size),
}

impl Order {
    fn bytes(self) -> [u8; MESSAGE] {
        let (kind, buffer, size) = match self {
            Self::Key(buffer) => (0, buffer, Size::default()),
            Self::Room(buffer, size) => (1, buffer, size),
        };
        message(kind, buffer, size)
    }

    fn read(bytes: [u8; MESSAGE]) -> Option<Self> {
        let (kind, buffer, size) = parts(bytes)?;
        match kind {
            0 => Some(Self::Key(buffer)),
            1 => Some(Self::Room(buffer, size)),
            _ => None,
        }
    }
}

fn message(kind: u8, buffer: Buffer, size: Size) -> [u8; MESSAGE] {
    let number = u8::try_from(buffer.number()).unwrap_or(0);
    let words = [[kind, number, 0, 0], size.w().to_le_bytes(), size.h().to_le_bytes()];
    let mut bytes = [0; MESSAGE];
    bytes.copy_from_slice(words.as_flattened());
    bytes
}

fn parts(bytes: [u8; MESSAGE]) -> Option<(u8, Buffer, Size)> {
    let ([[kind, number, _, _], wide, high], []) = bytes.as_chunks::<4>() else {
        return None;
    };
    let size = Size::new(i32::from_le_bytes(*wide), i32::from_le_bytes(*high));
    Some((*kind, Buffer::from_number((*number).into())?, size))
}

/// The editor without a window, and the memory that it is drawn into.
struct Forme {
    ui: Ui<()>,
    canvas: Canvas,
    files: Vec<File>,
    /// What has changed since each buffer was written.
    stale: [Rect; Buffer::ALL.len()],
}

fn text() -> String {
    LINE.repeat(200)
}

const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };

impl Forme {
    fn new(files: Vec<File>) -> Result<Self, Failure> {
        let mut ui = Ui::new(Fonts::system("sans-serif", TextSize::pixels(13))?)?;
        ui.set_margin(0);
        let editor =
            ui.add_view(ui.root(), Editor::new().with_text(&text()), Size::new(100, 100))?;
        ui.focus(editor)?;
        ui.event(Event::Active(true));
        Ok(Self { ui, canvas: Canvas::new(Size::new(1, 1))?, files, stale: [Rect::default(); 4] })
    }

    /// Does what the host wants, and says what is in which buffer then.
    fn act(&mut self, order: Order) -> Result<(Buffer, Size), Failure> {
        let buffer = match order {
            Order::Key(buffer) => {
                self.ui.event(Event::Key(Key::Char('a'), PLAIN));
                buffer
            }
            Order::Room(buffer, size) => {
                self.canvas = Canvas::new(size)?;
                self.ui.event(Event::Exposed(Rect::of(size)));
                self.stale = [Rect::of(size); 4];
                buffer
            }
        };
        let size = self.canvas.size();
        self.ui.layout(size);
        let changed = self.ui.paint(&mut self.canvas);
        for stale in &mut self.stale {
            *stale = stale.union(changed);
        }
        let stale = self.stale.get_mut(buffer.number()).map(std::mem::take).unwrap_or_default();
        // Whole rows: one write each time.
        let rows = Rect::new(0, stale.y(), size.w(), stale.h());
        let start = u64::try_from(rows.y())?.saturating_mul(u64::try_from(size.w())?);
        if let Some(file) = self.files.get(buffer.number()) {
            file.write_all_at(self.canvas.rows(rows), start.saturating_mul(4))?;
        }
        Ok((buffer, size))
    }
}

/// The other process: does what it reads, and says when that is done, until the host is gone.
fn be_the_forme(host: &str) -> Result<(), Failure> {
    // The files are the host's, opened again. A real forme would be handed them, and be allowed nothing else.
    let files = std::env::args().skip(3).map(|number| {
        File::options().read(true).write(true).open(format!("/proc/{host}/fd/{number}"))
    });
    let mut forme = Forme::new(files.collect::<Result<_, _>>()?)?;
    let (mut orders, mut answers) = (std::io::stdin().lock(), std::io::stdout().lock());
    let mut bytes = [0; MESSAGE];
    while orders.read_exact(&mut bytes).is_ok() {
        let order = Order::read(bytes).ok_or("the host says what nobody understands")?;
        let (buffer, size) = forme.act(order)?;
        answers.write_all(&message(0, buffer, size))?;
        answers.flush()?;
    }
    Ok(())
}

#[derive(Clone, Copy, Debug)]
enum Message {
    /// A letter is typed now.
    Type,
    Drawn(Buffer, Size),
    Film(FilmNews),
    Frame(FrameNews),
    /// The other process has ended.
    Gone,
}

/// Who draws.
enum Way {
    Usual,
    Within(Id<Surface<Message>>, Box<Forme>),
    Apart(Id<Surface<Message>>, Child, ChildStdin),
}

/// Times, in microseconds.
#[derive(Default)]
struct Times(Vec<u128>);

impl Times {
    fn add(&mut self, since: Time) {
        self.0.push(Time::now().since(since).as_micros());
    }

    fn say(&mut self) -> String {
        self.0.sort_unstable();
        let at = |part: usize| {
            let place = self.0.len().saturating_mul(part) / 100;
            self.0.get(place).or(self.0.last()).copied().unwrap_or(0)
        };
        format!("{} us, 95 of 100 under {}, {} at most", at(50), at(95), at(100))
    }
}

struct Host {
    window: WindowId,
    way: Way,
    buffers: Buffers,
    free: Vec<Buffer>,
    left: usize,
    /// How many letters are left when it goes to the whole monitor.
    full_at: Option<usize>,
    /// What is under way: since when, the buffer if it is one, and whether it is a change of size.
    under_way: Option<(Time, Option<Buffer>, bool)>,
    ready: Times,
    shown: Times,
    sizes: Times,
    /// When the forme was begun, until its first picture was shown.
    begun: Option<Time>,
    start: u128,
}

impl Host {
    fn order(&mut self, ui: &mut Ui<Message>, order: Order) -> Result<(), UiError> {
        match &mut self.way {
            Way::Usual => Ok(()),
            Way::Within(surface, forme) => match forme.act(order) {
                Ok((buffer, size)) => {
                    let surface = *surface;
                    self.show(ui, surface, buffer, size)
                }
                Err(why) => {
                    say(&format!("the forme failed: {why}"));
                    Ok(())
                }
            },
            // If it is gone, `Gone` says so.
            Way::Apart(_, _, orders) => {
                orders.write_all(&order.bytes()).and_then(|()| orders.flush()).unwrap_or_default();
                Ok(())
            }
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui<Message>,
        surface: Id<Surface<Message>>,
        buffer: Buffer,
        size: Size,
    ) -> Result<(), UiError> {
        ui.show_film(surface, Showing { buffer, size, not_before: None })?;
        if let Some((since, Some(own), false)) = self.under_way
            && own == buffer
        {
            self.ready.add(since);
        }
        Ok(())
    }

    /// Types a letter, if the last one has been seen.
    fn type_one(&mut self, ui: &mut Ui<Message>) -> Result<(), UiError> {
        if self.under_way.is_some() || self.begun.is_some() {
            return Ok(());
        }
        if self.full_at == Some(self.left) {
            self.full_at = None;
            ui.set_fullscreen(true);
        }
        if let Way::Usual = &self.way {
            self.under_way = Some((Time::now(), None, false));
            ui.event(Event::Key(Key::Char('a'), PLAIN));
        } else if let Some(buffer) = self.free.pop() {
            self.under_way = Some((Time::now(), Some(buffer), false));
            self.order(ui, Order::Key(buffer))?;
        }
        self.left = self.left.saturating_sub(1);
        Ok(())
    }

    fn heard(&mut self, ui: &mut Ui<Message>, news: FilmNews) -> Result<(), UiError> {
        match news {
            FilmNews::Room(size) => {
                if self.buffers.make_room(size).is_ok()
                    && let Some(buffer) = self.free.pop()
                {
                    // A letter that was under way is not counted.
                    self.under_way = Some((Time::now(), Some(buffer), true));
                    self.order(ui, Order::Room(buffer, size))?;
                }
            }
            FilmNews::Shown { buffer, at, .. } => {
                // For what waits for no refresh it is the time of the last one.
                let at = if has("wait") { at } else { Time::now() };
                if let Some(begun) = self.begun.take() {
                    self.start = at.since(begun).as_millis();
                    self.under_way = None;
                } else if let Some((since, _, is_size)) =
                    self.under_way.take_if(|under_way| under_way.1 == Some(buffer))
                {
                    let times = if is_size { &mut self.sizes } else { &mut self.shown };
                    times.0.push(at.since(since).as_micros());
                }
            }
            FilmNews::Free(buffer) => self.free.push(buffer),
            FilmNews::Refused(_) => say("this display shows no pictures from shared memory"),
        }
        Ok(())
    }

    fn report(&mut self) {
        let (name, other) = match &self.way {
            Way::Usual => ("usual", None),
            Way::Within(..) => ("within", None),
            Way::Apart(_, child, _) => ("apart", Some(child.id())),
        };
        say(&format!("{name}: ready {}", self.ready.say()));
        if !self.shown.0.is_empty() {
            say(&format!("{name}: shown {}", self.shown.say()));
            say(&format!("{name}: first picture after {} ms", self.start));
        }
        if !self.sizes.0.is_empty() {
            say(&format!("{name}: another size {}", self.sizes.say()));
        }
        let own = memory(std::process::id());
        let others =
            other.map_or_else(String::new, |other| format!(", and the forme's {}", memory(other)));
        say(&format!("{name}: memory {own}{others}"));
    }
}

/// What a process has for itself, with its share of what it has with others.
fn memory(process: u32) -> String {
    let all = std::fs::read_to_string(format!("/proc/{process}/smaps_rollup")).unwrap_or_default();
    let line = all.lines().find_map(|line| line.strip_prefix("Pss:"));
    line.map_or_else(|| String::from("not known"), |line| line.trim().to_owned())
}

/// Whether the program was started with this word.
fn has(word: &str) -> bool {
    std::env::args().skip(1).any(|given| given == word)
}

/// Whoever closed the pipe does not want to know.
fn say(line: &str) {
    drop(writeln!(std::io::stdout(), "{line}"));
}

impl App for Host {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        if self.left == 0 && self.under_way.is_none() || matches!(message, Message::Gone) {
            self.report();
            program.quit();
            return Ok(());
        }
        let Some(ui) = program.window(self.window) else {
            return Ok(());
        };
        match message {
            Message::Type => self.type_one(ui),
            Message::Drawn(buffer, size) => match &self.way {
                Way::Apart(surface, ..) => {
                    let surface = *surface;
                    self.show(ui, surface, buffer, size)
                }
                Way::Usual | Way::Within(..) => Ok(()),
            },
            Message::Film(news) => self.heard(ui, news),
            Message::Frame(FrameNews::Sent { .. }) => {
                if matches!(self.way, Way::Usual)
                    && let Some((since, ..)) = self.under_way.take()
                {
                    self.ready.add(since);
                }
                Ok(())
            }
            Message::Frame(_) | Message::Gone => Ok(()),
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        if let Way::Apart(_, child, _) = &mut self.way {
            // It ends by itself when nobody writes to it any more. This is for one that hangs.
            child.kill().unwrap_or_default();
            child.wait().map(drop).unwrap_or_default();
        }
    }
}

/// Starts the other process, and a thread that hears it.
fn start_forme(buffers: &Buffers, proxy: Proxy<Message>) -> Result<(Child, ChildStdin), Failure> {
    let files = Buffer::ALL.map(|buffer| buffers.file(buffer).as_raw_fd().to_string());
    let mut child = Command::new(std::env::current_exe()?)
        .args([FORME, &std::process::id().to_string()])
        .args(files)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()?;
    let orders = child.stdin.take().ok_or("no pipe")?;
    let mut answers = child.stdout.take().ok_or("no pipe")?;
    thread::Builder::new().spawn(move || {
        let mut bytes = [0; MESSAGE];
        while answers.read_exact(&mut bytes).is_ok()
            && let Some((_, buffer, size)) = parts(bytes)
            && proxy.send(Message::Drawn(buffer, size)).is_ok()
        {}
        proxy.send(Message::Gone).unwrap_or_default();
    })?;
    Ok((child, orders))
}

fn start(program: &mut Program<Message>, way: &str, letters: usize) -> Result<Host, Failure> {
    let begun = Time::now();
    let buffers = Buffers::new()?;
    let window = Window::new("Forme").size(WINDOW);
    let is_usual = way == "usual";
    let opened = program.open(window, |ui| {
        ui.set_margin(0);
        ui.on_frame(|news| Some(Message::Frame(news)));
        if is_usual {
            let editor = Editor::new().with_text(&text());
            let editor = ui.add_view(ui.root(), editor, Size::new(100, 100))?;
            ui.focus(editor)?;
            return Ok(None);
        }
        let surface = Surface::new(&buffers).least(Size::new(100, 100)).on_news(Message::Film);
        let surface = if has("wait") { surface } else { surface.at_once() };
        Ok(Some(ui.add_expanding(ui.root(), surface)?))
    })?;
    let (window, shown) = opened.ok_or(UiError::Gone)?;
    let way = match (shown, way) {
        (None, _) => Way::Usual,
        (Some(surface), "within") => {
            let files = Buffer::ALL.map(|buffer| buffers.file(buffer).try_clone_to_owned());
            let files = files.into_iter().map(|file| file.map(File::from));
            Way::Within(surface, Box::new(Forme::new(files.collect::<Result<_, _>>()?)?))
        }
        (Some(surface), "apart") => {
            let (child, orders) = start_forme(&buffers, program.proxy())?;
            Way::Apart(surface, child, orders)
        }
        _ => return Err("the ways are `usual`, `within` and `apart`".into()),
    };
    let proxy = program.proxy();
    thread::Builder::new().spawn(move || {
        while proxy.send(Message::Type).is_ok() {
            thread::sleep(EVERY);
        }
    })?;
    let is_full = has("full");
    Ok(Host {
        window,
        way,
        buffers,
        free: Buffer::ALL.to_vec(),
        left: letters,
        full_at: is_full.then_some(letters / 2),
        under_way: None,
        ready: Times::default(),
        shown: Times::default(),
        sizes: Times::default(),
        begun: (!is_usual).then_some(begun),
        start: 0,
    })
}

fn main() -> ExitCode {
    let word = |at: usize| std::env::args().nth(at);
    let ran = match (word(1), word(2)) {
        (Some(way), Some(host)) if way == FORME => be_the_forme(&host),
        (Some(way), letters) if way != "full" => {
            let letters = letters.and_then(|letters| letters.parse().ok()).unwrap_or(200);
            one(&way, letters)
        }
        _ => all(),
    };
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            #[expect(clippy::print_stderr, reason = "a program says why it ends")]
            {
                eprintln!("forme: {why}");
            }
            ExitCode::FAILURE
        }
    }
}

fn one(way: &str, letters: usize) -> Result<(), Failure> {
    // What goes wrong at the start is told apart from what `run` says.
    let (told, why) = channel();
    let ran = run(Options::new("paranoid-ui-forme"), |program| {
        start(program, way, letters).map_err(|why| {
            told.send(why.to_string()).unwrap_or_default();
            UiError::Gone
        })
    });
    match (ran, why.try_recv()) {
        (_, Ok(why)) => Err(why.into()),
        (ran, Err(_)) => Ok(ran?),
    }
}

/// Each way in a process of its own, so that none has what another left behind.
fn all() -> Result<(), Failure> {
    let program = std::env::current_exe()?;
    for (way, more) in [("usual", ""), ("within", ""), ("apart", ""), ("apart", "wait")] {
        let status = Command::new(&program).args([way, "200", "full", more]).status()?;
        if !status.success() {
            return Err(format!("`{way}` failed").into());
        }
    }
    Ok(())
}
