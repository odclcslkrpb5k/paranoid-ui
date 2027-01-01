//! Memory that is handed to the other side, for what is too large for a message.
//!
//! - **For pictures** ([`Drawn`], [`Shown`]): it can never become shorter or longer, and the guest goes on drawing into it.
//! - **For everything else** ([`seal`], [`unseal`]): it can't be written to any more either. Otherwise somebody copies `ls`, and ten minutes
//!   later `rm` is pasted.
//!
//! Whoever gets one never maps it, and looks at its seals before anything else: what has none is no memory, and may take as long as it
//! likes for any other question.

use std::fmt;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::os::unix::fs::FileExt as _;

use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, fcntl_get_seals, memfd_create};

use crate::aside;

/// It can't be cut short or made longer, and nobody can change that.
const FIXED: SealFlags = SealFlags::SHRINK.union(SealFlags::GROW).union(SealFlags::SEAL);

fn memory() -> io::Result<File> {
    let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
    Ok(File::from(memfd_create("paranoid-ui guest", flags)?))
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
}

impl fmt::Display for NotGood {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Unsealed => "what was handed over is no sealed memory",
            Self::Length => "what was handed over has the wrong length",
        })
    }
}

impl std::error::Error for NotGood {}

/// Looks at a stranger's descriptor, and closes it aside if it is not good.
fn checked(strange: OwnedFd, seals: SealFlags, most: u64) -> Result<(File, u64), NotGood> {
    // The kernel answers this by itself for everything that is no memory of its own.
    if !fcntl_get_seals(&strange).is_ok_and(|has| has.contains(seals)) {
        aside::close(vec![strange]);
        return Err(NotGood::Unsealed);
    }
    let file = File::from(strange);
    match file.metadata() {
        Ok(found) if found.len() <= most => Ok((file, found.len())),
        Ok(_) | Err(_) => Err(NotGood::Length),
    }
}

/// A guest's memory, in the host.
#[derive(Debug)]
pub struct Shown {
    file: File,
    bytes: u64,
}

impl Shown {
    /// `bytes` is what the guest says that it has, and `most` what is left for this view.
    ///
    /// # Errors
    /// See [`NotGood`]. The guest is not to be listened to any longer.
    pub fn new(strange: OwnedFd, bytes: u64, most: u64) -> Result<Self, NotGood> {
        let (file, found) = checked(strange, FIXED, most)?;
        if found == bytes { Ok(Self { file, bytes }) } else { Err(NotGood::Length) }
    }

    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }

    /// Fills `into` with what is there now. The guest may be writing at the same time: then it is a picture half old and half new, and
    /// nothing worse.
    ///
    /// # Errors
    /// When it is not that long.
    pub fn read(&self, at: u64, into: &mut [u8]) -> io::Result<()> {
        self.file.read_exact_at(into, at)
    }
}

/// For the X server, which maps it by itself.
impl AsFd for Shown {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

/// Puts bytes into a memory that nobody can change any more.
///
/// # Errors
/// When the system has no room for them.
pub fn seal(bytes: &[u8]) -> io::Result<OwnedFd> {
    let file = memory()?;
    file.write_all_at(bytes, 0)?;
    fcntl_add_seals(&file, FIXED | SealFlags::WRITE)?;
    Ok(file.into())
}

/// The bytes that the other side sealed.
///
/// # Errors
/// See [`NotGood`].
pub fn unseal(strange: OwnedFd, most: u64) -> Result<Vec<u8>, NotGood> {
    let (file, length) = checked(strange, FIXED | SealFlags::WRITE, most)?;
    let length = usize::try_from(length).map_err(|_huge| NotGood::Length)?;
    let mut bytes = vec![0; length];
    file.read_exact_at(&mut bytes, 0).map_err(|_gone| NotGood::Length)?;
    Ok(bytes)
}
