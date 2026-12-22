//! The loop between a program and the window system.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Instant;

use paranoid_ui_base::{Canvas, CanvasError, Desktop, Event, Image, Size};
use paranoid_ui_x11::{
    Asked, Display, Error as WindowError, Incoming, Options as WindowOptions, Popup, Side,
    WindowId as Shown,
};

use crate::clipboard::ClipboardAsk;
use crate::fonts::{FontChoice, Fonts, FontsError};
use crate::menu::PopupId;
use crate::program::{App, Moment, Opening, Order, Program, WindowId};
use crate::theme::{CLASSIC, Theme};
use crate::tree::UiError;
use crate::ui::Ui;

/// Events taken between two frames, so that a flood of them cannot keep the windows from drawing.
const EVENTS_PER_FRAME: usize = 256;

/// What a program is, before it has windows.
#[derive(Clone, Debug)]
pub struct Options {
    /// The application's name for the window manager (`WM_CLASS`), as in its desktop file.
    pub class: String,
    /// Without one, the desktop's font, followed when the user changes it.
    pub font: Option<FontChoice>,
    /// `theme::CLASSIC`, unless the application has its own.
    pub theme: Theme,
    /// For the task bar.
    pub icon: Option<Image>,
}

impl Options {
    #[must_use]
    pub fn new(class: impl Into<String>) -> Self {
        Self { class: class.into(), font: None, theme: CLASSIC, icon: None }
    }
}

#[derive(Debug)]
pub enum RunError {
    Fonts(FontsError),
    Ui(UiError),
    /// The window system could not be reached, refused something or was lost.
    Window(Box<dyn std::error::Error + Send + Sync>),
    Canvas(CanvasError),
    /// The pipe that wakes the program could not be made or read.
    Wake(std::io::Error),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fonts(why) => why.fmt(f),
            Self::Ui(why) => why.fmt(f),
            Self::Window(why) => why.fmt(f),
            Self::Canvas(why) => why.fmt(f),
            Self::Wake(why) => write!(f, "cannot wake the program: {why}"),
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

/// A window on the screen.
struct Frame {
    shown: Shown,
    canvas: Canvas,
    /// The size asked for, for a window the user cannot resize.
    fixed: Option<Size>,
    smallest: Size,
    /// Its menus, outermost first.
    popups: Vec<(PopupId, Shown, Canvas)>,
}

/// Everything on the screen.
struct Screen {
    display: Display,
    class: String,
    icon: Option<Image>,
    /// The application's own font, and the one in use.
    font: Option<FontChoice>,
    chosen: FontChoice,
    frames: BTreeMap<WindowId, Frame>,
    /// The windows that wait for the clipboard, by the number their question got here.
    reads: BTreeMap<u64, (WindowId, u64)>,
    last_read: u64,
}

impl Screen {
    fn shown(&self, id: WindowId) -> Option<Shown> {
        self.frames.get(&id).map(|frame| frame.shown)
    }

    /// Does what the program ordered.
    fn obey(&mut self, order: Order) -> Result<(), RunError> {
        match order {
            Order::Open(id, opening) => self.open(id, opening)?,
            Order::Close(id) => {
                if let Some(frame) = self.frames.remove(&id) {
                    for (_, popup, _) in frame.popups.into_iter().rev() {
                        self.display.close(popup)?;
                    }
                    self.display.close(frame.shown)?;
                }
            }
            Order::Orphan(id) => {
                if let Some(shown) = self.shown(id) {
                    self.display.orphan(shown)?;
                }
            }
            Order::Raise(id, moment) => {
                if let Some(shown) = self.shown(id) {
                    self.display.raise(shown, moment.map(Moment::time))?;
                }
            }
            Order::Attention(id) => {
                if let Some(shown) = self.shown(id) {
                    self.display.demand_attention(shown)?;
                }
            }
            Order::Clipboard(_, ClipboardAsk::Offer(selection, offer)) => {
                self.display.offer(selection, offer)?;
            }
            Order::Clipboard(id, ClipboardAsk::Read(number, selection, want)) => {
                self.last_read = self.last_read.saturating_add(1);
                self.reads.insert(self.last_read, (id, number));
                self.display.read(self.last_read, selection, want)?;
            }
        }
        Ok(())
    }

