//! Files by their folder, so that nothing can put another folder in between.

use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata};
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use rustix::fs::{AtFlags, CWD, Mode, OFlags};
use rustix::io::Errno;

/// How many names are tried for a new file beside another.
const NAMES: usize = 1000;
/// More than a tick of the clock that files are stamped by, and of one that knows only whole seconds.
pub(crate) const TICK: Duration = Duration::from_millis(100);
const COARSE_TICK: Duration = Duration::from_secs(3);
/// Where the system has the files that this program has open.
const OPEN_FILES: &str = "/proc/self/fd";

/// Opens for reading what is there. A pipe does not make it wait.
pub(crate) fn open(path: &Path) -> io::Result<File> {
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    Ok(File::from(rustix::fs::openat(CWD, path, flags, Mode::empty())?))
}

/// The folder and the name that a path leads to in the end, over all links. The file need not exist.
pub(crate) fn target(path: &Path) -> io::Result<(PathBuf, OsString)> {
    let real = match path.canonicalize() {
        Ok(real) => real,
        Err(why) if why.kind() == ErrorKind::NotFound => {
            let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
            let name = path.file_name().ok_or(ErrorKind::InvalidInput)?;
            folder.unwrap_or_else(|| Path::new(".")).canonicalize()?.join(name)
        }
        Err(why) => return Err(why),
    };
    let name = real.file_name().ok_or(ErrorKind::IsADirectory)?.to_owned();
    let folder = real.parent().ok_or(ErrorKind::IsADirectory)?.to_owned();
    Ok((folder, name))
}

/// Opens a folder to work in.
pub(crate) fn folder(path: &Path) -> io::Result<OwnedFd> {
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    Ok(rustix::fs::openat(CWD, path, flags, Mode::empty())?)
}

/// Whether two looks are at the same file, which nobody wrote to between them.
pub(crate) fn is_same(one: &Metadata, other: &Metadata) -> bool {
    let of =
        |file: &Metadata| (file.dev(), file.ino(), file.size(), file.mtime(), file.mtime_nsec());
    of(one) == of(other)
}

/// What the system says of a file without reading it. While that is the same, so is what is in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stamp {
    file: (u64, u64),
    size: u64,
    written: (i64, i64),
    /// Set by the system at every change, and by nobody else.
    changed: (i64, i64),
}

impl Stamp {
    pub(crate) fn of(state: &Metadata) -> Self {
        Self {
            file: (state.dev(), state.ino()),
            size: state.size(),
            written: (state.mtime(), state.mtime_nsec()),
            changed: (state.ctime(), state.ctime_nsec()),
        }
    }

    /// Whether a file with this stamp, of which so many bytes were read from `began` on, will have another as soon as somebody writes to it. Not if it was changed just before: the
    /// system's clock for files has ticks, and what is written in the same tick looks the same.
    pub(crate) fn is_sure(&self, read: u64, began: SystemTime) -> bool {
        let (seconds, rest) = self.changed;
        let since_1970 = u64::try_from(seconds).ok().zip(u32::try_from(rest).ok());
        let changed = since_1970.and_then(|(seconds, rest)| {
            SystemTime::UNIX_EPOCH.checked_add(Duration::new(seconds, rest))
        });
        // Some file systems know only whole seconds, or every other one.
        let tick = if rest == 0 { COARSE_TICK } else { TICK };
        let age = changed.and_then(|changed| began.duration_since(changed).ok());
        // The system's own files say nothing of their length, nor of when they change.
        age.is_some_and(|age| age > tick) && read == self.size
    }
}

/// What is under a name, itself if it is a link, or nothing.
pub(crate) fn state(folder: &OwnedFd, name: &OsStr) -> Option<Metadata> {
    let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let file = rustix::fs::openat(folder, name, flags, Mode::empty()).ok()?;
    File::from(file).metadata().ok()
}

/// A new file that nobody sees until it is whole. It has no name if the system can do that, so nothing
/// stays of it when the program is stopped half-way; and what is left under a name goes when this is dropped.
#[derive(Debug)]
pub(crate) struct Temp<'a> {
    folder: &'a OwnedFd,
    pub(crate) file: File,
    /// Its name, if there is anything of ours under one.
    pub(crate) name: Option<OsString>,
}

impl<'a> Temp<'a> {
    pub(crate) fn new(folder: &'a OwnedFd, mode: u32) -> Result<Self, Errno> {
        let flags = OFlags::RDWR | OFlags::TMPFILE | OFlags::CLOEXEC;
        // Without that folder it could not get a name later.
        if Path::new(OPEN_FILES).exists()
            && let Ok(file) = rustix::fs::openat(folder, ".", flags, Mode::from_raw_mode(mode))
        {
            return Ok(Self { folder, file: File::from(file), name: None });
        }
        let flags =
            OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let open =
            |name: &OsStr| rustix::fs::openat(folder, name, flags, Mode::from_raw_mode(mode));
        let (file, name) = free_name(open)?;
        Ok(Self { folder, file: File::from(file), name: Some(name) })
    }

    /// Its name, which it gets now if it had none.
    pub(crate) fn named(&mut self) -> Result<OsString, Errno> {
        if let Some(name) = &self.name {
            return Ok(name.clone());
        }
        let ((), name) = free_name(|name| self.link(name))?;
        self.name = Some(name.clone());
        Ok(name)
    }

    /// Gives it this name as well, if nothing has it.
    pub(crate) fn link(&self, name: &OsStr) -> Result<(), Errno> {
        if let Some(own) = &self.name {
            return rustix::fs::linkat(self.folder, own, self.folder, name, AtFlags::empty());
        }
        let own = format!("{OPEN_FILES}/{}", self.file.as_raw_fd());
        rustix::fs::linkat(CWD, own, self.folder, name, AtFlags::SYMLINK_FOLLOW)
    }
}

/// Tries names until one is free.
fn free_name<T>(take: impl Fn(&OsStr) -> Result<T, Errno>) -> Result<(T, OsString), Errno> {
    /// The number of the next: two threads may save at once.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    for _ in 0..NAMES {
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let name = OsString::from(format!(".saving.{}.{number}", std::process::id()));
        match take(&name) {
            Ok(taken) => return Ok((taken, name)),
            Err(Errno::EXIST) => {}
            Err(why) => return Err(why),
        }
    }
    Err(Errno::EXIST)
}

impl Drop for Temp<'_> {
    fn drop(&mut self) {
        if let Some(name) = &self.name {
            let _best_effort = rustix::fs::unlinkat(self.folder, name, AtFlags::empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stamp_is_believed_only_once_the_tick_is_over() {
        let path = std::env::temp_dir().join(format!("paranoid-stamp-{}", std::process::id()));
        std::fs::write(&path, "four").unwrap();
        let mut stamp = Stamp::of(&path.metadata().unwrap());
        std::fs::remove_file(&path).unwrap();
        for (rest, tick) in [(5, TICK), (0, COARSE_TICK)] {
            stamp.changed = (1_000_000, rest);
            let of = Duration::new(1_000_000, u32::try_from(rest).unwrap());
            let after = |more: Duration| SystemTime::UNIX_EPOCH + of + more;
            assert!(stamp.is_sure(4, after(tick * 2)));
            assert!(!stamp.is_sure(4, after(tick)));
            // One of the system's own, and a clock that was set back.
            assert!(!stamp.is_sure(3, after(tick * 2)));
            assert!(!stamp.is_sure(4, SystemTime::UNIX_EPOCH));
        }
    }
}
