//! The connection, and the windows on it.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

use paranoid_ui_base::{
    Button, Canvas, Desktop, Event, Got, Image, MAX_SIDE, Modifiers, Offer, Point, Rect, Selection,
    Size, Want,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use x11rb::connection::Connection;
use x11rb::protocol::Event as X;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xinput::{
    ConnectionExt as _, Device, EventMask as XiMask, GrabOwner, ModifierInfo, PointerEventFlags,
    XIEventMask,
};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
    CreateWindowAux, EventMask, Gcontext, GrabMode, GrabStatus, Gravity, ImageOrder, KeyButMask,
    NotifyDetail, NotifyMode, PropMode, Screen, Timestamp, VisualClass, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use crate::Error;
use crate::keys::Keymap;
use crate::place::{Side, place};
use crate::selection::Selections;
use crate::settings::Settings;
use crate::surface::{Surface, offset, side};
use crate::wheel::Wheels;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        _NET_WM_PING,
        _NET_WM_NAME,
        _NET_WM_PID,
        _NET_WM_ICON,
        _NET_WM_WINDOW_TYPE,
        _NET_WM_WINDOW_TYPE_DIALOG,
        _NET_WM_STATE,
        _NET_WM_STATE_MODAL,
        _NET_WM_STATE_DEMANDS_ATTENTION,
        _NET_WM_USER_TIME,
        _NET_ACTIVE_WINDOW,
        _NET_WM_WINDOW_TYPE_POPUP_MENU,
        UTF8_STRING,
    }
}

/// One notch of a wheel, in the 120ths that `Event::Wheel` counts.
const STEP: i32 = 120;

/// How a window opens.
#[derive(Clone, Debug)]
pub struct Options {
    pub title: String,
    /// The application's name for the window manager (`WM_CLASS`), as in its desktop file.
    pub class: String,
    pub size: Size,
    pub min_size: Size,
    pub icon: Option<Image>,
    pub resizable: bool,
    /// The window it stays above.
    pub parent: Option<WindowId>,
    /// Its parent takes no input meanwhile.
    pub modal: bool,
    pub asked: Asked,
}

/// Why a window opens, for the window manager to decide whether it gets the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// The program was just started. The window manager knows best what the user did for that.
    Start,
    /// It answers the input at this time, as `Display::input` gave it.
    Input(u32),
    /// No input asked for it: it is not to take the keyboard.
    Nobody,
}

/// How a popup opens: a window with no frame, that holds the mouse and keyboard until it closes.
#[derive(Clone, Copy, Debug)]
pub struct Popup {
    /// The window or popup it belongs to.
    pub parent: WindowId,
    /// What it opens by, in that window.
    pub anchor: Rect,
    pub side: Side,
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WindowId(u32);

/// What arrives.
#[derive(Debug)]
pub enum Incoming {
    Window(WindowId, Event),
    /// The answer to `read` with this token.
    Read(u64, Got),
    /// The user changed the desktop's settings.
    Desktop(Desktop),
}

/// The connection to the X server, with everything on it.
pub struct Display {
    connection: RustConnection,
    root: u32,
    gc: Gcontext,
    depth: u8,
    can_share: bool,
    atoms: Atoms,
    keymap: Keymap,
    windows: BTreeMap<u32, Surface>,
    selections: Selections,
    settings: Settings,
    /// Where fractions of a step come from, if the server can tell.
    wheels: Option<Wheels>,
    /// When the user last did something, by the server's clock.
    input: Timestamp,
    /// Found out, and not yet told.
    ready: VecDeque<Incoming>,
}

impl fmt::Debug for Display {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Display").field("windows", &self.windows).finish_non_exhaustive()
    }
}