    /// The user changed the desktop's settings.
    fn follow<M: Clone + 'static>(&mut self, program: &mut Program<M>, desktop: &Desktop) {
        program.set_desktop(desktop);
        let chosen = self.font.clone().unwrap_or_else(|| FontChoice::of_desktop(desktop));
        if chosen != self.chosen {
            // With a font that cannot be had, the program keeps the one it has.
            if let Ok(fonts) = Fonts::system(&chosen.family, chosen.pixels) {
                program.set_fonts(fonts);
            }
            self.chosen = chosen;
        }
    }

    fn open(&mut self, id: WindowId, opening: Opening) -> Result<(), RunError> {
        let Opening { title, size, min_size, resizable, parent, modal, moment, at_start } = opening;
        let shown = self.display.open(&WindowOptions {
            title,
            class: self.class.clone(),
            size,
            min_size,
            icon: self.icon.clone(),
            resizable,
            parent: parent.and_then(|parent| self.shown(parent)),
            modal,
            asked: match moment {
                Some(moment) => Asked::Input(moment.time()),
                None if at_start => Asked::Start,
                None => Asked::Nobody,
            },
        })?;
        let canvas = Canvas::new(self.display.size(shown))?;
        let fixed = (!resizable).then_some(size);
        let frame = Frame { shown, canvas, fixed, smallest: min_size, popups: Vec::new() };
        self.frames.insert(id, frame);
        Ok(())
    }

    /// Draws what changed in a window and its menus.
    fn draw<M: Clone + 'static>(&mut self, id: WindowId, ui: &mut Ui<M>) -> Result<(), RunError> {
        let (display, Some(frame)) = (&mut self.display, self.frames.get_mut(&id)) else {
            return Ok(());
        };
        if let Some(title) = ui.take_title() {
            display.set_title(frame.shown, &title)?;
        }
        if ui.take_bell() {
            display.bell()?;
        }
        let natural = ui.natural_size();
        if natural != frame.smallest {
            frame.smallest = natural;
            display.set_sizes(frame.shown, natural, frame.fixed.map(|fixed| fixed.max(natural)))?;
        }
        // Until the server has read the last frame, changes gather for the next one.
        if display.ready(frame.shown) {
            let size = display.size(frame.shown);
            if frame.canvas.size() != size {
                frame.canvas = Canvas::new(size)?;
            }
            ui.layout(size);
            let damage = ui.paint(&mut frame.canvas);
            display.present(frame.shown, &frame.canvas, damage)?;
        }
        frame.show_popups(display, ui)
    }
}

