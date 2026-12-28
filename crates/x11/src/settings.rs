//! The desktop's settings, from its settings daemon (the XSETTINGS specification, 0.5). Another
//! program wrote these bytes, so every length in them is checked.

use std::collections::BTreeMap;

use paranoid_ui_base::Desktop;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask,
};
use x11rb::rust_connection::RustConnection;

use crate::Error;

/// The most settings read. Desktops have some 60.
const MAX_SETTINGS: u32 = 4096;

/// The most words read of them: 1 MiB.
const MAX_WORDS: u32 = 1 << 18;

#[derive(Debug, PartialEq, Eq)]
enum Value {
    Number(i32),
    Text(String),
}

/// Where the settings come from.
#[derive(Debug)]
pub(crate) struct Settings {
    root: u32,
    /// Owned by the daemon.
    selection: Atom,
    property: Atom,
    /// Says that a daemon has started.
    pub(crate) manager: Atom,
    /// The daemon's window.
    owner: u32,
}

impl Settings {
    pub(crate) fn new(
        connection: &RustConnection,
        root: u32,
        screen: usize,
    ) -> Result<Self, Error> {
        let atom = |name: &str| connection.intern_atom(false, name.as_bytes());
        let selection = atom(&format!("_XSETTINGS_S{screen}"))?;
        let (property, manager) = (atom("_XSETTINGS_SETTINGS")?, atom("MANAGER")?);
        // A new daemon tells the root window.
        let look = ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY);
        connection.change_window_attributes(root, &look)?;
        Ok(Self {
            root,
            selection: selection.reply()?.atom,
            property: property.reply()?.atom,
            manager: manager.reply()?.atom,
            owner: 0,
        })
    }

    /// Whether this change of a property is one of the settings.
    pub(crate) const fn is_change(&self, window: u32, property: Atom) -> bool {
        self.owner != 0 && window == self.owner && property == self.property
    }

    pub(crate) const fn is_daemon(&self, selection: Atom) -> bool {
        selection == self.selection
    }

    /// Reads the settings as they are now, and hears of their changes from here on.
    pub(crate) fn read(&mut self, connection: &RustConnection) -> Result<Desktop, Error> {
        self.owner = connection.get_selection_owner(self.selection)?.reply()?.owner;
        let mut desktop = Desktop::default();
        if self.owner != 0 {
            // The daemon may end at any time: what goes wrong with its window is not our error.
            let look = ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE);
            connection.change_window_attributes(self.owner, &look)?.ignore_error();
            let (window, property) = (self.owner, self.property);
            let any = AtomEnum::ANY;
            let reply =
                connection.get_property(false, window, property, any, 0, MAX_WORDS)?.reply();
            if let Some(values) = reply.ok().and_then(|reply| parse(&reply.value)) {
                desktop = from_values(&values);
            }
        }
        if desktop.dpi.is_none() {
            let (name, string) = (AtomEnum::RESOURCE_MANAGER, AtomEnum::STRING);
            let reply = connection.get_property(false, self.root, name, string, 0, MAX_WORDS)?;
            desktop.dpi = dpi_resource(&String::from_utf8_lossy(&reply.reply()?.value));
        }
        Ok(desktop)
    }
}

fn from_values(values: &BTreeMap<String, Value>) -> Desktop {
    let number = |name: &str| match values.get(name) {
        Some(Value::Number(number)) => u32::try_from(*number).ok(),
        Some(Value::Text(_)) | None => None,
    };
    let text = |name: &str| match values.get(name) {
        Some(Value::Text(text)) if !text.is_empty() => Some(text.clone()),
        Some(_) | None => None,
    };
    let is_folder = |name: &String| {
        !name.starts_with('.') && !name.contains('/') && !name.chars().any(char::is_control)
    };
    Desktop {
        font: text("Gtk/FontName"),
        theme: text("Net/ThemeName").filter(is_folder),
        icon_theme: text("Net/IconThemeName").filter(is_folder),
        dpi: number("Xft/DPI").filter(|&dpi| dpi > 0),
        double_click_time: number("Net/DoubleClickTime"),
        double_click_distance: number("Net/DoubleClickDistance"),
        drag_threshold: number("Net/DndDragThreshold"),
        input_method: text("Gtk/IMModule"),
    }
}

/// The resolution among the X resources, for desktops without a settings daemon: `Xft.dpi: 96`.
fn dpi_resource(resources: &str) -> Option<u32> {
    let value = resources.lines().find_map(|line| line.strip_prefix("Xft.dpi:"))?;
    let whole: u32 = value.trim().split('.').next()?.parse().ok()?;
    whole.checked_mul(1024).filter(|&dpi| dpi > 0)
}

/// Takes numbers and text off the front of the bytes.
struct Reader<'a> {
    bytes: &'a [u8],
    is_big: bool,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.bytes.split_at_checked(count)?;
        self.bytes = rest;
        Some(taken)
    }

    fn short(&mut self) -> Option<u16> {
        let bytes = self.take(2)?.try_into().ok()?;
        Some(if self.is_big { u16::from_be_bytes(bytes) } else { u16::from_le_bytes(bytes) })
    }

    fn long(&mut self) -> Option<u32> {
        let bytes = self.take(4)?.try_into().ok()?;
        Some(if self.is_big { u32::from_be_bytes(bytes) } else { u32::from_le_bytes(bytes) })
    }

    /// Text of a known length, and what fills it up to a multiple of four.
    fn text(&mut self, length: usize) -> Option<String> {
        let text = String::from_utf8_lossy(self.take(length)?).into_owned();
        self.take(length.wrapping_neg() % 4)?;
        Some(text)
    }
}

