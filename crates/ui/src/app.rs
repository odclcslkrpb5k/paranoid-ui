//! The loop between a window and an application.

use std::fmt;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsFd;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use paranoid_ui_base::{Canvas, CanvasError, Image, Size};
use paranoid_ui_x11::{
    Display, Error as WindowError, Incoming, Options as WindowOptions, Popup, Side, WindowId,
};

use crate::clipboard::ClipboardAsk;
use crate::fonts::{Fonts, FontsError};
use crate::menu::PopupId;
use crate::theme::{CLASSIC, Theme};
use crate::tree::UiError;
use crate::ui::Ui;

/// Events taken between two frames, so that a flood of them cannot keep the window from drawing.
const EVENTS_PER_FRAME: usize = 256;

/// An application: its state, and what each message does to it.
pub trait App {
    /// What a click or another thread can ask for. Usually an enum.
    type Message: Clone + 'static;

    /// Handles one message.
    ///
    /// # Errors
    /// An error ends the program: `run` returns it.
    fn update(&mut self, ui: &mut Ui<Self::Message>, message: Self::Message)
    -> Result<(), UiError>;
}

/// How an application's window opens.
#[derive(Clone, Debug)]
pub struct Options {
    pub title: String,
    /// The application's name for the window manager (`WM_CLASS`), as in its desktop file.
    pub class: String,
    /// The first size; at least everything's natural size, which is also the smallest.
    pub size: Size,
    pub font: String,
    /// Text size in pixels per em. 13 is 10 points at 96 dots per inch.
    pub font_pixels: u16,
    /// `theme::CLASSIC`, unless the application has its own.
    pub theme: Theme,
    /// For the task bar.
    pub icon: Option<Image>,
}

impl Options {
    #[must_use]
    pub fn new(title: impl Into<String>, class: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            class: class.into(),
            size: Size::default(),
            font: String::from("sans-serif"),
            font_pixels: 13,
            theme: CLASSIC,
            icon: None,
        }
    }
}

#[derive(Debug)]
pub enum RunError {
    Fonts(FontsError),
    Ui(UiError),
    /// The window system could not be reached, refused something or was lost.
    Window(Box<dyn std::error::Error + Send + Sync>),
    Canvas(CanvasError),
    /// The pipe that wakes the window could not be made or read.
    Wake(std::io::Error),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fonts(why) => why.fmt(f),
            Self::Ui(why) => why.fmt(f),
            Self::Window(why) => why.fmt(f),
            Self::Canvas(why) => why.fmt(f),
            Self::Wake(why) => write!(f, "cannot wake the window: {why}"),
        }
    }
}

impl std::error::Error for RunError {}

macro_rules! run_error {
    ($($variant:ident($type:ty)),*) => {$(
        impl From<$type> for RunError {
            fn from(why: $type) -> Self {
                Self::$variant(why)
            }
        }
    )*};
}
run_error!(Fonts(FontsError), Ui(UiError), Canvas(CanvasError));

impl From<WindowError> for RunError {
    fn from(why: WindowError) -> Self {
        Self::Window(Box::new(why))
    }
}

/// Sends messages to the window from other threads. Work that waits, on a file or the network,
/// belongs on a thread that has one of these.
pub struct Proxy<M> {
    messages: Sender<M>,
    wake: Arc<UnixStream>,
}

impl<M> Clone for Proxy<M> {
    fn clone(&self) -> Self {
        Self { messages: self.messages.clone(), wake: Arc::clone(&self.wake) }
    }
}

impl<M> fmt::Debug for Proxy<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Proxy")
    }
}

/// The window has closed. It holds the message that was not delivered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed<M>(pub M);

impl<M> Proxy<M> {
    /// Hands the application a message, as a click would.
    ///
    /// # Errors
    /// When the window has closed. The thread should end.
    pub fn send(&self, message: M) -> Result<(), Closed<M>> {
        self.messages.send(message).map_err(|back| Closed(back.0))?;
        // A full pipe means that the window has not woken since the last byte: it will. A closed
        // one means that it is ending, which the next `send` reports.
        match (&*self.wake).write(&[0]) {
            Ok(_) | Err(_) => Ok(()),
        }
    }
}

