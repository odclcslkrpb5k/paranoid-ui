//! From key codes to meanings, by the server's own table (the core protocol's keyboard mapping,
//! which XKB fills in). Every number in it is checked: a key the table does not cover does nothing.

use paranoid_ui_base::keysym::character_of;
use paranoid_ui_base::{Key, Modifiers};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt;
use x11rb::rust_connection::RustConnection;

use crate::Error;

// Modifier bits of an event's state (X11 protocol, "SETofKEYBUTMASK").
const SHIFT: u16 = 1;
const LOCK: u16 = 2;
const CONTROL: u16 = 4;
const MOD1: u16 = 8;
const MOD4: u16 = 64;

// Keysyms that say which modifier bit a key sets (X11/keysymdef.h).
const NUM_LOCK: u32 = 0xff7f;
const LEVEL3_SHIFT: u32 = 0xfe03;

#[derive(Debug)]
pub(crate) struct Keymap {
    first: u8,
    per_key: usize,
    symbols: Vec<u32>,
    num_lock: u16,
    level3: u16,
}

impl Keymap {
    pub(crate) fn load(connection: &RustConnection) -> Result<Self, Error> {
        let (first, last) = (connection.setup().min_keycode, connection.setup().max_keycode);
        let count = last.saturating_sub(first).saturating_add(1);
        let symbols = connection.get_keyboard_mapping(first, count)?.reply()?;
        let modifiers = connection.get_modifier_mapping()?.reply()?;
        let mut map = Self {
            first,
            per_key: usize::from(symbols.keysyms_per_keycode),
            symbols: symbols.keysyms,
            num_lock: 0,
            level3: 0,
        };
        // Eight rows, one per modifier bit from Shift up, of the key codes that set it.
        let per_modifier = usize::from(modifiers.keycodes_per_modifier()).max(1);
        for (bit, codes) in (0..8_u16).zip(modifiers.keycodes.chunks(per_modifier)) {
            for &code in codes.iter().filter(|&&code| code != 0) {
                let bit = 1_u16.checked_shl(bit.into()).unwrap_or(0);
                if map.row(code).contains(&NUM_LOCK) {
                    map.num_lock |= bit;
                }
                if map.row(code).contains(&LEVEL3_SHIFT) {
                    map.level3 |= bit;
                }
            }
        }
        Ok(map)
    }

    fn row(&self, code: u8) -> &[u32] {
        let Some(index) = code.checked_sub(self.first) else {
            return &[];
        };
        self.symbols.chunks_exact(self.per_key.max(1)).nth(index.into()).unwrap_or_default()
    }

    /// What pressing `code` means while `state` is held.
    pub(crate) fn key(&self, code: u8, state: u16) -> Option<(Key, Modifiers)> {
        let Pressed { key, held, .. } = self.press(code, state)?;
        Some((key?, held))
    }

    /// Whether anything is held that `Modifiers` has no name for: Hyper on a modifier of its own, say. Without
    /// it, a hotkey would be another one. The locks do not count.
    pub(crate) const fn holds_others(&self, state: u16) -> bool {
        /// The eight modifiers. Above them are the buttons and the layout.
        const ALL: u16 = 0xff;
        state & ALL & !(SHIFT | LOCK | CONTROL | MOD1 | MOD4 | self.num_lock) != 0
    }

    /// A key for somebody else, to whom Caps Lock makes another symbol.
    pub(crate) fn raw(&self, code: u8, state: u16, way: KeyWay) -> RawKey {
        let pressed = self.press(code, state);
        let symbol = pressed.map_or(0, |pressed| match pressed.key {
            // The symbols of these are their characters.
            Some(Key::Char(c @ ('a'..='z' | 'A'..='Z'))) => u32::from(c),
            Some(_) | None => pressed.symbol,
        });
        RawKey { symbol, code, state, way }
    }

    /// The same back again.
    pub(crate) fn pressed(&self, key: RawKey) -> Option<Pressed> {
        if key.code != 0 {
            return self.press(key.code, key.state);
        }
        let held = held(key.state);
        Some(Pressed { symbol: key.symbol, key: meaning(key.symbol), held })
    }

