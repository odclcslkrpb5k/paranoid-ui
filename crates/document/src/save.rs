//! Saving in one step: the new text goes into a file beside the old one, which then takes its place.

use std::ffi::{CString, OsStr};
use std::fmt;
use std::fs::{File, Metadata, Permissions};
use std::io::{self, ErrorKind, Read as _, Seek as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::Path;

use rustix::fs::{FallocateFlags, Mode, OFlags, RenameFlags, XattrFlags};
use rustix::io::Errno;

use crate::encoding::Unencodable;
use crate::place::{self, Temp};
use crate::version::FileVersion;

/// Who may read, write and run it; the bits that make a program run as somebody else do not stay when
/// its contents change.
const RWX: u32 = 0o777;
/// How much an attribute of a file may be: more than the kernel allows.
const ATTRIBUTE: usize = 64 << 10;

/// What a save may replace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Over {
    /// Nothing: there is to be no such file yet.
    Nothing,
    /// The version that the text was made from.
    Version(FileVersion),
    /// Whatever is there. The user was asked.
    Whatever,
}

/// Why the file itself was written into, for otherwise something of it would be lost. If the machine
/// stops at that moment the file may be half of each; the recovery file has the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InPlace {
    /// The file has other names, which would keep the old text.
    OtherNames,
    /// It is somebody else's, and would become this user's.
    Owner,
    /// It has attributes, such as a list of who may do what, that this user may not give.
    Attributes,
    /// Nothing may be made in its folder.
    Folder,
}

/// A text was saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Saved {
    /// What the next save replaces.
    pub version: FileVersion,
    pub in_place: Option<InPlace>,
}

/// Why a text was not saved.
#[derive(Debug)]
pub enum SaveError {
    /// The encoding lacks a character of the text.
    Unencodable(Unencodable),
    /// Somebody else has written the file since. Ask the user, and then say `Over::Whatever`, or better
    /// the version that `read` finds.
    Changed,
    /// The file is no longer there. `Over::Nothing` makes it again.
    Gone,
    /// There is one already, where there was to be none.
    Exists,
    /// This user may not write it.
    ReadOnly,
    /// A folder, a pipe, a device.
    NotAFile,
    /// Nothing was changed.
    Io(io::Error),
    /// It failed while the file itself was written into, and what was there could not be put back.
    Damaged(io::Error),
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unencodable(what) => what.fmt(f),
            Self::Changed => f.write_str("another program has changed the file"),
            Self::Gone => f.write_str("the file no longer exists"),
            Self::Exists => f.write_str("there is already a file of this name"),
            Self::ReadOnly => f.write_str("the file may not be written"),
            Self::NotAFile => f.write_str("it is not a regular file"),
            Self::Io(why) => why.fmt(f),
            Self::Damaged(why) => {
                write!(f, "the file is damaged, as writing stopped half-way: {why}")
            }
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Unencodable(what) => Some(what),
            Self::Io(why) | Self::Damaged(why) => Some(why),
            Self::Changed | Self::Gone | Self::Exists | Self::ReadOnly | Self::NotAFile => None,
        }
    }
}

impl From<Unencodable> for SaveError {
    fn from(what: Unencodable) -> Self {
        Self::Unencodable(what)
    }
}

impl From<io::Error> for SaveError {
    fn from(why: io::Error) -> Self {
        Self::Io(why)
    }
}

impl From<Errno> for SaveError {
    fn from(why: Errno) -> Self {
        Self::Io(why.into())
    }
}

pub(crate) fn save(path: &Path, bytes: &[u8], over: Over) -> Result<Saved, SaveError> {
    let (folder, name) = place::target(path)?;
    let folder = place::folder(&folder)?;
    let flags =
        OFlags::RDWR | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    // To write as well, though it seldom is: the system then says whether that is allowed.
    let old = match rustix::fs::openat(&folder, &name, flags, Mode::empty()) {
        Ok(old) => Some(File::from(old)),
        Err(Errno::NOENT) => None,
        Err(Errno::ACCESS | Errno::PERM | Errno::ROFS) => return Err(SaveError::ReadOnly),
        // A link that leads nowhere, a folder, and a pipe or socket nobody reads.
        Err(Errno::LOOP | Errno::ISDIR | Errno::NXIO) => return Err(SaveError::NotAFile),
        Err(why) => return Err(why.into()),
    };
    let in_place = match (old, over) {
        (Some(_), Over::Nothing) => return Err(SaveError::Exists),
        (None, Over::Version(_)) => return Err(SaveError::Gone),
        (None, Over::Nothing | Over::Whatever) => {
            make(&folder, &name, bytes)?;
            None
        }
        (Some(old), Over::Version(version)) => {
            replace(&Old::new(&folder, &name, old)?, bytes, Some(version))?
        }
        (Some(old), Over::Whatever) => replace(&Old::new(&folder, &name, old)?, bytes, None)?,
    };
    // The new name, too. Not every file system can, and the text is there.
    let _best_effort = rustix::fs::fsync(&folder);
    Ok(Saved { version: FileVersion::of(bytes), in_place })
}

