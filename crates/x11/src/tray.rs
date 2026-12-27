//! An icon in a panel's tray: the System Tray Protocol, 0.4, of freedesktop.org, with XEMBED. The
//! panel is another program: it takes our window into its own, and gives it its size.

use std::sync::Arc;

use paranoid_ui_base::{Event, Image, Rect, Size};
use x11rb::connection::Connection;
use x11rb::properties::WmSizeHints;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, BackPixmap, ChangeWindowAttributesAux, ClientMessageEvent, ColormapAlloc,
    ConnectionExt as _, CreateGCAux, CreateWindowAux, EventMask, ImageFormat, PropMode,
    VisualClass, Visualid, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

use crate::Error;

/// The size before the panel says one.
const FIRST: Size = Size::new(22, 22);

/// What is behind an icon that the panel cannot show through: without anything there, each picture would be drawn over
/// the last. A grey on which light and dark ones can be seen, for nobody says what colour the panel has.
const PLAIN: u32 = 0x0080_8080;

/// The largest side drawn. Panels are at most some 128 pixels.
const MAX_SIDE: i32 = 1024;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_SYSTEM_TRAY_COLORS,
        _NET_SYSTEM_TRAY_OPCODE,
        _NET_SYSTEM_TRAY_VISUAL,
        _NET_WM_NAME,
        _XEMBED_INFO,
        UTF8_STRING,
    }
}

/// What a tray icon looks like.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TrayLook {
    /// For people who hear the panel read to them, and for tests.
    pub title: String,
    /// The application's name for the panel (`WM_CLASS`).
    pub class: String,
    /// The same picture in one or more sizes.
    pub icons: Vec<Arc<Image>>,
    /// The same as shapes, of which only the opacity counts: drawn in the colour that the panel names, if it does.
    pub shapes: Vec<Arc<Image>>,
}

/// Our window in the panel.
#[derive(Debug)]
struct Icon {
    window: u32,
    depth: u8,
    size: Size,
    /// The panel has taken it.
    is_taken: bool,
}

#[derive(Debug)]
pub(crate) struct Tray {
    atoms: Atoms,
    root: u32,
    /// Whoever owns it is the panel with the tray.
    selection: Atom,
    look: Option<TrayLook>,
    host: u32,
    /// What the panel wants shapes to be drawn in.
    ink: Option<[u8; 3]>,
    icon: Option<Icon>,
}

impl Tray {
    pub(crate) fn new(
        connection: &RustConnection,
        root: u32,
        screen: usize,
    ) -> Result<Self, Error> {
        let atoms = Atoms::new(connection)?.reply()?;
        let name = format!("_NET_SYSTEM_TRAY_S{screen}");
        let selection = connection.intern_atom(false, name.as_bytes())?.reply()?.atom;
        Ok(Self { atoms, root, selection, look: None, host: NONE, ink: None, icon: None })
    }

    pub(crate) const fn is_tray(&self, selection: Atom) -> bool {
        selection == self.selection
    }

    pub(crate) fn window(&self) -> Option<u32> {
        self.icon.as_ref().filter(|icon| icon.is_taken).map(|icon| icon.window)
    }

    pub(crate) fn size(&self) -> Size {
        self.icon.as_ref().map_or_else(Size::default, |icon| icon.size)
    }

    fn is_ours(&self, window: u32) -> bool {
        self.icon.as_ref().is_some_and(|icon| icon.window == window)
    }

    /// Changes the look, or takes the icon away. True when a panel has yet to be asked for a place.
    pub(crate) fn show(
        &mut self,
        connection: &RustConnection,
        look: Option<TrayLook>,
    ) -> Result<bool, Error> {
        self.look = look;
        if self.look.is_none() {
            self.drop_window(connection)?;
            return Ok(false);
        }
        if let Some(icon) = &self.icon {
            self.name(connection, icon.window)?;
            self.draw(connection)?;
        }
        Ok(self.icon.is_none())
    }

    fn drop_window(&mut self, connection: &RustConnection) -> Result<(), Error> {
        if let Some(icon) = self.icon.take() {
            // The panel may have destroyed it already, with its own.
            connection.destroy_window(icon.window)?.ignore_error();
        }
        Ok(())
    }