    /// The same with the keysym, which there is also for keys that mean nothing by themselves. `None` for a
    /// key without any.
    pub(crate) fn press(&self, code: u8, state: u16) -> Option<Pressed> {
        let modifiers = held(state);
        // Each row holds pairs, plain and shifted: group 1, group 2, then group 1 with AltGr and
        // group 2 with AltGr (XKB protocol, "Core Keyboard Mapping to XKB").
        let row = self.row(code);
        let group = usize::from((state >> 13) & 1);
        let altgr = if state & self.level3 != 0 { 2_usize } else { 0 };
        let mut pairs = row.chunks(2);
        let filled = |pair: &&[u32]| pair.iter().any(|&symbol| symbol != 0);
        let pair = [altgr.saturating_add(group), altgr, group, 0]
            .into_iter()
            .find_map(|at| row.chunks(2).nth(at).filter(filled))
            .or_else(|| pairs.next())?;
        let plain = pair.first().copied().unwrap_or(0);
        let shifted = pair.get(1).copied().filter(|&symbol| symbol != 0);
        let keypad = shifted.is_some_and(|symbol| (0xff80..=0xffbd).contains(&symbol));
        let shift =
            if keypad { modifiers.shift != (state & self.num_lock != 0) } else { modifiers.shift };
        let symbol = if shift { shifted.unwrap_or(plain) } else { plain };
        let upper = (state & LOCK != 0) != (modifiers.shift && shifted.is_none());
        let key = meaning(symbol);
        let key = if upper { key.map(|key| swap_case(key, modifiers.shift)) } else { key };
        Some(Pressed { symbol, key, held: modifiers })
    }
}

/// What a key did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyWay {
    Down,
    /// It is held, and types again.
    Repeats,
    Up,
}

impl KeyWay {
    pub(crate) const fn down(is_repeat: bool) -> Self {
        if is_repeat { Self::Repeats } else { Self::Down }
    }
}

/// A key as the X server knows it, for whoever has to pass it on.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct RawKey {
    /// The keysym, with Shift and Caps Lock applied.
    pub symbol: u32,
    /// The server's number for the key, or 0 for one that was not pressed on a keyboard.
    pub code: u8,
    /// What was held before it: the server's bits.
    pub state: u16,
    pub way: KeyWay,
}

impl RawKey {
    #[must_use]
    pub fn is_up(&self) -> bool {
        self.way == KeyWay::Up
    }
}

impl std::fmt::Debug for RawKey {
    /// Without what was typed, which may be a secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawKey").field("way", &self.way).finish_non_exhaustive()
    }
}

/// A key that was pressed.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pressed {
    pub(crate) symbol: u32,
    pub(crate) key: Option<Key>,
    pub(crate) held: Modifiers,
}

const fn held(state: u16) -> Modifiers {
    Modifiers {
        shift: state & SHIFT != 0,
        ctrl: state & CONTROL != 0,
        alt: state & MOD1 != 0,
        logo: state & MOD4 != 0,
    }
}

/// Caps Lock turns letters over: capital without Shift, small with it.
fn swap_case(key: Key, shift: bool) -> Key {
    let Key::Char(c) = key else {
        return key;
    };
    // Only a letter whose other case is one character: "ß" stays as it is.
    let one = |mut cases: std::char::ToUppercase| cases.next().filter(|_| cases.next().is_none());
    let other =
        if shift && c.is_uppercase() { c.to_lowercase().next() } else { one(c.to_uppercase()) };
    Key::Char(other.unwrap_or(c))
}

/// The meaning of a keysym (X11/keysymdef.h).
fn meaning(symbol: u32) -> Option<Key> {
    let key = match symbol {
        0xff08 => Key::Backspace,
        0xff09 | 0xff89 | 0xfe20 => Key::Tab,
        0xff0d | 0xff8d => Key::Enter,
        0xff1b => Key::Escape,
        0xffff | 0xff9f => Key::Delete,
        0xff50 | 0xff95 => Key::Home,
        0xff51 | 0xff96 => Key::Left,
        0xff52 | 0xff97 => Key::Up,
        0xff53 | 0xff98 => Key::Right,
        0xff54 | 0xff99 => Key::Down,
        0xff55 | 0xff9a => Key::PageUp,
        0xff56 | 0xff9b => Key::PageDown,
        0xff57 | 0xff9c => Key::End,
        0xff67 => Key::Menu,
        0xffbe..=0xffe0 => Key::F(u8::try_from(symbol.saturating_sub(0xffbd)).ok()?),
        0xff80 => Key::Char(' '),
        0xffbd => Key::Char('='),
        // The keypad's * + , - . / and digits lie 0xff80 above their characters.
        0xffaa..=0xffb9 => character(symbol.saturating_sub(0xff80))?,
        _ => Key::Char(character_of(symbol)?),
    };
    Some(key)
}

