//! One window's pixels on their way to the server.

use paranoid_ui_base::{Canvas, Rect, Size};
use x11rb::connection::RequestConnection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::{ConnectionExt as _, Gcontext, ImageFormat};
use x11rb::rust_connection::RustConnection;

use crate::Error;
use crate::frame::SharedFrame;

#[derive(Debug)]
pub(crate) struct Surface {
    pub(crate) window: u32,
    pub(crate) size: Size,
    pub(crate) is_popup: bool,
    gc: Gcontext,
    depth: u8,
    shared: Option<SharedFrame>,
    can_share: bool,
    /// The server is still reading the shared frame.
    pub(crate) busy: bool,
}

impl Surface {
    pub(crate) const fn new(
        window: u32,
        size: Size,
        is_popup: bool,
        (gc, depth, can_share): (Gcontext, u8, bool),
    ) -> Self {
        Self { window, size, is_popup, gc, depth, shared: None, can_share, busy: false }
    }

    pub(crate) fn present(
        &mut self,
        connection: &RustConnection,
        canvas: &Canvas,
        damage: Rect,
    ) -> Result<(), Error> {
        let band = Rect::new(0, damage.y(), canvas.size().w(), damage.h());
        let band = band.intersect(Rect::of(canvas.size()));
        if damage.is_empty() || band.is_empty() {
            return Ok(());
        }
        let bytes = canvas.rows(band);
        let room = canvas.rows(Rect::of(canvas.size())).len();
        if self.share(connection, room, bytes)? {
            self.present_shared(connection, band)
        } else {
            self.present_sent(connection, band, bytes)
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
        self.shared.take().map_or(Ok(()), |frame| frame.release(connection))
    }

    fn present_shared(&mut self, connection: &RustConnection, band: Rect) -> Result<(), Error> {
        let Some(frame) = &self.shared else {
            return Ok(());
        };
        let (w, h) = (side(band.w()), side(band.h()));
        let format = ImageFormat::Z_PIXMAP.into();
        connection.shm_put_image(
            self.window,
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

    fn present_sent(
        &self,
        connection: &RustConnection,
        band: Rect,
        bytes: &[u8],
    ) -> Result<(), Error> {
        let stride = usize::try_from(band.w()).unwrap_or(0).saturating_mul(4).max(1);
        // The request's own header takes 28 bytes at most.
        let room = connection.maximum_request_bytes().saturating_sub(28);
        let rows = room.checked_div(stride).unwrap_or(1).clamp(1, 1024);
        let format = ImageFormat::Z_PIXMAP;
        let tops = (band.y()..band.bottom()).step_by(rows);
        for (y, part) in tops.zip(bytes.chunks(rows.saturating_mul(stride))) {
            let h = u16::try_from(part.len().checked_div(stride).unwrap_or(0)).unwrap_or(0);
            let (w, y) = (side(band.w()), offset(y));
            connection.put_image(format, self.window, self.gc, w, h, 0, y, 0, self.depth, part)?;
        }
        Ok(())
    }
}

/// A side as the protocol has it. Sides here are at most `MAX_SIDE`.
pub(crate) fn side(value: i32) -> u16 {
    u16::try_from(value).unwrap_or(1)
}

pub(crate) fn offset(value: i32) -> i16 {
    i16::try_from(value).unwrap_or(0)
}