/// Why a save could not put a new file in the place of the old one, if so.
pub(crate) fn in_place(path: &Path) -> io::Result<Option<InPlace>> {
    let (folder, name) = place::target(path)?;
    let folder = place::folder(&folder)?;
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::NOFOLLOW;
    let old = match rustix::fs::openat(&folder, &name, flags | OFlags::CLOEXEC, Mode::empty()) {
        Ok(old) => Old::new(&folder, &name, File::from(old))?,
        Err(Errno::NOENT) => return Ok(None),
        Err(why) => return Err(why.into()),
    };
    if old.state.nlink() > 1 {
        return Ok(Some(InPlace::OtherNames));
    }
    // An empty one, which goes again without having had a name.
    match beside(&old, b"") {
        Ok(new) => Ok(new.err()),
        Err(SaveError::Io(why)) => Err(why),
        Err(why) => Err(io::Error::other(why)),
    }
}

/// A file where there is none, and never over one that came meanwhile.
fn make(folder: &OwnedFd, name: &OsStr, bytes: &[u8]) -> Result<(), SaveError> {
    // The system takes away what this user lets nobody have.
    let mut new = Temp::new(folder, 0o666)?;
    new.file.write_all(bytes)?;
    new.file.sync_all()?;
    match new.link(name) {
        Ok(()) => return Ok(()),
        Err(Errno::EXIST) => return Err(SaveError::Exists),
        Err(_) => {}
    }
    // A file system without second names, such as that of a USB stick.
    let own = new.named()?;
    match rustix::fs::renameat_with(folder, &own, folder, name, RenameFlags::NOREPLACE) {
        Ok(()) => {
            new.name = None;
            Ok(())
        }
        Err(Errno::EXIST) => Err(SaveError::Exists),
        Err(why) => Err(why.into()),
    }
}

/// The file that is there.
#[derive(Debug)]
struct Old<'a> {
    folder: &'a OwnedFd,
    name: &'a OsStr,
    file: File,
    /// As it was before it was read.
    state: Metadata,
}

impl<'a> Old<'a> {
    fn new(folder: &'a OwnedFd, name: &'a OsStr, file: File) -> io::Result<Self> {
        let state = file.metadata()?;
        Ok(Self { folder, name, file, state })
    }
}

fn replace(
    old: &Old<'_>,
    bytes: &[u8],
    known: Option<FileVersion>,
) -> Result<Option<InPlace>, SaveError> {
    if !old.state.is_file() {
        return Err(SaveError::NotAFile);
    }
    let mut before = None;
    if let Some(known) = known {
        // Its length first, so that nothing longer is read than was before.
        let mut read = Vec::new();
        (&old.file).take(known.length.saturating_add(1)).read_to_end(&mut read)?;
        if FileVersion::of(&read) != known {
            return Err(SaveError::Changed);
        }
        before = Some(read);
    }
    let why = if old.state.nlink() > 1 {
        InPlace::OtherNames
    } else {
        match beside(old, bytes)? {
            Ok(new) => return swap(old, new, known.is_some()).map(|()| None),
            Err(why) => why,
        }
    };
    write_into(old, bytes, before.as_deref())?;
    Ok(Some(why))
}

/// Makes the new file, like the old one in all but the text; or says why that cannot be.
fn beside<'a>(old: &Old<'a>, bytes: &[u8]) -> Result<Result<Temp<'a>, InPlace>, SaveError> {
    let mut new = match Temp::new(old.folder, 0o600) {
        Ok(new) => new,
        Err(Errno::ACCESS | Errno::PERM | Errno::ROFS) => return Ok(Err(InPlace::Folder)),
        Err(why) => return Err(why.into()),
    };
    let (of, own) = (&old.state, new.file.metadata()?);
    if (of.uid(), of.gid()) != (own.uid(), own.gid())
        && std::os::unix::fs::fchown(&new.file, Some(of.uid()), Some(of.gid())).is_err()
    {
        return Ok(Err(InPlace::Owner));
    }
    new.file.write_all(bytes)?;
    if copy_attributes(&old.file, &new.file, of.permissions().mode() & RWX).is_err() {
        return Ok(Err(InPlace::Attributes));
    }
    new.file.sync_all()?;
    Ok(Ok(new))
}

/// The attributes' names; none where the file system has no attributes.
fn attributes(of: &File) -> Result<Vec<CString>, Errno> {
    let mut names = vec![0; ATTRIBUTE];
    let length = match rustix::fs::flistxattr(of, &mut names) {
        Ok(length) => length,
        Err(Errno::NOTSUP) => 0,
        Err(why) => return Err(why),
    };
    let names = names.get(..length).unwrap_or_default().split(|byte| *byte == 0);
    Ok(names.filter(|name| !name.is_empty()).filter_map(|name| CString::new(name).ok()).collect())
}