impl Display {
    /// Connects to the X server that `name` or else `DISPLAY` names.
    ///
    /// # Errors
    /// When no server answers, or its pixels have a format not known here.
    pub fn connect(name: Option<&str>) -> Result<Self, Error> {
        let (connection, number) = RustConnection::connect(name)?;
        let setup = connection.setup();
        let screen = setup.roots.get(number).ok_or(Error::PixelFormat)?;
        if !supported(setup.image_byte_order, &setup.pixmap_formats, screen) {
            return Err(Error::PixelFormat);
        }
        let (root, depth) = (screen.root, screen.root_depth);
        let gc = connection.generate_id()?;
        // Of the root's depth, so it draws on every window here.
        connection.create_gc(gc, root, &CreateGCAux::new().graphics_exposures(0))?;
        let atoms = Atoms::new(&connection)?.reply()?;
        let keymap = Keymap::load(&connection)?;
        let selections = Selections::new(&connection, root)?;
        let settings = Settings::new(&connection, root, number)?;
        let wheels = find_wheels(&connection);
        let can_share = connection.shm_query_version().is_ok_and(|cookie| {
            cookie.reply().is_ok_and(|v| (v.major_version, v.minor_version) >= (1, 2))
        });
        Ok(Self {
            connection,
            root,
            gc,
            depth,
            can_share,
            atoms,
            keymap,
            windows: BTreeMap::new(),
            selections,
            settings,
            wheels,
            input: CURRENT_TIME,
            ready: VecDeque::new(),
        })
    }

    /// Shows a window.
    ///
    /// # Errors
    /// When the server refuses it or is lost.
    pub fn open(&mut self, options: &Options) -> Result<WindowId, Error> {
        let size = options.size.max(options.min_size).max(Size::new(1, 1));
        let id = self.create(Rect::of(size), false)?;
        self.describe(id, options)?;
        self.connection.map_window(id.0)?;
        self.connection.flush()?;
        Ok(id)
    }

    fn create(&mut self, rect: Rect, is_popup: bool) -> Result<WindowId, Error> {
        let window = self.connection.generate_id()?;
        // No background, and the old pixels stay in the top left corner: the server never paints
        // anything of its own, so resizing does not flicker.
        let look = CreateWindowAux::new()
            .event_mask(input_events() | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY)
            .bit_gravity(Gravity::NORTH_WEST)
            .override_redirect(u32::from(is_popup));
        let (x, y, w, h) = (offset(rect.x()), offset(rect.y()), side(rect.w()), side(rect.h()));
        let class = WindowClass::INPUT_OUTPUT;
        self.connection
            .create_window(0, window, self.root, x, y, w, h, 0, class, 0, &look)?
            .check()?;
        if self.wheels.is_some() {
            // These come in place of the core protocol's.
            let mask = pointer_events() | XIEventMask::ENTER | XIEventMask::DEVICE_CHANGED;
            let masks = [XiMask { deviceid: Device::ALL_MASTER.into(), mask: vec![mask] }];
            self.connection.xinput_xi_select_events(window, &masks)?;
        }
        let drawing = (self.gc, self.depth, self.can_share);
        self.windows.insert(window, Surface::new(window, rect.size(), is_popup, drawing));
        Ok(WindowId(window))
    }

