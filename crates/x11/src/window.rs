use std::fmt;
use std::os::fd::{AsFd, BorrowedFd};
use std::time::Duration;

use paranoid_ui_base::{Button, Canvas, Event, MAX_SIDE, Modifiers, Point, Rect, Size};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::Event as X;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ClientMessageEvent, ConnectionExt as _, CreateGCAux, CreateWindowAux,
    EventMask, Gcontext, Gravity, ImageFormat, ImageOrder, KeyButMask, NotifyDetail, PropMode,
    Screen, VisualClass, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::Error;
use crate::frame::SharedFrame;
use crate::keys::Keymap;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS,
        WM_DELETE_WINDOW,
        _NET_WM_PING,
        _NET_WM_NAME,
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
}

/// A window on the screen, and the connection it lives on.
pub struct Window {
    connection: RustConnection,
    id: u32,
    root: u32,
    gc: Gcontext,
    depth: u8,
    atoms: Atoms,
    keymap: Keymap,
    size: Size,
    shared: Option<SharedFrame>,
    can_share: bool,
    /// The server is still reading the shared frame.
    busy: bool,
}

impl fmt::Debug for Window {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Window").field("size", &self.size).finish_non_exhaustive()
    }
}

impl Window {
    /// Connects to the X server `DISPLAY` names and shows a window.
    ///
    /// # Errors
    /// When no server answers, it refuses the window, or its pixels have another format.
    pub fn open(options: &Options) -> Result<Self, Error> {
        let (connection, screen) = RustConnection::connect(None)?;
        let setup = connection.setup();
        let screen = setup.roots.get(screen).ok_or(Error::PixelFormat)?;
        if !supported(setup.image_byte_order, &setup.pixmap_formats, screen) {
            return Err(Error::PixelFormat);
        }
        let (root, depth) = (screen.root, screen.root_depth);
        let (window, gc) = (connection.generate_id()?, connection.generate_id()?);
        let events = EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY
            | EventMask::FOCUS_CHANGE
            | EventMask::KEY_PRESS
            | EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION;
        // No background, and the old pixels stay in the top left corner: the server never paints
        // anything of its own, so resizing does not flicker.
        let look = CreateWindowAux::new().event_mask(events).bit_gravity(Gravity::NORTH_WEST);
        let size = options.size.max(options.min_size).max(Size::new(1, 1));
        let (w, h) = (side(size.w()), side(size.h()));
        let class = WindowClass::INPUT_OUTPUT;
        connection.create_window(0, window, root, 0, 0, w, h, 0, class, 0, &look)?.check()?;
        connection.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?;
        let atoms = Atoms::new(&connection)?.reply()?;
        let keymap = Keymap::load(&connection)?;
        let can_share = connection.shm_query_version().is_ok_and(|cookie| {
            cookie.reply().is_ok_and(|v| (v.major_version, v.minor_version) >= (1, 2))
        });
        let window = Self {
            connection,
            id: window,
            root,
            gc,
            depth,
            atoms,
            keymap,
            size,
            shared: None,
            can_share,
            busy: false,
        };
        window.describe(options)?;
        window.connection.map_window(window.id)?;
        window.connection.flush()?;
        Ok(window)
    }

    fn describe(&self, options: &Options) -> Result<(), Error> {
        let protocols = [self.atoms.WM_DELETE_WINDOW, self.atoms._NET_WM_PING];
        let name = self.atoms.WM_PROTOCOLS;
        let atom = AtomEnum::ATOM;
        let replace = PropMode::REPLACE;
        self.connection.change_property32(replace, self.id, name, atom, &protocols)?;
        // Two strings, each ending in NUL (ICCCM 4.1.2.5); one inside would split them.
        let class = options.class.replace('\0', "");
        let class = format!("{class}\0{class}\0");
        let (name, string) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
        self.connection.change_property8(replace, self.id, name, string, class.as_bytes())?;
        self.set_min_size(options.min_size)?;
        self.set_title(&options.title)
    }

