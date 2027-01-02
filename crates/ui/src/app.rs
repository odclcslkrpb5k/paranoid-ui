//! The loop between a program and the window system.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use paranoid_ui_base::{
    Canvas, CanvasError, Desktop, DragEnd, Event, Got, Image, Point, Rect, Size,
};
use paranoid_ui_guest::{Place, Question, Said, Text};
use paranoid_ui_x11::{
    Asked, Display, DragNews, Error as WindowError, Incoming, Options as WindowOptions, Popup,
    Side, TrayLook, WindowId as Shown,
};

use crate::clipboard::ClipboardAsk;
use crate::drag::DragPlan;
use crate::embed::{button_from, held_from, key_from, size_of, written_of};
use crate::fonts::{FontChoice, Fonts, FontsError};
use crate::input_method::typing::{Next, Typing};
use crate::launch::{Launch, given_token};
use crate::menu::PopupId;
use crate::program::{App, Leave, Moment, Opening, Order, Program, WindowId, Writing};
use crate::served::{Input, Served, Work, farewell};
use crate::surface::Showing;
use crate::theme::{CLASSIC, Theme};
use crate::tray::TrayPlan;
use crate::tree::UiError;
use crate::ui::{FrameNews, Ui};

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
    /// `None` while the window rests: it is as large as the window, and only what changed is drawn.
    canvas: Option<Canvas>,
    /// The size asked for, for a window the user cannot resize.
    fixed: Option<Size>,
    smallest: Size,
    /// The window has not been told that the server has read its last frame.
    is_unread: bool,
    /// The display knows of a film in it.
    has_film: bool,
    popups: Popups,
}

/// The menus of a window or of the icon in the tray, outermost first, or its tip.
#[derive(Default)]
struct Popups(Vec<(PopupId, Shown, Canvas)>);

/// Everything on the screen.
struct Screen {
    display: Display,
    class: String,
    icon: Option<Image>,
    /// The application's own font, and the one in use.
    font: Option<FontChoice>,
    chosen: FontChoice,
    frames: BTreeMap<WindowId, Frame>,
    /// The icon in the tray, once a panel shows it, with its menus.
    tray: Option<(Shown, Popups)>,
    /// The windows that wait for the clipboard, by the number their question got here.
    reads: BTreeMap<u64, (WindowId, u64)>,
    last_read: u64,
    /// What follows the pointer in a drag, with whether it has to be drawn.
    dragged: Option<(Shown, Canvas, bool)>,
    /// Tokens for the program, by the number it asked under.
    /// Set by the thread that checks the fonts, when they are others now.
    fonts_changed: Arc<AtomicBool>,
    tokens: Vec<(u64, String)>,
    typing: Typing,
    /// The hosts that show windows of ours.
    served: BTreeMap<u64, Served>,
}

impl Screen {
    fn shown(&self, id: WindowId) -> Option<Shown> {
        self.frames.get(&id).map(|frame| frame.shown)
    }

    /// The host that shows this window.
    fn host_of(&mut self, id: WindowId) -> Option<&mut Served> {
        self.served.values_mut().find(|served| served.window == Some(id))
    }

    /// What a dialog of this window is above: the window, or that of its host.
    fn above(&self, id: WindowId) -> Option<Shown> {
        let host = || self.served.values().find(|served| served.window == Some(id));
        self.shown(id).or_else(|| Shown::named(host()?.above()))
    }

