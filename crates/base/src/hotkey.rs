//! A key with others held, such as one that starts something wherever the user is.

use std::fmt;
use std::str::FromStr;

use crate::Modifiers;
use crate::keysym::{UNICODE, character_of, keysyms};

// Keysyms (X11/keysymdef.h).
const TAB: u32 = 0xff09;
const LEFT_TAB: u32 = 0xfe20;
const ESCAPE: u32 = 0xff1b;

/// A key, and what is held with it. It is written and read as GTK and Xfce write it, `<Primary><Alt>v`,
/// and `label` is for people: `Ctrl+Alt+V`.
///
/// Letters are small ones, whatever Shift and Caps Lock make of them. A sign is the one that is typed:
/// Shift and 1 are `<Shift>exclam`, as in GTK.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Hotkey {
    symbol: u32,
    held: Modifiers,
}

impl Hotkey {
    /// From the keysym of a key that was pressed. `None` for a key that is only held with others, as Shift
    /// is, and for one without a name.
    #[must_use]
    pub fn pressed(symbol: u32, held: Modifiers) -> Option<Self> {
        // Shift to Hyper, the locks and levels of ISO, Num Lock and the switch of modes.
        if matches!(symbol, 0xffe1..=0xffee | 0xfe01..=0xfe13 | 0xff7e | 0xff7f) {
            return None;
        }
        let held = Modifiers { shift: held.shift || symbol == LEFT_TAB, ..held };
        let symbol = if symbol == LEFT_TAB { TAB } else { small(symbol) };
        let key = Self { symbol: named(symbol)?, held };
        Some(key)
    }

    /// The keysym, of a small letter.
    #[must_use]
    pub const fn symbol(self) -> u32 {
        self.symbol
    }

    #[must_use]
    pub const fn held(self) -> Modifiers {
        self.held
    }

    /// F1 to F35: these are no use for typing, so they can be hotkeys alone.
    #[must_use]
    pub const fn is_function_key(self) -> bool {
        matches!(self.symbol, 0xffbe..=0xffe0)
    }

    /// Escape with nothing held.
    #[must_use]
    pub fn is_escape(self) -> bool {
        self.symbol == ESCAPE && self.held == Modifiers::default()
    }

    /// As it is on a keyboard: `Ctrl+Alt+V`.
    #[must_use]
    pub fn label(self) -> String {
        let Modifiers { shift, ctrl, alt, logo } = self.held;
        let held = [(ctrl, "Ctrl+"), (alt, "Alt+"), (shift, "Shift+"), (logo, "Super+")];
        let mut label: String = held.iter().filter(|(is, _)| *is).map(|(_, name)| *name).collect();
        label.push_str(&self.key_label());
        label
    }

    fn key_label(self) -> String {
        if let Some(c) = character_of(self.symbol).filter(|c| !c.is_whitespace()) {
            return c.to_uppercase().collect();
        }
        let name = match self.name() {
            "Return" => "Enter",
            "BackSpace" => "Backspace",
            "space" => "Space",
            name => name,
        };
        let (start, name) = match (name.strip_prefix("KP_"), name.strip_prefix("XF86")) {
            (Some(key), _) => ("Keypad ", key),
            (None, Some(key)) => ("", key),
            (None, None) => ("", name),
        };
        // `Page_Up`, and `AudioPlay`.
        let mut label = String::from(start);
        let mut was_small = false;
        for c in name.chars() {
            if c == '_' || (was_small && c.is_uppercase()) {
                label.push(' ');
            }
            was_small = c.is_lowercase();
            label.extend((c != '_').then_some(c));
        }
        label
    }

    fn name(self) -> &'static str {
        keysyms().find(|entry| entry.symbol == self.symbol).map_or("", |entry| entry.name)
    }
}

/// The keysym of the small letter, if this is a capital with one.
fn small(symbol: u32) -> u32 {
    let Some(capital) = character_of(symbol) else {
        return symbol;
    };
    let mut cases = capital.to_lowercase();
    match (cases.next(), cases.next()) {
        (Some(c), None) if c != capital => of_character(c).unwrap_or(symbol),
        _ => symbol,
    }
}

/// The keysym with a name for a character.
fn of_character(c: char) -> Option<u32> {
    Some(keysyms().find(|entry| entry.code == Some(u32::from(c)))?.symbol)
}

/// The keysym with a name for this one. Of a character that has two, the old one: GTK knows that name.
fn named(symbol: u32) -> Option<u32> {
    let old = || of_character(character_of(symbol)?);
    let is_named = || keysyms().any(|entry| entry.symbol == symbol);
    if symbol < UNICODE && is_named() {
        Some(symbol)
    } else {
        old().or_else(|| is_named().then_some(symbol))
    }
}

/// As GTK writes it, and Xfce in its settings.
impl fmt::Display for Hotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Modifiers { shift, ctrl, alt, logo } = self.held;
        for (is, name) in [(ctrl, "Primary"), (shift, "Shift"), (alt, "Alt"), (logo, "Super")] {
            if is {
                write!(f, "<{name}>")?;
            }
        }
        f.write_str(self.name())
    }
}

/// A text that is no hotkey, or one with something held that is not known here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoHotkey;