    fn describe(&self, id: WindowId, options: &Options) -> Result<(), Error> {
        let (connection, replace) = (&self.connection, PropMode::REPLACE);
        let protocols = [self.atoms.WM_DELETE_WINDOW, self.atoms._NET_WM_PING];
        let atom = AtomEnum::ATOM;
        connection.change_property32(replace, id.0, self.atoms.WM_PROTOCOLS, atom, &protocols)?;
        // Two strings, each ending in NUL (ICCCM 4.1.2.5); one inside would split them.
        let class = options.class.replace('\0', "");
        let class = format!("{class}\0{class}\0");
        let (name, string) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
        connection.change_property8(replace, id.0, name, string, class.as_bytes())?;
        // The process only means something together with its machine (EWMH, _NET_WM_PID).
        let machine = rustix::system::uname().nodename().to_bytes().to_vec();
        let name = AtomEnum::WM_CLIENT_MACHINE;
        connection.change_property8(replace, id.0, name, string, &machine)?;
        let (name, number) = (self.atoms._NET_WM_PID, AtomEnum::CARDINAL);
        connection.change_property32(replace, id.0, name, number, &[std::process::id()])?;
        if let Some(icon) = &options.icon {
            let side = |side: i32| u32::try_from(side).unwrap_or(0);
            let mut words = vec![side(icon.size().w()), side(icon.size().h())];
            words
                .extend(icon.pixels().iter().map(|&[r, g, b, a]| u32::from_be_bytes([a, r, g, b])));
            let name = self.atoms._NET_WM_ICON;
            connection.change_property32(replace, id.0, name, number, &words)?;
        }
        // 0 says that no input asked for the window (EWMH, _NET_WM_USER_TIME).
        let input = match options.asked {
            Asked::Start => None,
            Asked::Input(time) => Some(time),
            Asked::Nobody => Some(0),
        };
        if let Some(input) = input {
            let name = self.atoms._NET_WM_USER_TIME;
            connection.change_property32(replace, id.0, name, number, &[input])?;
        }
        if let Some(parent) = options.parent {
            let (name, window) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
            connection.change_property32(replace, id.0, name, window, &[parent.0])?;
            let (name, kind) =
                (self.atoms._NET_WM_WINDOW_TYPE, self.atoms._NET_WM_WINDOW_TYPE_DIALOG);
            connection.change_property32(replace, id.0, name, atom, &[kind])?;
        }
        if options.modal {
            let (name, state) = (self.atoms._NET_WM_STATE, self.atoms._NET_WM_STATE_MODAL);
            connection.change_property32(replace, id.0, name, atom, &[state])?;
        }
        self.set_hints(
            id,
            options.min_size,
            (!options.resizable).then_some(options.size.max(options.min_size)),
        )?;
        self.set_title(id, &options.title)
    }

    /// Shows a popup by its anchor, as near to the size asked for as the monitor allows, and gives
    /// it the mouse and keyboard. `None` when another program holds them: there is no popup then.
    ///
    /// # Errors
    /// When the server is lost.
    pub fn open_popup(&mut self, popup: &Popup) -> Result<Option<WindowId>, Error> {
        let Popup { parent, anchor, side, size } = *popup;
        let origin = self.connection.translate_coordinates(parent.0, self.root, 0, 0)?.reply()?;
        let anchor = anchor.moved(origin.dst_x.into(), origin.dst_y.into());
        let rect = place(anchor, size.max(Size::new(1, 1)), side, self.monitor(anchor)?);
        let id = self.create(rect, true)?;
        let (replace, atom) = (PropMode::REPLACE, AtomEnum::ATOM);
        let (name, kind) =
            (self.atoms._NET_WM_WINDOW_TYPE, self.atoms._NET_WM_WINDOW_TYPE_POPUP_MENU);
        self.connection.change_property32(replace, id.0, name, atom, &[kind])?;
        let (name, window) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
        self.connection.change_property32(replace, id.0, name, window, &[parent.0])?;
        self.connection.map_window(id.0)?;
        let is_first = self.windows.values().filter(|surface| surface.is_popup).count() == 1;
        if is_first && !self.grab(id)? {
            self.close(id)?;
            return Ok(None);
        }
        self.connection.flush()?;
        Ok(Some(id))
    }

    /// Takes the mouse and keyboard for a popup. Events in windows of ours still name those
    /// windows; everything else names the popup, with a point outside it.
    fn grab(&self, id: WindowId) -> Result<bool, Error> {
        let mode = GrabMode::ASYNC;
        let time = self.input;
        let keyboard = self.connection.grab_keyboard(true, id.0, time, mode, mode)?;
        // While the button that opened a menu is down, its press holds the pointer already, and the
        // server lets only a grab of the same kind take over.
        let pointer = if self.wheels.is_some() {
            let device = self.pointer()?;
            let mask = [u32::from(pointer_events())];
            let owner = GrabOwner::OWNER;
            let grab = self
                .connection
                .xinput_xi_grab_device(id.0, time, NONE, device, mode, mode, owner, &mask)?;
            grab.reply()?.status
        } else {
            // Only events a pointer grab may ask for.
            let events =
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
            let grab =
                self.connection.grab_pointer(true, id.0, events, mode, mode, NONE, NONE, time)?;
            grab.reply()?.status
        };
        let pointer = pointer == GrabStatus::SUCCESS;
        let keyboard = keyboard.reply()?.status == GrabStatus::SUCCESS;
        if !(pointer && keyboard) {
            self.ungrab()?;
        }
        Ok(pointer && keyboard)
    }