fn attribute(of: &File, name: &CString) -> Result<Vec<u8>, Errno> {
    let mut value = vec![0; ATTRIBUTE];
    let length = rustix::fs::fgetxattr(of, name, &mut value)?;
    value.truncate(length);
    Ok(value)
}

/// Gives `new` the permissions and attributes of `old`, and no others.
fn copy_attributes(old: &File, new: &File, mode: u32) -> io::Result<()> {
    let names = attributes(old)?;
    // The folder may have given it some.
    for name in attributes(new)?.iter().filter(|name| !names.contains(name)) {
        rustix::fs::fremovexattr(new, name)?;
    }
    // Before the lists of who may do what, which say it more exactly.
    new.set_permissions(Permissions::from_mode(mode))?;
    for name in &names {
        let value = attribute(old, name)?;
        // The system gives some itself, which nobody else may.
        if attribute(new, name).as_ref() != Ok(&value) {
            rustix::fs::fsetxattr(new, name, &value, XattrFlags::empty())?;
        }
    }
    Ok(())
}

/// Puts the new file in the place of the old one. If that is to be the one that was read, the two change
/// places first: so somebody who saved at the very same moment is noticed, and loses nothing.
fn swap(old: &Old<'_>, mut new: Temp<'_>, is_known: bool) -> Result<(), SaveError> {
    let (folder, name) = (old.folder, old.name);
    let is_old = |at: &OsStr| {
        place::state(folder, at).is_some_and(|there| place::is_same(&there, &old.state))
    };
    let own = new.named()?;
    if is_known {
        let exchange =
            || rustix::fs::renameat_with(folder, &own, folder, name, RenameFlags::EXCHANGE);
        match exchange() {
            // The old one goes with `new`.
            Ok(()) if is_old(&own) => return Ok(()),
            Ok(()) => {
                let ours = new.file.metadata()?;
                // Whatever is under the name of ours now is somebody's, unless it is ours again.
                new.name = None;
                exchange().map_err(|why| SaveError::Damaged(why.into()))?;
                let is_ours =
                    place::state(folder, &own).is_some_and(|it| place::is_same(&it, &ours));
                new.name = is_ours.then_some(own);
                return Err(SaveError::Changed);
            }
            Err(Errno::NOENT) => return Err(SaveError::Gone),
            // A file system that cannot, such as one of the network.
            Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) if is_old(name) => {}
            Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => return Err(SaveError::Changed),
            Err(why) => return Err(why.into()),
        }
    }
    rustix::fs::renameat(folder, &own, folder, name)?;
    new.name = None;
    Ok(())
}

/// Writes into the file itself. `before` is what to put back if that fails.
fn write_into(old: &Old<'_>, bytes: &[u8], before: Option<&[u8]>) -> Result<(), SaveError> {
    let length = |of: &[u8]| {
        u64::try_from(of.len()).map_err(|_long| io::Error::from(ErrorKind::FileTooLarge))
    };
    let all = length(bytes)?;
    // Room for all of it first: a full disk is then noticed before anything is overwritten.
    if all > 0 {
        let room = rustix::fs::fallocate(&old.file, FallocateFlags::KEEP_SIZE, 0, all);
        // Not every file system can say.
        if let Err(why @ (Errno::NOSPC | Errno::DQUOT | Errno::FBIG)) = room {
            return Err(why.into());
        }
    }
    let write = |bytes: &[u8]| -> io::Result<()> {
        let mut file = &old.file;
        file.rewind()?;
        file.write_all(bytes)?;
        file.set_len(length(bytes)?)?;
        file.sync_all()
    };
    write(bytes).map_err(|why| {
        if before.is_some_and(|before| write(before).is_ok()) {
            SaveError::Io(why)
        } else {
            SaveError::Damaged(why)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Somebody saves after this program has looked and before its own text is there.
    #[test]
    fn who_saves_at_the_very_same_moment_is_not_replaced() {
        let path = std::env::temp_dir().join(format!("paranoid-moment-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let folder = place::folder(&path).unwrap();
        let (name, file) = (OsStr::new("a"), path.join("a"));
        // Theirs is a new file in its place, or written into the old one.
        for is_new in [true, false] {
            std::fs::write(&file, "old").unwrap();
            let old = Old::new(&folder, name, File::open(&file).unwrap()).unwrap();
            let new = beside(&old, b"mine").unwrap().unwrap();
            if is_new {
                std::fs::write(path.join("b"), "theirs").unwrap();
                std::fs::rename(path.join("b"), &file).unwrap();
            } else {
                std::fs::write(&file, "theirs").unwrap();
            }
            assert!(matches!(swap(&old, new, true), Err(SaveError::Changed)));
            assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs");
            assert_eq!(std::fs::read_dir(&path).unwrap().count(), 1);
        }
        std::fs::remove_dir_all(&path).unwrap();
    }
}
