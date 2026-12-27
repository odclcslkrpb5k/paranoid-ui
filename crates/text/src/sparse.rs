//! A font file read in parts. A font for Chinese is 20 MB, nearly all of it outlines, and a program
//! that shows one Chinese name needs a few hundred bytes of those.
//!
//! The font library wants the file as one slice. It gets one as long as the file and full of zeros,
//! which costs no memory until it is written to: the system hands out zeroed pages only when they are
//! first touched. Everything but the outlines is read into its place at the start, and each outline
//! before it is drawn. A part that was not read is zeros, which is a damaged font at worst: the
//! outline is refused or blank.

use std::io;
use std::ops::Range;

/// Where a font's bytes are.
pub trait Source {
    /// The number of bytes.
    fn length(&self) -> u64;

    /// Fills `into` with the bytes from `at` on.
    ///
    /// # Errors
    /// When they cannot be read, or there are not so many.
    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()>;
}

impl Source for Vec<u8> {
    fn length(&self) -> u64 {
        u64::try_from(self.len()).unwrap_or(u64::MAX)
    }

    fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        let at = usize::try_from(at).unwrap_or(usize::MAX);
        let from =
            self.get(at..at.saturating_add(into.len())).ok_or(io::ErrorKind::UnexpectedEof)?;
        into.copy_from_slice(from);
        Ok(())
    }
}

/// Tables that say how to shape, colour or name glyphs, which nothing here reads. Some are large.
const UNUSED: [&[u8; 4]; 16] = [
    b"GSUB", b"GPOS", b"GDEF", b"BASE", b"DSIG", b"kern", b"name", b"morx", b"SVG ", b"CBDT",
    b"CBLC", b"EBDT", b"EBLC", b"sbix", b"gvar", b"VORG",
];

/// Those that are read all the same once a text needs shaping.
const RULES: [&[u8; 4]; 4] = [b"GDEF", b"GSUB", b"GPOS", b"kern"];

/// The tables that pictures need: which character is which glyph, which glyphs are joined to one, where the pictures are,
/// and what every font has to have.
const FOR_PICTURES: [&[u8; 4]; 8] =
    [b"cmap", b"GSUB", b"GDEF", b"CBLC", b"maxp", b"head", b"hhea", b"hmtx"];

/// The largest picture read, and the sizes of one looked at.
const MAX_PICTURE: usize = 1 << 20;
const MAX_STRIKES: usize = 8;

/// Glyphs made of glyphs, this deep and this many: as far as the font library follows them.
const MAX_DEPTH: u8 = 8;
const MAX_PARTS: usize = 256;

/// The longest list that has something for each glyph: two bytes for each of the 65,536 that a font may have, and a little for
/// its header.
const PER_GLYPH: usize = 2 * 65_536 + 16;

/// Glyphs that a font may have, and ranges of them with pictures: beyond these a list says nothing true.
const MAX_GLYPHS: usize = 65_536;
const MAX_RANGES: usize = 4096;

pub(crate) struct Sparse {
    source: Box<dyn Source>,
    data: Vec<u8>,
    /// Where the list of outlines of a `CFF ` table is.
    outlines: Option<Index>,
    /// Where the tables of the face are, by their names.
    tables: Vec<([u8; 4], Range<usize>)>,
    /// Whether the rules for scripts are there.
    has_rules: bool,
}

/// A list of a `CFF ` table: `count` things of any length, one after the other.
#[derive(Clone, Copy, Debug)]
struct Index {
    count: usize,
    /// Bytes in each entry of the list of offsets, which starts at `offsets`.
    width: usize,
    offsets: usize,
}

impl Index {
    /// Where the things themselves start, less one: offsets count from 1.
    const fn base(self) -> usize {
        let list = self.count.saturating_add(1).saturating_mul(self.width);
        self.offsets.saturating_add(list).saturating_sub(1)
    }
}

impl Sparse {
    /// Reads what every glyph needs of face number `face`.
    pub(crate) fn new(source: Box<dyn Source>, face: u32, limit: usize) -> io::Result<Self> {
        Self::with(source, face, limit, |name| {
            name != b"glyf" && UNUSED.iter().all(|unused| name != unused.as_slice())
        })
    }

