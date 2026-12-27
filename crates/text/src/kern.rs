//! Kerning: how much nearer than usual two letters stand, as in `AV`, by the font's own tables.
//!
//! Pairs only, which is what fonts use for letters side by side. What a font does by context or with marks comes with the
//! scripts that need it.

use paranoid_font::{Char, Face, Fuel, Shaping};

/// The work that one pair may cost: real fonts need some hundred.
const FUEL: u64 = 20_000;

/// The script that a letter is of, as fonts name them. Signs and digits go with the letters beside them,
/// and here with the Latin ones.
const fn script(c: char) -> [u8; 4] {
    match c {
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => *b"grek",
        '\u{400}'..='\u{52f}' => *b"cyrl",
        _ => *b"latn",
    }
}

/// How much more room there is between two characters than their advances give, in units of the font.
pub(crate) fn between(font: &Face<'_>, first: char, second: char) -> i32 {
    let how = Shaping {
        script: script(first),
        backward: false,
        ligatures: false,
        kerning: true,
        small_capitals: false,
        vertical: false,
    };
    let text = [(first, 0), (second, 1)].map(|(c, cluster)| Char { c, cluster, apart: true });
    let Ok(set) = font.shape(&text, how, &mut Fuel::new(FUEL)) else {
        return 0;
    };
    // One that became other glyphs says nothing of these two: they are drawn as they are.
    let own = [font.glyph(first), font.glyph(second)];
    if set.len() != 2 || !set.iter().zip(own).all(|(glyph, own)| Some(glyph.id) == own) {
        return 0;
    }
    let is_alone = |glyph: u16| i32::from(font.advance(glyph));
    set.first().map_or(0, |glyph| glyph.advance.saturating_sub(is_alone(glyph.id)))
}