/// The settings by name, or nothing if the bytes are not what they should be.
fn parse(bytes: &[u8]) -> Option<BTreeMap<String, Value>> {
    // 0 is LSBFirst and 1 MSBFirst.
    let is_big = match bytes.first()? {
        0 => false,
        1 => true,
        _ => return None,
    };
    let mut reader = Reader { bytes, is_big };
    // The byte order and its padding, and a serial number.
    reader.take(8)?;
    let count = reader.long()?;
    if count > MAX_SETTINGS {
        return None;
    }
    let mut values = BTreeMap::new();
    for _ in 0..count {
        let kind = *reader.take(2)?.first()?;
        let length = usize::from(reader.short()?);
        let name = reader.text(length)?;
        // When it last changed.
        reader.long()?;
        match kind {
            0 => {
                let number = i32::from_ne_bytes(reader.long()?.to_ne_bytes());
                values.insert(name, Value::Number(number));
            }
            1 => {
                let length = usize::try_from(reader.long()?).ok()?;
                values.insert(name, Value::Text(reader.text(length)?));
            }
            // A colour, which nothing here follows.
            2 => {
                reader.take(8)?;
            }
            _ => return None,
        }
    }
    Some(values)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn padded(text: &str) -> Vec<u8> {
        let mut bytes = text.as_bytes().to_vec();
        bytes.resize(text.len().next_multiple_of(4), 0);
        bytes
    }

    /// Settings as a daemon writes them.
    fn written(is_big: bool, settings: &[(&str, Value)]) -> Vec<u8> {
        let short = |n: usize| {
            let n = u16::try_from(n).unwrap();
            if is_big { n.to_be_bytes() } else { n.to_le_bytes() }
        };
        let long = |n: i32| if is_big { n.to_be_bytes() } else { n.to_le_bytes() };
        let length = |n: usize| i32::try_from(n).unwrap();
        let mut bytes = vec![u8::from(is_big), 0, 0, 0];
        bytes.extend(long(7));
        bytes.extend(long(length(settings.len())));
        for (name, value) in settings {
            bytes.extend([u8::from(matches!(value, Value::Text(_))), 0]);
            bytes.extend(short(name.len()));
            bytes.extend(padded(name));
            bytes.extend(long(1));
            match value {
                Value::Number(number) => bytes.extend(long(*number)),
                Value::Text(text) => {
                    bytes.extend(long(length(text.len())));
                    bytes.extend(padded(text));
                }
            }
        }
        bytes
    }

    fn example() -> Vec<(&'static str, Value)> {
        vec![
            ("Xft/DPI", Value::Number(96 * 1024)),
            ("Net/DoubleClickTime", Value::Number(250)),
            ("Net/DndDragThreshold", Value::Number(-3)),
            ("Gtk/IMModule", Value::Text("ibus".into())),
            // Last, for a cut to fall within it.
            ("Gtk/FontName", Value::Text("Inclusive Sans 10".into())),
        ]
    }

    #[test]
    fn settings_are_read_in_either_byte_order() {
        for is_big in [false, true] {
            let desktop = from_values(&parse(&written(is_big, &example())).unwrap());
            assert_eq!(desktop.font.as_deref(), Some("Inclusive Sans 10"));
            assert_eq!((desktop.dpi, desktop.double_click_time), (Some(98_304), Some(250)));
            assert_eq!(desktop.drag_threshold, None, "a negative distance is none");
            assert_eq!(desktop.input_method.as_deref(), Some("ibus"));
        }
    }

    #[test]
    fn a_theme_is_a_folder_and_leads_nowhere_else() {
        let named = |name: &str| {
            let setting = |of| (of, Value::Text(name.into()));
            let both = [setting("Net/IconThemeName"), setting("Net/ThemeName")];
            let desktop = from_values(&parse(&written(false, &both)).unwrap());
            assert_eq!(desktop.icon_theme, desktop.theme);
            desktop.theme
        };
        assert_eq!(named("elementary-xfce").as_deref(), Some("elementary-xfce"));
        for bad in ["", ".", "..", "../../tmp", "/tmp", "a/b", ".hidden", "a\0b", "a\nb"] {
            assert_eq!(named(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_number_where_text_belongs_is_no_font() {
        let values = parse(&written(false, &[("Gtk/FontName", Value::Number(3))])).unwrap();
        assert_eq!(from_values(&values), Desktop::default());
    }

    #[test]
    fn settings_cut_short_anywhere_are_none() {
        let whole = written(false, &example());
        for length in 0..whole.len() {
            assert_eq!(parse(&whole[..length]), None, "{length}");
        }
    }

    #[test]
    fn a_resolution_is_found_among_the_resources() {
        assert_eq!(dpi_resource("Xcursor.size: 16\nXft.dpi:\t120\n"), Some(122_880));
        assert_eq!(dpi_resource("Xft.dpi: 96.5"), Some(98_304));
        for none in ["", "Xft.dpi: many", "Xft.dpi: 99999999999", "Xft.dpi: 0"] {
            assert_eq!(dpi_resource(none), None);
        }
    }

    proptest! {
        #[test]
        fn no_bytes_break_it(
            mut bytes in prop::collection::vec(any::<u8>(), 0..200),
            damage in prop::collection::vec((0..200_usize, any::<u8>()), 0..6),
        ) {
            parse(&bytes);
            bytes = written(false, &example());
            for (at, byte) in damage {
                if let Some(place) = bytes.get_mut(at) {
                    *place = byte;
                }
            }
            parse(&bytes);
        }
    }
}