    /// The pointer that clicks for this program.
    fn pointer(&self) -> Result<u16, Error> {
        Ok(self.connection.xinput_xi_get_client_pointer(NONE)?.reply()?.deviceid)
    }

    fn ungrab(&self) -> Result<(), Error> {
        if self.wheels.is_some() {
            self.connection.xinput_xi_ungrab_device(CURRENT_TIME, self.pointer()?)?;
        } else {
            self.connection.ungrab_pointer(CURRENT_TIME)?;
        }
        self.connection.ungrab_keyboard(CURRENT_TIME)?;
        Ok(())
    }

    /// The monitor that holds the start of `anchor`, or the whole screen.
    fn monitor(&self, anchor: Rect) -> Result<Rect, Error> {
        let at = Point::new(anchor.x(), anchor.y());
        let monitors = self.connection.randr_get_monitors(self.root, true);
        let monitors = monitors.ok().and_then(|cookie| cookie.reply().ok());
        let mut areas = monitors.into_iter().flat_map(|reply| reply.monitors).map(|monitor| {
            let (w, h) = (monitor.width.into(), monitor.height.into());
            Rect::new(monitor.x.into(), monitor.y.into(), w, h)
        });
        if let Some(area) = areas.find(|area| area.contains(at)) {
            return Ok(area);
        }
        let screen = self.connection.get_geometry(self.root)?.reply()?;
        Ok(Rect::new(0, 0, screen.width.into(), screen.height.into()))
    }

    /// Closes a window or popup. With the last popup, the mouse and keyboard are free again.
    ///
    /// # Errors
    /// When the server is lost.
    pub fn close(&mut self, id: WindowId) -> Result<(), Error> {
        let Some(mut surface) = self.windows.remove(&id.0) else {
            return Ok(());
        };
        surface.release(&self.connection)?;
        if surface.is_popup && !self.windows.values().any(|surface| surface.is_popup) {
            self.ungrab()?;
        }
        self.connection.destroy_window(id.0)?;
        self.connection.flush()?;
        Ok(())
    }

    /// # Errors
    /// When the connection is lost.
    pub fn set_title(&self, id: WindowId, title: &str) -> Result<(), Error> {
        let kind = self.atoms.UTF8_STRING;
        let title = title.as_bytes();
        for name in [self.atoms._NET_WM_NAME, AtomEnum::WM_NAME.into()] {
            self.connection.change_property8(PropMode::REPLACE, id.0, name, kind, title)?;
        }
        Ok(())
    }