    /// Asks the panel for a place, if there is one with a tray. Returns the window to listen to.
    pub(crate) fn dock(&mut self, connection: &RustConnection) -> Result<Option<u32>, Error> {
        self.drop_window(connection)?;
        self.host = connection.get_selection_owner(self.selection)?.reply()?.owner;
        if self.look.is_none() || self.host == NONE {
            return Ok(None);
        }
        let watch = ChangeWindowAttributesAux::new().event_mask(crate::selection::foreign_events());
        connection.change_window_attributes(self.host, &watch)?.ignore_error();
        // After asking to hear of changes: none is missed.
        self.ink = self.read_ink(connection)?;
        let (window, class) = (connection.generate_id()?, WindowClass::INPUT_OUTPUT);
        let events = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY;
        let (w, h) = (22, 22);
        let depth = if let Some(visual) = self.clear_visual(connection)? {
            // A visual that the parent does not have needs all three of these.
            let colors = connection.generate_id()?;
            connection.create_colormap(ColormapAlloc::NONE, colors, self.root, visual)?;
            let look = CreateWindowAux::new()
                .event_mask(events)
                .background_pixel(0)
                .border_pixel(0)
                .colormap(colors);
            connection
                .create_window(32, window, self.root, 0, 0, w, h, 0, class, visual, &look)?
                .check()?;
            // The window keeps it for as long as it needs it.
            connection.free_colormap(colors)?;
            32
        } else {
            let look = CreateWindowAux::new().event_mask(events).background_pixel(PLAIN);
            let same = COPY_DEPTH_FROM_PARENT;
            connection
                .create_window(same, window, self.root, 0, 0, w, h, 0, class, 0, &look)?
                .check()?;
            24
        };
        self.icon = Some(Icon { window, depth, size: FIRST, is_taken: false });
        self.name(connection, window)?;
        // Panels made with GTK take one that names no size for one that hides, and put it aside.
        let least = Some((FIRST.w(), FIRST.h()));
        let hints = WmSizeHints { min_size: least, ..WmSizeHints::default() };
        hints.set_normal_hints(connection, window)?;
        // The version, and that it wants to be seen (XEMBED_MAPPED).
        let (info, replace) = (self.atoms._XEMBED_INFO, PropMode::REPLACE);
        connection.change_property32(replace, window, info, info, &[0, 1])?;
        // SYSTEM_TRAY_REQUEST_DOCK is 0.
        let ask = [CURRENT_TIME, 0, window, 0, 0];
        let ask = ClientMessageEvent::new(32, self.host, self.atoms._NET_SYSTEM_TRAY_OPCODE, ask);
        connection.send_event(false, self.host, EventMask::NO_EVENT, ask)?.ignore_error();
        Ok(Some(window))
    }

    fn name(&self, connection: &RustConnection, window: u32) -> Result<(), Error> {
        let Some(look) = &self.look else {
            return Ok(());
        };
        let (replace, utf8) = (PropMode::REPLACE, self.atoms.UTF8_STRING);
        for name in [self.atoms._NET_WM_NAME, AtomEnum::WM_NAME.into()] {
            connection.change_property8(replace, window, name, utf8, look.title.as_bytes())?;
        }
        let class = look.class.replace('\0', "");
        let class = format!("{class}\0{class}\0");
        let (name, string) = (AtomEnum::WM_CLASS, AtomEnum::STRING);
        connection.change_property8(replace, window, name, string, class.as_bytes())?;
        Ok(())
    }

    /// The colour that the panel has for shapes: the first of its four, each of red, green and blue in 16 bits.
    fn read_ink(&self, connection: &RustConnection) -> Result<Option<[u8; 3]>, Error> {
        /// Foreground, error, warning and success.
        const PARTS: usize = 12;
        let (name, kind) = (self.atoms._NET_SYSTEM_TRAY_COLORS, AtomEnum::CARDINAL);
        // One more than there are, to see that there are no more.
        let reply = connection.get_property(false, self.host, name, kind, 0, 13)?.reply();
        let Ok(reply) = reply else {
            return Ok(None);
        };
        let parts: Vec<u32> = reply.value32().map_or_else(Vec::new, Iterator::collect);
        Ok(if parts.len() == PARTS { ink(&parts) } else { None })
    }

    /// True for the panel's own word on its colours. The icon has them then.
    pub(crate) fn recoloured(
        &mut self,
        connection: &RustConnection,
        window: u32,
        name: Atom,
    ) -> Result<bool, Error> {
        if window == NONE || window != self.host || name != self.atoms._NET_SYSTEM_TRAY_COLORS {
            return Ok(false);
        }
        let ink = self.read_ink(connection)?;
        if ink != self.ink {
            self.ink = ink;
            self.draw(connection)?;
        }
        Ok(true)
    }

