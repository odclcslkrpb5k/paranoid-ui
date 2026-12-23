//! A font file read in parts. A font for Chinese is 20 MB, nearly all of it outlines, and a program
//! that shows one Chinese name needs a few hundred bytes of those.
//!
//! The font library wants the file as one slice. It gets one as long as the file and full of zeros,
//! which costs no memory until it is written to: the system hands out zeroed pages only when they are
//! first touched. Everything but the outlines is read into its place at the start, and each outline
//! before it is drawn. A part that was not read is zeros, which is a damaged font at worst: the
//! outline is refused or blank.

use std::io;

use skrifa::raw::ps::cff::dict::{Entry, entries};
use skrifa::raw::tables::glyf::Glyph;
use skrifa::raw::{FontRef, TableProvider};
use skrifa::{GlyphId, Tag};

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

/// The tables that pictures need: which character is which glyph, which glyphs are joined to one, and
/// where the pictures are.
const FOR_PICTURES: [&[u8; 4]; 4] = [b"cmap", b"GSUB", b"CBLC", b"maxp"];

/// The largest picture read, and the sizes of one looked at.
const MAX_PICTURE: usize = 1 << 20;
const MAX_STRIKES: usize = 8;

/// Glyphs made of glyphs, this deep and this many: as far as the font library follows them.
const MAX_DEPTH: u8 = 8;
const MAX_PARTS: usize = 256;

/// The longest list of which glyph has which private data: a byte for each of the 65,536 glyphs a
/// font may have, and a little for its header.
const FD_SELECT: usize = 65_536 + 16;

pub(crate) struct Sparse {
    source: Box<dyn Source>,
    data: Vec<u8>,
    /// Where the `CFF ` table and, in the file, its list of outlines are.
    outlines: Option<Index>,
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
        if let Some(pictures) = font.table(face, *b"CBDT") {
            // Its version. The rest is pictures.
            font.load(pictures, 4)?;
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
        let mut font = Self { source, data: vec![0; length], outlines: None };
        font.read_tables(face, wants)?;
        Ok(font)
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
            let name = self.data.get(record..record.saturating_add(4)).unwrap_or_default();
            let is_cff = name == b"CFF ";
            if !wants(name) {
                continue;
            }
            let at = self.number(record.saturating_add(8), 4);
            let length = self.number(record.saturating_add(12), 4);
            if is_cff {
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
        for entry in self.dict(dicts, 0) {
            self.read_private(table, &entry)?;
            if let Entry::CharstringsOffset(at) = entry {
                self.outlines = Some(self.read_index(table.saturating_add(at))?);
            } else if let Entry::FdSelectOffset(at) = entry {
                self.load(table.saturating_add(at), FD_SELECT)?;
            } else if let Entry::FdArrayOffset(at) = entry {
                let (fonts, _) = self.read_whole_index(table.saturating_add(at))?;
                for font in 0..fonts.count {
                    for entry in self.dict(fonts, font) {
                        self.read_private(table, &entry)?;
                    }
                }
            }
        }
        Ok(())
    }

    fn dict(&self, index: Index, at: usize) -> Vec<Entry> {
        let (start, length) = self.entry(index, at);
        let bytes = self.data.get(start..start.saturating_add(length)).unwrap_or_default();
        entries(bytes, None).filter_map(Result::ok).collect()
    }

    /// Reads the private data an entry points to, and its subroutines.
    fn read_private(&mut self, table: usize, entry: &Entry) -> io::Result<()> {
        let Entry::PrivateDictRange(range) = entry else {
            return Ok(());
        };
        let start = table.saturating_add(range.start);
        let end = table.saturating_add(range.end);
        self.load(start, end.saturating_sub(start))?;
        let bytes = self.data.get(start..end).unwrap_or_default();
        let inside: Vec<Entry> = entries(bytes, None).filter_map(Result::ok).collect();
        for entry in inside {
            if let Entry::SubrsOffset(at) = entry {
                self.read_whole_index(start.saturating_add(at))?;
            }
        }
        Ok(())
    }

    /// Reads a glyph's outline, with those of the glyphs it is made of.
    pub(crate) fn load_glyph(&mut self, face: u32, id: GlyphId) -> io::Result<()> {
        if let Some(outlines) = self.outlines {
            let id = usize::try_from(id.to_u32()).unwrap_or(usize::MAX);
            if id < outlines.count {
                let (at, length) = self.entry(outlines, id);
                self.load(at, length)?;
            }
            return Ok(());
        }
        let mut ahead = vec![(id, 0_u8)];
        for _ in 0..MAX_PARTS {
            let Some((id, depth)) = ahead.pop() else {
                break;
            };
            let Some((at, length)) = self.glyf_place(face, id) else {
                continue;
            };
            self.load(at, length)?;
            if depth < MAX_DEPTH {
                let parts = self.parts(face, id);
                ahead.extend(parts.into_iter().map(|part| (part, depth.saturating_add(1))));
            }
        }
        Ok(())
    }

    /// Reads the picture of a glyph, in each size there is.
    pub(crate) fn load_picture(&mut self, face: u32, id: GlyphId) -> io::Result<()> {
        let Some(pictures) = self.table(face, *b"CBDT") else {
            return Ok(());
        };
        for (at, length) in self.picture_places(face, id).unwrap_or_default() {
            if length <= MAX_PICTURE {
                self.load(pictures.saturating_add(at), length)?;
            }
        }
        Ok(())
    }

    fn picture_places(&self, face: u32, id: GlyphId) -> Option<Vec<(usize, usize)>> {
        let places = FontRef::from_index(&self.data, face).ok()?.cblc().ok()?;
        let sizes = places.bitmap_sizes().iter().take(MAX_STRIKES);
        let place = sizes.filter_map(|size| size.location(places.offset_data(), id).ok());
        Some(place.map(|place| (place.data_offset, place.data_size)).collect())
    }

    /// Where a table starts in the file.
    fn table(&self, face: u32, name: [u8; 4]) -> Option<usize> {
        let font = FontRef::from_index(&self.data, face).ok()?;
        let mut tables = font.table_directory().table_records().iter();
        let table = tables.find(|record| record.tag() == Tag::new(&name))?;
        usize::try_from(table.offset()).ok()
    }

    fn glyf_place(&self, face: u32, id: GlyphId) -> Option<(usize, usize)> {
        let font = FontRef::from_index(&self.data, face).ok()?;
        let is_long = font.head().ok()?.index_to_loc_format() == 1;
        let loca = font.loca(is_long).ok()?;
        let id = usize::try_from(id.to_u32()).ok()?;
        let start = usize::try_from(loca.get_raw(id)?).ok()?;
        let end = usize::try_from(loca.get_raw(id.checked_add(1)?)?).ok()?;
        let table = self.table(face, *b"glyf")?;
        Some((table.checked_add(start)?, end.checked_sub(start)?))
    }

    /// The glyphs that a glyph already read is made of.
    fn parts(&self, face: u32, id: GlyphId) -> Vec<GlyphId> {
        let glyph = FontRef::from_index(&self.data, face).ok().and_then(|font| {
            let loca = font.loca(font.head().ok()?.index_to_loc_format() == 1).ok()?;
            loca.get_glyf(id, &font.glyf().ok()?).ok()?
        });
        match glyph {
            Some(Glyph::Composite(glyph)) => {
                glyph.components().take(MAX_PARTS).map(|part| part.glyph).collect()
            }
            Some(Glyph::Simple(_)) | None => Vec::new(),
        }
    }
}
