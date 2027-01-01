//! The fonts that a forme starts with: one piece of memory with all files in it, one after the other.

use crate::Nonsense;
use paranoid_ui_bytes::{Part, Rest, numbered};

numbered! {
    /// What a font is for.
    FontFamily { 0 Interface, 1 Sans, 2 Mono, }
}

/// The most fonts. Each family has four styles.
const MOST: usize = 64;

/// A font file, and what it is for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Face<'a> {
    pub data: &'a [u8],
    /// Which font of the file, if it has several.
    pub index: u32,
    pub family: FontFamily,
    pub bold: bool,
    pub italic: bool,
}

impl std::fmt::Debug for Face<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Self { data, index, family, bold, italic } = self;
        write!(f, "Face({} bytes, {index}, {family:?}, {bold}, {italic})", data.len())
    }
}

/// How many fonts, for each what it is and how long, and then the files. The first ones are the desktop's four styles.
/// `None` when they are too many or too long.
#[must_use]
pub fn fonts_to_bytes(faces: &[Face<'_>]) -> Option<Vec<u8>> {
    if faces.len() > MOST {
        return None;
    }
    let mut all = Vec::new();
    u32::try_from(faces.len()).ok()?.put(&mut all);
    for face in faces {
        u32::try_from(face.data.len()).ok()?.put(&mut all);
        face.index.put(&mut all);
        face.family.put(&mut all);
        face.bold.put(&mut all);
        face.italic.put(&mut all);
        0_u8.put(&mut all);
    }
    for face in faces {
        all.extend_from_slice(face.data);
    }
    Some(all)
}

/// The fonts again.
///
/// # Errors
/// When these are none.
pub fn fonts_from_bytes(bytes: &[u8]) -> Result<Vec<Face<'_>>, Nonsense> {
    let mut rest = Rest::new(bytes);
    let count = usize::try_from(u32::take(&mut rest)?).map_err(|_huge| Nonsense)?;
    if count > MOST {
        return Err(Nonsense);
    }
    let mut faces = Vec::new();
    for _ in 0..count {
        let length = usize::try_from(u32::take(&mut rest)?).map_err(|_huge| Nonsense)?;
        let index = u32::take(&mut rest)?;
        let family = FontFamily::take(&mut rest)?;
        let (bold, italic) = (bool::take(&mut rest)?, bool::take(&mut rest)?);
        rest.zeros::<1>()?;
        faces.push((length, Face { data: &[], index, family, bold, italic }));
    }
    let faces =
        faces.into_iter().map(|(length, face)| Ok(Face { data: rest.some(length)?, ..face }));
    let faces = faces.collect::<Result<_, _>>()?;
    rest.end()?;
    Ok(faces)
}
