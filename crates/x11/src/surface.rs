//! One window's pixels on their way to the server.

use std::time::{Duration, Instant};

use paranoid_ui_base::{Canvas, Pointer, Rect, Size};
use x11rb::connection::RequestConnection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{ConnectionExt as _, Gcontext, ImageFormat};
use x11rb::rust_connection::RustConnection;

use crate::Error;
use crate::frame::SharedFrame;

/// What a window is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Window,
    /// Holds the mouse and keyboard while it is open.
    Popup,
    /// Takes no input.
    Tip,
}

#[derive(Debug)]
pub(crate) struct Surface {
    pub(crate) window: u32,
    pub(crate) size: Size,
    pub(crate) role: Role,
    pub(crate) pointer: Pointer,
    /// It has all of a monitor.
    pub(crate) is_full: bool,
    gc: Gcontext,
    depth: u8,
    shared: Option<SharedFrame>,
    can_share: bool,
    /// The server is still reading the shared frame.
    busy: bool,
    /// When we heard that the server has read the last frame.
    pub(crate) read_at: Option<Instant>,
    /// When the window has not changed for a while: the shared frame is then given back.
    pub(crate) rests: Option<Instant>,
}

/// A window that has not changed for this long is not being scrolled or typed in. Its shared frame, as
/// large as the window, is only a copy: making another takes less than a millisecond.
const REST: Duration = Duration::from_secs(1);

impl Surface {
    pub(crate) const fn new(
        window: u32,
        size: Size,
        role: Role,
        (gc, depth, can_share): (Gcontext, u8, bool),
    ) -> Self {
        Self {
            window,
            size,
            role,
            pointer: Pointer::Arrow,
            is_full: false,
            gc,
            depth,
            shared: None,
            can_share,
            busy: false,
            read_at: None,
            rests: None,
        }
    }

    /// Draws with another graphics context from now on.
    pub(crate) const fn draw_with(&mut self, gc: Gcontext) {
        self.gc = gc;
    }

    pub(crate) const fn ready(&self) -> bool {
        !self.busy
    }

    /// The server has read the shared frame.
    pub(crate) fn read(&mut self) {
        let now = Instant::now();
        self.busy = false;
        self.read_at = Some(now);
        self.rests = now.checked_add(REST);
    }

    /// Gives the shared frame back once it has rested long enough.
    pub(crate) fn rest(&mut self, connection: &RustConnection) -> Result<(), Error> {
        if self.rests.is_some_and(|due| due <= Instant::now()) {
            self.release(connection)?;
        }
        Ok(())
    }

    pub(crate) fn present(
        &mut self,
        connection: &RustConnection,
        canvas: &Canvas,
        damage: Rect,
    ) -> Result<(), Error> {
        let damage = damage.intersect(Rect::of(canvas.size()));
        if damage.is_empty() {
            return Ok(());
        }
        self.read_at = None;
        let bytes = canvas.rows(damage);
        let room = canvas.rows(Rect::of(canvas.size())).len();
        if self.share(connection, room, bytes)? {
            self.present_shared(connection, damage, canvas.size().w())
        } else {
            self.present_sent(connection, damage, (canvas.size().w(), bytes))
        }
    }

    /// Puts `bytes` in a shared frame with room for `room` of them, if there can be one.
    fn share(
        &mut self,
        connection: &RustConnection,
        room: usize,
        bytes: &[u8],
    ) -> Result<bool, Error> {
        if !self.can_share {
            return Ok(false);
        }
        if self.shared.as_ref().is_none_or(|frame| !frame.holds(room)) {
            self.release(connection)?;
            // Half as much again, so that dragging an edge does not make a new one each time.
            self.shared = SharedFrame::new(connection, room.saturating_add(room / 2));
        }
        // A frame that cannot be made or written now never will be: send pixels from here on.
        self.can_share = self.shared.as_ref().is_some_and(|frame| frame.write(bytes).is_ok());
        Ok(self.can_share)
    }

    pub(crate) fn release(&mut self, connection: &RustConnection) -> Result<(), Error> {
        self.rests = None;
        self.shared.take().map_or(Ok(()), |frame| frame.release(connection))
    }

    /// The shared frame has the whole rows that the damage touches.
    fn present_shared(
        &mut self,
        connection: &RustConnection,
        damage: Rect,
        width: i32,
    ) -> Result<(), Error> {
        let Some(frame) = &self.shared else {
            return Ok(());
        };
        let (w, h) = (side(damage.w()), side(damage.h()));
        let x = offset(damage.x());
        let format = ImageFormat::Z_PIXMAP.into();
        connection.shm_put_image(
            self.window,
            self.gc,
            side(width),
            h,
            side(damage.x()),
            0,
            w,
            h,
            x,
            offset(damage.y()),
            self.depth,
            format,
            true,
            frame.segment,
            0,
        )?;
        self.busy = true;
        self.rests = None;
        Ok(())
    }

    fn present_sent(
        &mut self,
        connection: &RustConnection,
        damage: Rect,
        (width, bytes): (i32, &[u8]),
    ) -> Result<(), Error> {
        let bytes_of = |pixels: i32| usize::try_from(pixels).unwrap_or(0).saturating_mul(4);
        let (stride, start) = (bytes_of(width).max(1), bytes_of(damage.x()));
        let shown = start..start.saturating_add(bytes_of(damage.w()));
        // The request's own header takes 28 bytes at most.
        let room = connection.maximum_request_bytes().saturating_sub(28);
        let rows = room.checked_div(shown.len()).unwrap_or(1).clamp(1, 1024);
        let format = ImageFormat::Z_PIXMAP;
        let tops = (damage.y()..damage.bottom()).step_by(rows);
        for (y, part) in tops.zip(bytes.chunks(rows.saturating_mul(stride))) {
            let h = u16::try_from(part.len().checked_div(stride).unwrap_or(0)).unwrap_or(0);
            let (x, y, w) = (offset(damage.x()), offset(y), side(damage.w()));
            let packed: Vec<u8>;
            let part = if shown.len() == stride {
                part
            } else {
                let rows = part.chunks_exact(stride).filter_map(|row| row.get(shown.clone()));
                packed = rows.flatten().copied().collect();
                &packed
            };
            connection.put_image(format, self.window, self.gc, w, h, x, y, 0, self.depth, part)?;
        }
        self.rests = Instant::now().checked_add(REST);
        Ok(())
    }

    /// It was drawn to not long ago.
    pub(crate) const fn in_use(&self) -> bool {
        self.busy || self.rests.is_some()
    }
}

/// A side as the protocol has it. Sides here are at most `MAX_SIDE`.
pub(crate) fn side(value: i32) -> u16 {
    u16::try_from(value).unwrap_or(1)
}

pub(crate) fn offset(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(0)
}