    /// Asks the window manager not to make the window smaller than `min`. With `fixed` the window
    /// becomes that size, and the user cannot change it.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_sizes(&self, id: WindowId, min: Size, fixed: Option<Size>) -> Result<(), Error> {
        self.set_hints(id, min, fixed)?;
        if let Some(size) = fixed {
            let (w, h) = (side(size.w()).max(1), side(size.h()).max(1));
            let change = ConfigureWindowAux::new().width(u32::from(w)).height(u32::from(h));
            self.connection.configure_window(id.0, &change)?;
        }
        Ok(())
    }

    fn set_hints(&self, id: WindowId, min: Size, fixed: Option<Size>) -> Result<(), Error> {
        let pair = |size: Size| (size.w().max(1), size.h().max(1));
        let hints = x11rb::properties::WmSizeHints {
            min_size: Some(pair(fixed.unwrap_or(min))),
            max_size: fixed.map(pair),
            ..Default::default()
        };
        hints.set_normal_hints(&self.connection, id.0)?;
        Ok(())
    }

    /// The window's parent is gone: it is a window of its own now.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn orphan(&self, id: WindowId) -> Result<(), Error> {
        self.connection.delete_property(id.0, AtomEnum::WM_TRANSIENT_FOR.into())?;
        Ok(())
    }

    /// Asks the window manager to bring a window to the front and give it the keyboard.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn raise(&self, id: WindowId, input: Option<u32>) -> Result<(), Error> {
        // 1 says that an application asks, and not a task bar.
        self.ask_manager(id, self.atoms._NET_ACTIVE_WINDOW, [1, input.unwrap_or(0), 0, 0, 0])
    }

    /// Asks the window manager to show that something waits in a window.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn demand_attention(&self, id: WindowId) -> Result<(), Error> {
        // 1 adds the state (EWMH, _NET_WM_STATE), and the other asks for an application.
        let state = self.atoms._NET_WM_STATE_DEMANDS_ATTENTION;
        self.ask_manager(id, self.atoms._NET_WM_STATE, [1, state, 0, 1, 0])
    }

    fn ask_manager(&self, id: WindowId, what: Atom, data: [u32; 5]) -> Result<(), Error> {
        let message = ClientMessageEvent::new(32, id.0, what, data);
        let to = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
        self.connection.send_event(false, self.root, to, message)?;
        Ok(())
    }

    /// When the user last did something, by the server's clock.
    #[must_use]
    pub const fn input(&self) -> u32 {
        self.input
    }

    /// Beeps, or whatever the desktop does instead.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn bell(&self) -> Result<(), Error> {
        self.connection.bell(0)?;
        Ok(())
    }

    /// A window's size now; nothing for one that is closed.
    #[must_use]
    pub fn size(&self, id: WindowId) -> Size {
        self.windows.get(&id.0).map_or_else(Size::default, |surface| surface.size)
    }

    /// Whether a window can take a new frame now. After `present`, not until the server has read
    /// it; an event then arrives and ends `wait`.
    #[must_use]
    pub fn ready(&self, id: WindowId) -> bool {
        self.windows.get(&id.0).is_some_and(Surface::ready)
    }

    /// Shows the rows of `canvas` that `damage` touches.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn present(&mut self, id: WindowId, canvas: &Canvas, damage: Rect) -> Result<(), Error> {
        if let Some(surface) = self.windows.get_mut(&id.0) {
            surface.present(&self.connection, canvas, damage)?;
            self.connection.flush()?;
        }
        Ok(())
    }

    /// Offers something to paste, in place of whatever was there.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn offer(&mut self, selection: Selection, offer: Offer) -> Result<(), Error> {
        self.selections.offer(&self.connection, selection, offer, self.input)
    }

    /// Asks for what there is to paste. `Incoming::Read` answers with the same token.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn read(&mut self, token: u64, selection: Selection, want: Want) -> Result<(), Error> {
        self.selections.read(&self.connection, token, selection, want, self.input)?;
        self.connection.flush()?;
        Ok(())
    }

    /// The desktop's settings now. `Incoming::Desktop` tells of changes from here on.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn desktop(&mut self) -> Result<Desktop, Error> {
        self.settings.read(&self.connection)
    }

    /// The next thing that has arrived, without waiting.
    ///
    /// # Errors
    /// When the connection is lost, or the server refused an earlier request.
    pub fn next_incoming(&mut self) -> Result<Option<Incoming>, Error> {
        self.selections.give_up(&self.connection)?;
        for surface in self.windows.values_mut() {
            surface.rest(&self.connection)?;
        }
        loop {
            if let Some((token, got)) = self.selections.take_done() {
                return Ok(Some(Incoming::Read(token, got)));
            }
            if let Some(incoming) = self.ready.pop_front() {
                return Ok(Some(incoming));
            }
            let Some(event) = self.connection.poll_for_event()? else {
                // Whoever waits for an answer from us gets it now.
                self.connection.flush()?;
                return Ok(None);
            };
            if let Some((window, event)) = self.translate(event)? {
                return Ok(Some(Incoming::Window(WindowId(window), event)));
            }
        }
    }

    /// Sleeps until the server sends something, `wake` can be read or `limit` has passed. Call it
    /// only once `next_incoming` has returned `None`.
    ///
    /// # Errors
    /// When the system refuses to wait.
    pub fn wait(&self, wake: BorrowedFd<'_>, limit: Option<Duration>) -> Result<(), Error> {
        self.connection.flush()?;
        let rests = self.windows.values().filter_map(|surface| surface.rests);
        let due = rests.chain(self.selections.deadline()).min();
        let due = due.map(|due| due.saturating_duration_since(Instant::now()));
        let limit = limit.into_iter().chain(due).min().map(|limit| Timespec {
            tv_sec: i64::try_from(limit.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: limit.subsec_nanos().into(),
        });
        let server = self.connection.stream().as_fd();
        let mut both = [PollFd::new(&server, PollFlags::IN), PollFd::new(&wake, PollFlags::IN)];
        match poll(&mut both, limit.as_ref()) {
            Ok(_) | Err(Errno::INTR) => Ok(()),
            Err(why) => Err(Error::Wait(why.into())),
        }
    }

    /// What an event from the server means, and for which window of ours.
    #[expect(clippy::wildcard_enum_match_arm, reason = "x11rb names every event of X11")]
    fn translate(&mut self, event: X) -> Result<Option<(u32, Event)>, Error> {
        // Any client may send any other a made-up event. Input is believed only from the server;
        // what window managers and selection owners send this way is read below.
        let made_up = event.sent_event();
        let (window, event) = match event {
            X::Error(why) => return Err(Error::Refused(Box::new(why))),
            X::Expose(e) => {
                let (w, h) = (e.width.into(), e.height.into());
                (e.window, Some(Event::Exposed(Rect::new(e.x.into(), e.y.into(), w, h))))
            }
            X::ConfigureNotify(e) => {
                let (w, h) = (i32::from(e.width).min(MAX_SIDE), i32::from(e.height).min(MAX_SIDE));
                (e.window, self.resized(e.window, Size::new(w, h)))
            }
            X::MappingNotify(_) => {
                self.keymap = Keymap::load(&self.connection)?;
                return Ok(None);
            }
            X::ClientMessage(e) if e.type_ == self.settings.manager => {
                // The second number is the selection that has a new owner (ICCCM 2.8).
                if e.data.as_data32().get(1).is_some_and(|&it| self.settings.is_daemon(it)) {
                    self.settings_changed()?;
                }
                return Ok(None);
            }
            X::ClientMessage(e) => (e.window, self.message(&e)?),
            X::SelectionNotify(e) => {
                self.selections.answered(&self.connection, &e)?;
                return Ok(None);
            }
            X::FocusIn(e) if real_focus(e.mode, e.detail) => (e.event, Some(Event::Active(true))),
            X::FocusOut(e) if real_focus(e.mode, e.detail) => (e.event, Some(Event::Active(false))),
            _ if made_up => return Ok(None),
            X::ShmCompletion(e) => {
                if let Some(surface) = self.windows.get_mut(&e.drawable) {
                    surface.read();
                }
                return Ok(None);
            }
            X::SelectionClear(e) => {
                self.selections.lost(e.selection);
                return Ok(None);
            }
            X::SelectionRequest(e) => {
                self.selections.asked(&self.connection, &e)?;
                return Ok(None);
            }
            X::PropertyNotify(e) if self.settings.is_change(e.window, e.atom) => {
                self.settings_changed()?;
                return Ok(None);
            }
            X::PropertyNotify(e) => {
                self.selections.property_changed(&self.connection, &e)?;
                return Ok(None);
            }
            X::KeyPress(e) => {
                self.used(e.event, e.time)?;
                let key = self.keymap.key(e.detail, e.state.into());
                (e.event, key.map(|(key, held)| Event::Key(key, held)))
            }
            other => return self.translate_pointer(other),
        };
        Ok(self.of_open_window(window, event))
    }

    /// The pointer's events, in the core protocol and in `XInput` 2.
    #[expect(clippy::wildcard_enum_match_arm, reason = "x11rb names every event of X11")]
    fn translate_pointer(&mut self, event: X) -> Result<Option<(u32, Event)>, Error> {
        let (window, event) = match event {
            X::MotionNotify(e) => (e.event, Some(Event::PointerMoved(at(e.event_x, e.event_y)))),
            X::ButtonPress(e) => {
                let (at, held) = (at(e.event_x, e.event_y), modifiers(e.state));
                (e.event, self.pressed(e.event, e.detail.into(), at, held, e.time)?)
            }
            X::ButtonRelease(e) => {
                self.used(e.event, e.time)?;
                let at = at(e.event_x, e.event_y);
                (e.event, button(e.detail.into()).map(|b| Event::Released(at, b)))
            }
            X::XinputButtonPress(e) => {
                // A whole step of a wheel whose fractions have been told already.
                let is_repeated = e.flags.contains(PointerEventFlags::POINTER_EMULATED);
                if is_repeated && (4..=7).contains(&e.detail) {
                    return Ok(None);
                }
                let (at, held) = (fixed(e.event_x, e.event_y), held(&e.mods));
                (e.event, self.pressed(e.event, e.detail, at, held, e.time)?)
            }
            X::XinputButtonRelease(e) => {
                self.used(e.event, e.time)?;
                let at = fixed(e.event_x, e.event_y);
                (e.event, button(e.detail).map(|b| Event::Released(at, b)))
            }
            X::XinputMotion(e) => {
                let at = fixed(e.event_x, e.event_y);
                let wheels = self.wheels.get_or_insert_default();
                let scrolled = wheels.moved(e.sourceid, &e.valuator_mask, &e.axisvalues);
                if scrolled.is_empty() || !self.windows.contains_key(&e.event) {
                    (e.event, Some(Event::PointerMoved(at)))
                } else {
                    // Scrolling does not move the pointer.
                    self.used(e.event, e.time)?;
                    let (id, held) = (WindowId(e.event), held(&e.mods));
                    let events = scrolled.into_iter().map(|(_, by)| Event::Wheel(at, by, held));
                    self.ready.extend(events.map(|event| Incoming::Window(id, event)));
                    return Ok(None);
                }
            }
            X::XinputEnter(_) => {
                self.wheels.get_or_insert_default().forget();
                return Ok(None);
            }
            X::XinputDeviceChanged(e) => {
                self.wheels.get_or_insert_default().learn(e.sourceid, &e.classes);
                return Ok(None);
            }
            _ => return Ok(None),
        };
        Ok(self.of_open_window(window, event))
    }

    /// An event may still come for a window that has just been closed.
    fn of_open_window(&self, window: u32, event: Option<Event>) -> Option<(u32, Event)> {
        let is_open = self.windows.contains_key(&window);
        event.filter(|_| is_open).map(|event| (window, event))
    }

    fn settings_changed(&mut self) -> Result<(), Error> {
        let desktop = self.settings.read(&self.connection)?;
        self.ready.push_back(Incoming::Desktop(desktop));
        Ok(())
    }

    /// What a press of a button means, the wheel's among them.
    fn pressed(
        &mut self,
        window: u32,
        detail: u32,
        at: Point,
        held: Modifiers,
        time: Timestamp,
    ) -> Result<Option<Event>, Error> {
        self.used(window, time)?;
        Ok(match detail {
            // Up and left, then down and right.
            4 | 6 => Some(Event::Wheel(at, -STEP, held)),
            5 | 7 => Some(Event::Wheel(at, STEP, held)),
            other => button(other).map(|b| Event::Pressed(at, b, held, time)),
        })
    }

    /// Notes the user's input, for the window manager too: it lets a new window take the keyboard
    /// only from one used no later than what the new one answers.
    fn used(&mut self, window: u32, time: Timestamp) -> Result<(), Error> {
        self.input = time;
        if self.windows.get(&window).is_some_and(|surface| !surface.is_popup) {
            let (name, kind) = (self.atoms._NET_WM_USER_TIME, AtomEnum::CARDINAL);
            let replace = PropMode::REPLACE;
            self.connection.change_property32(replace, window, name, kind, &[time])?;
        }
        Ok(())
    }

    fn resized(&mut self, window: u32, size: Size) -> Option<Event> {
        let surface = self.windows.get_mut(&window)?;
        (surface.size != size).then(|| {
            surface.size = size;
            Event::Resized(size)
        })
    }

    /// The window manager's two questions: close, and are you alive.
    fn message(&self, e: &ClientMessageEvent) -> Result<Option<Event>, Error> {
        if e.type_ != self.atoms.WM_PROTOCOLS || e.format != 32 {
            return Ok(None);
        }
        let mut data = e.data.as_data32();
        let protocol: Atom = data.first().copied().unwrap_or(0);
        if protocol == self.atoms.WM_DELETE_WINDOW {
            return Ok(Some(Event::CloseRequested));
        }
        if protocol == self.atoms._NET_WM_PING {
            if let Some(window) = data.get_mut(2) {
                *window = e.window;
            }
            let answer = ClientMessageEvent::new(32, self.root, e.type_, data);
            let to = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
            self.connection.send_event(false, self.root, to, answer)?;
        }
        Ok(None)
    }
}

