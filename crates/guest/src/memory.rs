//! Memory that is handed to the other side, for what is too large for a message.
//!
//! - **For pictures** ([`Drawn`]; the host's side of it is in [`crate::Host`]): it can never become shorter or longer, and the guest goes on drawing into it.
//! - **For everything else** ([`seal`], [`unseal`]): it can't be written to any more either. Otherwise somebody copies `ls`, and ten minutes
//!   later `rm` is pasted.
//!
//! Whoever gets one never maps it, and looks at its seals before anything else: what has none is no memory, and may take as long as it
//! likes for any other question.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::{BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt as _;

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, fstat, memfd_create};
use rustix::io::{Errno, pread};

use crate::aside::Strange;
use crate::limits;

/// It can't be cut short or made longer, and nobody can change that.
const FIXED: SealFlags = SealFlags::SHRINK.union(SealFlags::GROW).union(SealFlags::SEAL);

fn memory() -> io::Result<File> {
    let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
    // Some systems refuse one that could be run as a program, and Linux before 6.3 does not know how to say that.
    let made = memfd_create("paranoid-ui guest", flags | MemfdFlags::NOEXEC_SEAL);
    Ok(File::from(made.or_else(|_old| memfd_create("paranoid-ui guest", flags))?))
}

/// A memory that the guest draws into.
#[derive(Debug)]
pub struct Drawn {
    file: File,
    bytes: u64,
}

impl Drawn {
    /// # Errors
    /// When the system has none.
    pub fn new(bytes: u64) -> io::Result<Self> {
        let file = memory()?;
        file.set_len(bytes)?;
        fcntl_add_seals(&file, FIXED)?;
        Ok(Self { file, bytes })
    }

    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Writes there. Not between a `Said::Picture` of it and the next question.
    ///
    /// # Errors
    /// When it is not that long.
    pub fn write(&self, at: u64, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all_at(bytes, at)
    }

    /// To send with `Said::Memory`.
    ///
    /// # Errors
    /// When the system has no descriptor left.
    pub fn to_hand(&self) -> io::Result<OwnedFd> {
        Ok(self.file.try_clone()?.into())
    }
}

/// What came is not what it should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotGood {
    /// It is no memory, or can still be changed in a way that it must not.
    Unsealed,
    /// It is not as long as was said, or longer than may be.
    Length,
    /// It has a number that is given already, or there are too many.
    Number,
}

impl fmt::Display for NotGood {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsealed => "what was handed over is no sealed memory",
            Self::Length => "what was handed over has the wrong length",
            Self::Number => "more was handed over than may be, or twice under one number",
        })
    }
}

impl std::error::Error for NotGood {}

/// Looks at a stranger's descriptor.
fn checked(strange: OwnedFd, seals: SealFlags, most: u64) -> Result<(Strange, u64), NotGood> {
    let strange = Strange::new(strange);
    let file = strange.get().map_err(|_never| NotGood::Unsealed)?;
    // The kernel answers this by itself for everything that is no memory of its own.
    if !fcntl_get_seals(file).is_ok_and(|has| has.contains(seals)) {
        return Err(NotGood::Unsealed);
    }
    let found = fstat(file).ok().and_then(|found| u64::try_from(found.st_size).ok());
    match found {
        Some(length) if length <= most => Ok((strange, length)),
        Some(_) | None => Err(NotGood::Length),
    }
}

/// Fills `into` from there on. An error when it is not that long.
fn read_all(from: BorrowedFd<'_>, mut at: u64, mut into: &mut [u8]) -> io::Result<()> {
    while !into.is_empty() {
        match pread(from, &mut *into, at) {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(count) => {
                at = at.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
                into = into.get_mut(count..).unwrap_or_default();
            }
            Err(Errno::INTR) => {}
            Err(why) => return Err(why.into()),
        }
    }
    Ok(())
}

/// The memories of one guest, in the host: by their numbers, never too many, and never too large together.
#[derive(Debug)]
pub(crate) struct Memories {
    all: BTreeMap<u32, (Strange, u64)>,
    /// Bytes that are left.
    left: u64,
}

impl Memories {
    pub(crate) const fn new(most: u64) -> Self {
        Self { all: BTreeMap::new(), left: most }
    }

    pub(crate) fn add(&mut self, number: u32, bytes: u64, strange: OwnedFd) -> Result<(), NotGood> {
        let (strange, found) = checked(strange, FIXED, self.left)?;
        if found != bytes {
            return Err(NotGood::Length);
        }
        if self.all.len() >= limits::MEMORIES || self.all.contains_key(&number) {
            return Err(NotGood::Number);
        }
        self.left = self.left.saturating_sub(bytes);
        self.all.insert(number, (strange, bytes));
        Ok(())
    }

    /// False if there is none.
    pub(crate) fn forget(&mut self, number: u32) -> bool {
        let gone = self.all.remove(&number);
        self.left = self.left.saturating_add(gone.as_ref().map_or(0, |gone| gone.1));
        gone.is_some()
    }

    /// Whether a picture of this size is in there.
    pub(crate) fn holds(&self, number: u32, width: u32, height: u32) -> bool {
        let bytes = u64::from(width).saturating_mul(u64::from(height)).saturating_mul(4);
        self.all.get(&number).is_some_and(|memory| bytes <= memory.1)
    }

    pub(crate) fn get(&self, number: u32) -> Option<BorrowedFd<'_>> {
        self.all.get(&number)?.0.get().ok()
    }

    pub(crate) fn read(&self, number: u32, at: u64, into: &mut [u8]) -> io::Result<()> {
        read_all(self.get(number).ok_or(io::ErrorKind::NotFound)?, at, into)
    }
}

/// Puts bytes into a memory that nobody can change any more. It takes as long as there are many, so large ones belong on a thread.
///
/// # Errors
/// When the system has no room for them.
pub fn seal(bytes: &[u8]) -> io::Result<OwnedFd> {
    let file = memory()?;
    file.write_all_at(bytes, 0)?;
    fcntl_add_seals(&file, FIXED | SealFlags::WRITE)?;
    Ok(file.into())
}

/// The bytes that the other side sealed. It takes as long as there are many, so large ones belong on a thread.
///
/// # Errors
/// See [`NotGood`].
pub fn unseal(strange: OwnedFd, most: u64) -> Result<Vec<u8>, NotGood> {
    let (file, length) = checked(strange, FIXED | SealFlags::WRITE, most)?;
    let length = usize::try_from(length).map_err(|_huge| NotGood::Length)?;
    let mut bytes = vec![0; length];
    file.get().and_then(|file| read_all(file, 0, &mut bytes)).map_err(|_gone| NotGood::Length)?;
    Ok(bytes)
}