    /// Does what the program ordered.
    fn obey(&mut self, order: Order) -> Result<(), RunError> {
        match order {
            Order::Open(id, opening) => self.open(id, opening)?,
            Order::Close(id) => {
                if let Some(served) = self.host_of(id) {
                    served.closed();
                }
                if let Some(frame) = self.frames.remove(&id) {
                    frame.popups.close(&mut self.display)?;
                    self.display.close(frame.shown)?;
                }
            }
            Order::Orphan(id) => {
                if let Some(shown) = self.shown(id) {
                    self.display.orphan(shown)?;
                }
            }
            Order::Raise(id, moment) => {
                if let Some(served) = self.host_of(id) {
                    served.say(Said::BringForward { token: Text::default() });
                }
                if let Some(shown) = self.shown(id) {
                    self.display.raise(shown, self.time(moment)?)?;
                }
            }
            Order::Attention(id) => {
                if let Some(shown) = self.shown(id) {
                    self.display.demand_attention(shown)?;
                }
            }
            Order::Serve(number, guest) => {
                self.served.insert(number, Served::new(guest));
            }
            Order::Refuse(number, why) => {
                if let Some(served) = self.served.get_mut(&number) {
                    served.say(match why {
                        Some(why) => Said::Refused { why: Text::cut(&why) },
                        None => Said::Elsewhere {},
                    });
                }
            }
            Order::Tell(id, news) => {
                if let Some(served) = self.host_of(id) {
                    served.tell(news);
                }
            }
            Order::OpenOther(id, ask, file) => {
                if let Some(served) = self.host_of(id) {
                    served.say(file.to_host(ask));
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
            Order::Drag(id, number, DragPlan { formats, actions, picture, is_fine_anywhere }) => {
                // A window that is gone drags nothing, which the display then says.
                let origin = self.shown(id).unwrap_or_default();
                let size = picture.as_ref().map_or_else(Size::default, Canvas::size);
                let panel = self.display.drag(number, origin, &formats, &actions, size)?;
                if is_fine_anywhere {
                    self.display.drag_is_fine_anywhere()?;
                }
                self.dragged = panel.zip(picture).map(|(panel, picture)| (panel, picture, true));
            }
            Order::Give(request, bytes) => self.display.give(request, bytes)?,
            Order::Tray(plan) => {
                let class = self.class.clone();
                if plan.is_none()
                    && let Some((_, popups)) = self.tray.take()
                {
                    popups.close(&mut self.display)?;
                }
                let look = plan.map(|plan| {
                    let TrayPlan { title, icons, shapes } = plan;
                    TrayLook { title, class, icons, shapes }
                });
                self.display.set_tray(look)?;
            }
            Order::Launch(number, Launch { starting, announced, moment }) => {
                let starting = announced.then_some(&starting);
                let time = self.time(moment)?;
                let id = self.display.launch(starting, time)?;
                self.tokens.push((number, id));
            }
            Order::NotLaunched(id) => self.display.not_launched(&id)?,
            Order::Appeared(id) => self.display.appeared(&id)?,
        }
        Ok(())
    }

    /// When something was, by the display's clock.
    fn time(&self, moment: Option<Moment>) -> Result<Option<u32>, RunError> {
        Ok(match moment.map(Moment::time) {
            Some(None) => Some(self.display.now()?),
            Some(time) => time,
            None => None,
        })
    }

    /// What there is to see to next, once the keys have been to the input method.
    fn next<M: Clone + 'static>(
        &mut self,
        program: &mut Program<M>,
    ) -> Result<Option<Next>, RunError> {
        let Self { display, typing, frames, .. } = self;
        // Nearly nobody has one, and then nobody asks.
        let writing = if typing.is_wanted() { program.write_spot() } else { Writing::default() };
        typing.aim(writing, |(id, spot)| {
            let frame = frames.get(id);
            let shown = frame.and_then(|frame| match spot.popup() {
                Some(popup) => frame.popups.shown(popup),
                None => Some(frame.shown),
            });
            shown.map_or(Ok(None), |shown| display.on_screen(shown, spot.caret()))
        })?;
        let frame = writing.spot.and_then(|(id, _)| frames.get(&id));
        let is_its = |window: Shown| {
            frame.is_some_and(|frame| frame.shown == window || frame.popups.has(window))
        };
        Ok(typing.next(display, is_its)?)
    }

    /// Draws what follows the pointer.
    fn draw_dragged(&mut self) -> Result<(), RunError> {
        if let Some((panel, picture, is_stale)) = &mut self.dragged
            && *is_stale
            && self.display.ready(*panel)
        {
            self.display.present(*panel, picture, Rect::of(picture.size()))?;
            *is_stale = false;
        }
        Ok(())
    }

    fn window(&self, shown: Shown) -> Option<WindowId> {
        self.frames.iter().find(|(_, frame)| frame.shown == shown).map(|(&id, _)| id)
    }

    /// News of a drag, of this program or another.
    fn drag_news<A: App>(
        &mut self,
        app: &mut A,
        program: &mut Program<A::Message>,
        news: DragNews,
    ) -> Result<(), RunError> {
        match news {
            DragNews::Over(shown, over) => {
                let verdict = match self.window(shown) {
                    Some(id) => program.drag_over(app, id, over)?,
                    None => None,
                };
                self.display.answer_drag(shown, verdict)?;
            }
            DragNews::Left(shown) => {
                if let Some(id) = self.window(shown) {
                    program.drag_left(app, id)?;
                }
            }
            DragNews::Dropped(shown, over) => {
                let moment = Moment::new(self.display.input());
                let read = match self.window(shown) {
                    Some(id) => program
                        .dropped(app, id, &over, Some(moment))?
                        .map(|(number, want)| (id, number, want)),
                    None => None,
                };
                self.last_read = self.last_read.saturating_add(1);
                let Some((id, number, want)) = read else {
                    self.display.take_drop(self.last_read, None)?;
                    return Ok(());
                };
                if self.display.take_drop(self.last_read, Some(want))? {
                    self.reads.insert(self.last_read, (id, number));
                } else {
                    program.clipboard_answer(app, id, number, Got::Nothing)?;
                }
            }
            DragNews::Wanted { drag, request, format, dropped } => {
                program.drag_wanted(app, drag, request, format, dropped)?;
            }
            DragNews::Ended(number, end) => {
                // Letting go is what a new window answers, say. Of a lost one nobody knows how long ago that was.
                let is_new = !matches!(end, DragEnd::Lost { .. });
                let moment = is_new.then(|| Moment::new(self.display.input()));
                program.drag_ended(app, number, end, moment)?;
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
            if let Ok(fonts) = Fonts::remembered(&chosen.family, chosen.size) {
                program.set_fonts(fonts);
                self.check_fonts(program);
            }
            self.chosen = chosen;
        }
    }

    /// Finds out in a while whether the fonts are still those that fontconfig names.
    fn check_fonts<M: Clone + 'static>(&self, program: &Program<M>) {
        let (changed, wake) = (Arc::clone(&self.fonts_changed), program.waker());
        program.typefaces().check(move || {
            changed.store(true, Ordering::Release);
            wake();
        });
    }

    /// Takes the right fonts in place of the remembered ones, if a check has found that they differ.
    fn correct_fonts<M: Clone + 'static>(&self, program: &mut Program<M>) {
        if self.fonts_changed.swap(false, Ordering::Acquire)
            && let Ok(fonts) = Fonts::system(&self.chosen.family, self.chosen.size)
        {
            program.set_fonts(fonts);
        }
    }