    /// # Errors
    /// When the connection is lost.
    pub fn set_title(&self, title: &str) -> Result<(), Error> {
        let kind = self.atoms.UTF8_STRING;
        let title = title.as_bytes();
        for name in [self.atoms._NET_WM_NAME, AtomEnum::WM_NAME.into()] {
            self.connection.change_property8(PropMode::REPLACE, self.id, name, kind, title)?;
        }
        Ok(())
    }

    /// Asks the window manager not to make the window smaller.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn set_min_size(&self, min: Size) -> Result<(), Error> {
        let hints = x11rb::properties::WmSizeHints {
            min_size: Some((min.w().max(1), min.h().max(1))),
            ..Default::default()
        };
        hints.set_normal_hints(&self.connection, self.id)?;
        Ok(())
    }

    /// Beeps, or whatever the desktop does instead.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn bell(&self) -> Result<(), Error> {
        self.connection.bell(0)?;
        Ok(())
    }

    #[must_use]
    pub const fn size(&self) -> Size {
        self.size
    }

    /// Whether a new frame can be taken now. After `present`, not until the server has read it;
    /// an event then arrives and ends `wait`.
    #[must_use]
    pub const fn ready(&self) -> bool {
        !self.busy
    }

    /// Shows the rows of `canvas` that `damage` touches.
    ///
    /// # Errors
    /// When the connection is lost.
    pub fn present(&mut self, canvas: &Canvas, damage: Rect) -> Result<(), Error> {
        let band = Rect::new(0, damage.y(), canvas.size().w(), damage.h());
        let band = band.intersect(Rect::of(canvas.size()));
        if band.is_empty() {
            return Ok(());
        }
        let bytes = canvas.rows(band);
        if self.share(canvas.rows(Rect::of(canvas.size())).len(), bytes)? {
            self.present_shared(band)?;
        } else {
            self.present_sent(band, bytes)?;
        }
        self.connection.flush()?;
        Ok(())
    }

    /// Puts `bytes` in a shared frame with room for `room` of them, if there can be one.
    fn share(&mut self, room: usize, bytes: &[u8]) -> Result<bool, Error> {
        if !self.can_share {
            return Ok(false);
        }
        if self.shared.as_ref().is_none_or(|frame| !frame.holds(room)) {
            if let Some(old) = self.shared.take() {
                old.release(&self.connection)?;
            }
            // Half as much again, so that dragging an edge does not make a new one each time.
            self.shared = SharedFrame::new(&self.connection, room.saturating_add(room / 2));
        }
        // A frame that cannot be made or written now never will be: send pixels from here on.
        self.can_share = self.shared.as_ref().is_some_and(|frame| frame.write(bytes).is_ok());
        Ok(self.can_share)
    }

    fn present_shared(&mut self, band: Rect) -> Result<(), Error> {
        let Some(frame) = &self.shared else {
            return Ok(());
        };
        let (w, h) = (side(band.w()), side(band.h()));
        let format = ImageFormat::Z_PIXMAP.into();
        self.connection.shm_put_image(
            self.id,
            self.gc,
            w,
            h,
            0,
            0,
            w,
            h,
            0,
            offset(band.y()),
            self.depth,
            format,
            true,
            frame.segment,
            0,
        )?;
        self.busy = true;
        Ok(())
    }

    fn present_sent(&self, band: Rect, bytes: &[u8]) -> Result<(), Error> {
        let stride = usize::try_from(band.w()).unwrap_or(0).saturating_mul(4).max(1);
        // The request's own header takes 28 bytes at most.
        let room = self.connection.maximum_request_bytes().saturating_sub(28);
        let rows = room.checked_div(stride).unwrap_or(1).clamp(1, 1024);
        let format = ImageFormat::Z_PIXMAP;
        let tops = (band.y()..band.bottom()).step_by(rows);
        for (y, part) in tops.zip(bytes.chunks(rows.saturating_mul(stride))) {
            let h = u16::try_from(part.len().checked_div(stride).unwrap_or(0)).unwrap_or(0);
            let (w, y) = (side(band.w()), offset(y));
            self.connection.put_image(format, self.id, self.gc, w, h, 0, y, 0, self.depth, part)?;
        }
        Ok(())
    }

    /// The next event that has arrived, without waiting. Runs of pointer movement and of resizing
    /// arrive as their last one.
    ///
    /// # Errors
    /// When the connection is lost, or the server refused an earlier request.
    pub fn next_event(&mut self) -> Result<Option<Event>, Error> {
        while let Some(event) = self.connection.poll_for_event()? {
            if let Some(event) = self.translate(event)? {
                return Ok(Some(event));
            }
        }
        Ok(None)
    }

    /// Sleeps until the server sends something, `wake` can be read or `limit` has passed. Call it only once
    /// `next_event` has returned `None`.
    ///
    /// # Errors
    /// When the system refuses to wait.
    pub fn wait(&self, wake: BorrowedFd<'_>, limit: Option<Duration>) -> Result<(), Error> {
        self.connection.flush()?;
        let server = self.connection.stream().as_fd();
        let mut both = [PollFd::new(&server, PollFlags::IN), PollFd::new(&wake, PollFlags::IN)];
        let limit = limit.map(|limit| Timespec {
            tv_sec: i64::try_from(limit.as_secs()).unwrap_or(i64::MAX),
            tv_nsec: limit.subsec_nanos().into(),
        });
        match poll(&mut both, limit.as_ref()) {
            Ok(_) | Err(Errno::INTR) => Ok(()),
            Err(why) => Err(Error::Wait(why.into())),
        }
    }

    #[expect(clippy::wildcard_enum_match_arm, reason = "x11rb names every event of X11")]
    fn translate(&mut self, event: X) -> Result<Option<Event>, Error> {
        // Any client may send any other a made-up event. Input is believed only from the server;
        // what window managers send this way is read below.
        let made_up = event.sent_event();
        Ok(match event {
            X::Error(why) => return Err(Error::Refused(Box::new(why))),
            X::ShmCompletion(_) if !made_up => {
                self.busy = false;
                None
            }
            X::Expose(e) => Some(Event::Exposed(Rect::new(
                e.x.into(),
                e.y.into(),
                e.width.into(),
                e.height.into(),
            ))),
            X::ConfigureNotify(e) => {
                let size =
                    Size::new(i32::from(e.width).min(MAX_SIDE), i32::from(e.height).min(MAX_SIDE));
                (size != self.size).then(|| {
                    self.size = size;
                    Event::Resized(size)
                })
            }
            X::MappingNotify(_) => {
                self.keymap = Keymap::load(&self.connection)?;
                None
            }
            X::ClientMessage(e) => self.message(&e)?,
            X::FocusIn(e) if real_focus(e.detail) => Some(Event::Active(true)),
            X::FocusOut(e) if real_focus(e.detail) => Some(Event::Active(false)),
            _ if made_up => None,
            X::KeyPress(e) => {
                self.keymap.key(e.detail, e.state.into()).map(|(key, held)| Event::Key(key, held))
            }
            X::MotionNotify(e) => Some(Event::PointerMoved(at(e.event_x, e.event_y))),
            X::ButtonPress(e) => match e.detail {
                // Up and left, then down and right.
                4 | 6 => Some(Event::Wheel(at(e.event_x, e.event_y), -STEP, modifiers(e.state))),
                5 | 7 => Some(Event::Wheel(at(e.event_x, e.event_y), STEP, modifiers(e.state))),
                other => button(other).map(|b| {
                    Event::Pressed(at(e.event_x, e.event_y), b, modifiers(e.state), e.time)
                }),
            },
            X::ButtonRelease(e) => {
                button(e.detail).map(|b| Event::Released(at(e.event_x, e.event_y), b))
            }
            _ => None,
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
                *window = self.id;
            }
            let answer = ClientMessageEvent::new(32, self.root, e.type_, data);
            let to = EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT;
            self.connection.send_event(false, self.root, to, answer)?;
        }
        Ok(None)
    }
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

/// Focus that only the pointer's place gives, and that a grab moves for a moment, is not the
/// window's.
fn real_focus(detail: NotifyDetail) -> bool {
    detail != NotifyDetail::POINTER && detail != NotifyDetail::INFERIOR
}

const fn button(detail: u8) -> Option<Button> {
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

/// A side as the protocol has it. Sides here are at most `MAX_SIDE`.
fn side(value: i32) -> u16 {
    u16::try_from(value).unwrap_or(1)
}

fn offset(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(0)
}
