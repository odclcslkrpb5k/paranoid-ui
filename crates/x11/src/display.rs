//! The connection, and the windows on it.

use std::cell::OnceCell;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::{Duration, Instant};

use paranoid_ui_base::{
    Action, Button, Canvas, Desktop, DragEnd, Event, Got, Hotkey, Image, Key, MAX_SIDE, Modifiers,
    Offer, Point, Pointer, Rect, Selection, Size, Want,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use x11rb::connection::Connection;
use x11rb::protocol::Event as X;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::SK as ShapeKind;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xfixes::ConnectionExt as _;
use x11rb::protocol::xinput::{
    ConnectionExt as _, Device, EventMask as XiMask, GrabOwner, ModifierInfo, PointerEventFlags,
    XIDeviceInfo, XIEventMask,
};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConfigureWindowAux,
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, Gcontext, GrabMode, GrabStatus,
    Gravity, ImageOrder, KEY_PRESS_EVENT, KeyButMask, NotifyDetail, NotifyMode, PropMode,
    PropertyNotifyEvent, Rectangle, Screen, StackMode, Timestamp, VisualClass, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use crate::Error;
use crate::compose::{Compose, Fed};
use crate::drag::{Out, Place};
use crate::drags::{DragNews, Drags};
use crate::film::{Buffer, Buffers, Film, FilmNews, Room, Support, Time};
use crate::keys::{KeyWay, Keymap, Pressed, RawKey};
use crate::place::{FRAME, Side, held_at, near, place};
use crate::selection::Selections;
use crate::settings::Settings;
use crate::startup::{Starting, Startups, checked, time_of};
use crate::surface::{Role, Surface, offset, side};
use crate::tray::{Tray, TrayLook};
use crate::wheel::Wheels;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        // What the two drivers for touchpads say of one, and of no other device.
        TAPPING: b"libinput Tapping Enabled",
        SYNAPTICS: b"Synaptics Off",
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
        _NET_WM_STATE_FULLSCREEN,
        _NET_WM_USER_TIME,
        _NET_STARTUP_ID,
        _NET_CURRENT_DESKTOP,
        _NET_WORKAREA,
        _NET_ACTIVE_WINDOW,
        _NET_WM_WINDOW_TYPE_POPUP_MENU,
        _NET_WM_WINDOW_TYPE_TOOLTIP,
        UTF8_STRING,
    }
}

/// One notch of a wheel, in the 120ths that `Event::Wheel` counts.
const STEP: i32 = 120;

/// How a window opens.
#[derive(Clone, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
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
    /// No frame, at the pointer, and it holds the mouse and keyboard until it closes.
    pub popup: bool,
    /// The user has put it where the pointer is, and so its title bar goes there.
    pub at_pointer: bool,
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
    /// It takes no input instead, and lets every press through to what is below.
    pub is_tip: bool,
    pub size: Size,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct WindowId(pub(crate) u32);

impl WindowId {
    /// Its name for other programs, in the form that desktop portals use.
    #[must_use]
    pub fn name(self) -> String {
        format!("x11:{:x}", self.0)
    }

    /// The window of this name, which another program has. It may be gone, or never have been: only for what a window of ours is to be above.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        let number = name.strip_prefix("x11:")?;
        u32::from_str_radix(number, 16).ok().filter(|&number| number != 0).map(Self)
    }
}

/// What arrives.
#[derive(Debug)]
pub enum Incoming {
    Window(WindowId, Event),
    /// A key as the server tells of it, once `hand_over_keys` was called.
    Key(WindowId, RawKey),
    /// The answer to `read` with this token.
    Read(u64, Got),
    /// The user changed the desktop's settings.
    Desktop(Desktop),
    Drag(DragNews),
    Film(WindowId, FilmNews),
}

/// How long a popup window tries to get the mouse and keyboard, and how often: the key that opened it
/// is held by its owner for a moment longer.
const TAKE_FOR: Duration = Duration::from_secs(1);
const TAKE_EVERY: Duration = Duration::from_millis(25);

/// What windows of ours go on hearing of while one of them holds the mouse and keyboard.
#[derive(Clone, Copy, Debug)]
struct Shared {
    mouse: bool,
    keys: bool,
}

/// The popup window, and where it was opened.
#[derive(Debug)]
struct Corner {
    id: WindowId,
    at: Point,
    /// Until when it tries to get the mouse and keyboard, and when next.
    takes: Option<(Instant, Instant)>,
}

/// A drag that has the pointer and the keyboard.
#[derive(Debug)]
struct Hand {
    /// The window it started in.
    origin: WindowId,
    /// What follows the pointer. The pointer and the keyboard belong to it.
    panel: WindowId,
    actions: Vec<Action>,
    /// Where it went since it was last dealt with.
    news: Option<(Point, Modifiers, Timestamp)>,
    /// The glyph the pointer shows.
    shape: Option<u16>,
    /// It does not say no where nobody takes it.
    is_fine_anywhere: bool,
}