impl fmt::Display for NoHotkey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("this names no key")
    }
}

impl std::error::Error for NoHotkey {}

/// Reads what GTK or Xfce wrote, in any of the ways there are to name what is held.
impl FromStr for Hotkey {
    type Err = NoHotkey;

    fn from_str(text: &str) -> Result<Self, NoHotkey> {
        let (mut rest, mut held) = (text, Modifiers::default());
        while let Some((name, after)) = rest.strip_prefix('<').and_then(|rest| rest.split_once('>'))
        {
            match &*name.to_ascii_lowercase() {
                "primary" | "control" | "ctrl" | "ctl" => held.ctrl = true,
                "shift" | "shft" => held.shift = true,
                "alt" | "mod1" => held.alt = true,
                "super" | "mod4" => held.logo = true,
                _ => return Err(NoHotkey),
            }
            rest = after;
        }
        // Some versions of GTK leave out the maker's name.
        let is_named = |name: &str| name == rest || name.strip_prefix("XF86") == Some(rest);
        let entry = keysyms().find(|entry| is_named(entry.name)).ok_or(NoHotkey)?;
        Self::pressed(entry.symbol, held).ok_or(NoHotkey)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
    const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
    const SUPER: Modifiers = Modifiers { logo: true, ..PLAIN };

    #[test]
    fn it_is_written_as_gtk_does_and_shown_as_people_say_it() {
        let all = Modifiers { shift: true, ctrl: true, alt: true, logo: true };
        for (symbol, held, name, label) in [
            (0x76, all, "<Primary><Shift><Alt><Super>v", "Ctrl+Alt+Shift+Super+V"),
            (0x48, SUPER, "<Super>h", "Super+H"),
            (0xffc2, PLAIN, "F5", "F5"),
            (0xff0d, CTRL, "<Primary>Return", "Ctrl+Enter"),
            (0xfe20, CTRL, "<Primary><Shift>Tab", "Ctrl+Shift+Tab"),
            (0xff1b, CTRL, "<Primary>Escape", "Ctrl+Escape"),
            (0x2b, CTRL, "<Primary>plus", "Ctrl++"),
            (0x20, SUPER, "<Super>space", "Super+Space"),
            (0xff55, PLAIN, "Page_Up", "Page Up"),
            (0xffb1, PLAIN, "KP_1", "Keypad 1"),
            (0xffab, PLAIN, "KP_Add", "Keypad Add"),
            (0x1008_ff14, PLAIN, "XF86AudioPlay", "Audio Play"),
            (0xdc, CTRL, "<Primary>udiaeresis", "Ctrl+Ü"),
            // A Unicode keysym, of a letter that has an old one.
            (0x0100_0430, CTRL, "<Primary>Cyrillic_a", "Ctrl+А"),
        ] {
            let key = Hotkey::pressed(symbol, held).unwrap();
            assert_eq!((&*key.to_string(), &*key.label()), (name, label));
            assert_eq!(name.parse(), Ok(key));
        }
    }

    #[test]
    fn what_is_held_has_many_names_and_nonsense_is_no_hotkey() {
        let key = Hotkey::pressed(0x76, CTRL).unwrap();
        for name in ["<Control>v", "<ctrl>v", "<CTL>V", "<Primary><Primary>v"] {
            assert_eq!(name.parse(), Ok(key), "{name}");
        }
        assert_eq!("AudioPlay".parse::<Hotkey>(), "XF86AudioPlay".parse());
        for bad in ["", "<Primary>", "<Hyper>a", "<Primary", "x y", "<>a", "nokey", "Shift_L", ">a"]
        {
            assert_eq!(bad.parse::<Hotkey>(), Err(NoHotkey), "{bad}");
        }
        // Shift, Caps Lock, AltGr and Num Lock, no key at all, and a character without a name.
        for symbol in [0xffe1, 0xffe5, 0xfe03, 0xff7f, 0, 0x0101_f600] {
            assert_eq!(Hotkey::pressed(symbol, CTRL), None, "{symbol:x}");
        }
    }

    #[test]
    fn escape_alone_and_the_function_keys_are_known() {
        let key = |name: &str| name.parse::<Hotkey>().unwrap();
        assert!(key("Escape").is_escape() && !key("<Shift>Escape").is_escape());
        assert!(key("<Super>F1").is_function_key() && key("F35").is_function_key());
        assert!(!key("Home").is_function_key());
    }

    proptest! {
        #[test]
        fn every_key_survives_being_written(at in 0..keysyms().count(), bits in 0..16_u8) {
            let is = |bit: u8| bits & bit != 0;
            let held = Modifiers { shift: is(1), ctrl: is(2), alt: is(4), logo: is(8) };
            let entry = keysyms().nth(at).unwrap();
            if let Some(key) = Hotkey::pressed(entry.symbol, held) {
                prop_assert_eq!(key.to_string().parse(), Ok(key), "{}", key);
                prop_assert!(!key.label().is_empty());
            }
        }

        #[test]
        fn no_text_is_too_odd(text in "(<|>|Primary|Alt|v|ü|_|XF86){0,9}") {
            if let Ok(key) = text.parse::<Hotkey>() {
                prop_assert!(!key.label().is_empty());
            }
        }
    }
}