/// The user's input, for windows and for what a popup holds.
fn input_events() -> EventMask {
    EventMask::FOCUS_CHANGE
        | EventMask::KEY_PRESS
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE
        | EventMask::POINTER_MOTION
}

/// Little-endian 32-bit words holding blue, green and red from the lowest byte up.
fn supported(
    order: ImageOrder,
    formats: &[x11rb::protocol::xproto::Format],
    screen: &Screen,
) -> bool {
    let visual = screen
        .allowed_depths
        .iter()
        .flat_map(|depth| &depth.visuals)
        .find(|visual| visual.visual_id == screen.root_visual);
    order == ImageOrder::LSB_FIRST
        && screen.root_depth == 24
        && formats.iter().any(|f| f.depth == 24 && f.bits_per_pixel == 32)
        && visual.is_some_and(|v| {
            v.class == VisualClass::TRUE_COLOR
                && (v.red_mask, v.green_mask, v.blue_mask) == (0xff_0000, 0xff00, 0xff)
        })
}

/// Focus that only the pointer's place gives, and that a grab moves for as long as it lasts (a
/// menu's own among them), says nothing about the window.
fn real_focus(mode: NotifyMode, detail: NotifyDetail) -> bool {
    mode != NotifyMode::GRAB
        && mode != NotifyMode::UNGRAB
        && detail != NotifyDetail::POINTER
        && detail != NotifyDetail::INFERIOR
}