    /// Reads what every picture needs of a font of emoji.
    pub(crate) fn of_pictures(
        source: Box<dyn Source>,
        face: u32,
        limit: usize,
    ) -> io::Result<Self> {
        let mut font = Self::with(source, face, limit, |name| {
            FOR_PICTURES.iter().any(|wanted| name == wanted.as_slice())
        })?;
        if let Some(pictures) = font.table(*b"CBDT") {
            // Its version. The rest is pictures.
            font.load(pictures.start, 4)?;
        }
        Ok(font)
    }

    fn with(
        source: Box<dyn Source>,
        face: u32,
        limit: usize,
        wants: impl Fn(&[u8]) -> bool,
    ) -> io::Result<Self> {
        let length = usize::try_from(source.length()).unwrap_or(usize::MAX);
        if length > limit {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        // Not `resize`, which would write the zeros and so take the memory.
        let mut font = Self {
            source,
            data: vec![0; length],
            outlines: None,
            tables: Vec::new(),
            has_rules: false,
        };
        font.read_tables(face, wants)?;
        Ok(font)
    }

    /// Reads what says how letters join, change places and carry marks: none of the plain ones need it.
    pub(crate) fn load_rules(&mut self) -> io::Result<()> {
        if std::mem::replace(&mut self.has_rules, true) {
            return Ok(());
        }
        for name in RULES {
            if let Some(table) = self.table(*name) {
                self.load(table.start, table.len())?;
            }
        }
        Ok(())
    }

    pub(crate) fn bytes(&self) -> &[u8] {
        &self.data
    }

    /// Reads `length` bytes into their place, or as many as there are.
    fn load(&mut self, at: usize, length: usize) -> io::Result<()> {
        let end = at.saturating_add(length).min(self.data.len());
        match self.data.get_mut(at..end) {
            Some(place) => self.source.read(u64::try_from(at).unwrap_or(u64::MAX), place),
            None => Ok(()),
        }
    }

    /// A big-endian number of up to four bytes, from what has been read.
    fn number(&self, at: usize, width: usize) -> usize {
        let bytes = self.data.get(at..at.saturating_add(width)).unwrap_or_default();
        bytes.iter().fold(0, |sum, &byte| (sum << 8) | usize::from(byte))
    }

    fn read_tables(&mut self, face: u32, wants: impl Fn(&[u8]) -> bool) -> io::Result<()> {
        self.load(0, 12)?;
        let mut start = 0;
        if self.data.starts_with(b"ttcf") {
            let entry = usize::try_from(face).unwrap_or(usize::MAX).saturating_mul(4);
            let entry = entry.saturating_add(12);
            // The library reads the whole list of faces.
            let faces = self.number(8, 4).min(1024);
            self.load(12, faces.saturating_mul(4))?;
            start = self.number(entry, 4);
            self.load(start, 12)?;
        }
        let tables = self.number(start.saturating_add(4), 2);
        let first = start.saturating_add(12);
        self.load(first, tables.saturating_mul(16))?;
        for table in 0..tables {
            let record = first.saturating_add(table.saturating_mul(16));
            let Some(&name) = self.data.get(record..).and_then(|name| name.first_chunk::<4>())
            else {
                break;
            };
            let at = self.number(record.saturating_add(8), 4);
            let length = self.number(record.saturating_add(12), 4);
            self.tables.push((name, at..at.saturating_add(length)));
            if !wants(&name) {
                continue;
            }
            if name == *b"CFF " {
                self.read_cff(at)?;
            } else {
                self.load(at, length)?;
            }
        }
        Ok(())
    }

    /// Reads where the things in a list are, and returns the list.
    fn read_index(&mut self, at: usize) -> io::Result<Index> {
        self.load(at, 3)?;
        let index = Index {
            count: self.number(at, 2),
            width: self.number(at.saturating_add(2), 1).min(4),
            offsets: at.saturating_add(3),
        };
        if index.count > 0 {
            self.load(index.offsets, index.count.saturating_add(1).saturating_mul(index.width))?;
        }
        Ok(index)
    }

    /// Where a thing in a list is: its start and its length.
    fn entry(&self, index: Index, at: usize) -> (usize, usize) {
        let offset = |at: usize| {
            self.number(index.offsets.saturating_add(at.saturating_mul(index.width)), index.width)
        };
        let (start, end) = (offset(at), offset(at.saturating_add(1)));
        (index.base().saturating_add(start), end.saturating_sub(start))
    }

    /// Reads a list and all that is in it. Returns the list, and where it ends.
    fn read_whole_index(&mut self, at: usize) -> io::Result<(Index, usize)> {
        let index = self.read_index(at)?;
        if index.count == 0 {
            return Ok((index, at.saturating_add(2)));
        }
        let (last, length) = self.entry(index, index.count.saturating_sub(1));
        let end = last.saturating_add(length);
        let start = index.base().saturating_add(1);
        self.load(start, end.saturating_sub(start))?;
        Ok((index, end))
    }

    /// Everything in a `CFF ` table but the outlines themselves (Adobe Technical Note 5176).
    fn read_cff(&mut self, table: usize) -> io::Result<()> {
        self.load(table, 4)?;
        let names = table.saturating_add(self.number(table.saturating_add(2), 1));
        let (_, dicts) = self.read_whole_index(names)?;
        let (dicts, strings) = self.read_whole_index(dicts)?;
        let (_, subroutines) = self.read_whole_index(strings)?;
        self.read_whole_index(subroutines)?;
        let top = self.dict(dicts, 0);
        self.read_private(table, &top)?;
        let place = |entry: &[usize]| entry.first().map(|&at| table.saturating_add(at));
        if let Some(at) = find(&top, CHAR_STRINGS).and_then(place) {
            self.outlines = Some(self.read_index(at)?);
        }
        // Lists that are a few bytes for each glyph: which name it has, and which private data.
        for list in [CHARSET, FD_SELECT] {
            // Small numbers name a list that every reader knows.
            if let Some(at) = find(&top, list).filter(|at| at.first() > Some(&2)).and_then(place) {
                self.load(at, PER_GLYPH)?;
            }
        }
        if let Some(at) = find(&top, FD_ARRAY).and_then(place) {
            let (fonts, _) = self.read_whole_index(at)?;
            for font in 0..fonts.count {
                let inside = self.dict(fonts, font);
                self.read_private(table, &inside)?;
            }
        }
        Ok(())
    }

    fn dict(&self, index: Index, at: usize) -> Dict {
        let (start, length) = self.entry(index, at);
        entries(self.data.get(start..start.saturating_add(length)).unwrap_or_default())
    }

    /// Reads the private data that a list of settings points to, and its subroutines.
    fn read_private(&mut self, table: usize, settings: &Dict) -> io::Result<()> {
        let Some(&[length, at]) = find(settings, PRIVATE) else {
            return Ok(());
        };
        let start = table.saturating_add(at);
        self.load(start, length)?;
        let inside =
            entries(self.data.get(start..start.saturating_add(length)).unwrap_or_default());
        if let Some(&[at]) = find(&inside, SUBROUTINES) {
            self.read_whole_index(start.saturating_add(at))?;
        }
        Ok(())
    }

    /// Reads a glyph's outline, with those of the glyphs it is made of.
    pub(crate) fn load_glyph(&mut self, id: u16) -> io::Result<()> {
        if let Some(outlines) = self.outlines {
            if usize::from(id) < outlines.count {
                let (at, length) = self.entry(outlines, id.into());
                self.load(at, length)?;
            }
            return Ok(());
        }
        let mut ahead = vec![(id, 0_u8)];
        for _ in 0..MAX_PARTS {
            let Some((id, depth)) = ahead.pop() else {
                break;
            };
            let Some(place) = self.glyf_place(id) else {
                continue;
            };
            self.load(place.start, place.len())?;
            if depth < MAX_DEPTH {
                let parts = self.parts(place);
                ahead.extend(parts.into_iter().map(|part| (part, depth.saturating_add(1))));
            }
        }
        Ok(())
    }

    /// Reads the picture of a glyph, in each size there is.
    pub(crate) fn load_picture(&mut self, id: u16) -> io::Result<()> {
        let Some(pictures) = self.table(*b"CBDT") else {
            return Ok(());
        };
        for (at, length) in self.picture_places(id).unwrap_or_default() {
            if length <= MAX_PICTURE {
                self.load(pictures.start.saturating_add(at), length)?;
            }
        }
        Ok(())
    }

    /// Where a glyph's pictures are in `CBDT`, and how long: one of each size (OpenType, `CBLC` and `EBLC`).
    fn picture_places(&self, id: u16) -> Option<Vec<(usize, usize)>> {
        let list = self.table(*b"CBLC")?.start;
        let sizes = self.number(list.checked_add(4)?, 4).min(MAX_STRIKES);
        let of_size = |size: usize| {
            let size = list.checked_add(8)?.checked_add(size.checked_mul(48)?)?;
            let parts = list.checked_add(self.number(size, 4))?;
            let count = self.number(size.checked_add(8)?, 4).min(MAX_RANGES);
            (0..count).find_map(|part| self.picture_in(parts, part, id.into()))
        };
        Some((0..sizes).filter_map(of_size).collect())
    }

    /// The same in one range of glyphs, if it has this one.
    fn picture_in(&self, parts: usize, part: usize, id: usize) -> Option<(usize, usize)> {
        let range = parts.checked_add(part.checked_mul(8)?)?;
        let first = self.number(range, 2);
        if !(first..=self.number(range.checked_add(2)?, 2)).contains(&id) {
            return None;
        }
        let nth = id.checked_sub(first)?;
        let table = parts.checked_add(self.number(range.checked_add(4)?, 4))?;
        let (kind, pictures) = (self.number(table, 2), self.number(table.checked_add(4)?, 4));
        let body = table.checked_add(8)?;
        let numbered = |at: usize, width: usize| {
            Some(self.number(body.checked_add(at.checked_mul(width)?)?, width))
        };
        let (start, end) = match kind {
            1 => (numbered(nth, 4)?, numbered(nth.checked_add(1)?, 4)?),
            3 => (numbered(nth, 2)?, numbered(nth.checked_add(1)?, 2)?),
            // All are as long. The second kind of these lists which glyphs there are.
            2 | 5 => {
                let length = self.number(body, 4);
                let nth = if kind == 2 {
                    nth
                } else {
                    let count = self.number(body.checked_add(12)?, 4).min(MAX_GLYPHS);
                    let glyph = |at: &usize| {
                        self.number(body.saturating_add(16).saturating_add(at.saturating_mul(2)), 2)
                    };
                    (0..count).find(|at| glyph(at) == id)?
                };
                (length.checked_mul(nth)?, length.checked_mul(nth.checked_add(1)?)?)
            }
            4 => {
                let count = self.number(body, 4).min(MAX_GLYPHS);
                let pair = |at: usize| body.saturating_add(4).saturating_add(at.saturating_mul(4));
                let at = (0..count).find(|&at| self.number(pair(at), 2) == id)?;
                let place = |at: usize| self.number(pair(at).saturating_add(2), 2);
                (place(at), place(at.checked_add(1)?))
            }
            _ => return None,
        };
        Some((pictures.checked_add(start)?, end.checked_sub(start)?))
    }

    /// Where a table is in the file.
    pub(crate) fn table(&self, name: [u8; 4]) -> Option<Range<usize>> {
        self.tables.iter().find(|table| table.0 == name).map(|table| table.1.clone())
    }

    fn glyf_place(&self, id: u16) -> Option<Range<usize>> {
        let is_long = self.number(self.table(*b"head")?.start.checked_add(50)?, 2) == 1;
        let (list, table) = (self.table(*b"loca")?, self.table(*b"glyf")?);
        let place = |id: usize| {
            let (width, unit) = if is_long { (4, 1) } else { (2, 2) };
            let at = list.start.checked_add(id.checked_mul(width)?)?;
            let is_there = at.checked_add(width)? <= list.end;
            is_there.then(|| self.number(at, width).saturating_mul(unit))
        };
        let (start, end) = (place(id.into())?, place(usize::from(id).checked_add(1)?)?);
        (start < end).then_some(table.start.checked_add(start)?..table.start.checked_add(end)?)
    }

    /// The glyphs that a glyph already read is made of (OpenType, `glyf`).
    fn parts(&self, place: Range<usize>) -> Vec<u16> {
        /// What the numbers before each part say: that two words follow and not two bytes, that there is another part, and
        /// how it is scaled.
        const WORDS: usize = 0x1;
        const MORE: usize = 0x20;
        const SCALES: [(usize, usize); 3] = [(0x8, 2), (0x40, 4), (0x80, 8)];
        let mut parts = Vec::new();
        // A number of outlines below 0 says that it is made of others.
        if self.number(place.start, 2) < 0x8000 {
            return parts;
        }
        let mut at = place.start.saturating_add(10);
        while at < place.end && parts.len() < MAX_PARTS {
            let flags = self.number(at, 2);
            parts.push(u16::try_from(self.number(at.saturating_add(2), 2)).unwrap_or(0));
            let place = if flags & WORDS == 0 { 2 } else { 4 };
            let scale = SCALES.iter().find(|scale| flags & scale.0 != 0).map_or(0, |scale| scale.1);
            at = at.saturating_add(4).saturating_add(place).saturating_add(scale);
            if flags & MORE == 0 {
                break;
            }
        }
        parts
    }
}

/// Settings of a `CFF ` table that say where something is, by their numbers. Those from 1200 on have two bytes, of which the
/// first is 12.
const CHARSET: u16 = 15;
const CHAR_STRINGS: u16 = 17;
const PRIVATE: u16 = 18;
const SUBROUTINES: u16 = 19;
const FD_ARRAY: u16 = 1236;
const FD_SELECT: u16 = 1237;

/// Settings, each with its numbers.
type Dict = Vec<(u16, Vec<usize>)>;

fn find(settings: &Dict, wanted: u16) -> Option<&[usize]> {
    settings.iter().find(|setting| setting.0 == wanted).map(|setting| &*setting.1)
}

/// Reads settings (Adobe Technical Note 5176, 4). Of what is no place in the file, such as a fraction or a number below 0,
/// only that it is there is kept.
fn entries(bytes: &[u8]) -> Dict {
    /// More than one setting may have.
    const MAX_NUMBERS: usize = 48;
    let (mut settings, mut numbers) = (Vec::new(), Vec::new());
    let mut bytes = bytes.iter().map(|&byte| usize::from(byte));
    while let Some(first) = bytes.next() {
        let mut next = || bytes.next().unwrap_or(0);
        let number = match first {
            12 => {
                let name = u16::try_from(next().saturating_add(1200)).unwrap_or(0);
                settings.push((name, std::mem::take(&mut numbers)));
                continue;
            }
            0..=21 => {
                let name = u16::try_from(first).unwrap_or(0);
                settings.push((name, std::mem::take(&mut numbers)));
                continue;
            }
            28 => next() << 8 | next(),
            29 => next() << 24 | next() << 16 | next() << 8 | next(),
            // A fraction: two digits to a byte, of which 15 is the end.
            30 => {
                for _ in 0..bytes.len() {
                    let digits = bytes.next().unwrap_or(0xff);
                    if digits & 0xf == 0xf || digits >> 4 == 0xf {
                        break;
                    }
                }
                0
            }
            32..=246 => first.saturating_sub(139),
            247..=250 => first
                .saturating_sub(247)
                .saturating_mul(256)
                .saturating_add(next())
                .saturating_add(108),
            // Below 0, with a second byte.
            251..=254 => {
                next();
                0
            }
            _ => 0,
        };
        if numbers.len() < MAX_NUMBERS {
            numbers.push(number);
        }
    }
    settings
}
