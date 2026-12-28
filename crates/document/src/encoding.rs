//! Bytes to text and back. What is read and written unchanged is the same to the byte.

use std::fmt;

/// How a file has its text. The names with a mark start with a byte order mark, which is not in the text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Encoding {
    #[default]
    Utf8,
    Utf8Marked,
    /// Little-endian, with a mark.
    Utf16Le,
    /// Big-endian, with a mark.
    Utf16Be,
    /// Western European, a byte for each character. Every file can be read as this, so it is what is left
    /// to guess; the five bytes that mean nothing are control characters.
    Windows1252,
}

/// What 0x80 to 0x9f are in Windows-1252. Above that it is Unicode's own order.
const WINDOWS_1252: [char; 32] = [
    '\u{20ac}', '\u{81}', '\u{201a}', '\u{192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}',
    '\u{2c6}', '\u{2030}', '\u{160}', '\u{2039}', '\u{152}', '\u{8d}', '\u{17d}', '\u{8f}',
    '\u{90}', '\u{2018}', '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}',
    '\u{2dc}', '\u{2122}', '\u{161}', '\u{203a}', '\u{153}', '\u{9d}', '\u{17e}', '\u{178}',
];

/// The byte order marks.
const MARK_8: [u8; 3] = [0xef, 0xbb, 0xbf];
const MARK_LE: [u8; 2] = [0xff, 0xfe];
const MARK_BE: [u8; 2] = [0xfe, 0xff];

/// A character that the file's encoding does not have. Offer the user UTF-8.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unencodable {
    pub character: char,
    /// The byte of the text where it is, to show it.
    pub at: usize,
    pub encoding: Encoding,
}

impl fmt::Display for Unencodable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} cannot hold the character {:?}", self.encoding, self.character)
    }
}

impl std::error::Error for Unencodable {}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl Encoding {
    /// All of them, in the order to offer.
    pub const ALL: [Self; 5] =
        [Self::Utf8, Self::Utf8Marked, Self::Utf16Le, Self::Utf16Be, Self::Windows1252];

    /// What to call it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Marked => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
        }
    }

    pub(crate) fn encode(self, text: &str) -> Result<Vec<u8>, Unencodable> {
        let units = |mark: [u8; 2], bytes: fn(u16) -> [u8; 2]| {
            mark.into_iter().chain(text.encode_utf16().flat_map(bytes)).collect()
        };
        Ok(match self {
            Self::Utf8 => text.as_bytes().to_vec(),
            Self::Utf8Marked => [&MARK_8, text.as_bytes()].concat(),
            Self::Utf16Le => units(MARK_LE, u16::to_le_bytes),
            Self::Utf16Be => units(MARK_BE, u16::to_be_bytes),
            Self::Windows1252 => text
                .char_indices()
                .map(|(at, character)| {
                    to_1252(character).ok_or(Unencodable { character, at, encoding: self })
                })
                .collect::<Result<_, _>>()?,
        })
    }
}

fn to_1252(character: char) -> Option<u8> {
    match u8::try_from(character) {
        Ok(byte @ (..0x80 | 0xa0..)) => Some(byte),
        Ok(_) | Err(_) => {
            (0x80..=0x9f).zip(WINDOWS_1252).find(|(_, of)| *of == character).map(|(byte, _)| byte)
        }
    }
}

fn from_1252(byte: u8) -> char {
    let special = byte.checked_sub(0x80).and_then(|at| WINDOWS_1252.get(usize::from(at)));
    special.copied().unwrap_or_else(|| char::from(byte))
}

fn from_utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> Option<String> {
    let (pairs, rest) = bytes.as_chunks::<2>();
    if !rest.is_empty() {
        return None;
    }
    char::decode_utf16(pairs.iter().map(|pair| unit(*pair))).collect::<Result<_, _>>().ok()
}

/// No text file has these: anything but tab, line and page ends, and escape.
const fn is_binary(byte: u8) -> bool {
    matches!(byte, 0..=8 | 0x0b | 0x0e..=0x1a | 0x1c..=0x1f)
}

/// The text, its encoding, and whether that is a guess. What the user says is believed if it is possible.
pub(crate) fn decode(bytes: Vec<u8>, said: Option<Encoding>) -> Option<(String, Encoding, bool)> {
    let encoding = said.unwrap_or_else(|| {
        if bytes.starts_with(&MARK_8) {
            Encoding::Utf8Marked
        } else if bytes.starts_with(&MARK_LE) {
            Encoding::Utf16Le
        } else if bytes.starts_with(&MARK_BE) {
            Encoding::Utf16Be
        } else if str::from_utf8(&bytes).is_ok() {
            Encoding::Utf8
        } else {
            Encoding::Windows1252
        }
    });
    let is_guess = said.is_none() && encoding == Encoding::Windows1252;
    let is_strange = match encoding {
        // UTF-8 with other control characters is somebody's text all the same.
        Encoding::Utf8 | Encoding::Utf8Marked => bytes.contains(&0),
        Encoding::Windows1252 => bytes.iter().copied().any(is_binary),
        Encoding::Utf16Le | Encoding::Utf16Be => false,
    };
    if said.is_none() && is_strange {
        return None;
    }
    let text = match encoding {
        Encoding::Utf8 => String::from_utf8(bytes).ok()?,
        Encoding::Utf8Marked => str::from_utf8(bytes.strip_prefix(&MARK_8)?).ok()?.to_owned(),
        Encoding::Utf16Le => from_utf16(bytes.strip_prefix(&MARK_LE)?, u16::from_le_bytes)?,
        Encoding::Utf16Be => from_utf16(bytes.strip_prefix(&MARK_BE)?, u16::from_be_bytes)?,
        Encoding::Windows1252 => bytes.into_iter().map(from_1252).collect(),
    };
    Some((text, encoding, is_guess))
}
