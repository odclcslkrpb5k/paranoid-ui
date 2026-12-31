//! Saving in one step: the new text goes into a file beside the old one, which then takes its place.

use std::ffi::{CString, OsStr};
use std::fmt;
use std::fs::{File, Metadata, Permissions};
use std::io::{self, BufWriter, Read as _, Seek as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};
use std::path::Path;

use rustix::fs::{FallocateFlags, Mode, OFlags, RenameFlags, XattrFlags};
use rustix::io::Errno;

use crate::encoding::{Encoded, Encoding, Stopped, Unencodable};
use crate::place::{self, Temp};
use crate::version::{FileVersion, ROOM};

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

impl From<Stopped> for SaveError {
    fn from(why: Stopped) -> Self {
        match why {
            Stopped::Lacks(what) => Self::Unencodable(what),
            Stopped::Io(why) => Self::Io(why),
        }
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

/// `length` is what the text takes in the file, known before anything is touched.
pub(crate) fn save(
    path: &Path,
    text: Encoded<'_>,
    length: u64,
    over: Over,
) -> Result<Saved, SaveError> {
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
    let (version, in_place) = match (old, over) {
        (Some(_), Over::Nothing) => return Err(SaveError::Exists),
        (None, Over::Version(_)) => return Err(SaveError::Gone),
        (None, Over::Nothing | Over::Whatever) => (make(&folder, &name, text)?, None),
        (Some(old), Over::Version(version)) => {
            replace(&Old::new(&folder, &name, old)?, text, length, Some(version))?
        }
        (Some(old), Over::Whatever) => {
            replace(&Old::new(&folder, &name, old)?, text, length, None)?
        }
    };
    // The new name, too. Not every file system can, and the text is there.
    let _best_effort = rustix::fs::fsync(&folder);
    Ok(Saved { version, in_place })
}

/// Writes a text from where the file is now, and says what that was.
fn write(file: &File, text: Encoded<'_>) -> Result<FileVersion, Stopped> {
    let mut version = FileVersion::EMPTY;
    let mut to = BufWriter::with_capacity(ROOM, file);
    text.each(&mut |bytes| {
        version.add(bytes);
        to.write_all(bytes)
    })?;
    to.flush().map_err(Stopped::Io)?;
    Ok(version)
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
    match beside(&old, Encoded { text: &"", encoding: Encoding::Utf8 }) {
        Ok(new) => Ok(new.err()),
        Err(SaveError::Io(why)) => Err(why),
        Err(why) => Err(io::Error::other(why)),
    }
}

/// A file where there is none, and never over one that came meanwhile.
fn make(folder: &OwnedFd, name: &OsStr, text: Encoded<'_>) -> Result<FileVersion, SaveError> {
    // The system takes away what this user lets nobody have.
    let mut new = Temp::new(folder, 0o666)?;
    let version = write(&new.file, text)?;
    new.file.sync_all()?;
    match new.link(name) {
        Ok(()) => return Ok(version),
        Err(Errno::EXIST) => return Err(SaveError::Exists),
        Err(_) => {}
    }
    // A file system without second names, such as that of a USB stick.
    let own = new.named()?;
    match rustix::fs::renameat_with(folder, &own, folder, name, RenameFlags::NOREPLACE) {
        Ok(()) => {
            new.name = None;
            Ok(version)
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
    text: Encoded<'_>,
    length: u64,
    known: Option<FileVersion>,
) -> Result<(FileVersion, Option<InPlace>), SaveError> {
    if !old.state.is_file() {
        return Err(SaveError::NotAFile);
    }
    if let Some(known) = known {
        // One more than there was, so that nothing longer is read.
        let there = FileVersion::read(&old.file, known.length.saturating_add(1))?;
        if there != known {
            return Err(SaveError::Changed);
        }
    }
    let why = if old.state.nlink() > 1 {
        InPlace::OtherNames
    } else {
        match beside(old, text)? {
            Ok((new, version)) => {
                return swap(old, new, known.is_some()).map(|()| (version, None));
            }
            Err(why) => why,
        }
    };
    Ok((write_into(old, text, length, known)?, Some(why)))
}

/// Makes the new file, like the old one in all but the text; or says why that cannot be.
fn beside<'a>(
    old: &Old<'a>,
    text: Encoded<'_>,
) -> Result<Result<(Temp<'a>, FileVersion), InPlace>, SaveError> {
    let new = match Temp::new(old.folder, 0o600) {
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
    let version = write(&new.file, text)?;
    if copy_attributes(&old.file, &new.file, of.permissions().mode() & RWX).is_err() {
        return Ok(Err(InPlace::Attributes));
    }
    new.file.sync_all()?;
    Ok(Ok((new, version)))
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

/// What was in a file, to put it back.
enum Before<'a> {
    File(Temp<'a>),
    Memory(Vec<u8>),
}

impl<'a> Before<'a> {
    /// A file beside it, without a name if that can be. In memory only where nothing may be made in the folder, or there is no room: no other
    /// place is known to be as safe from others' eyes.
    fn of(old: &Old<'a>, length: u64) -> io::Result<Self> {
        if let Ok(new) = Temp::new(old.folder, 0o600)
            && copy(&old.file, &new.file).is_ok()
        {
            return Ok(Self::File(new));
        }
        let mut all = Vec::new();
        let room = usize::try_from(length).unwrap_or(usize::MAX).saturating_add(1);
        all.try_reserve_exact(room)?;
        (&old.file).rewind()?;
        (&old.file).take(length.saturating_add(1)).read_to_end(&mut all)?;
        Ok(Self::Memory(all))
    }

    fn put_back(&self, file: &File) -> io::Result<()> {
        match self {
            Self::File(before) => copy(&before.file, file)?,
            Self::Memory(before) => {
                (&*file).rewind()?;
                (&*file).write_all(before)?;
            }
        }
        cut(file)
    }
}

/// All of one file over the start of the other.
fn copy(from: &File, to: &File) -> io::Result<()> {
    let (mut from, mut to) = (from, to);
    from.rewind()?;
    to.rewind()?;
    io::copy(&mut from, &mut to).map(drop)
}

/// Ends the file where it was written to last, and waits for the disk.
fn cut(mut file: &File) -> io::Result<()> {
    let end = file.stream_position()?;
    file.set_len(end)?;
    file.sync_all()
}

/// Writes into the file itself. If that fails, what was `known` to be there is put back.
fn write_into(
    old: &Old<'_>,
    text: Encoded<'_>,
    length: u64,
    known: Option<FileVersion>,
) -> Result<FileVersion, SaveError> {
    // To read a long file takes a while, and somebody may have written to it.
    let is_still = |state: &Metadata| -> io::Result<bool> {
        Ok(known.is_none() || place::is_same(&old.file.metadata()?, state))
    };
    if !is_still(&old.state)? {
        return Err(SaveError::Changed);
    }
    // Room for all of it first: a full disk is then noticed before anything is overwritten.
    if length > 0 {
        let room = rustix::fs::fallocate(&old.file, FallocateFlags::KEEP_SIZE, 0, length);
        // Not every file system can say.
        if let Err(why @ (Errno::NOSPC | Errno::DQUOT | Errno::FBIG)) = room {
            return Err(why.into());
        }
    }
    // That counts as a change, too.
    let state = old.file.metadata()?;
    let before = known.map(|known| Before::of(old, known.length)).transpose()?;
    if !is_still(&state)? {
        return Err(SaveError::Changed);
    }
    let write = || {
        (&old.file).rewind().map_err(Stopped::Io)?;
        let version = write(&old.file, text)?;
        cut(&old.file).map_err(Stopped::Io)?;
        Ok(version)
    };
    write().map_err(|why: Stopped| {
        if before.is_some_and(|before| before.put_back(&old.file).is_ok()) {
            return why.into();
        }
        SaveError::Damaged(match why {
            Stopped::Io(why) => why,
            Stopped::Lacks(what) => io::Error::other(what),
        })
    })
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn plain(text: &dyn fmt::Display) -> Encoded<'_> {
        Encoded { text, encoding: Encoding::Utf8 }
    }

    /// A text that breaks off the second time that it is read, when it is written.
    struct Breaks(Cell<bool>);

    impl fmt::Display for Breaks {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("half of a text")?;
            if self.0.replace(true) { Err(fmt::Error) } else { f.write_str(" and the rest") }
        }
    }

    #[test]
    fn a_write_that_fails_half_way_leaves_what_was_there() {
        let path = std::env::temp_dir().join(format!("paranoid-half-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let folder = place::folder(&path).unwrap();
        let file = path.join("a");
        for old in ["old", "an old text that is a good deal longer than the new one"] {
            for names in [1, 2] {
                std::fs::write(&file, old).unwrap();
                if names > 1 {
                    std::fs::hard_link(&file, path.join("b")).unwrap();
                }
                let text = Breaks(Cell::new(false));
                let length = plain(&text).length().unwrap();
                let over = Over::Version(FileVersion::of(old.as_bytes()));
                let failed = save(&file, plain(&text), length, over);
                assert!(matches!(failed, Err(SaveError::Io(_))), "{failed:?}, {names}");
                assert_eq!(std::fs::read_to_string(&file).unwrap(), old);
                assert_eq!(std::fs::read_dir(&path).unwrap().count(), names);
            }
            // Where no file can be beside it, from memory.
            let file = File::options().read(true).write(true).open(&file).unwrap();
            let state = Old::new(&folder, OsStr::new("a"), file).unwrap();
            let before = Before::Memory(old.into());
            write(&state.file, plain(&"something else")).unwrap();
            before.put_back(&state.file).unwrap();
            assert_eq!(std::fs::read_to_string(path.join("b")).unwrap(), old);
            std::fs::remove_file(path.join("b")).unwrap();
        }
        std::fs::remove_dir_all(&path).unwrap();
    }

    #[test]
    fn a_file_written_to_since_it_was_compared_is_not_written_into() {
        let path = std::env::temp_dir().join(format!("paranoid-since-{}", std::process::id()));
        std::fs::create_dir_all(&path).unwrap();
        let folder = place::folder(&path).unwrap();
        let file = path.join("a");
        std::fs::write(&file, "old").unwrap();
        let open = File::options().read(true).write(true).open(&file).unwrap();
        let old = Old::new(&folder, OsStr::new("a"), open).unwrap();
        std::fs::write(&file, "theirs").unwrap();
        let known = Some(FileVersion::of(b"old"));
        let refused = write_into(&old, plain(&"mine"), 4, known);
        assert!(matches!(refused, Err(SaveError::Changed)));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "theirs");
        std::fs::remove_dir_all(&path).unwrap();
    }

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
            let (new, _) = beside(&old, plain(&"mine")).unwrap().unwrap();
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
