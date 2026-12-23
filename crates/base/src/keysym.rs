//! Keys by the numbers and names that X11 and Wayland share: keysyms.

/// Keysyms by name, from `X11/keysymdef.h` and `X11/XF86keysym.h`: the name, the number, and the character
/// if it is one. Of several names for one number, the first is the one that GTK writes.
const KEYSYMS: &str = include_str!("keysyms.txt");

/// Unicode keysyms are this much above their characters.
pub const UNICODE: u32 = 0x0100_0000;

#[derive(Clone, Copy, Debug)]
pub struct Keysym {
    pub name: &'static str,
    pub symbol: u32,
    pub code: Option<u32>,
}

/// All that have a name.
pub fn keysyms() -> impl Iterator<Item = Keysym> {
    KEYSYMS.lines().filter_map(|line| {
        let mut fields = line.split(' ');
        let (name, symbol) = (fields.next()?, u32::from_str_radix(fields.next()?, 16).ok()?);
        let code = fields.next().and_then(|code| u32::from_str_radix(code, 16).ok());
        Some(Keysym { name, symbol, code })
    })
}

/// The character of a keysym, if it has one: also of the old ones that layouts for Greek, Russian and
/// others send.
#[must_use]
pub fn character_of(symbol: u32) -> Option<char> {
    let code = match symbol {
        0x20..=0x7e | 0xa0..=0xff => symbol,
        0x0100_0100..=0x0110_ffff => symbol.checked_sub(UNICODE)?,
        // Few keys send these, and going through the list takes microseconds.
        0x100..=0x20ff => keysyms().find(|entry| entry.symbol == symbol)?.code?,
        _ => return None,
    };
    char::from_u32(code).filter(|c| !c.is_control())
}