/// The popups on the screen, for those that `Ui` says there should be.
#[derive(Default)]
struct Popups(Vec<(PopupId, WindowId, Canvas)>);

impl Popups {
    fn id(&self, window: WindowId) -> Option<PopupId> {
        self.0.iter().find(|popup| popup.1 == window).map(|popup| popup.0)
    }

    /// Opens and closes popups until they are what `ui` wants, and draws them.
    fn show<M: Clone + 'static>(
        &mut self,
        display: &mut Display,
        main: WindowId,
        ui: &mut Ui<M>,
    ) -> Result<(), RunError> {
        let plans = ui.popups();
        // The innermost first: a popup never outlives the one it belongs to.
        while let Some(&(id, window, _)) = self.0.last() {
            if plans.iter().any(|plan| plan.id == id) {
                break;
            }
            display.close(window)?;
            self.0.pop();
        }
        for plan in plans {
            if self.0.iter().any(|popup| popup.0 == plan.id) {
                continue;
            }
            let find = |id| self.0.iter().find(|popup| popup.0 == id).map(|popup| popup.1);
            let parent = plan.parent.map_or(Some(main), find).unwrap_or(main);
            let opens = if plan.beside { Side::Beside } else { Side::Below };
            let popup = Popup { parent, anchor: plan.anchor, side: opens, size: plan.size };
            let Some(window) = display.open_popup(&popup)? else {
                // Another program holds the mouse or keyboard: there can be no menu now.
                ui.dismiss_menu();
                return Ok(());
            };
            let size = display.size(window);
            ui.popup_resized(plan.id, size);
            self.0.push((plan.id, window, Canvas::new(size)?));
        }
        for (id, window, canvas) in &mut self.0 {
            if display.ready(*window) {
                if canvas.size() != display.size(*window) {
                    *canvas = Canvas::new(display.size(*window))?;
                }
                let damage = ui.paint_popup(*id, canvas);
                display.present(*window, canvas, damage)?;
            }
        }
        Ok(())
    }
}

/// Opens a window, lets `build` fill it, and runs until it closes.
///
/// # Errors
/// When the window cannot be opened or is lost, no font is found, or `build` or `update` fails.
pub fn run<A: App>(
    options: Options,
    build: impl FnOnce(&mut Ui<A::Message>, Proxy<A::Message>) -> Result<A, UiError>,
) -> Result<(), RunError> {
    let fonts = Fonts::system(&options.font, options.font_pixels)?;
    let mut ui = Ui::with_theme(fonts, options.theme)?;
    let (wake, woken) = UnixStream::pair().map_err(RunError::Wake)?;
    for end in [&wake, &woken] {
        end.set_nonblocking(true).map_err(RunError::Wake)?;
    }
    let (messages, inbox) = channel();
    let proxy = Proxy { messages, wake: Arc::new(wake) };
    // One proxy lives as long as the loop, so that the pipe never reads as closed.
    let mut app = build(&mut ui, proxy.clone())?;
    let min_size = ui.natural_size();
    let Options { title, class, size, icon, .. } = options;
    let mut display = Display::connect(None)?;
    let main = display.open(&WindowOptions { title, class, size, min_size, icon })?;
    let mut canvas = Canvas::new(display.size(main))?;
    let mut popups = Popups::default();
    let mut smallest = min_size;
    let mut last = Instant::now();
    loop {
        // Before the inbox is read: a message sent after that leaves a byte to wake for.
        drain(&woken)?;
        let now = Instant::now();
        ui.advance(now.saturating_duration_since(last));
        last = now;
        handle_messages(&mut app, &mut ui)?;
        take_events(&mut display, main, &mut popups, &mut app, &mut ui)?;
        let messages_left = take_inbox(&mut app, &mut ui, &inbox)?;
        if ui.quitting() {
            return Ok(());
        }
        if let Some(title) = ui.take_title() {
            display.set_title(main, &title)?;
        }
        if ui.take_bell() {
            display.bell()?;
        }
        ask_clipboard(&mut display, &mut ui)?;
        // Until the server has read the last frame, changes gather for the next one.
        if display.ready(main) {
            let size = display.size(main);
            if canvas.size() != size {
                canvas = Canvas::new(size)?;
            }
            ui.layout(size);
            let damage = ui.paint(&mut canvas);
            display.present(main, &canvas, damage)?;
            let natural = ui.natural_size();
            if natural != smallest {
                smallest = natural;
                display.set_min_size(main, natural)?;
            }
        }
        popups.show(&mut display, main, &mut ui)?;
        // Asking the server something may have brought events, which would not end `wait`. What they
        // changed is still to be drawn, so there is no sleeping after any. A layout may have sent
        // messages, too.
        let came = take_events(&mut display, main, &mut popups, &mut app, &mut ui)?;
        if came == 0 && !messages_left && !ui.has_work() {
            display.wait(woken.as_fd(), ui.next_due())?;
        }
    }
}