    /// The visual the panel wants, if that is one with opacity: 32 bits, colours as everywhere here.
    fn clear_visual(&self, connection: &RustConnection) -> Result<Option<Visualid>, Error> {
        let (name, kind) = (self.atoms._NET_SYSTEM_TRAY_VISUAL, AtomEnum::VISUALID);
        let reply = connection.get_property(false, self.host, name, kind, 0, 1)?.reply();
        let wanted = reply.ok().and_then(|reply| reply.value32()?.next());
        let screens = connection.setup().roots.iter().filter(|screen| screen.root == self.root);
        let deep = screens.flat_map(|screen| &screen.allowed_depths).filter(|d| d.depth == 32);
        let mut visuals = deep.flat_map(|depth| &depth.visuals).filter(|visual| {
            visual.class == VisualClass::TRUE_COLOR
                && (visual.red_mask, visual.green_mask, visual.blue_mask)
                    == (0xff_0000, 0xff00, 0xff)
        });
        let found = visuals.find(|visual| Some(visual.visual_id) == wanted);
        Ok(found.map(|visual| visual.visual_id))
    }

    /// Our window has another parent: the panel took it, or gave it up.
    pub(crate) fn moved(
        &mut self,
        connection: &RustConnection,
        window: u32,
        parent: u32,
    ) -> Result<(), Error> {
        if !self.is_ours(window) {
            return Ok(());
        }
        if parent == self.root {
            return self.drop_window(connection);
        }
        let Some(icon) = &mut self.icon else {
            return Ok(());
        };
        icon.is_taken = true;
        if icon.depth != 32 {
            // What the panel has behind it shows through, if the two are of a kind.
            let behind = connection.get_geometry(parent)?.reply();
            if behind.is_ok_and(|behind| behind.depth == icon.depth) {
                let look =
                    ChangeWindowAttributesAux::new().background_pixmap(BackPixmap::PARENT_RELATIVE);
                connection.change_window_attributes(window, &look)?.ignore_error();
            }
        }
        self.draw(connection)
    }

    pub(crate) fn resized(
        &mut self,
        connection: &RustConnection,
        window: u32,
        size: Size,
    ) -> Result<Option<Event>, Error> {
        let Some(icon) = self.icon.as_mut().filter(|icon| icon.window == window) else {
            return Ok(None);
        };
        let size = Size::new(size.w().min(MAX_SIDE), size.h().min(MAX_SIDE));
        if icon.size == size {
            return Ok(None);
        }
        icon.size = size;
        self.draw(connection)?;
        Ok(Some(Event::Resized(size)))
    }

    /// True for a window that this drew.
    pub(crate) fn exposed(&self, connection: &RustConnection, window: u32) -> Result<bool, Error> {
        if self.is_ours(window) {
            self.draw(connection)?;
        }
        Ok(self.is_ours(window))
    }

    /// The panel is gone, or our window with it. A new panel says that it is there.
    pub(crate) fn vanished(
        &mut self,
        connection: &RustConnection,
        window: u32,
    ) -> Result<(), Error> {
        if self.is_ours(window) || (window == self.host && window != NONE) {
            self.host = NONE;
            self.drop_window(connection)?;
        }
        Ok(())
    }

    /// Draws the whole icon: it is small, and rarely changes.
    fn draw(&self, connection: &RustConnection) -> Result<(), Error> {
        let (Some(icon), Some(look)) = (&self.icon, &self.look) else {
            return Ok(());
        };
        let (all, window) = (Rect::of(icon.size), icon.window);
        if !icon.is_taken || all.is_empty() {
            return Ok(());
        }
        connection.clear_area(false, window, 0, 0, 0, 0)?.ignore_error();
        let shape = self.ink.and_then(|ink| Some((best(&look.shapes, icon.size)?, ink)));
        let image = match shape {
            Some((shape, ink)) => inked(&shape.fitted(icon.size), ink),
            None => match best(&look.icons, icon.size) {
                Some(image) => image.fitted(icon.size),
                None => return Ok(()),
            },
        };
        let small = |n: i32| u16::try_from(n).unwrap_or(0);
        let (w, h) = (small(image.size().w()), small(image.size().h()));
        let place = |n: i32| i16::try_from(n).unwrap_or(0);
        let (x, y) = (place(all.center(w.into())), place(all.middle(h.into())));
        let format = ImageFormat::Z_PIXMAP;
        // Of a window that is not to be seen there is no picture; it is drawn once it is.
        let behind = if icon.depth == 32 {
            Vec::new()
        } else {
            let Ok(got) = connection.get_image(format, window, x, y, w, h, !0)?.reply() else {
                return Ok(());
            };
            got.data
        };
        let pixels = blend(&image, &behind);
        let gc = connection.generate_id()?;
        connection.create_gc(gc, window, &CreateGCAux::new().graphics_exposures(0))?.ignore_error();
        connection
            .put_image(format, window, gc, w, h, x, y, 0, icon.depth, &pixels)?
            .ignore_error();
        connection.free_gc(gc)?.ignore_error();
        Ok(())
    }
}