    /// Opens a window for what a host has shown until now.
    fn take_home<M: Clone + 'static>(
        &mut self,
        program: &mut Program<M>,
        id: WindowId,
        (title, size): (String, Size),
        (moment, at_pointer): (Option<Moment>, bool),
    ) -> Result<(), RunError> {
        let Some(ui) = program.window(id) else { return Ok(()) };
        ui.expose(Rect::of(size));
        let opening = Opening {
            title,
            size,
            min_size: ui.natural_size(),
            resizable: true,
            parent: None,
            modal: false,
            popup: false,
            fits: true,
            host: None,
            moment,
            at_start: false,
            at_pointer,
        };
        self.open(id, opening)?;
        // Its dialogs were above the host's window.
        if let Some(window) = self.shown(id) {
            for dialog in program.dialogs_of(id).into_iter().filter_map(|id| self.shown(id)) {
                self.display.set_parent(dialog, window)?;
            }
        }
        Ok(())
    }

    fn open(&mut self, id: WindowId, opening: Opening) -> Result<(), RunError> {
        let Opening { title, mut size, min_size, resizable, parent, modal, popup, .. } = opening;
        if let Some(number) = opening.host {
            if let Some(served) = self.served.get_mut(&number) {
                served.open(id, title);
            }
            return Ok(());
        }
        if opening.fits {
            size = self.display.fitting(size)?;
        }
        let shown = self.display.open(&WindowOptions {
            title,
            class: self.class.clone(),
            size,
            min_size,
            icon: self.icon.clone(),
            resizable,
            parent: parent.and_then(|parent| self.above(parent)),
            modal,
            popup,
            at_pointer: opening.at_pointer,
            asked: match self.time(opening.moment)? {
                Some(time) => Asked::Input(time),
                None if opening.at_start => Asked::Start,
                None => Asked::Nobody,
            },
        })?;
        let fixed = (!resizable).then_some(size);
        let frame = Frame {
            shown,
            canvas: None,
            fixed,
            smallest: min_size,
            is_unread: false,
            has_film: false,
            popups: Popups::default(),
        };
        self.frames.insert(id, frame);
        Ok(())
    }

    /// Draws what changed in a window and its menus.
    fn draw<M: Clone + 'static>(&mut self, id: WindowId, ui: &mut Ui<M>) -> Result<(), RunError> {
        let (display, Some(frame)) = (&mut self.display, self.frames.get_mut(&id)) else {
            return Ok(());
        };
        if ui.window_name.is_empty() {
            ui.window_name = frame.shown.name();
        }
        if let Some(title) = ui.take_title() {
            display.set_title(frame.shown, &title)?;
        }
        if let Some(fullscreen) = ui.take_fullscreen() {
            display.set_fullscreen(frame.shown, fullscreen)?;
        }
        if ui.take_bell() {
            display.bell()?;
        }
        let natural = ui.natural_size();
        if natural != frame.smallest {
            frame.smallest = natural;
            display.set_sizes(frame.shown, natural, frame.fixed.map(|fixed| fixed.max(natural)))?;
        }
        display.set_pointer(frame.shown, ui.pointer_shape())?;
        if frame.is_unread
            && let Some(at) = display.read_at(frame.shown)
        {
            frame.is_unread = false;
            ui.framed(FrameNews::Read { at });
        }
        // Until the server has read the last frame, changes gather for the next one.
        if display.ready(frame.shown) {
            let begun = Instant::now();
            let size = display.size(frame.shown);
            ui.layout(size);
            // Before anything is drawn: that must not be over the film.
            let film = ui.film();
            if film.is_some() || frame.has_film {
                frame.has_film = film.is_some();
                let film = film.as_ref().map(|film| (&film.buffers, film.room.clone()));
                display.set_film(frame.shown, film)?;
            }
            if let Some(verdict) = ui.drag_again() {
                display.answer_drag(frame.shown, verdict)?;
            }
            if !ui.damage(size).is_empty() {
                let old = frame.canvas.take().filter(|canvas| canvas.size() == size);
                let mut canvas = old.map_or_else(|| Canvas::new(size), Ok)?;
                let damage = ui.paint(&mut canvas);
                display.present(frame.shown, &canvas, damage)?;
                frame.canvas = Some(canvas);
                frame.is_unread = true;
                let at = Instant::now();
                let spent = at.saturating_duration_since(begun);
                ui.framed(FrameNews::Sent { at, spent });
            } else if !display.in_use(frame.shown) {
                frame.canvas = None;
            }
        }
        if frame.has_film {
            for Showing { buffer, size, not_before } in ui.take_film() {
                display.show_film(frame.shown, (buffer, size), not_before)?;
            }
        }
        frame.popups.show(frame.shown, display, ui)
    }

    /// Whether the server has read a frame since `draw`, so that the next can be drawn.
    fn was_read(&self) -> bool {
        let is_news =
            |frame: &Frame| frame.is_unread && self.display.read_at(frame.shown).is_some();
        self.frames.values().any(is_news)
    }

    /// Follows the icon in the tray, which comes and goes with the panel, and shows its menu.
    fn draw_tray<M: Clone + 'static>(&mut self, ui: Option<&mut Ui<M>>) -> Result<(), RunError> {
        let now = self.display.tray();
        let Some(ui) = ui else {
            return Ok(());
        };
        let shown = now.map(|(shown, _)| shown);
        if self.tray.as_ref().map(|tray| tray.0) != shown {
            // What was open by the old one is not to come back by the new.
            ui.dismiss_menu();
            ui.tip_left();
            if let Some((_, popups)) = self.tray.take() {
                popups.close(&mut self.display)?;
            }
            self.tray = shown.map(|shown| (shown, Popups::default()));
        }
        if let (Some((shown, size)), Some((_, popups))) = (now, &mut self.tray) {
            ui.layout(size);
            popups.show(shown, &mut self.display, ui)?;
        }
        Ok(())
    }
}

