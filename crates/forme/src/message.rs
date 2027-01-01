//! Where a message begins and ends.

use crate::Nonsense;
use paranoid_ui_bytes::{Part as _, Rest};

/// The bytes before each message: how many follow, what it is, and three that are 0.
pub const HEAD: usize = 8;

/// What comes next. It says how much to read, which is never more than such a message may have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub(crate) kind: u8,
    length: usize,
}

impl Header {
    /// The number of bytes to read now.
    #[must_use]
    pub const fn length(self) -> usize {
        self.length
    }

    pub(crate) fn read(bytes: [u8; HEAD], most: fn(u8) -> usize) -> Result<Self, Nonsense> {
        let mut rest = Rest::new(&bytes);
        let length = usize::try_from(u32::take(&mut rest)?).map_err(|_huge| Nonsense)?;
        let kind = u8::take(&mut rest)?;
        rest.zeros::<3>()?;
        rest.end()?;
        if length > most(kind) { Err(Nonsense) } else { Ok(Self { kind, length }) }
    }
}

/// Writes a message, whose length is only known afterwards.
pub(crate) fn message(kind: u8, fields: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut all = vec![0; HEAD];
    fields(&mut all);
    // The types' limits keep it far below what a `u32` holds.
    let length = u32::try_from(all.len().saturating_sub(HEAD)).unwrap_or(u32::MAX);
    let [first, second, third, fourth] = length.to_le_bytes();
    if let Some(head) = all.first_chunk_mut() {
        *head = [first, second, third, fourth, kind, 0, 0, 0];
    }
    all
}
