//! What was in a file, in a few bytes.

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
    pub(crate) fn of(bytes: &[u8]) -> Self {
        let hash =
            bytes.iter().fold(START, |hash, byte| (hash ^ u64::from(*byte)).wrapping_mul(FACTOR));
        Self { length: u64::try_from(bytes.len()).unwrap_or(u64::MAX), hash }
    }
}
