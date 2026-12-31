//! What was in a file, in a few bytes.

use std::io::{self, BufRead as _, BufReader, ErrorKind, Read};

/// How much of a file is held at once.
pub(crate) const ROOM: usize = 1 << 17;
/// The start and the factor of FNV-1a with 64 bits.
const START: u64 = 0xcbf2_9ce4_8422_2325;
const FACTOR: u64 = 0x0100_0000_01b3;

/// Which contents a file had. The same contents are the same version, whatever the file's times say, in
/// another run of the program too. It tells accidents apart: somebody who can write the file could make two
/// that count as the same, and gains nothing with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileVersion {
    pub(crate) length: u64,
    pub(crate) hash: u64,
}

impl FileVersion {
    /// That of an empty file, to `add` to.
    pub(crate) const EMPTY: Self = Self { length: 0, hash: START };

    pub(crate) fn of(bytes: &[u8]) -> Self {
        let mut all = Self::EMPTY;
        all.add(bytes);
        all
    }

    /// Goes on with what comes next in the file.
    pub(crate) fn add(&mut self, bytes: &[u8]) {
        self.hash = bytes
            .iter()
            .fold(self.hash, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(FACTOR));
        let length = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        self.length = self.length.saturating_add(length);
    }

    /// That of what comes from here, but of no more than `most` bytes. It holds little of it at once.
    pub(crate) fn read(from: impl Read, most: u64) -> io::Result<Self> {
        let mut from = BufReader::with_capacity(ROOM, from.take(most));
        let mut all = Self::EMPTY;
        loop {
            let bytes = match from.fill_buf() {
                Ok(bytes) => bytes,
                Err(why) if why.kind() == ErrorKind::Interrupted => continue,
                Err(why) => return Err(why),
            };
            if bytes.is_empty() {
                return Ok(all);
            }
            all.add(bytes);
            let length = bytes.len();
            from.consume(length);
        }
    }
}
