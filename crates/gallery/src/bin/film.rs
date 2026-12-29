//! A player without a film: bars that move, drawn by a thread of its own into memory that only the X server
//! reads, with controls over them. Space stops and goes on, F is for the whole monitor.
//!
//! `film SECONDS` ends after so long and says how steadily the pictures came. `film SECONDS full` does so on the whole monitor
//! with pictures as large as that, and `film SECONDS full subtitles` with two long lines over them, which are others four times
//! a second: the most that subtitles can ask of a display. With `still` as well they stay the same, which tells what showing them
//! costs from what changing them does. `film SECONDS full labels` has thirty numbers over them, of which one is another four times a second,
//! and `film SECONDS full pictures` subtitles that are pictures, as discs have them. That goes with `still` as well.

use std::fs::File;
use std::io::Write as _;
use std::os::unix::fs::FileExt as _;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use paranoid_ui::{
    App, Buffer, Buffers, Button, FilmNews, Icon, Id, Image, Key, Label, MouseButton, Options,
    Panel, Program, Proxy, Rect, Row, Showing, Shuttle, Shuttling, Size, Subtitle, SubtitlePicture,
    Surface, SurfaceLabel, Time, UiError, Window, WindowId, run,
};

/// How large the pictures are: enough to see, and quickly drawn.
const PICTURE: Size = Size::new(640, 360);

/// Pictures until the bars are where they were.
const LENGTH: i64 = 600;

/// What is said over it, two lines at a time.
const WORDS: [&str; 3] = [
    "The quick brown fox, she said, was never going to jump over the lazy dog again,\nand nobody at the harbour believed a word of it until the following Wednesday.",
    "By then it was too late, of course: the dog had moved to another town by the sea,\nand had taken the only map with it, as well as the key to the boat house door.",
    "What became of the fox is told in many ways, and most of them cannot be true,\nbut all agree on the hat, on the ladder, and on the forty jars of marmalade.",
];

/// How long each of them stays when the display is measured, and as a rule.
const QUICK: Duration = Duration::from_millis(250);
const SLOW: Duration = Duration::from_secs(4);

/// The controls go with the pointer.
const REST: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug)]
enum Message {
    /// A buffer has this picture, of this size.
    Drawn(Buffer, i64, Size),
    /// The numbers of a scale, of which one goes on.
    Labels(u32),
    /// Other subtitles, by their number.
    Say(usize),
    /// Others that are pictures.
    Picture(usize),
    Film(FilmNews),
    Shuttle(Shuttling),
    Rest(bool),
    Pause,
    Fullscreen,
    /// A second press: the first has paused, or gone on, and that was not meant.
    Twice,
    End,
}

struct Player {
    window: WindowId,
    surface: Id<Surface<Message>>,
    shuttle: Id<Shuttle<Message>>,
    controls: Id<Panel>,
    pause: Id<Button<Message>>,
    painter: Sender<(Buffer, i64, Size)>,
    /// How large the pictures are to be.
    size: Size,
    is_full: bool,
    free: Vec<Buffer>,
    /// The picture to be drawn next.
    next: i64,
    is_paused: bool,
    shown: Vec<Time>,
    refused: usize,
}

impl Player {
    /// What a press on the button would do.
    const fn sign(&self) -> Icon {
        if self.is_paused { Icon::Play } else { Icon::Pause }
    }

    /// Has the next picture drawn, if there is a buffer for it.
    fn go_on(&mut self) {
        if !self.is_paused
            && let Some(buffer) = self.free.pop()
        {
            // The painter ends with the program.
            self.painter.send((buffer, self.next, self.size)).unwrap_or_default();
            self.next = self.next.saturating_add(1).checked_rem(LENGTH).unwrap_or(0);
        }
    }

    fn heard(&mut self, news: FilmNews) {
        match news {
            FilmNews::Room(size) => {
                // As a rule the bars are always as large.
                if self.is_full {
                    self.size = size;
                }
                return;
            }
            FilmNews::Shown { at, .. } => self.shown.push(at),
            FilmNews::Free(buffer) => self.free.push(buffer),
            FilmNews::Refused(buffer) => {
                self.free.push(buffer);
                self.refused = self.refused.saturating_add(1);
                self.is_paused = true;
            }
        }
        self.go_on();
    }

    fn report(&self) {
        let gaps = self.shown.windows(2).filter_map(|pair| {
            let [first, second] = pair else { return None };
            Some(second.since(*first).as_micros())
        });
        let mut gaps: Vec<_> = gaps.collect();
        gaps.sort_unstable();
        let middle = gaps.get(gaps.len() / 2).copied().unwrap_or(0);
        let longest = gaps.last().copied().unwrap_or(0);
        let (shown, refused) = (self.shown.len(), self.refused);
        // Of a steady display none is.
        let late = gaps.iter().filter(|&&gap| gap > middle.saturating_mul(3) / 2).count();
        let line = format!(
            "{shown} shown, {late} late, {refused} refused, {middle} us between them, {longest} at most"
        );
        // Whoever closed the pipe does not want to know.
        drop(writeln!(std::io::stdout(), "{line}"));
    }
}