fn character(code: u32) -> Option<Key> {
    char::from_u32(code).filter(|c| !c.is_control()).map(Key::Char)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A German-like table: four pairs a key. Codes from 8: a, 1, keypad 7, ß, q with @ on `AltGr`,
    /// Tab, a dead key.
    fn map() -> Keymap {
        let rows: [[u32; 8]; 7] = [
            [0x61, 0x41, 0x61, 0x41, 0, 0, 0, 0],
            [0x31, 0x21, 0x31, 0x21, 0, 0, 0, 0],
            [0xff95, 0xffb7, 0xff95, 0xffb7, 0, 0, 0, 0],
            [0xdf, 0x3f, 0xdf, 0x3f, 0, 0, 0, 0],
            [0x71, 0x51, 0x0100_0439, 0x0100_0419, 0x40, 0, 0, 0],
            [0xff09, 0xfe20, 0, 0, 0, 0, 0, 0],
            [0xfe51, 0, 0, 0, 0, 0, 0, 0],
        ];
        Keymap { first: 8, per_key: 8, symbols: rows.concat(), num_lock: 16, level3: 128 }
    }

    fn typed(code: u8, state: u16) -> Option<Key> {
        map().key(code, state).map(|(key, _)| key)
    }

    #[test]
    fn shift_and_caps_lock_choose_the_case_of_letters_only() {
        assert_eq!(typed(8, 0), Some(Key::Char('a')));
        assert_eq!(typed(8, SHIFT), Some(Key::Char('A')));
        assert_eq!(typed(8, LOCK), Some(Key::Char('A')));
        assert_eq!(typed(8, LOCK | SHIFT), Some(Key::Char('a')));
        assert_eq!(typed(9, LOCK), Some(Key::Char('1')));
        assert_eq!(typed(9, SHIFT), Some(Key::Char('!')));
        assert_eq!(typed(9, SHIFT | LOCK), Some(Key::Char('!')));
        assert_eq!(typed(11, LOCK), Some(Key::Char('ß')));
    }

    #[test]
    fn num_lock_turns_the_keypad_and_shift_turns_it_back() {
        assert_eq!(typed(10, 0), Some(Key::Home));
        assert_eq!(typed(10, 16), Some(Key::Char('7')));
        assert_eq!(typed(10, 16 | SHIFT), Some(Key::Home));
        assert_eq!(typed(8, 16), Some(Key::Char('a')));
    }

    #[test]
    fn altgr_and_the_second_layout_have_columns_of_their_own() {
        assert_eq!(typed(12, 128), Some(Key::Char('@')));
        assert_eq!(typed(12, 1 << 13), Some(Key::Char('й')));
        assert_eq!(typed(12, 1 << 13 | SHIFT), Some(Key::Char('Й')));
        // A key with nothing on AltGr types what it types without.
        assert_eq!(typed(8, 128), Some(Key::Char('a')));
    }

    #[test]
    fn what_has_no_name_here_is_noticed_and_locks_are_not() {
        // Num Lock is on 16 in this table.
        for state in [0, SHIFT | CONTROL, MOD1 | MOD4, LOCK | 16, 1 << 8, 1 << 13] {
            assert!(!map().holds_others(state), "{state}");
        }
        for state in [32, 128, CONTROL | 32] {
            assert!(map().holds_others(state), "{state}");
        }
    }

    #[test]
    fn shift_tab_is_tab_with_shift() {
        let held = Modifiers { shift: true, ..Modifiers::default() };
        assert_eq!(map().key(13, SHIFT), Some((Key::Tab, held)));
    }

    #[test]
    fn function_keys_count_from_one() {
        assert_eq!(meaning(0xffbe), Some(Key::F(1)));
        assert_eq!(meaning(0xffc7), Some(Key::F(10)));
        assert_eq!(meaning(0xff67), Some(Key::Menu));
    }

    /// Layouts for Greek and Russian send these, and not the Unicode ones.
    #[test]
    fn old_keysyms_type_their_characters() {
        let typed = [0x7e1, 0x6c1, 0x1b1, 0x20ac].map(meaning);
        assert_eq!(
            typed,
            ['\u{3b1}', '\u{430}', '\u{105}', '\u{20ac}'].map(|c| Some(Key::Char(c)))
        );
    }

    #[test]
    fn a_key_outside_the_table_does_nothing() {
        for code in [0, 7, 14, 15, 255] {
            assert_eq!(typed(code, 0), None, "{code}");
        }
        let empty = Keymap { first: 8, per_key: 0, symbols: vec![], num_lock: 0, level3: 0 };
        assert_eq!(empty.key(8, 0), None);
    }

    #[test]
    fn no_keysym_types_a_control_character() {
        for symbol in (0..0x1_0000).chain(0x0100_0000..0x0111_0010) {
            if let Some(Key::Char(c)) = meaning(symbol) {
                assert!(!c.is_control(), "{symbol:#x}");
            }
        }
    }
}
