//! A player without a film: bars that move, drawn by a thread of its own into memory that only the X server
//! reads, with controls over them. Space stops and goes on, F is for the whole monitor.
//!
//! `film SECONDS` ends after so long and says how steadily the pictures came.

use std::fs::File;
use std::io::Write as _;
use std::os::unix::fs::FileExt as _;
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;
use std::time::Duration;

use paranoid_ui::{
    App, Buffer, Buffers, Button, FilmNews, Icon, Id, Key, Label, MouseButton, Options, Panel,
    Program, Proxy, Row, Showing, Shuttle, Shuttling, Size, Surface, Time, UiError, Window,
    WindowId, run,
};

/// How large the pictures are: enough to see, and quickly drawn.
const PICTURE: Size = Size::new(640, 360);

/// Pictures until the bars are where they were.
const LENGTH: i64 = 600;

/// The controls go with the pointer.
const REST: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug)]
enum Message {
    /// A buffer has this picture.
    Drawn(Buffer, i64),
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
    painter: Sender<(Buffer, i64)>,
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
            self.painter.send((buffer, self.next)).unwrap_or_default();
            self.next = self.next.saturating_add(1).checked_rem(LENGTH).unwrap_or(0);
        }
    }

    fn heard(&mut self, news: FilmNews) {
        match news {
            // The bars are always as large.
            FilmNews::Room(_) => return,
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
        let line = format!(
            "{shown} shown, {refused} refused, {middle} us between them, {longest} at most"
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
            Message::Drawn(buffer, picture) => {
                let showing = Showing { buffer, size: PICTURE, not_before: None };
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
fn paint(buffers: &Buffers, orders: &Receiver<(Buffer, i64)>, proxy: &Proxy<Message>) {
    let width = i64::from(PICTURE.w());
    for (buffer, picture) in orders {
        let row = (0..width).flat_map(|x| {
            let bar = x.saturating_add(picture.saturating_mul(4)).checked_div(40).unwrap_or(0);
            let light = if bar & 1 == 0 { 0xd0 } else { 0x30 };
            [light, light / 2, 0xff_u8.saturating_sub(light), 0]
        });
        let row: Vec<u8> = row.collect();
        let rows = row.repeat(usize::try_from(PICTURE.h()).unwrap_or(0));
        let written = buffers
            .file(buffer)
            .try_clone_to_owned()
            .and_then(|file| File::from(file).write_all_at(&rows, 0));
        if written.is_err() || proxy.send(Message::Drawn(buffer, picture)).is_err() {
            return;
        }
    }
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
    let mut player = Player {
        window,
        surface,
        shuttle,
        controls,
        pause,
        painter,
        free: Buffer::ALL.to_vec(),
        next: 0,
        is_paused: false,
        shown: Vec::new(),
        refused: 0,
    };
    player.go_on();
    player.go_on();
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