impl App for Player {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        let Some(ui) = program.window(self.window) else {
            return Ok(());
        };
        match message {
            Message::Say(number) => {
                let said = WORDS.iter().cycle().nth(number).map(|text| Subtitle::new(text));
                ui.set_subtitles(self.surface, vec![], said.into_iter().collect())?;
            }
            Message::Labels(number) => ui.set_labels(self.surface, labels(number))?,
            Message::Picture(number) => {
                ui.set_subtitle_pictures(self.surface, picture(number).into_iter().collect())?;
            }
            Message::Drawn(buffer, picture, size) => {
                let showing = Showing { buffer, size, not_before: None };
                ui.show_film(self.surface, showing)?;
                ui.update_view(self.shuttle, |shuttle| shuttle.set_position(picture))?;
            }
            Message::Film(news) => self.heard(news),
            Message::Shuttle(
                Shuttling::Pressed(to)
                | Shuttling::Dragged(to)
                | Shuttling::Released(to)
                | Shuttling::Stepped(to),
            ) => self.next = to.min(LENGTH.saturating_sub(1)),
            Message::Shuttle(Shuttling::Cancelled) => {}
            Message::Rest(is_hidden) => ui.set_visible(self.controls, !is_hidden)?,
            Message::Pause => {
                self.is_paused = !self.is_paused;
                ui.set_icon(self.pause, self.sign())?;
                self.go_on();
            }
            Message::Fullscreen => ui.set_fullscreen(!ui.is_fullscreen()),
            Message::Twice => {
                ui.set_fullscreen(!ui.is_fullscreen());
                self.is_paused = !self.is_paused;
                ui.set_icon(self.pause, self.sign())?;
                self.go_on();
            }
            Message::End => {
                self.report();
                program.quit();
            }
        }
        Ok(())
    }
}

/// Draws what is asked for. In a real player this is another process, which can do nothing else.
fn paint(buffers: &Buffers, orders: &Receiver<(Buffer, i64, Size)>, proxy: &Proxy<Message>) {
    // Large pictures are drawn once, for it is the display that is measured, and this would take most of the time.
    let mut large = [Size::default(); Buffer::ALL.len()];
    for (buffer, picture, size) in orders {
        let is_large = size != PICTURE;
        if let Some(drawn) = large.get_mut(buffer.number()).filter(|_| is_large)
            && std::mem::replace(drawn, size) == size
        {
            if proxy.send(Message::Drawn(buffer, picture, size)).is_err() {
                return;
            }
            continue;
        }
        if buffers.make_room(size).is_err() {
            return;
        }
        let width = i64::from(size.w());
        let row = (0..width).flat_map(|x| {
            let bar = x.saturating_add(picture.saturating_mul(4)).checked_div(40).unwrap_or(0);
            let light = if bar & 1 == 0 { 0xd0 } else { 0x30 };
            [light, light / 2, 0xff_u8.saturating_sub(light), 0]
        });
        let row: Vec<u8> = row.collect();
        let rows = row.repeat(usize::try_from(size.h()).unwrap_or(0));
        let written = buffers
            .file(buffer)
            .try_clone_to_owned()
            .and_then(|file| File::from(file).write_all_at(&rows, 0));
        if written.is_err() || proxy.send(Message::Drawn(buffer, picture, size)).is_err() {
            return;
        }
    }
}

/// Thirty, along three sides.
fn labels(number: u32) -> Vec<SurfaceLabel> {
    let time = SurfaceLabel::new(&number.to_string(), 0.5, 0.1);
    let along = |n: u32| f64::from(n).mul_add(0.09, 0.09);
    let left = |n: u32| SurfaceLabel::new(&format!("{n} kHz"), 0.0, along(n)).pivot(0.0, 0.5);
    let right = |n: u32| SurfaceLabel::new(&format!("-{n}0 dB"), 1.0, along(n)).pivot(1.0, 0.5);
    let above = |n: u32| SurfaceLabel::new(&format!("0:{n}0"), along(n), 0.0).pivot(0.5, 0.0);
    let sides = (0..10).map(left).chain((0..10).map(right)).chain((0..9).map(above));
    std::iter::once(time).chain(sides).collect()
}