impl Popups {
    fn shown(&self, id: PopupId) -> Option<Shown> {
        self.0.iter().find(|popup| popup.0 == id).map(|popup| popup.1)
    }

    fn has(&self, shown: Shown) -> bool {
        self.0.iter().any(|popup| popup.1 == shown)
    }

    fn close(self, display: &mut Display) -> Result<(), RunError> {
        for (_, popup, _) in self.0.into_iter().rev() {
            display.close(popup)?;
        }
        Ok(())
    }

    /// Opens and closes popups until they are what `ui` wants, and draws them.
    fn show<M: Clone + 'static>(
        &mut self,
        shown: Shown,
        display: &mut Display,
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
            let parent = plan.parent.map_or(Some(shown), find).unwrap_or(shown);
            let opens = if plan.beside { Side::Beside } else { Side::Below };
            let popup = Popup {
                parent,
                anchor: plan.anchor,
                side: opens,
                is_tip: plan.is_tip,
                size: plan.size,
            };
            let Some(window) = display.open_popup(&popup)? else {
                // Another program holds the mouse or keyboard: there can be no menu now. Or the panel is gone, and the tray
                // with it.
                ui.dismiss_menu();
                ui.hide_tip();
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
    if let Some(id) = given_token() {
        display.started_with(&id);
    }
    let desktop = display.desktop()?;
    let chosen = font.clone().unwrap_or_else(|| FontChoice::of_desktop(&desktop));
    let fonts = Fonts::remembered(&chosen.family, chosen.size)?;
    let mut program = Program::new(fonts, theme).map_err(RunError::Wake)?;
    program.set_desktop(&desktop);
    let mut screen = Screen {
        display,
        font,
        chosen,
        class,
        icon,
        frames: BTreeMap::new(),
        tray: None,
        reads: BTreeMap::new(),
        last_read: 0,
        dragged: None,
        fonts_changed: Arc::default(),
        tokens: Vec::new(),
        typing: Typing::new(&desktop, program.waker()),
        served: BTreeMap::new(),
    };
    let mut app = start(&mut program)?;
    program.settle(&mut app, None)?;
    let mut last = Instant::now();
    screen.check_fonts(&program);
    loop {
        // Before anything is asked: what is sent after that leaves a byte to wake for.
        program.drain().map_err(RunError::Wake)?;
        screen.correct_fonts(&mut program);
        let was_held = program.is_held();
        let now = Instant::now();
        program.advance(&mut app, now.saturating_duration_since(last))?;
        last = now;
        take_events(&mut screen, &mut app, &mut program)?;
        program.hear_embeds(&mut app)?;
        hear_hosts(&mut screen, &mut app, &mut program)?;
        let messages_left = program.take_inbox(&mut app)?;
        if program.quitting() {
            farewell(screen.served.values_mut());
            return Ok(());
        }
        for order in program.take_orders() {
            screen.obey(order)?;
        }
        // Whoever started us waits for a window, but there may be none.
        screen.display.started()?;
        for (number, token) in std::mem::take(&mut screen.tokens) {
            program.launched(&mut app, number, token)?;
        }
        if !was_held && !messages_left && !program.is_held() {
            return Ok(());
        }
        for id in program.windows() {
            if let Some(ui) = program.window(id) {
                screen.draw(id, ui)?;
            }
        }
        answer_hosts(&mut screen, &mut program);
        screen.draw_tray(program.tray())?;
        screen.draw_dragged()?;
        // A layout may have sent messages, and a frame. What they change is still to be drawn.
        let was_told = program.has_messages();
        program.settle(&mut app, None)?;
        // Asking the server something may have brought events, which would not end `wait`. What they
        // changed is still to be drawn, so there is no sleeping after any.
        let came = take_events(&mut screen, &mut app, &mut program)?;
        let is_done = !was_told && !screen.was_read() && !messages_left && !program.has_orders();
        if came == 0 && is_done && program.is_held() && !program.quitting() {
            let due = program.next_due().into_iter().chain(screen.typing.due(Instant::now()));
            let lines = program.lines().into_iter();
            let lines = lines.chain(screen.served.values().filter_map(Served::line));
            screen.display.wait(program.woken(), &lines.collect::<Vec<_>>(), due.min())?;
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
        let incoming = match screen.next(program)? {
            None => return Ok(count),
            Some(Next::Written(what)) => {
                program.write(app, Some(what))?;
                continue;
            }
            Some(Next::Ended) => {
                program.write(app, None)?;
                continue;
            }
            Some(Next::Incoming(incoming)) => incoming,
        };
        match incoming {
            // Those are asked about one at a time.
            Incoming::Key(..) => {}
            Incoming::Desktop(desktop) => screen.follow(program, &desktop),
            Incoming::Film(shown, news) => {
                if let Some(id) = screen.window(shown) {
                    program.film_news(app, id, news)?;
                }
            }
            Incoming::Drag(news) => screen.drag_news(app, program, news)?,
            Incoming::Read(number, got) => {
                if let Some((id, number)) = screen.reads.remove(&number) {
                    program.clipboard_answer(app, id, number, got)?;
                }
            }
            Incoming::Window(shown, event) => {
                if let Some((panel, _, is_stale)) = &mut screen.dragged
                    && *panel == shown
                {
                    *is_stale |= matches!(event, Event::Exposed(_));
                    continue;
                }
                let is_input = matches!(
                    event,
                    Event::Key(..)
                        | Event::Pressed(..)
                        | Event::Released(..)
                        | Event::Wheel(..)
                        | Event::WheelAside(..)
                );
                let moment = is_input.then(|| Moment::new(screen.display.input()));
                let find = |popups: &Popups| {
                    popups.0.iter().find(|popup| popup.1 == shown).map(|popup| popup.0)
                };
                if let Some((icon, size)) = screen.display.tray()
                    && icon == shown
                {
                    program.tray_event(app, event, size, moment)?;
                    continue;
                }
                if let Some(popup) = screen.tray.as_ref().and_then(|(_, popups)| find(popups)) {
                    program.tray_popup_event(app, popup, event, moment)?;
                    continue;
                }
                let frame = screen.frames.iter().find_map(|(&id, frame)| {
                    let popup = find(&frame.popups);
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

/// Hears one question of each host, and does what it is about. The answer is given once all is drawn.
fn hear_hosts<A: App>(
    screen: &mut Screen,
    app: &mut A,
    program: &mut Program<A::Message>,
) -> Result<(), RunError> {
    for number in screen.served.keys().copied().collect::<Vec<_>>() {
        if program.quitting() {
            return Ok(());
        }
        let Some(served) = screen.served.get_mut(&number) else { continue };
        let (work, window) = (served.hear(number), served.window);
        match work {
            Work::Nothing => {}
            Work::Show(asked) => program.view_asked(app, asked)?,
            Work::Input(input) => {
                let Some(id) = window else { continue };
                let used = hear_input(app, program, id, input)?;
                if let Some(served) = screen.served.get_mut(&number) {
                    served.used = used;
                }
            }
            Work::MayClose => {
                if let Some(id) = window {
                    program.host_closes(app, id)?;
                }
            }
            Work::Opened(ask, is_open) => program.host_opened(app, ask, is_open)?,
            Work::GoOn => {
                if let Some(id) = window {
                    program.set_leave(id, Leave::No);
                }
            }
            Work::MoveTo(line) => {
                let moved = window.and_then(|id| program.host_moves(id, number));
                if let Some((new, served)) = moved.zip(screen.served.get_mut(&number)) {
                    let served = served.moved_to(line);
                    screen.served.insert(new, served);
                }
                program.settle(app, None)?;
            }
            Work::GoHome(token) => {
                let (Some(id), Some(served)) = (window, screen.served.get_mut(&number)) else {
                    continue;
                };
                let look = (served.title().to_owned(), served.size());
                served.left();
                let moment = program.comes_home(app, id, &token)?;
                screen.take_home(program, id, look, (moment, true))?;
            }
            Work::Close | Work::Lost => {
                let Some(served) = screen.served.remove(&number) else { continue };
                program.host_gone(number);
                let Some(id) = window else { continue };
                if program.host_ended(app, id, matches!(work, Work::Close))? {
                    let look = (served.title().to_owned(), served.size());
                    screen.take_home(program, id, look, (None, false))?;
                }
            }
        }
    }
    Ok(())
}

/// Gives a window what a host says of the user. False if it had no use for a key or a button at the side of the mouse.
fn hear_input<A: App>(
    app: &mut A,
    program: &mut Program<A::Message>,
    id: WindowId,
    input: Input,
) -> Result<bool, RunError> {
    let now = Some(Moment::JUST_NOW);
    let point = |place: Place| Point::new(place.x, place.y);
    let (popup, question) = match input {
        Input::Question(question) => (None, question),
        Input::Popup(popup, question) => (Some(popup), question),
    };
    if let Some(written) = written_of(&question) {
        program.write_hosted(app, id, written)?;
        return Ok(true);
    }
    if let Some(ui) = program.window(id) {
        ui.was_unused = false;
    }
    let mut events = Vec::new();
    match question {
        Question::Key { key, held, repeats } => {
            events.push(Event::KeyDown(None));
            events.extend(repeats.then_some(Event::KeyRepeats));
            events.push(Event::Key(key_from(key), held_from(held)));
        }
        Question::Press { place, button, held, time, .. } => {
            events.push(Event::Pressed(point(place), button_from(button), held_from(held), time));
        }
        Question::Release { place, button, .. } => {
            events.push(Event::Released(point(place), button_from(button)));
        }
        Question::Move { place, .. } => events.push(Event::PointerMoved(point(place))),
        Question::Leave { .. } => events.push(Event::PointerLeft),
        Question::Wheel { place, across, down, held, fingers, .. } => {
            let (at, held) = (point(place), held_from(held));
            events.push(Event::Fingers(fingers));
            events.extend((down != 0).then_some(Event::Wheel(at, down, held)));
            events.extend((across != 0).then_some(Event::WheelAside(at, across, held)));
        }
        Question::Focus { has_keyboard, is_window_active } => {
            events.push(Event::Active(has_keyboard && is_window_active));
        }
        Question::Cancel {} => {
            if let Some(ui) = program.window(id) {
                ui.end_presses();
            }
        }
        Question::Popup { width, height, .. } => {
            if let Some((ui, popup)) = program.window(id).zip(popup) {
                ui.popup_resized(popup, size_of(width, height));
            }
        }
        Question::PopupGone { .. } => {
            if let Some(ui) = program.window(id) {
                ui.dismiss_menu();
                ui.hide_tip();
            }
        }
        // `Served` has seen to these.
        Question::Hello { .. }
        | Question::Open { .. }
        | Question::Room { .. }
        | Question::Seen { .. }
        | Question::Composing { .. }
        | Question::Written { .. }
        | Question::Speak {}
        | Question::Opened { .. }
        | Question::Token { .. }
        | Question::MayClose { .. }
        | Question::GoOn {}
        | Question::Close {}
        | Question::MoveTo {}
        | Question::GoHome { .. }
        | Question::Who { .. } => {}
    }
    for event in events {
        match popup {
            Some(popup) => program.popup_event(app, id, popup, event, now)?,
            None => program.event(app, id, event, now)?,
        }
    }
    program.settle(app, None)?;
    Ok(!program.window(id).is_some_and(|ui| ui.was_unused))
}

/// Draws the windows that hosts show, and answers what they asked.
fn answer_hosts<M: Clone + 'static>(screen: &mut Screen, program: &mut Program<M>) {
    let count = |count: usize| u32::try_from(count).unwrap_or(u32::MAX);
    let all = program.windows().len();
    let unsaved = screen.served.values().filter(|served| served.is_unsaved).count();
    for served in screen.served.values_mut() {
        let others = (
            count(all.saturating_sub(usize::from(served.window.is_some()))),
            count(unsaved.saturating_sub(usize::from(served.is_unsaved))),
        );
        served.answer_close(served.window.map_or(Leave::Allowed, |id| program.leave(id)));
        let ui = served.window.and_then(|id| program.window(id));
        served.show(ui, others);
    }
}