impl Frame {
    /// Opens and closes popups until they are what `ui` wants, and draws them.
    fn show_popups<M: Clone + 'static>(
        &mut self,
        display: &mut Display,
        ui: &mut Ui<M>,
    ) -> Result<(), RunError> {
        let plans = ui.popups();
        // The innermost first: a popup never outlives the one it belongs to.
        while let Some(&(id, window, _)) = self.popups.last() {
            if plans.iter().any(|plan| plan.id == id) {
                break;
            }
            display.close(window)?;
            self.popups.pop();
        }
        for plan in plans {
            if self.popups.iter().any(|popup| popup.0 == plan.id) {
                continue;
            }
            let find = |id| self.popups.iter().find(|popup| popup.0 == id).map(|popup| popup.1);
            let parent = plan.parent.map_or(Some(self.shown), find).unwrap_or(self.shown);
            let opens = if plan.beside { Side::Beside } else { Side::Below };
            let popup = Popup { parent, anchor: plan.anchor, side: opens, size: plan.size };
            let Some(window) = display.open_popup(&popup)? else {
                // Another program holds the mouse or keyboard: there can be no menu now.
                ui.dismiss_menu();
                return Ok(());
            };
            let size = display.size(window);
            ui.popup_resized(plan.id, size);
            self.popups.push((plan.id, window, Canvas::new(size)?));
        }
        for (id, window, canvas) in &mut self.popups {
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

/// Runs a program: `start` opens its first windows, if it has any. It ends when there is no window
/// and no `KeepAlive`, or at `Program::quit`. The application is dropped before this returns, however
/// it ends.
///
/// # Errors
/// When the window system cannot be reached or is lost, no font is found, or `start` or `update`
/// fails.
pub fn run<A: App>(
    options: Options,
    start: impl FnOnce(&mut Program<A::Message>) -> Result<A, UiError>,
) -> Result<(), RunError> {
    let Options { class, font, theme, icon } = options;
    let mut display = Display::connect(None)?;
    let desktop = display.desktop()?;
    let chosen = font.clone().unwrap_or_else(|| FontChoice::of_desktop(&desktop));
    let fonts = Fonts::system(&chosen.family, chosen.pixels)?;
    let mut program = Program::new(fonts, theme).map_err(RunError::Wake)?;
    program.set_desktop(&desktop);
    let mut screen = Screen {
        display,
        font,
        chosen,
        class,
        icon,
        frames: BTreeMap::new(),
        reads: BTreeMap::new(),
        last_read: 0,
    };
    let mut app = start(&mut program)?;
    program.settle(&mut app, None)?;
    let mut last = Instant::now();
    loop {
        // Before anything is asked: what is sent after that leaves a byte to wake for.
        program.drain().map_err(RunError::Wake)?;
        let was_held = program.is_held();
        let now = Instant::now();
        program.advance(&mut app, now.saturating_duration_since(last))?;
        last = now;
        take_events(&mut screen, &mut app, &mut program)?;
        let messages_left = program.take_inbox(&mut app)?;
        if program.quitting() {
            return Ok(());
        }
        for order in program.take_orders() {
            screen.obey(order)?;
        }
        if !was_held && !messages_left && !program.is_held() {
            return Ok(());
        }
        for id in program.windows() {
            if let Some(ui) = program.window(id) {
                screen.draw(id, ui)?;
            }
        }
        // A layout may have sent messages.
        program.settle(&mut app, None)?;
        // Asking the server something may have brought events, which would not end `wait`. What they
        // changed is still to be drawn, so there is no sleeping after any.
        let came = take_events(&mut screen, &mut app, &mut program)?;
        let is_idle = came == 0 && !messages_left && !program.has_orders() && program.is_held();
        if is_idle && !program.quitting() {
            screen.display.wait(program.woken(), program.next_due())?;
        }
    }
}

/// Feeds what arrived to the program, which has the application handle all that comes of each event
/// before the next: a button that one click disables is disabled for the second. Returns how many
/// there were.
fn take_events<A: App>(
    screen: &mut Screen,
    app: &mut A,
    program: &mut Program<A::Message>,
) -> Result<usize, RunError> {
    for count in 0..EVENTS_PER_FRAME {
        if program.quitting() {
            return Ok(count);
        }
        match screen.display.next_incoming()? {
            None => return Ok(count),
            Some(Incoming::Desktop(desktop)) => screen.follow(program, &desktop),
            Some(Incoming::Read(number, got)) => {
                if let Some((id, number)) = screen.reads.remove(&number) {
                    program.clipboard_answer(app, id, number, got)?;
                }
            }
            Some(Incoming::Window(shown, event)) => {
                let is_input = matches!(
                    event,
                    Event::Key(..) | Event::Pressed(..) | Event::Released(..) | Event::Wheel(..)
                );
                let moment = is_input.then(|| Moment::new(screen.display.input()));
                let frame = screen.frames.iter().find_map(|(&id, frame)| {
                    let popup = frame.popups.iter().find(|popup| popup.1 == shown);
                    let popup = popup.map(|popup| popup.0);
                    (frame.shown == shown || popup.is_some()).then_some((id, popup))
                });
                match frame {
                    Some((id, None)) => program.event(app, id, event, moment)?,
                    Some((id, Some(popup))) => {
                        program.popup_event(app, id, popup, event, moment)?;
                    }
                    None => {}
                }
            }
        }
    }
    Ok(EVENTS_PER_FRAME)
}