/// As large as two long lines on a disc: stripes with soft edges, which are other ones for each number.
fn picture(number: usize) -> Option<SubtitlePicture> {
    /// Where discs have them, in a picture of 1920x1080.
    const PLACE: Rect = Rect::new(260, 860, 1400, 180);
    let start = number % 24;
    let pixel = |at: usize| match (at.saturating_add(start) % 24, at / 1400 % 90) {
        (_, 70..) => [0; 4],
        (0..6, _) => [0xf0, 0xf0, 0xf0, 0xff],
        (6 | 23, _) => [0, 0, 0, 0x80],
        _ => [0; 4],
    };
    let image = Image::new(PLACE.size(), (0..1400 * 180).map(pixel).collect())?;
    Some(SubtitlePicture::new(image, PLACE, Size::new(1920, 1080)))
}

/// Whether the program was started with this word.
fn has(word: &str) -> bool {
    std::env::args().skip(1).any(|given| given == word)
}

fn start(program: &mut Program<Message>, buffers: &Buffers) -> Result<Player, UiError> {
    let window = Window::new("Film").size(PICTURE);
    let opened = program.open(window, |ui| {
        ui.set_margin(0);
        let on_press = |button, count| match (button, count) {
            (MouseButton::Left, 1) => Some(Message::Pause),
            (MouseButton::Left, 2) => Some(Message::Twice),
            _ => None,
        };
        let surface = Surface::new(buffers).least(Size::new(320, 180));
        let surface = surface.on_news(Message::Film).on_press(on_press);
        let surface = ui.add_expanding(ui.root(), surface)?;
        let controls = ui.add(surface, Panel::raised())?;
        let row = ui.add(controls, Row::new())?;
        let pause = ui.add(row, Button::new("", Message::Pause).icon(Icon::Pause))?;
        ui.set_tip(pause, "Stop or go on (Space)")?;
        let shuttle = Shuttle::new(LENGTH).on_move(Message::Shuttle);
        let shuttle = ui.add_view(row, shuttle, Size::new(100, 0))?;
        ui.add(row, Label::new("No film"))?;
        ui.keep_from_keyboard(controls)?;
        ui.on_key(|key, _| {
            let is_pause = (key == Key::Char(' ')).then_some(Message::Pause);
            is_pause.or_else(|| (key == Key::Char('f')).then_some(Message::Fullscreen))
        });
        ui.hide_pointer(REST, |is_hidden| Some(Message::Rest(is_hidden)));
        Ok((surface, shuttle, controls, pause))
    })?;
    let (window, (surface, shuttle, controls, pause)) = opened.ok_or(UiError::Gone)?;
    let (painter, orders) = channel();
    let (proxy, buffers) = (program.proxy(), buffers.clone());
    drop(thread::Builder::new().spawn(move || paint(&buffers, &orders, &proxy)));
    if let Some(seconds) = std::env::args().nth(1).and_then(|seconds| seconds.parse().ok()) {
        let proxy = program.proxy();
        drop(thread::Builder::new().spawn(move || {
            thread::sleep(Duration::from_secs(seconds));
            proxy.send(Message::End).unwrap_or_default();
        }));
    }
    let is_full = has("full");
    if is_full && let Some(ui) = program.window(window) {
        ui.set_fullscreen(true);
    }
    if has("labels") {
        let proxy = program.proxy();
        drop(thread::Builder::new().spawn(move || {
            for number in 0.. {
                if proxy.send(Message::Labels(number)).is_err() {
                    return;
                }
                thread::sleep(QUICK);
            }
        }));
    }
    if has("subtitles") || has("pictures") {
        let message = if has("pictures") { Message::Picture } else { Message::Say };
        let is_still = has("still");
        let (proxy, stay) = (program.proxy(), if is_full { QUICK } else { SLOW });
        drop(thread::Builder::new().spawn(move || {
            for number in 0..if is_still { 1 } else { usize::MAX } {
                if proxy.send(message(number)).is_err() {
                    return;
                }
                thread::sleep(stay);
            }
        }));
    }
    let mut player = Player {
        window,
        surface,
        shuttle,
        controls,
        pause,
        painter,
        size: PICTURE,
        is_full,
        free: Buffer::ALL.to_vec(),
        next: 0,
        is_paused: false,
        shown: Vec::new(),
        refused: 0,
    };
    player.go_on();
    player.go_on();
    if is_full {
        // One is always ready, as a player's is: it does no harm then if this program is busy for a moment.
        player.go_on();
    }
    Ok(player)
}

fn main() -> ExitCode {
    let ran = Buffers::new().and_then(|buffers| buffers.make_room(PICTURE).map(|()| buffers));
    let ran = ran.map_err(|why| why.to_string()).and_then(|buffers| {
        let options = Options::new("paranoid-ui-film");
        run(options, |program| start(program, &buffers)).map_err(|why| why.to_string())
    });
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            #[expect(clippy::print_stderr, reason = "a program says why it ends")]
            {
                eprintln!("film: {why}");
            }
            ExitCode::FAILURE
        }
    }
}
