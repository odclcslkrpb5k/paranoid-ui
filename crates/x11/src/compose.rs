//! Several keys that type one thing: a dead key and a letter, or the Compose key and what follows. The
//! rules are the desktop's, from the files that every X11 program goes by (Compose(5)): the user's
//! `~/.XCompose`, or else the one of the language.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use paranoid_ui_base::{Key, Modifiers};

/// Keysyms by name, from `X11/keysymdef.h`: the name, the number, and the character if it is one.
const KEYSYMS: &str = include_str!("keysyms.txt");

/// Where the files of all languages are.
const SYSTEM: &str = "/usr/share/X11/locale";

/// The keysym of the Compose key, and those of the dead keys.
const MULTI_KEY: u32 = 0xff20;
const DEAD: std::ops::RangeInclusive<u32> = 0xfe50..=0xfe93;

/// Bounds on what is read: the largest file there is has half a megabyte and 5,125 sequences.
const MAX_FILE: u64 = 4 << 20;
const MAX_SEQUENCES: usize = 100_000;
const MAX_KEYS: usize = 16;
const MAX_TEXT: usize = 64;
/// Files that take in files.
const MAX_DEPTH: u8 = 4;

/// Unicode keysyms are this much above their characters.
const UNICODE: u32 = 0x0100_0000;

/// The character of a keysym, if it has one: also of the old ones that layouts for Greek, Russian and
/// others send.
pub(crate) fn character_of(symbol: u32) -> Option<char> {
    let code = match symbol {
        0x20..=0x7e | 0xa0..=0xff => symbol,
        0x0100_0100..=0x0110_ffff => symbol.checked_sub(UNICODE)?,
        // Few keys send these, and going through the list takes microseconds.
        0x100..=0x20ff => keysyms().find(|entry| entry.symbol == symbol)?.code?,
        _ => return None,
    };
    char::from_u32(code).filter(|c| !c.is_control())
}

struct Keysym {
    name: &'static str,
    symbol: u32,
    code: Option<u32>,
}

fn keysyms() -> impl Iterator<Item = Keysym> {
    KEYSYMS.lines().filter_map(|line| {
        let mut fields = line.split(' ');
        let (name, symbol) = (fields.next()?, u32::from_str_radix(fields.next()?, 16).ok()?);
        let code = fields.next().and_then(|code| u32::from_str_radix(code, 16).ok());
        Some(Keysym { name, symbol, code })
    })
}

/// What sequences of keys type. A key is its character, as a Unicode keysym, or else its keysym.
type Table = BTreeMap<Vec<u32>, Box<str>>;

/// What became of a key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fed {
    /// It means what it always does.
    Key,
    /// It is a part of a sequence, or was the wrong one for it.
    Nothing,
    /// This is typed instead.
    Text(Box<str>),
    /// This is typed, and then the key means what it always does.
    TextAndKey(Box<str>),
}

/// The keys typed of a sequence so far.
#[derive(Debug, Default)]
pub(crate) struct Compose {
    /// Read at the first key that begins a sequence: most users have none.
    table: Option<Table>,
    typed: Vec<u32>,
}

impl Compose {
    /// Forgets a sequence that was begun: the keyboard went elsewhere.
    pub(crate) fn reset(&mut self) {
        self.typed.clear();
    }