/// The smallest icon that fills the room, or else the largest.
fn best(icons: &[Arc<Image>], room: Size) -> Option<&Arc<Image>> {
    let side = |icon: &&Arc<Image>| icon.size().w().max(icon.size().h());
    let room = room.w().min(room.h());
    let enough = icons.iter().filter(|icon| side(icon) >= room).min_by_key(side);
    enough.or_else(|| icons.iter().max_by_key(side))
}

/// A colour of three parts with 16 bits each, or none if they have more.
fn ink(parts: &[u32]) -> Option<[u8; 3]> {
    let part = |at: usize| {
        let part = u16::try_from(*parts.get(at)?).ok()?;
        // 65535 is 255 times this, so half of it rounds.
        u8::try_from(u32::from(part).saturating_add(128) / 257).ok()
    };
    Some([part(0)?, part(1)?, part(2)?])
}

/// A shape in one colour.
fn inked(shape: &Image, [r, g, b]: [u8; 3]) -> Image {
    let pixels = shape.pixels().iter().map(|&[.., a]| [r, g, b, a]).collect();
    Image::new(shape.size(), pixels).unwrap_or_default()
}

/// Blue, green, red and opacity for each pixel: over what is behind it, or where that is not given
/// with the colours multiplied by the opacity, as X wants them.
fn blend(image: &Image, behind: &[u8]) -> Vec<u8> {
    let part = |value: u8, share: u8| {
        let product = u32::from(value).saturating_mul(share.into()).saturating_add(127);
        u8::try_from(product / 255).unwrap_or(u8::MAX)
    };
    let mut under = behind.as_chunks::<4>().0.iter();
    let pixels = image.pixels().iter().flat_map(|&[r, g, b, a]| {
        let under = under.next().copied().unwrap_or_default();
        let [below_b, below_g, below_r, _] = under;
        let rest = u8::MAX.saturating_sub(a);
        let mix = |top, below| part(top, a).saturating_add(part(below, rest));
        [mix(b, below_b), mix(g, below_g), mix(r, below_r), a]
    });
    pixels.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(side: i32, pixel: [u8; 4]) -> Arc<Image> {
        let count = usize::try_from(side.saturating_mul(side)).unwrap();
        Arc::new(Image::new(Size::new(side, side), vec![pixel; count]).unwrap())
    }

    #[test]
    fn the_icon_that_needs_the_least_scaling_is_taken() {
        let icons = [48, 16, 24].map(|side| image(side, [0; 4]));
        let taken = |room: i32| best(&icons, Size::new(room, room + 9)).unwrap().size().w();
        assert_eq!([16, 17, 24, 25, 99].map(taken), [16, 24, 24, 48, 48]);
        assert!(best(&[], FIRST).is_none());
    }

    #[test]
    fn a_colour_has_16_bits_a_part() {
        assert_eq!(ink(&[0, 65535, 0x8080, 1]), Some([0, 255, 128]));
        assert_eq!(ink(&[128, 129, 65406]), Some([0, 1, 254]));
        assert_eq!(ink(&[65536, 0, 0]), None);
        assert_eq!(ink(&[0, 0]), None);
    }

    #[test]
    fn opacity_is_kept_or_shows_what_is_behind() {
        let half = image(1, [255, 0, 100, 128]);
        assert_eq!(blend(&half, &[]), [50, 0, 128, 128]);
        assert_eq!(blend(&half, &[0, 255, 0, 0]), [50, 127, 128, 128]);
        assert_eq!(blend(&image(1, [1, 2, 3, 0]), &[9, 8, 7, 0]), [9, 8, 7, 0]);
        assert_eq!(blend(&image(1, [1, 2, 3, 255]), &[9, 8, 7, 0]), [3, 2, 1, 255]);
    }
}