fn ask_clipboard<M: Clone + 'static>(
    display: &mut Display,
    ui: &mut Ui<M>,
) -> Result<(), WindowError> {
    for ask in ui.take_clipboard_asks() {
        match ask {
            ClipboardAsk::Offer(selection, offer) => display.offer(selection, offer)?,
            ClipboardAsk::Read(number, selection, want) => {
                display.read(number, selection, want)?;
            }
        }
    }
    Ok(())
}

/// Feeds what arrived to the widgets, and the messages of each event to the application before the
/// next: a button that one click disables is disabled for the second. Returns how many there were.
fn take_events<A: App>(
    display: &mut Display,
    main: WindowId,
    popups: &mut Popups,
    app: &mut A,
    ui: &mut Ui<A::Message>,
) -> Result<usize, RunError> {
    for count in 0..EVENTS_PER_FRAME {
        match display.next_incoming()? {
            None => return Ok(count),
            Some(Incoming::Read(number, got)) => ui.clipboard_answer(number, got),
            Some(Incoming::Window(window, event)) if window == main => ui.event(event),
            Some(Incoming::Window(window, event)) => {
                if let Some(id) = popups.id(window) {
                    ui.popup_event(id, event);
                }
            }
        }
        handle_messages(app, ui)?;
        if ui.quitting() {
            break;
        }
    }
    Ok(EVENTS_PER_FRAME)
}

/// Empties the pipe that wakes the window. The messages themselves are in the channel.
fn drain(mut woken: &UnixStream) -> Result<(), RunError> {
    let mut bytes = [0; 256];
    loop {
        match woken.read(&mut bytes) {
            Ok(0) => return Ok(()),
            Ok(_) => {}
            Err(why) if why.kind() == ErrorKind::Interrupted => {}
            Err(why) if why.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(why) => return Err(RunError::Wake(why)),
        }
    }
}

/// Hands the application what the widgets sent.
fn handle_messages<A: App>(app: &mut A, ui: &mut Ui<A::Message>) -> Result<(), UiError> {
    for message in ui.take_messages() {
        if !ui.quitting() {
            app.update(ui, message)?;
        }
    }
    Ok(())
}

/// Hands the application what other threads sent. True when there may be more.
fn take_inbox<A: App>(
    app: &mut A,
    ui: &mut Ui<A::Message>,
    inbox: &Receiver<A::Message>,
) -> Result<bool, UiError> {
    for _ in 0..EVENTS_PER_FRAME {
        let Ok(message) = inbox.try_recv() else {
            return Ok(false);
        };
        if ui.quitting() {
            return Ok(false);
        }
        app.update(ui, message)?;
    }
    Ok(true)
}