    /// Takes a key that was pressed: its keysym, and what it means by itself.
    pub(crate) fn feed(&mut self, symbol: u32, key: Option<Key>, held: Modifiers) -> Fed {
        // Shift, Ctrl and the like, with those that choose a level or a layout.
        if matches!(symbol, 0xffe1..=0xffee | 0xfe01..=0xfe13 | 0xff7e | 0xff7f) {
            return Fed::Key;
        }
        let begins = symbol == MULTI_KEY || DEAD.contains(&symbol);
        if self.typed.is_empty() && !begins {
            return Fed::Key;
        }
        if !held.types() || matches!(key, Some(Key::Escape | Key::Backspace)) {
            let was_begun = !self.typed.is_empty();
            self.reset();
            // Escape and Backspace take back what was begun, and do nothing else.
            return if was_begun && held.types() { Fed::Nothing } else { Fed::Key };
        }
        let Self { table, typed } = self;
        let table = table.get_or_insert_with(|| read(&Places::of_system()));
        typed.push(
            if let Some(Key::Char(c)) = key
                && !(0xff00..=0xffff).contains(&symbol)
            {
                UNICODE | u32::from(c)
            } else {
                symbol
            },
        );
        if let Some(text) = table.get(typed) {
            let text = text.clone();
            typed.clear();
            return Fed::Text(text);
        }
        let next = table.range(typed.clone()..).next();
        if next.is_some_and(|(keys, _)| keys.starts_with(typed)) {
            return Fed::Nothing;
        }
        let first = typed.first().copied().unwrap_or(0);
        let is_short = typed.len() == 2;
        typed.clear();
        if DEAD.contains(&first) && is_short && !begins {
            // The accent does not go on this letter: they are typed one after the other.
            let alone = table.get(&vec![first, UNICODE | u32::from(' ')]);
            return alone.cloned().map_or(Fed::Key, Fed::TextAndKey);
        }
        // A key that moves or deletes was meant as that.
        if matches!(key, Some(Key::Char(_)) | None) { Fed::Nothing } else { Fed::Key }
    }
}

/// Where rules are looked for.
#[derive(Clone, Debug, Default)]
struct Places {
    /// The file that `XCOMPOSEFILE` names.
    named: Option<PathBuf>,
    home: Option<PathBuf>,
    system: PathBuf,
    /// Such as `de_DE.UTF-8`.
    locale: String,
}

impl Places {
    fn of_system() -> Self {
        let get = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"].into_iter().find_map(get);
        Self {
            named: get("XCOMPOSEFILE").map(PathBuf::from),
            home: get("HOME").map(PathBuf::from),
            system: get("XLOCALEDIR").map_or_else(|| PathBuf::from(SYSTEM), PathBuf::from),
            locale: locale.unwrap_or_default().to_string_lossy().into_owned(),
        }
    }

    /// The file of the language. All text here is UTF-8, whatever the locale says of that.
    fn of_language(&self) -> PathBuf {
        let name = self.locale.split(['.', '@']).next().unwrap_or_default();
        let wanted = format!("{name}.UTF-8");
        let list = text_of(&self.system.join("compose.dir")).unwrap_or_default();
        let find = |line: &str| {
            let mut fields = line.split_whitespace();
            let file = fields.next()?.trim_end_matches(':');
            (!file.starts_with('#') && fields.next()? == wanted).then(|| self.system.join(file))
        };
        let found = list.lines().find_map(find);
        found.unwrap_or_else(|| self.system.join("en_US.UTF-8/Compose"))
    }

    /// The file that a line takes in: `%H` is home, `%L` the file of the language, and `%S` the folder of
    /// all languages.
    fn included(&self, name: &str) -> Option<PathBuf> {
        let mut path = String::new();
        let mut rest = name.chars();
        while let Some(c) = rest.next() {
            if c != '%' {
                path.push(c);
                continue;
            }
            let part = match rest.next()? {
                'H' => self.home.clone()?,
                'L' => self.of_language(),
                'S' => self.system.clone(),
                '%' => PathBuf::from("%"),
                _ => return None,
            };
            path.push_str(part.to_str()?);
        }
        Some(PathBuf::from(path))
    }
}

/// The text of a file, if it is one and not absurdly large.
fn text_of(path: &Path) -> Option<String> {
    // Opening a pipe would wait for its other end.
    if !std::fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path).ok()?.take(MAX_FILE).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The user's rules, or those of the language. Without any file no sequence types anything.
fn read(places: &Places) -> Table {
    let own = places.home.as_ref().map(|home| home.join(".XCompose"));
    let own = [places.named.clone(), own].into_iter().flatten();
    let text = own.chain([places.of_language()]).find_map(|path| text_of(&path));
    let names: BTreeMap<&str, u32> = keysyms()
        .map(|entry| (entry.name, entry.code.map_or(entry.symbol, |code| UNICODE | code)))
        .collect();
    let mut table = Table::new();
    parse(&text.unwrap_or_default(), places, &names, &mut table, 0);
    table
}