/// What the pointer does, as `XInput` 2 tells it.
fn pointer_events() -> XIEventMask {
    XIEventMask::BUTTON_PRESS | XIEventMask::BUTTON_RELEASE | XIEventMask::MOTION
}

/// The devices that scroll in fractions of a step, if the server knows `XInput` 2.1 or later.
fn find_wheels(connection: &RustConnection) -> Option<Wheels> {
    let version = connection.xinput_xi_query_version(2, 1).ok()?.reply().ok()?;
    if (version.major_version, version.minor_version) < (2, 1) {
        return None;
    }
    let devices = connection.xinput_xi_query_device(Device::ALL).ok()?.reply().ok()?;
    Some(Wheels::new(&devices.infos))
}

fn held(mods: &ModifierInfo) -> Modifiers {
    // The same bits as the core protocol's.
    modifiers(KeyButMask::from(u16::try_from(mods.effective & 0xff).unwrap_or(0)))
}

/// A point in 65,536ths of a pixel.
fn fixed(x: i32, y: i32) -> Point {
    Point::new(x >> 16, y >> 16)
}

const fn button(detail: u32) -> Option<Button> {
    match detail {
        1 => Some(Button::Left),
        2 => Some(Button::Middle),
        3 => Some(Button::Right),
        8 => Some(Button::Back),
        9 => Some(Button::Forward),
        _ => None,
    }
}

fn modifiers(state: KeyButMask) -> Modifiers {
    Modifiers {
        shift: state.contains(KeyButMask::SHIFT),
        ctrl: state.contains(KeyButMask::CONTROL),
        alt: state.contains(KeyButMask::MOD1),
        logo: state.contains(KeyButMask::MOD4),
    }
}

fn at(x: i16, y: i16) -> Point {
    Point::new(x.into(), y.into())
}