/// The connection to the X server, with everything on it.
pub struct Display {
    /// Of the server, if it is not that of the environment.
    name: Option<String>,
    connection: RustConnection,
    root: u32,
    gc: Gcontext,
    depth: u8,
    can_share: bool,
    atoms: Atoms,
    keymap: Keymap,
    compose: Compose,
    windows: BTreeMap<u32, Surface>,
    selections: Selections,
    settings: Settings,
    drags: Drags,
    startups: Startups,
    /// The id this program was started with, until it has appeared.
    started_with: Option<String>,
    /// When the user asked for this program, if whoever started it said so. That outlasts the token.
    started_at: Option<u32>,
    /// The drag that has the pointer.
    hand: Option<Hand>,
    corner: Option<Corner>,
    tray: Tray,
    /// Where fractions of a step come from, if the server can tell.
    wheels: Option<Wheels>,
    /// Which window was told last what scrolls, and what that was.
    fingers: Option<(u32, bool)>,
    /// When the user last did something, by the server's clock.
    input: Timestamp,
    /// Found out, and not yet told.
    ready: VecDeque<Incoming>,
    /// The key that went up last, and when.
    key_up: Option<(u8, Timestamp)>,
    /// Somebody wants to see each key before it means anything.
    hands_keys_over: bool,
    films: BTreeMap<u32, Film>,
    /// Whether the server can show films, once it was asked.
    film_support: OnceCell<Option<Support>>,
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
        let startups = Startups::new(&connection, root, number)?;
        let drags = Drags::new(&connection)?;
        let tray = Tray::new(&connection, root, number)?;
        let settings = Settings::new(&connection, root, number)?;
        let wheels = find_wheels(&connection, &atoms);
        let can_share = connection.shm_query_version().is_ok_and(|cookie| {
            cookie.reply().is_ok_and(|v| (v.major_version, v.minor_version) >= (1, 2))
        });
        Ok(Self {
            name: name.map(str::to_owned),
            connection,
            root,
            gc,
            depth,
            can_share,
            atoms,
            keymap,
            compose: Compose::default(),
            windows: BTreeMap::new(),
            selections,
            settings,
            drags,
            startups,
            started_with: None,
            started_at: None,
            hand: None,
            corner: None,
            tray,
            wheels,
            fingers: None,
            input: CURRENT_TIME,
            ready: VecDeque::new(),
            key_up: None,
            hands_keys_over: false,
            films: BTreeMap::new(),
            film_support: OnceCell::new(),
        })
    }

    /// Shows a window.
    ///
    /// # Errors
    /// When the server refuses it or is lost.
    pub fn open(&mut self, options: &Options) -> Result<WindowId, Error> {
        let size = options.size.max(options.min_size).max(Size::new(1, 1));
        let corner = if options.popup { Some(self.pointer_place()?) } else { None };
        let (rect, role) = match corner {
            Some(at) => (near(at, size, self.room_at(at)?), Role::Popup),
            None if options.at_pointer => {
                let at = self.pointer_place()?;
                (held_at(at, size, self.room_at(at)?), Role::Window)
            }
            None => (Rect::of(size), Role::Window),
        };
        let id = self.create(rect, role)?;
        self.describe(id, options, options.at_pointer.then_some(rect))?;
        if role == Role::Window {
            self.drags.welcome(&self.connection, id.0)?;
        }
        if let Some(token) = &self.started_with {
            let (name, kind) = (self.atoms._NET_STARTUP_ID, self.atoms.UTF8_STRING);
            let bytes = token.as_bytes();
            self.connection.change_property8(PropMode::REPLACE, id.0, name, kind, bytes)?;
        }
        self.connection.map_window(id.0)?;
        self.started()?;
        if let Some(at) = corner {
            let now = Instant::now();
            let until = now.checked_add(TAKE_FOR).unwrap_or(now);
            self.corner = Some(Corner { id, at, takes: Some((until, now)) });
            self.take_hold()?;
        }
        self.connection.flush()?;
        Ok(id)
    }

    /// Where the pointer is on the screen.
    fn pointer_place(&self) -> Result<Point, Error> {
        let now = self.connection.query_pointer(self.root)?.reply()?;
        Ok(at(now.root_x, now.root_y))
    }

    /// The part of a point's monitor that panels leave free.
    fn room_at(&self, at: Point) -> Result<Rect, Error> {
        let monitor = self.monitor(Rect::new(at.x, at.y, 1, 1))?;
        let numbers = |name| -> Result<Vec<u32>, Error> {
            let kind = AtomEnum::CARDINAL;
            let reply = self.connection.get_property(false, self.root, name, kind, 0, 1024)?;
            Ok(reply.reply()?.value32().map_or_else(Vec::new, Iterator::collect))
        };
        let desktop = numbers(self.atoms._NET_CURRENT_DESKTOP)?.first().copied().unwrap_or(0);
        let areas = numbers(self.atoms._NET_WORKAREA)?;
        let area = areas.as_chunks::<4>().0.get(usize::try_from(desktop).unwrap_or(0));
        let small = |n: u32| i32::try_from(n).unwrap_or(i32::MAX);
        let free = area.map(|&[x, y, w, h]| Rect::new(small(x), small(y), small(w), small(h)));
        let free = free.map_or(monitor, |free| free.intersect(monitor));
        Ok(if free.is_empty() { monitor } else { free })
    }

    /// A size, or a smaller one of the same shape that has room with its frame on the monitor where the pointer is.
    ///
    /// # Errors
    /// When the server is lost.
    pub fn fitting(&self, size: Size) -> Result<Size, Error> {
        let room = self.room_at(self.pointer_place()?)?;
        let (w, h) = (room.w().saturating_sub(FRAME.w()), room.h().saturating_sub(FRAME.h()));
        let share = |side: i32, room: i32, of: i32| {
            let share = i64::from(side).saturating_mul(room.into()).checked_div(of.into());
            share.and_then(|share| i32::try_from(share).ok()).unwrap_or(side).max(1)
        };
        Ok(if size.w() <= w && size.h() <= h {
            size
        } else if share(size.h(), w, size.w()) <= h {
            Size::new(w.max(1), share(size.h(), w, size.w()))
        } else {
            Size::new(share(size.w(), h, size.h()), h.max(1))
        })
    }

    /// Tries to get the mouse and keyboard for the popup window, if it is time to. When another
    /// program will not let go of them, the window is told so.
    fn take_hold(&mut self) -> Result<(), Error> {
        let now = Instant::now();
        let Some(Corner { id, takes: Some((until, next)), .. }) = self.corner else {
            return Ok(());
        };
        if now < next {
            return Ok(());
        }
        // The mouse is for menus opened from it as well. Keys are for it alone, or they would go to
        // whichever window of ours has the focus.
        let is_held = self.grab(id, Shared { mouse: true, keys: false })?;
        if !is_held && now >= until {
            self.ready.push_back(Incoming::Window(id, Event::NoHold));
        }
        if let Some(corner) = &mut self.corner {
            let next = now.checked_add(TAKE_EVERY).unwrap_or(until);
            corner.takes = (!is_held && now < until).then_some((until, next));
        }
        Ok(())
    }

    /// Notes the id this program was started with. Its first window has it.
    pub fn started_with(&mut self, id: &str) {
        self.started_with = checked(id).map(str::to_owned);
        self.started_at = self.started_with.as_deref().and_then(time_of);
    }

    /// Tells whoever started this program that it has appeared, or runs without a window. It does so
    /// once; showing the first window does it too.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn started(&mut self) -> Result<(), Error> {
        if let Some(id) = self.started_with.take() {
            self.startups.end(&self.connection, self.selections.owner, &id)?;
        }
        Ok(())
    }

    /// Tells whoever started another process that what it was started for is done here. The id is that of the other process.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn appeared(&self, id: &str) -> Result<(), Error> {
        checked(id)
            .map_or(Ok(()), |id| self.startups.end(&self.connection, self.selections.owner, id))
    }

    /// The server's clock now.
    ///
    /// # Errors
    /// When the server is lost.
    pub fn now(&self) -> Result<u32, Error> {
        // It says the time only with an event, which on a connection of its own is the only one.
        let (connection, number) = RustConnection::connect(self.name.as_deref())?;
        let screen = connection.setup().roots.get(number).ok_or(Error::PixelFormat)?;
        let window = connection.generate_id()?;
        let events = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE);
        let kind = WindowClass::INPUT_ONLY;
        connection.create_window(0, window, screen.root, 0, 0, 1, 1, 0, kind, 0, &events)?;
        let name = AtomEnum::WM_NAME;
        connection.change_property8(PropMode::APPEND, window, name, AtomEnum::STRING, &[])?;
        connection.flush()?;
        loop {
            if let X::PropertyNotify(event) = connection.wait_for_event()? {
                return Ok(event.time);
            }
        }
    }

    /// Makes the id for a program that is about to be started, for what the user did at `time`. With
    /// `starting`, the desktop shows that it is starting until it has appeared.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn launch(
        &mut self,
        starting: Option<&Starting>,
        time: Option<u32>,
    ) -> Result<String, Error> {
        let (window, time) = (self.selections.owner, time.unwrap_or(0));
        let id = self.startups.begin(&self.connection, window, starting, time)?;
        // The desktop has to know of it before the program does.
        self.connection.flush()?;
        Ok(id)
    }

    /// What was to start with this id does not.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn not_launched(&mut self, id: &str) -> Result<(), Error> {
        self.startups.cancel(&self.connection, self.selections.owner, id)
    }

    fn create(&mut self, rect: Rect, role: Role) -> Result<WindowId, Error> {
        let window = self.connection.generate_id()?;
        // No background, and the old pixels stay in the top left corner: the server never paints
        // anything of its own, so resizing does not flicker.
        let news = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE;
        let look = CreateWindowAux::new()
            .event_mask(input_events() | news)
            .bit_gravity(Gravity::NORTH_WEST)
            .override_redirect(u32::from(role != Role::Window));
        let (x, y, w, h) = (offset(rect.x()), offset(rect.y()), side(rect.w()), side(rect.h()));
        let class = WindowClass::INPUT_OUTPUT;
        self.connection
            .create_window(0, window, self.root, x, y, w, h, 0, class, 0, &look)?
            .check()?;
        self.listen_to_pointer(window)?;
        let drawing = (self.gc, self.depth, self.can_share);
        self.windows.insert(window, Surface::new(window, rect.size(), role, drawing));
        Ok(WindowId(window))
    }

    /// Hears of the pointer in a window by `XInput` 2, if the server has it.
    fn listen_to_pointer(&self, window: u32) -> Result<(), Error> {
        if self.wheels.is_some() {
            // These come in place of the core protocol's.
            let mask = pointer_events() | XIEventMask::ENTER | XIEventMask::DEVICE_CHANGED;
            let masks = [XiMask { deviceid: Device::ALL_MASTER.into(), mask: vec![mask] }];
            self.connection.xinput_xi_select_events(window, &masks)?;
        }
        Ok(())
    }

    /// Shows an icon in the panel's tray, changes it, or takes it away. While there is no panel with a
    /// tray, it waits for one.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_tray(&mut self, look: Option<TrayLook>) -> Result<(), Error> {
        if self.tray.show(&self.connection, look)? {
            self.dock()?;
        }
        Ok(())
    }

    fn dock(&mut self) -> Result<(), Error> {
        if let Some(window) = self.tray.dock(&self.connection)? {
            let look = ChangeWindowAttributesAux::new()
                .event_mask(input_events() | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY);
            self.connection.change_window_attributes(window, &look)?;
            self.listen_to_pointer(window)?;
        }
        Ok(())
    }

    /// The icon in the tray, while a panel shows it. Events for it come under this name, and a popup
    /// may open by it.
    #[must_use]
    pub fn tray(&self) -> Option<(WindowId, Size)> {
        Some((WindowId(self.tray.window()?), self.tray.size()))
    }

    /// With a place, the user has put it there.
    fn describe(&self, id: WindowId, options: &Options, place: Option<Rect>) -> Result<(), Error> {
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
            // When the user asked for this program, if whoever started it knew.
            Asked::Start => self.started_at,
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
        if options.popup {
            let kind = self.atoms._NET_WM_WINDOW_TYPE_POPUP_MENU;
            let name = self.atoms._NET_WM_WINDOW_TYPE;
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
            place,
        )?;
        self.set_title(id, &options.title)
    }

    /// Where a part of a window is on the screen, or `None` if the window is gone.
    ///
    /// # Errors
    /// When the server is lost.
    pub fn on_screen(&self, id: WindowId, part: Rect) -> Result<Option<Rect>, Error> {
        let origin = self.connection.translate_coordinates(id.0, self.root, 0, 0)?.reply();
        Ok(origin.ok().map(|origin| part.moved(origin.dst_x.into(), origin.dst_y.into())))
    }

    /// Shows a popup by its anchor, as near to the size asked for as the monitor allows, and gives
    /// it the mouse and keyboard. `None` when another program holds them: there is no popup then.
    ///
    /// # Errors
    /// When the server is lost.
    pub fn open_popup(&mut self, popup: &Popup) -> Result<Option<WindowId>, Error> {
        let Popup { parent, anchor, side, is_tip, size } = *popup;
        let origin = self.connection.translate_coordinates(parent.0, self.root, 0, 0)?.reply();
        // The icon in a panel's tray goes when the panel does.
        let Ok(origin) = origin else {
            return Ok(None);
        };
        let anchor = anchor.moved(origin.dst_x.into(), origin.dst_y.into());
        let rect = place(anchor, size.max(Size::new(1, 1)), side, self.monitor(anchor)?);
        let id = self.create(rect, if is_tip { Role::Tip } else { Role::Popup })?;
        if is_tip {
            self.let_through(id)?;
        }
        let (replace, atom) = (PropMode::REPLACE, AtomEnum::ATOM);
        let menu = self.atoms._NET_WM_WINDOW_TYPE_POPUP_MENU;
        let kind = if is_tip { self.atoms._NET_WM_WINDOW_TYPE_TOOLTIP } else { menu };
        let name = self.atoms._NET_WM_WINDOW_TYPE;
        self.connection.change_property32(replace, id.0, name, atom, &[kind])?;
        let (name, window) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
        self.connection.change_property32(replace, id.0, name, window, &[parent.0])?;
        self.connection.map_window(id.0)?;
        let is_first =
            self.windows.values().filter(|surface| surface.role == Role::Popup).count() == 1;
        if !is_tip && is_first && !self.grab(id, Shared { mouse: true, keys: true })? {
            self.close(id)?;
            return Ok(None);
        }
        self.connection.flush()?;
        Ok(Some(id))
    }

    /// Has the pointer see through a window.
    fn let_through(&self, id: WindowId) -> Result<(), Error> {
        // Regions and shapes of windows came with version 2. Without it a tip may take a press.
        let version = self.connection.xfixes_query_version(2, 0);
        let version = version.ok().and_then(|cookie| cookie.reply().ok());
        if version.is_some_and(|version| version.major_version >= 2) {
            let nothing = self.connection.generate_id()?;
            self.connection.xfixes_create_region(nothing, &[])?;
            let input = ShapeKind::INPUT;
            self.connection.xfixes_set_window_shape_region(id.0, input, 0, 0, nothing)?;
            self.connection.xfixes_destroy_region(nothing)?;
        }
        Ok(())
    }

    /// Takes the mouse and keyboard for a window without a frame. Events that are not `shared` with the
    /// windows of ours they would be for name this one, with a point outside it.
    fn grab(&self, id: WindowId, shared: Shared) -> Result<bool, Error> {
        let mode = GrabMode::ASYNC;
        // Whatever it answers may be long ago, when it waited for something dropped.
        let time = CURRENT_TIME;
        let keyboard = self.connection.grab_keyboard(shared.keys, id.0, time, mode, mode)?;
        // While the button that opened a menu is down, its press holds the pointer already, and the
        // server lets only a grab of the same kind take over.
        let pointer = if self.wheels.is_some() {
            let device = self.pointer()?;
            let mask = [u32::from(pointer_events())];
            let owner = GrabOwner::from(shared.mouse);
            let grab = self
                .connection
                .xinput_xi_grab_device(id.0, time, NONE, device, mode, mode, owner, &mask)?;
            grab.reply()?.status
        } else {
            // Only events a pointer grab may ask for.
            let events =
                EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
            let grab = self.connection.grab_pointer(
                shared.mouse,
                id.0,
                events,
                mode,
                mode,
                NONE,
                NONE,
                time,
            )?;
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
        if self.hand.as_ref().is_some_and(|hand| hand.origin == id) {
            self.end_drag(Out::cancel)?;
        }
        self.drags.vanished(id.0);
        self.corner.take_if(|corner| corner.id == id);
        let Some(mut surface) = self.windows.remove(&id.0) else {
            return Ok(());
        };
        surface.release(&self.connection)?;
        if let Some(mut film) = self.films.remove(&id.0) {
            film.end(&self.connection)?;
        }
        if surface.role == Role::Popup
            && !self.windows.values().any(|surface| surface.role == Role::Popup)
        {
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

    /// Asks the window manager not to make the window smaller than `min`, and makes it larger if it
    /// is. With `fixed` the window becomes that size, and the user cannot change it.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_sizes(&self, id: WindowId, min: Size, fixed: Option<Size>) -> Result<(), Error> {
        self.set_hints(id, min, fixed, None)?;
        if let Some(corner) = self.corner.as_ref().filter(|corner| corner.id == id) {
            // It may have to move, to stay where all of it can be seen.
            let rect = near(corner.at, fixed.unwrap_or(min), self.room_at(corner.at)?);
            let (w, h) = (side(rect.w()).max(1), side(rect.h()).max(1));
            let change = ConfigureWindowAux::new().x(rect.x()).y(rect.y());
            let change = change.width(u32::from(w)).height(u32::from(h));
            self.connection.configure_window(id.0, &change)?;
            return Ok(());
        }
        // Nobody makes a window larger for being told that it is too small.
        let now = self.size(id);
        let needs = fixed.unwrap_or_else(|| now.max(min));
        if needs != now {
            let (w, h) = (side(needs.w()).max(1), side(needs.h()).max(1));
            let change = ConfigureWindowAux::new().width(u32::from(w)).height(u32::from(h));
            self.connection.configure_window(id.0, &change)?;
        }
        Ok(())
    }

    /// The window manager leaves a window at the place that the user has given it. It reads that when the window is shown, and never again.
    fn set_hints(
        &self,
        id: WindowId,
        min: Size,
        fixed: Option<Size>,
        place: Option<Rect>,
    ) -> Result<(), Error> {
        use x11rb::properties::{WmSizeHints, WmSizeHintsSpecification::UserSpecified};
        let pair = |size: Size| (size.w().max(1), size.h().max(1));
        let hints = WmSizeHints {
            position: place.map(|place| (UserSpecified, place.x(), place.y())),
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

    /// The window stays above this one from now on.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_parent(&self, id: WindowId, parent: WindowId) -> Result<(), Error> {
        let (name, window) = (AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW);
        self.connection.change_property32(PropMode::REPLACE, id.0, name, window, &[parent.0])?;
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

    /// Asks the window manager to give a window all of a monitor, or to take that back. What becomes of
    /// it is told by `Event::Fullscreen`.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_fullscreen(&self, id: WindowId, fullscreen: bool) -> Result<(), Error> {
        let state = self.atoms._NET_WM_STATE_FULLSCREEN;
        self.ask_manager(id, self.atoms._NET_WM_STATE, [fullscreen.into(), state, 0, 1, 0])
    }

    /// The window manager wrote down something about one of our windows. Whether it is fullscreen now, if
    /// that is new.
    fn state_changed(&mut self, window: u32) -> Result<Option<Event>, Error> {
        /// Atoms read. There are some dozen states.
        const MOST: u32 = 64;
        let name = self.atoms._NET_WM_STATE;
        let reply =
            self.connection.get_property(false, window, name, AtomEnum::ATOM, 0, MOST)?.reply();
        // A window may be gone by now.
        let is_full = reply.is_ok_and(|reply| {
            let mut states = reply.value32().into_iter().flatten();
            states.any(|state| state == self.atoms._NET_WM_STATE_FULLSCREEN)
        });
        let surface = self.windows.get_mut(&window);
        let is_news = surface
            .is_some_and(|surface| std::mem::replace(&mut surface.is_full, is_full) != is_full);
        Ok(is_news.then_some(Event::Fullscreen(is_full)))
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

    /// When the server had read the last frame, as soon as that is known. Never without shared memory:
    /// a server elsewhere does not say.
    #[must_use]
    pub fn read_at(&self, id: WindowId) -> Option<Instant> {
        self.windows.get(&id.0).and_then(|surface| surface.read_at)
    }

    /// Changes what the mouse looks like over a window.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_pointer(&mut self, id: WindowId, pointer: Pointer) -> Result<(), Error> {
        let Some(surface) = self.windows.get_mut(&id.0) else {
            return Ok(());
        };
        if std::mem::replace(&mut surface.pointer, pointer) == pointer {
            return Ok(());
        }
        let glyph = match pointer {
            // The desktop's own.
            Pointer::Arrow => None,
            // xterm, hand2, sb_h_double_arrow and sb_v_double_arrow.
            Pointer::Text => Some(152),
            Pointer::Link => Some(60),
            Pointer::Sideways => Some(108),
            Pointer::UpAndDown => Some(116),
            Pointer::Hidden => return self.hide_cursor(id),
        };
        self.set_cursor(id, glyph)
    }

    /// Shows nothing for the pointer: a shape of one pixel, and that one left out.
    fn hide_cursor(&self, id: WindowId) -> Result<(), Error> {
        let connection = &self.connection;
        let (shape, gc) = (connection.generate_id()?, connection.generate_id()?);
        let cursor = connection.generate_id()?;
        connection.create_pixmap(1, shape, id.0, 1, 1)?;
        connection.create_gc(gc, shape, &CreateGCAux::new().foreground(0))?;
        let all = Rectangle { x: 0, y: 0, width: 1, height: 1 };
        connection.poly_fill_rectangle(shape, gc, &[all])?;
        connection.create_cursor(cursor, shape, shape, 0, 0, 0, 0, 0, 0, 0, 0)?;
        let look = ChangeWindowAttributesAux::new().cursor(cursor);
        connection.change_window_attributes(id.0, &look)?;
        connection.free_cursor(cursor)?;
        connection.free_gc(gc)?;
        connection.free_pixmap(shape)?;
        Ok(())
    }

    /// Shows a glyph of X's own cursor font over a window, or what is shown around it for none.
    fn set_cursor(&self, id: WindowId, glyph: Option<u16>) -> Result<(), Error> {
        let Some(glyph) = glyph else {
            let look = ChangeWindowAttributesAux::new().cursor(NONE);
            self.connection.change_window_attributes(id.0, &look)?;
            return Ok(());
        };
        let cursor = self.connection.generate_id()?;
        let font = self.connection.generate_id()?;
        // The shapes that every X server has. Each is followed by its mask.
        let (mask, white) = (glyph.saturating_add(1), u16::MAX);
        self.connection.open_font(font, b"cursor")?;
        self.connection
            .create_glyph_cursor(cursor, font, font, glyph, mask, 0, 0, 0, white, white, white)?;
        let look = ChangeWindowAttributesAux::new().cursor(cursor);
        self.connection.change_window_attributes(id.0, &look)?;
        self.connection.free_cursor(cursor)?;
        self.connection.close_font(font)?;
        Ok(())
    }

    /// Gives a part of a window to a film, or changes which part, or takes it back. Nothing that `present` is
    /// given is drawn there, and all of it is black until there is a picture.
    ///
    /// # Errors
    /// When the server refuses it or is lost.
    pub fn set_film(&mut self, id: WindowId, film: Option<(&Buffers, Room)>) -> Result<(), Error> {
        let (Some(surface), connection) = (self.windows.get_mut(&id.0), &self.connection) else {
            return Ok(());
        };
        let is_other = |now: &mut Film| film.as_ref().is_none_or(|(files, _)| !now.is_of(files));
        if self.films.get_mut(&id.0).is_some_and(is_other)
            && let Some(mut old) = self.films.remove(&id.0)
        {
            surface.draw_with(self.gc);
            old.end(connection)?;
        }
        let Some((buffers, room)) = film else {
            return Ok(());
        };
        let Some(support) = *self.film_support.get_or_init(|| Support::of(connection, self.depth))
        else {
            return Ok(());
        };
        let film = match self.films.entry(id.0) {
            Entry::Occupied(film) => film.into_mut(),
            Entry::Vacant(place) => {
                let window = (id.0, self.depth);
                let film = Film::new(connection, window, support, buffers.clone())?;
                surface.draw_with(film.outside);
                place.insert(film)
            }
        };
        film.set_room(connection, room)
    }

    /// Shows a picture in the part that `set_film` gave to a film, at the first refresh that is not before a time.
    /// `Incoming::Film` says what becomes of it.
    ///
    /// # Errors
    /// When the server refuses it or is lost.
    pub fn show_film(
        &mut self,
        id: WindowId,
        picture: (Buffer, Size),
        not_before: Option<Time>,
    ) -> Result<(), Error> {
        if let Some(film) = self.films.get_mut(&id.0) {
            return film.show(&self.connection, picture, not_before);
        }
        self.ready.push_back(Incoming::Film(id, FilmNews::Refused(picture.0)));
        Ok(())
    }

    /// Hands pictures to the server whose time has come, and gathers what there is to tell.
    fn tend_films(&mut self) -> Result<(), Error> {
        for (&window, film) in &mut self.films {
            film.hurry(&self.connection)?;
            let id = WindowId(window);
            self.ready.extend(film.news.drain(..).map(|news| Incoming::Film(id, news)));
            let spoiled = film.spoiled.drain(..).filter(|rect| !rect.is_empty());
            self.ready.extend(spoiled.map(|rect| Incoming::Window(id, Event::Exposed(rect))));
        }
        Ok(())
    }

    /// Whether a window was drawn to in the last second or so. When that ends, so does `wait`.
    #[must_use]
    pub fn in_use(&self, id: WindowId) -> bool {
        self.windows.get(&id.0).is_some_and(Surface::in_use)
    }

    /// Shows the part of `canvas` that is `damage`. The rest of it need not be what the window shows.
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

    /// Starts to drag something, while the left button is down. What becomes of it comes as
    /// `DragNews`, under this number: at once that it is cancelled, if another program holds the
    /// pointer. Returns the window that shows `picture` beside the pointer while there is one.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn drag(
        &mut self,
        number: u64,
        origin: WindowId,
        formats: &[String],
        actions: &[Action],
        picture: Size,
    ) -> Result<Option<WindowId>, Error> {
        if self.hand.is_some() || !self.windows.contains_key(&origin.0) || actions.is_empty() {
            self.drags.news.push_back(DragNews::Ended(number, DragEnd::Cancelled));
            return Ok(None);
        }
        let now = self.connection.query_pointer(self.root)?.reply()?;
        let (at, held) = (at(now.root_x, now.root_y), modifiers(now.mask));
        let panel = self.create(beside(at, picture.max(Size::new(1, 1))), Role::Popup)?;
        self.connection.map_window(panel.0)?;
        if !self.grab(panel, Shared { mouse: false, keys: false })? {
            self.close(panel)?;
            self.drags.news.push_back(DragNews::Ended(number, DragEnd::Cancelled));
            return Ok(None);
        }
        let place = Place { at, time: self.input, action: asked(actions, held) };
        let (connection, selections) = (&self.connection, &mut self.selections);
        self.drags.begin(connection, selections, number, formats, actions, place)?;
        let news = Some((at, held, self.input));
        self.hand = Some(Hand {
            origin,
            panel,
            actions: actions.to_vec(),
            news,
            shape: None,
            is_fine_anywhere: false,
        });
        self.steer()?;
        // The button may have come up before the pointer was ours, and would never do so again.
        if !now.mask.contains(KeyButMask::BUTTON1) {
            self.end_drag(|out| out.release(Instant::now()))?;
        }
        self.connection.flush()?;
        Ok(self.hand.as_ref().map(|hand| hand.panel))
    }

    /// Something comes of what is dragged now where nobody takes it, too: the pointer does not say no there.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn drag_is_fine_anywhere(&mut self) -> Result<(), Error> {
        if let Some(hand) = &mut self.hand {
            hand.is_fine_anywhere = true;
        }
        self.speak()?;
        self.connection.flush()?;
        Ok(())
    }

    /// Moves what is dragged to where the pointer is.
    fn steer(&mut self) -> Result<(), Error> {
        let Some(hand) = &mut self.hand else {
            return Ok(());
        };
        if let Some((at, held, time)) = hand.news.take() {
            let size = self.windows.get(&hand.panel.0).map_or_else(Size::default, |s| s.size);
            let to = beside(at, size);
            let change = ConfigureWindowAux::new().x(to.x()).y(to.y()).stack_mode(StackMode::ABOVE);
            // Out of the way first, or it would be what is under the pointer.
            self.connection.configure_window(hand.panel.0, &change)?;
            let action = asked(&hand.actions, held);
            let over = self.drags.find(&self.connection, self.root, at)?;
            if let Some(out) = self.drags.held() {
                out.moved(over, Place { at, time, action });
            }
        }
        self.speak()
    }

    fn speak(&mut self) -> Result<(), Error> {
        let windows = &self.windows;
        let is_ours = |window: u32| windows.contains_key(&window);
        self.drags.speak(&self.connection, self.selections.owner, is_ours)?;
        let Some(hand) = &mut self.hand else {
            return Ok(());
        };
        let accepted = self.drags.held().and_then(|out| out.accepted());
        let glyph = shape(accepted.or(if_nobody(&hand.actions, hand.is_fine_anywhere)));
        if hand.shape != Some(glyph) {
            hand.shape = Some(glyph);
            let panel = hand.panel;
            self.set_cursor(panel, Some(glyph))?;
        }
        Ok(())
    }

    /// Lets go of the pointer, after telling the drag why.
    fn end_drag(&mut self, how: impl FnOnce(&mut Out)) -> Result<(), Error> {
        self.steer()?;
        if let Some(out) = self.drags.held() {
            how(out);
        }
        if let Some(hand) = self.hand.take() {
            self.close(hand.panel)?;
            // The popup window had them before, and they went with the panel.
            if let Some(corner) = &mut self.corner {
                let now = Instant::now();
                corner.takes = Some((now.checked_add(TAKE_FOR).unwrap_or(now), now));
            }
            self.take_hold()?;
        }
        self.speak()
    }

    /// Takes the input that belongs to a drag. False for any other event.
    #[expect(clippy::wildcard_enum_match_arm, reason = "x11rb names every event of X11")]
    fn dragged(&mut self, event: &X) -> Result<bool, Error> {
        let Some(hand) = &mut self.hand else {
            return Ok(false);
        };
        let panel = hand.panel.0;
        let is_up = match event {
            X::XinputMotion(e) if e.event == panel => {
                hand.news = Some((fixed(e.root_x, e.root_y), held(&e.mods), e.time));
                false
            }
            X::MotionNotify(e) if e.event == panel => {
                hand.news = Some((at(e.root_x, e.root_y), modifiers(e.state), e.time));
                false
            }
            X::XinputButtonRelease(e) if e.event == panel => {
                hand.news = Some((fixed(e.root_x, e.root_y), held(&e.mods), e.time));
                self.input = e.time;
                e.detail == 1
            }
            X::ButtonRelease(e) if e.event == panel => {
                hand.news = Some((at(e.root_x, e.root_y), modifiers(e.state), e.time));
                self.input = e.time;
                e.detail == 1
            }
            X::KeyPress(e) | X::KeyRelease(e) if e.event == panel => {
                let is_press = e.response_type & 0x7f == KEY_PRESS_EVENT;
                let key = self.keymap.key(e.detail, e.state.into());
                if is_press && matches!(key, Some((Key::Escape, _))) {
                    self.end_drag(Out::cancel)?;
                    return Ok(true);
                }
                // The event tells which keys were held before it, and not since.
                let now = self.connection.query_pointer(self.root)?.reply()?;
                hand.news = Some((at(now.root_x, now.root_y), modifiers(now.mask), e.time));
                false
            }
            X::XinputButtonPress(e) if e.event == panel => false,
            X::ButtonPress(e) if e.event == panel => false,
            _ => return Ok(false),
        };
        if is_up {
            self.end_drag(|out| out.release(Instant::now()))?;
        }
        Ok(true)
    }

    /// Says whether something dragged over a window may be dropped where it is, and what would
    /// become of it. It may change without a movement.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn answer_drag(&mut self, id: WindowId, verdict: Option<Action>) -> Result<(), Error> {
        self.drags.answer(&self.connection, id.0, verdict)
    }

    /// Reads what was dropped, in the first of these formats that there is, or refuses it with
    /// `None`. `Incoming::Read` answers with the same token; false when it will not. The other
    /// program is told that we are done as soon as the data is here.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn take_drop(&mut self, token: u64, want: Option<Want>) -> Result<bool, Error> {
        self.drags.take(&self.connection, &mut self.selections, token, want)
    }

    /// Answers `DragNews::Wanted`, with nothing for data that cannot be had.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn give(&mut self, request: u64, bytes: Option<Vec<u8>>) -> Result<(), Error> {
        self.drags.give(&self.connection, &mut self.selections, request, bytes)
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
        self.take_hold()?;
        self.startups.expire(&self.connection, self.selections.owner)?;
        self.drags.expire(Instant::now());
        self.speak()?;
        loop {
            if let Some((token, got)) = self.selections.take_done() {
                self.drags.read(&self.connection, token, got != Got::Nothing)?;
                return Ok(Some(Incoming::Read(token, got)));
            }
            self.tend_films()?;
            if let Some(incoming) = self.ready.pop_front() {
                return Ok(Some(incoming));
            }
            if let Some(news) = self.drags.news.pop_front() {
                return Ok(Some(Incoming::Drag(news)));
            }
            let Some(event) = self.connection.poll_for_event()? else {
                // Only the last of many movements counts.
                if self.hand.as_ref().is_some_and(|hand| hand.news.is_some()) {
                    self.steer()?;
                    continue;
                }
                // Whoever waits for an answer from us gets it now.
                self.connection.flush()?;
                return Ok(None);
            };
            if let Some((window, event)) = self.translate(event)? {
                return Ok(Some(Incoming::Window(WindowId(window), event)));
            }
        }
    }

    /// Sleeps until the server sends something, `wake` or one of `lines` can be read, one of those that are marked can be written to, or `limit` has passed. Call it
    /// only once `next_incoming` has returned `None`.
    ///
    /// # Errors
    /// When the system refuses to wait.
    pub fn wait(
        &self,
        wake: BorrowedFd<'_>,
        lines: &[(BorrowedFd<'_>, bool)],
        limit: Option<Duration>,
    ) -> Result<(), Error> {
        self.connection.flush()?;
        let rests = self.windows.values().filter_map(|surface| surface.rests);
        let due = rests.chain(self.selections.deadline()).chain(self.drags.due());
        let takes = self.corner.as_ref().and_then(|corner| corner.takes).map(|(_, next)| next);
        let due = due.chain(self.startups.due()).chain(takes).min();
        let due = due.map(|due| due.saturating_duration_since(Instant::now()));
        let films = self.films.values().filter_map(Film::due);
        let due = due.into_iter().chain(films.map(|due| due.since(Time::now())));
        let limit = limit.into_iter().chain(due).min().map(|limit| Timespec {
            tv_sec: i64::try_from(limit.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: limit.subsec_nanos().into(),
        });
        let server = self.connection.stream().as_fd();
        let mut all = vec![PollFd::new(&server, PollFlags::IN), PollFd::new(&wake, PollFlags::IN)];
        all.extend(lines.iter().map(|(line, writes)| {
            PollFd::new(line, if *writes { PollFlags::IN | PollFlags::OUT } else { PollFlags::IN })
        }));
        match poll(&mut all, limit.as_ref()) {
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
        if !made_up && self.dragged(&event)? {
            return Ok(None);
        }
        let (window, event) = match event {
            X::Error(why) => return Err(Error::Refused(Box::new(why))),
            X::Expose(e) if self.tray.exposed(&self.connection, e.window)? => return Ok(None),
            X::Expose(e) => {
                if let Some(film) = self.films.get_mut(&e.window).filter(|_| e.count == 0) {
                    film.repair(&self.connection)?;
                }
                let (w, h) = (e.width.into(), e.height.into());
                (e.window, Some(Event::Exposed(Rect::new(e.x.into(), e.y.into(), w, h))))
            }
            X::ConfigureNotify(e) => {
                let (w, h) = (i32::from(e.width).min(MAX_SIDE), i32::from(e.height).min(MAX_SIDE));
                let size = Size::new(w, h);
                let icon = self.tray.resized(&self.connection, e.window, size)?;
                (e.window, icon.or_else(|| self.resized(e.window, size)))
            }
            X::MappingNotify(_) => {
                self.keymap = Keymap::load(&self.connection)?;
                return Ok(None);
            }
            X::ClientMessage(e) if e.type_ == self.settings.manager => {
                // The second number is the selection that has a new owner (ICCCM 2.8).
                let selection = e.data.as_data32().get(1).copied().unwrap_or(NONE);
                if self.settings.is_daemon(selection) {
                    self.settings_changed()?;
                } else if self.tray.is_tray(selection) {
                    self.dock()?;
                }
                return Ok(None);
            }
            X::ClientMessage(e) => {
                let (connection, owner) = (&self.connection, self.selections.owner);
                let windows = &self.windows;
                let is_ours =
                    |id: u32| windows.get(&id).is_some_and(|window| window.role == Role::Window);
                if self.drags.heard(connection, self.root, owner, is_ours, &e)? {
                    self.speak()?;
                    return Ok(None);
                }
                (e.window, self.message(&e)?)
            }
            X::ReparentNotify(e) => {
                self.tray.moved(&self.connection, e.window, e.parent)?;
                return Ok(None);
            }
            X::DestroyNotify(e) => {
                self.tray.vanished(&self.connection, e.window)?;
                self.drags.vanished(e.window);
                self.speak()?;
                return Ok(None);
            }
            X::SelectionNotify(e) => {
                self.selections.answered(&self.connection, &e)?;
                return Ok(None);
            }
            X::FocusIn(e) if real_focus(e.mode, e.detail) => (e.event, Some(Event::Active(true))),
            X::FocusOut(e) if real_focus(e.mode, e.detail) => {
                self.compose.reset();
                (e.event, Some(Event::Active(false)))
            }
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
            X::SelectionRequest(e) if self.drags.is_selection(e.selection) => {
                self.drags.asked(&self.connection, &e)?;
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
            X::PropertyNotify(e)
                if e.atom == self.atoms._NET_WM_STATE && self.windows.contains_key(&e.window) =>
            {
                (e.window, self.state_changed(e.window)?)
            }
            X::PropertyNotify(e) => {
                self.foreign_property(&e)?;
                return Ok(None);
            }
            X::LeaveNotify(e) => (e.event, Some(Event::PointerLeft)),
            other => return self.translate_input(other),
        };
        Ok(self.of_open_window(window, event))
    }

    /// A window of another program says something new: the panel, or whoever takes data.
    fn foreign_property(&mut self, e: &PropertyNotifyEvent) -> Result<(), Error> {
        if self.tray.recoloured(&self.connection, e.window, e.atom)? {
            return Ok(());
        }
        self.selections.property_changed(&self.connection, e)
    }

    /// Which key went down. What it types follows.
    fn key_down(&mut self, window: u32, code: u8, state: u16, is_repeat: bool) -> Option<Event> {
        if self.hands_keys_over {
            let key = self.keymap.raw(code, state, KeyWay::down(is_repeat));
            self.ready.push_back(Incoming::Key(WindowId(window), key));
            return None;
        }
        let pressed = self.keymap.press(code, state);
        for typed in self.typed_by(pressed) {
            self.ready.push_back(Incoming::Window(WindowId(window), typed));
        }
        Some(self.went_down(pressed, state, is_repeat))
    }

    fn went_down(&self, pressed: Option<Pressed>, state: u16, is_repeat: bool) -> Event {
        if is_repeat {
            return Event::KeyRepeats;
        }
        let pressed = pressed.filter(|_| !self.keymap.holds_others(state));
        Event::KeyDown(pressed.and_then(|key| Hotkey::pressed(key.symbol, key.held)))
    }

    /// From now on keys come as `Incoming::Key`, or no longer do. What each means is then asked with `meaning_of`: an input method has
    /// the first claim on it.
    pub const fn hand_over_keys(&mut self, does: bool) {
        self.hands_keys_over = does;
    }

    /// What a key means that nobody else had a use for: the events that would have come in its place.
    pub fn meaning_of(&mut self, key: RawKey) -> Vec<Event> {
        let is_repeat = match key.way {
            KeyWay::Up => return Vec::new(),
            KeyWay::Down => false,
            KeyWay::Repeats => true,
        };
        let pressed = self.keymap.pressed(key);
        let down = self.went_down(pressed, key.state, is_repeat);
        std::iter::once(down).chain(self.typed_by(pressed)).collect()
    }

    /// What a key types, alone or with those before it.
    fn typed_by(&mut self, pressed: Option<Pressed>) -> Vec<Event> {
        let Some(Pressed { symbol, key, held }) = pressed else {
            return Vec::new();
        };
        let fed = self.compose.feed(symbol, key, held);
        let key = key.map(|key| Event::Key(key, held));
        let (text, key) = match fed {
            Fed::Key => return key.into_iter().collect(),
            Fed::Nothing => return Vec::new(),
            Fed::Text(text) => (text, None),
            Fed::TextAndKey(text) => (text, key),
        };
        let typed = text.chars().map(|c| Event::Key(Key::Char(c), Modifiers::default()));
        typed.chain(key).collect()
    }

    /// The events of the keyboard and the pointer, in the core protocol and in `XInput` 2.
    #[expect(clippy::wildcard_enum_match_arm, reason = "x11rb names every event of X11")]
    fn translate_input(&mut self, event: X) -> Result<Option<(u32, Event)>, Error> {
        let mut by_fingers = false;
        let (window, event) = match event {
            X::PresentCompleteNotify(e) => {
                if let Some(film) = self.films.get_mut(&e.window) {
                    film.completed(&self.connection, &e)?;
                }
                return Ok(None);
            }
            X::KeyPress(e) => {
                self.used(e.event, e.time)?;
                // While a key is held, the server says that it went up and down at the same moment.
                let is_repeat = self.key_up.take() == Some((e.detail, e.time));
                (e.event, self.key_down(e.event, e.detail, e.state.into(), is_repeat))
            }
            X::KeyRelease(e) => {
                self.key_up = Some((e.detail, e.time));
                if self.hands_keys_over {
                    let key = self.keymap.raw(e.detail, e.state.into(), KeyWay::Up);
                    self.ready.push_back(Incoming::Key(WindowId(e.event), key));
                }
                return Ok(None);
            }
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
                by_fingers = self.wheels.as_ref().is_some_and(|w| w.is_touchpad(e.sourceid));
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
                by_fingers = wheels.is_touchpad(e.sourceid);
                match wheels.moved(e.sourceid, &e.valuator_mask, &e.axisvalues, e.time) {
                    None => (e.event, Some(Event::PointerMoved(at))),
                    // Scrolling does not move the pointer.
                    Some((_, 0)) => return Ok(None),
                    Some((way, by)) => {
                        self.used(e.event, e.time)?;
                        (e.event, Some(way.event(at, by, held(&e.mods))))
                    }
                }
            }
            X::XinputEnter(_) => {
                self.wheels.get_or_insert_default().forget();
                return Ok(None);
            }
            X::XinputDeviceChanged(e) => {
                // Another device may have this number by now.
                let asked = self.connection.xinput_xi_list_properties(e.sourceid)?;
                let known = asked.reply().map(|known| known.properties).unwrap_or_default();
                let is_touchpad = is_touchpads(&self.atoms, &known);
                let wheels = self.wheels.get_or_insert_default();
                wheels.learn(e.sourceid, &e.classes);
                wheels.note(e.sourceid, is_touchpad);
                return Ok(None);
            }
            _ => return Ok(None),
        };
        let told = self.of_open_window(window, event);
        Ok(told.map(|(window, event)| (window, self.with_fingers(window, event, by_fingers))))
    }

    /// Before the first event that scrolls: what does.
    fn with_fingers(&mut self, window: u32, event: Event, by_fingers: bool) -> Event {
        let scrolls = matches!(event, Event::Wheel(..) | Event::WheelAside(..));
        let now = Some((window, by_fingers));
        if !scrolls || self.fingers == now || !self.windows.contains_key(&window) {
            return event;
        }
        self.fingers = now;
        self.ready.push_front(Incoming::Window(WindowId(window), event));
        Event::Fingers(by_fingers)
    }

    /// An event may still come for a window that has just been closed.
    fn of_open_window(&self, window: u32, event: Option<Event>) -> Option<(u32, Event)> {
        let is_open = self.windows.contains_key(&window) || self.tray.window() == Some(window);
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
            4 => Some(Event::Wheel(at, -STEP, held)),
            5 => Some(Event::Wheel(at, STEP, held)),
            6 => Some(Event::WheelAside(at, -STEP, held)),
            7 => Some(Event::WheelAside(at, STEP, held)),
            other => button(other).map(|b| Event::Pressed(at, b, held, time)),
        })
    }

    /// Notes the user's input, for the window manager too: it lets a new window take the keyboard
    /// only from one used no later than what the new one answers.
    fn used(&mut self, window: u32, time: Timestamp) -> Result<(), Error> {
        self.input = time;
        if self.windows.get(&window).is_some_and(|surface| surface.role == Role::Window) {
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
        | EventMask::KEY_RELEASE
        | EventMask::BUTTON_PRESS
        | EventMask::BUTTON_RELEASE
        | EventMask::POINTER_MOTION
        | EventMask::LEAVE_WINDOW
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
fn find_wheels(connection: &RustConnection, atoms: &Atoms) -> Option<Wheels> {
    let version = connection.xinput_xi_query_version(2, 1).ok()?.reply().ok()?;
    if (version.major_version, version.minor_version) < (2, 1) {
        return None;
    }
    let devices = connection.xinput_xi_query_device(Device::ALL).ok()?.reply().ok()?;
    let mut wheels = Wheels::new(&devices.infos);
    // All are asked before the first answer is waited for.
    let ask = |device: &XIDeviceInfo| {
        Some((device.deviceid, connection.xinput_xi_list_properties(device.deviceid).ok()?))
    };
    let asked: Vec<_> = devices.infos.iter().filter_map(ask).collect();
    for (device, answer) in asked {
        wheels
            .note(device, answer.reply().is_ok_and(|known| is_touchpads(atoms, &known.properties)));
    }
    Some(wheels)
}

/// Whether these are the properties of a touchpad: by what its driver says of it, as GTK 3 finds out. Nothing in the events
/// tells.
fn is_touchpads(atoms: &Atoms, properties: &[Atom]) -> bool {
    properties.iter().any(|property| [atoms.TAPPING, atoms.SYNAPTICS].contains(property))
}

/// Where what is dragged goes: beside the pointer and never under it.
fn beside(at: Point, size: Size) -> Rect {
    Rect::new(at.x.saturating_add(12), at.y.saturating_add(12), size.w(), size.h())
}

/// What the user asks for with the keys they hold, as GTK 3 has it. Without any it is a copy if there
/// can be one, so that no program moves files by default.
fn asked(actions: &[Action], held: Modifiers) -> Action {
    let wish = match (held.ctrl, held.shift) {
        (true, true) => Action::Link,
        (false, true) => Action::Move,
        (_, false) => Action::Copy,
    };
    let known = [wish, Action::Copy].into_iter().find(|action| actions.contains(action));
    known.or(actions.first().copied()).unwrap_or(Action::Copy)
}

/// What a drop would do where nobody takes it, if something comes of it there.
fn if_nobody(actions: &[Action], is_fine: bool) -> Option<Action> {
    actions.first().copied().filter(|_| is_fine)
}

/// The glyph of X's own cursor font for what a drop would do.
const fn shape(action: Option<Action>) -> u16 {
    match action {
        // X_cursor, a cross.
        None => 0,
        // left_ptr, the plain arrow.
        Some(Action::Copy) => 68,
        // fleur, four arrows.
        Some(Action::Move) => 52,
        // hand2.
        Some(Action::Link) => 60,
        // question_arrow.
        Some(Action::Ask) => 92,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pointer_says_no_where_nobody_takes_it_unless_that_is_fine() {
        let actions = [Action::Move, Action::Copy];
        assert_eq!(shape(if_nobody(&actions, false)), shape(None));
        assert_eq!(shape(if_nobody(&actions, true)), shape(Some(Action::Move)));
    }
}