/// Adds the rules of a file. A line that is not understood is passed over, and a later one replaces
/// one before it.
fn parse(text: &str, places: &Places, names: &BTreeMap<&str, u32>, table: &mut Table, depth: u8) {
    for line in text.lines() {
        let line = line.trim_start();
        if let Some(name) = line.strip_prefix("include") {
            let name = name.trim().strip_prefix('"').and_then(|name| name.split('"').next());
            let path = name.and_then(|name| places.included(name));
            if depth < MAX_DEPTH
                && let Some(text) = path.and_then(|path| text_of(&path))
            {
                parse(&text, places, names, table, depth.saturating_add(1));
            }
        } else if table.len() < MAX_SEQUENCES
            && let Some((keys, text)) = rule(line, names)
        {
            add(table, keys, text);
        }
    }
}

/// Of two rules of which one goes on where the other ends, the longer counts: the shorter would hide it.
fn add(table: &mut Table, keys: Vec<u32>, text: Box<str>) {
    let next = table.range(keys.clone()..).next();
    if next.is_some_and(|(other, _)| *other != keys && other.starts_with(&keys)) {
        return;
    }
    for length in 1..keys.len() {
        table.remove(keys.get(..length).unwrap_or_default());
    }
    table.insert(keys, text);
}

/// Reads a line such as `<dead_acute> <a> : "á" aacute # A COMMENT`.
fn rule(line: &str, names: &BTreeMap<&str, u32>) -> Option<(Vec<u32>, Box<str>)> {
    let symbol = |name: &str| {
        let unicode = || {
            let code = u32::from_str_radix(name.strip_prefix('U')?, 16).ok()?;
            Some(UNICODE | u32::from(char::from_u32(code)?))
        };
        names.get(name).copied().or_else(unicode)
    };
    let mut keys = Vec::new();
    let mut rest = line;
    let result = loop {
        // Anything else before the colon is a modifier that has to be held, which nobody's files use.
        if let Some(result) = rest.strip_prefix(':') {
            break result.trim_start();
        }
        let (name, after) = rest.strip_prefix('<')?.split_once('>')?;
        keys.push(symbol(name)?);
        rest = after.trim_start();
    };
    if keys.is_empty() || keys.len() > MAX_KEYS {
        return None;
    }
    let text = if let Some(quoted) = result.strip_prefix('"') {
        unquoted(quoted)?
    } else {
        let name = result.split_whitespace().next()?;
        let code = symbol(name)?.checked_sub(UNICODE)?;
        char::from_u32(code)?.to_string()
    };
    let is_fit = !text.is_empty() && text.len() <= MAX_TEXT && !text.chars().any(char::is_control);
    is_fit.then(|| (keys, text.into()))
}

/// The text up to the closing quote. After a backslash: a quote, a backslash, or a byte as a
/// number. The ends of lines and tabs that there may be too are nothing to type here.
fn unquoted(text: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut rest = text.bytes().peekable();
    loop {
        let byte = rest.next()?;
        if byte == b'"' {
            return String::from_utf8(bytes).ok();
        }
        if byte != b'\\' {
            bytes.push(byte);
            continue;
        }
        let next = rest.next()?;
        let (mut value, radix, most) = match next {
            b'x' | b'X' => (0, 16, 2),
            b'0'..=b'7' => (u32::from(next.saturating_sub(b'0')), 8, 2),
            b'n' | b'r' | b't' => return None,
            _ => {
                bytes.push(next);
                continue;
            }
        };
        for _ in 0..most {
            let Some(digit) = rest.peek().and_then(|&byte| char::from(byte).to_digit(radix)) else {
                break;
            };
            value = value.saturating_mul(radix).saturating_add(digit);
            rest.next();
        }
        bytes.push(u8::try_from(value).ok()?);
    }
}

#[cfg(test)]
mod tests;
