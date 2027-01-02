//! Which applications can be embedded: the small files that installers leave in two fixed folders. Each names a program to be started, so
//! an entry counts only if nobody but the user and root could have written it, or its program, or could exchange either.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::io::{self, Read as _};
use std::os::fd::{AsRawFd as _, OwnedFd};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use rustix::fs::{CWD, Dir, FileType, Mode, OFlags, Stat};
use rustix::io::Errno;

use paranoid_ui_guest::is_unseen;

use super::Application;

/// Where packages leave them.
const PACKAGES: &str = "/usr/share/paranoid/embedded";
/// Where the user's own are, in the home folder.
const OWN: &str = ".local/share/paranoid/embedded";
/// The end of an entry's name.
const ENDING: &str = "embedded";
/// What an entry begins with.
const FIRST_LINE: &str = "paranoid-embedded 1";
/// The most bytes of an entry.
const MOST: usize = 16 << 10;
/// The most arguments of a program.
const MOST_ARGUMENTS: usize = 16;
/// The most entries of a folder.
const MOST_ENTRIES: usize = 256;
/// The most bytes of the lists of users and groups.
const MOST_USERS: usize = 4 << 20;

/// An application that is installed and can be embedded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Installed {
    /// Its application's id, such as `org.example.Viewer`. A desktop's setting for the usual program of a type names the same.
    pub id: String,
    /// Checked again before each start, and what was checked is what is started.
    pub application: Application,
    /// The types it shows, such as `text/markdown`.
    pub media: Vec<String>,
    /// It says that it reads files in something locked in. Otherwise a hostile file can do there what the application can. That is its own word and no proof.
    pub reads_locked_in: bool,
}

/// Why an entry, or a whole folder of them, does not count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refused {
    /// This belongs to somebody else: itself, its program, or a folder or link on the way to one of them.
    Stranger(PathBuf),
    /// Or somebody else may write to it.
    Writable(PathBuf),
    /// It is something else than a file, or its program cannot be started.
    NoProgram,
    /// It is longer than an entry may be, or the folder has more than are read.
    TooMuch,
    /// Its own name is no application's id.
    Name,
    /// This line of it, counted from 1, or something that is missing at its end.
    Line(usize),
    /// The system does not let it be read.
    Unreadable,
}

/// For somebody who wonders why a program is not found, with the remedy if there is one.
impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stranger(path) => write!(f, "{} belongs to another user", path.display()),
            Self::Writable(path) => {
                let path = path.display();
                write!(f, "other users may write to {path}: \"chmod go-w\" takes that away")
            }
            Self::NoProgram => f.write_str("it or its program is no file that can be used"),
            Self::TooMuch => f.write_str("it is too long, or there are too many"),
            Self::Name => f.write_str("its name is not the id of an application"),
            Self::Line(line) => write!(f, "line {line} is wrong or missing"),
            Self::Unreadable => f.write_str("it cannot be read"),
        }
    }
}

/// All that is installed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AllInstalled {
    /// The user's own first, each folder by its ids.
    pub applications: Vec<Installed>,
    /// What does not count. Show it where somebody sees it: a folder that others may write to is the usual reason for a program that is
    /// not found. An installer finds its own entry here if it does not count.
    pub refused: Vec<(PathBuf, Refused)>,
}

impl AllInstalled {
    /// Reads `~/.local/share/paranoid/embedded` and `/usr/share/paranoid/embedded`. No variable of the environment changes these: the
    /// home folder is the one that `/etc/passwd` has. An entry of the user's replaces the one of a package with its id. It
    /// reads files, so do it on a thread.
    #[must_use]
    pub fn read() -> Self {
        Self::below(Path::new("/"), rustix::process::geteuid().as_raw())
    }

    /// Those that show this type. If there are several, take the one whose id the desktop has for it, or else the first.
    pub fn for_media(&self, media: &str) -> impl Iterator<Item = &Installed> {
        self.applications.iter().filter(move |found| found.media.iter().any(|one| one == media))
    }

    /// The same in a system whose root is this folder.
    fn below(root: &Path, user: u32) -> Self {
        let mut all = Self::default();
        let Ok(folder) = open_root(root) else { return all };
        let (trust, home) = Trust::new(folder, user);
        for folder in home.map(|home| home.join(OWN)).into_iter().chain([PACKAGES.into()]) {
            all.read_folder(&trust, &folder, root);
        }
        all
    }

    fn read_folder(&mut self, trust: &Trust, folder: &Path, root: &Path) {
        let names = match trust.names(folder) {
            Ok(names) => names,
            Err(None) => return,
            Err(Some(why)) => return self.refused.push((folder.to_owned(), why)),
        };
        if names.len() > MOST_ENTRIES {
            self.refused.push((folder.to_owned(), Refused::TooMuch));
        }
        for name in names.into_iter().take(MOST_ENTRIES) {
            let path = folder.join(&name);
            let id = path.file_stem().and_then(OsStr::to_str).unwrap_or_default().to_owned();
            if self.applications.iter().any(|one| one.id == id) {
                continue;
            }
            match trust.entry(&path, id, root) {
                Ok(found) => self.applications.push(found),
                // Its program was removed.
                Err(None) => {}
                Err(Some(why)) => self.refused.push((path, why)),
            }
        }
    }
}

/// `None` for what is not there.
type Refusal = Option<Refused>;

fn unreadable(why: Errno) -> Refusal {
    (why != Errno::NOENT).then_some(Refused::Unreadable)
}

/// What was found on the way to a file, and may count.
struct Step {
    file: OwnedFd,
    stat: Stat,
    /// Without links.
    path: PathBuf,
}

/// Who may write to what counts.
struct Trust {
    root: OwnedFd,
    user: u32,
    /// The user's group, if nobody else is in it. Some systems let it write to all new files.
    group: Option<u32>,
}

impl Trust {
    /// With the user's home folder, if `/etc/passwd` has it.
    fn new(root: OwnedFd, user: u32) -> (Self, Option<PathBuf>) {
        let mut trust = Self { root, user, group: None };
        let users = trust.read(Path::new("/etc/passwd"), MOST_USERS).unwrap_or_default();
        let groups = trust.read(Path::new("/etc/group"), MOST_USERS).unwrap_or_default();
        let (users, groups) = (fields(&users), fields(&groups));
        trust.group = own_group(user, &users, &groups);
        let found = users.iter().find(|fields| number(fields, 2) == Some(user));
        let home = found.and_then(|fields| fields.get(5));
        let home = home.map(|home| PathBuf::from(OsString::from_vec(home.to_vec())));
        (trust, home.filter(|home| home.is_absolute()))
    }

    /// Whether only the user and root can change this.
    fn check(&self, file: &OwnedFd, path: &Path) -> Result<Stat, Refusal> {
        let stat = rustix::fs::fstat(file).map_err(unreadable)?;
        if stat.st_uid != 0 && stat.st_uid != self.user {
            return Err(Some(Refused::Stranger(path.to_owned())));
        }
        // What a link allows says nothing.
        if FileType::from_raw_mode(stat.st_mode) == FileType::Symlink {
            return Ok(stat);
        }
        let mode = Mode::from_raw_mode(stat.st_mode);
        let by_group = mode.contains(Mode::WGRP);
        if mode.contains(Mode::WOTH) || by_group && !self.is_own_group(file, stat.st_gid) {
            return Err(Some(Refused::Writable(path.to_owned())));
        }
        Ok(stat)
    }

    /// Whether what the group may do is only for the user. With a list of further people the group's rights stand for theirs.
    fn is_own_group(&self, file: &OwnedFd, group: u32) -> bool {
        let path = format!("/proc/self/fd/{}", file.as_raw_fd());
        let list = rustix::fs::getxattr(path, "system.posix_acl_access", &mut [0_u8; 0]);
        let has_none = matches!(list, Err(Errno::NODATA | Errno::OPNOTSUPP));
        self.group == Some(group) && has_none
    }

    /// Goes to a file from the root on, step by step, and looks at each folder on the way. Links are followed, as whoever could change one
    /// could change its folder.
    fn find(&self, path: &Path) -> Result<Step, Refusal> {
        /// So many links as the kernel follows.
        const LINKS: usize = 40;
        let flags = OFlags::PATH | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let open = |folder: &OwnedFd, name: &OsStr, path: PathBuf| {
            let file =
                rustix::fs::openat(folder, name, flags, Mode::empty()).map_err(unreadable)?;
            let stat = self.check(&file, &path)?;
            Ok::<_, Refusal>(Step { file, stat, path })
        };
        let steps = |path: &Path| -> Vec<OsString> {
            path.components().rev().map(|part| part.as_os_str().to_owned()).collect()
        };
        let mut way = vec![open(&self.root, OsStr::new("."), PathBuf::from("/"))?];
        let (mut left, mut links) = (steps(path), 0_usize);
        while let Some(step) = left.pop() {
            match Path::new(&step).components().next() {
                Some(Component::RootDir) => way.truncate(1),
                Some(Component::ParentDir) => way.truncate(way.len().saturating_sub(1).max(1)),
                Some(Component::Normal(name)) => {
                    let folder = way.last().ok_or(None)?;
                    let next = open(&folder.file, name, folder.path.join(name))?;
                    if FileType::from_raw_mode(next.stat.st_mode) != FileType::Symlink {
                        way.push(next);
                        continue;
                    }
                    links = links.saturating_add(1);
                    if links > LINKS {
                        return Err(Some(Refused::Unreadable));
                    }
                    let target = rustix::fs::readlinkat(&next.file, "", Vec::new());
                    let target = target.map_err(unreadable)?.into_bytes();
                    left.extend(steps(Path::new(OsStr::from_bytes(&target))));
                }
                Some(Component::CurDir | Component::Prefix(_)) | None => {}
            }
        }
        way.pop().ok_or(None)
    }

    /// Opens what was found, and nothing else, for reading.
    fn open(&self, path: &Path, kind: FileType) -> Result<OwnedFd, Refusal> {
        let Step { file, stat, .. } = self.find(path)?;
        if FileType::from_raw_mode(stat.st_mode) != kind {
            return Err(Some(Refused::NoProgram));
        }
        let path = format!("/proc/self/fd/{}", file.as_raw_fd());
        rustix::fs::openat(CWD, path, OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty())
            .map_err(|_why| Some(Refused::Unreadable))
    }

    fn read(&self, path: &Path, most: usize) -> Result<Vec<u8>, Refusal> {
        let file = std::fs::File::from(self.open(path, FileType::RegularFile)?);
        let limit = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes).map_err(|_why| Some(Refused::Unreadable))?;
        if bytes.len() > most { Err(Some(Refused::TooMuch)) } else { Ok(bytes) }
    }

    /// The names of the entries in a folder, sorted.
    fn names(&self, folder: &Path) -> Result<Vec<OsString>, Refusal> {
        let folder = self.open(folder, FileType::Directory)?;
        let mut names = Vec::new();
        for entry in Dir::read_from(folder).map_err(unreadable)? {
            let name =
                OsStr::from_bytes(entry.map_err(unreadable)?.file_name().to_bytes()).to_owned();
            // What an editor or an installer has not finished begins with a dot.
            if Path::new(&name).extension() == Some(OsStr::new(ENDING))
                && !name.as_bytes().starts_with(b".")
            {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    fn entry(&self, path: &Path, id: String, root: &Path) -> Result<Installed, Refusal> {
        if !is_id(&id) {
            return Err(Some(Refused::Name));
        }
        let bytes = self.read(path, MOST)?;
        let mut found = parse(&bytes, id).map_err(|line| Some(Refused::Line(line)))?;
        self.program(&found.application.program)?;
        found.application.installed = Some(root.to_owned());
        Ok(found)
    }

    /// Finds a program that can be started.
    fn program(&self, path: &Path) -> Result<OwnedFd, Refusal> {
        let Step { file, stat, .. } = self.find(path)?;
        let is_file = FileType::from_raw_mode(stat.st_mode) == FileType::RegularFile;
        let anybody = Mode::XUSR | Mode::XGRP | Mode::XOTH;
        let can_start = Mode::from_raw_mode(stat.st_mode).intersects(anybody);
        if is_file && can_start { Ok(file) } else { Err(Some(Refused::NoProgram)) }
    }
}

fn open_root(root: &Path) -> Result<OwnedFd, Errno> {
    let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
    rustix::fs::openat(CWD, root, flags, Mode::empty())
}

/// What starts an application. An installed one is checked again, as much may have changed since it was found, and is started by the
/// descriptor that was checked, which must stay open until then.
pub(super) fn command(application: &Application) -> io::Result<(Command, Option<OwnedFd>)> {
    /// Below it are the numbers at which a program finds what it is given.
    const FREE: i32 = 10;
    let path = &application.program;
    let Some(root) = &application.installed else { return Ok((Command::new(path), None)) };
    let trust = Trust::new(open_root(root)?, rustix::process::geteuid().as_raw()).0;
    let checked = trust.program(path).map_err(|why| match why {
        Some(why) => io::Error::new(io::ErrorKind::PermissionDenied, why.to_string()),
        None => io::ErrorKind::NotFound.into(),
    })?;
    let checked = rustix::io::fcntl_dupfd_cloexec(&checked, FREE)?;
    let mut command = Command::new(format!("/proc/self/fd/{}", checked.as_raw_fd()));
    command.arg0(path);
    Ok((command, Some(checked)))
}

/// The user's group, if it is certain that nobody else is in it. It has the user's name, as the systems do that give each user one.
fn own_group(user: u32, users: &[Vec<&[u8]>], groups: &[Vec<&[u8]>]) -> Option<u32> {
    // Such a line says that more come from somewhere else, as a rule from a network.
    if users
        .iter()
        .chain(groups)
        .any(|fields| fields.first().is_some_and(|name| name.starts_with(b"+")))
    {
        return None;
    }
    // With a line that is cut, or anything twice, nothing is certain.
    let mut mine = users.iter().filter(|fields| number(fields, 2) == Some(user));
    let me = mine.next().filter(|fields| fields.len() == 7 && mine.next().is_none())?;
    let (name, group) = (me.first()?, number(me, 3)?);
    let has = |fields: &[&[u8]], place| {
        number(fields, place) == Some(group) || fields.first() == Some(name)
    };
    let mut found = groups.iter().filter(|fields| has(fields, 2));
    let it = found.next().filter(|_| found.next().is_none())?;
    let alone = users.iter().filter(|fields| has(fields, 3)).count() == 1;
    let nobody_else = it.get(3).is_some_and(|all| all.is_empty() || all == name);
    let is_right = it.len() == 4 && it.first() == Some(name) && number(it, 2) == Some(group);
    (alone && nobody_else && is_right).then_some(group)
}

/// One of the fields as a number.
fn number(fields: &[&[u8]], place: usize) -> Option<u32> {
    std::str::from_utf8(fields.get(place)?).ok()?.parse().ok()
}

/// The lines of a list such as `/etc/passwd`, each cut at its colons.
fn fields(list: &[u8]) -> Vec<Vec<&[u8]>> {
    list.split(|byte| *byte == b'\n')
        .map(|line| line.split(|byte| *byte == b':').collect())
        .collect()
}

/// Reads an entry. All that is not known is refused, so that a mistake is seen and not passed over; the number is that of the line.
fn parse(bytes: &[u8], id: String) -> Result<Installed, usize> {
    let text = std::str::from_utf8(bytes).map_err(|_why| 1_usize)?;
    let mut lines = (1_usize..).zip(text.lines());
    if lines.next().is_none_or(|(_, first)| first != FIRST_LINE) {
        return Err(1);
    }
    let (mut name, mut path, mut reads, mut end) = (None, None, None, 2);
    let (mut media, mut arguments) = (Vec::new(), Vec::new());
    for (number, text) in lines {
        end = number.saturating_add(1);
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let (key, value) = text.split_once('=').ok_or(number)?;
        let is_new = match key {
            // Nothing in it may be unseen.
            "name" => {
                !value.is_empty() && !value.contains(is_unseen) && name.replace(value).is_none()
            }
            "program" => Path::new(value).is_absolute() && path.replace(value).is_none(),
            "argument" => {
                arguments.push(value);
                !value.is_empty() && arguments.len() <= MOST_ARGUMENTS
            }
            "reads" => matches!(value, "locked-in" | "openly") && reads.replace(value).is_none(),
            "type" => {
                media.push(value.to_owned());
                is_media(value)
            }
            _ => false,
        };
        if !is_new {
            return Err(number);
        }
    }
    let (Some(name), Some(path), Some(reads), false) = (name, path, reads, media.is_empty()) else {
        return Err(end);
    };
    let application =
        arguments.into_iter().fold(Application::new(name, path), Application::argument);
    Ok(Installed { id, application, media, reads_locked_in: reads == "locked-in" })
}

/// Letters, digits, dots, dashes and `_`, and no dot in front.
fn is_id(text: &str) -> bool {
    let is_sign = |byte: u8| byte.is_ascii_alphanumeric() || b".-_".contains(&byte);
    !text.starts_with('.') && !text.is_empty() && text.bytes().all(is_sign)
}

/// Whether this is written as a type is: `image/svg+xml`, and never `image/*`.
fn is_media(text: &str) -> bool {
    let is_sign =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b".+-_".contains(&byte);
    let is_part = |part: &str| !part.is_empty() && part.bytes().all(is_sign);
    text.split_once('/').is_some_and(|(kind, rest)| is_part(kind) && is_part(rest))
}

#[cfg(test)]
#[path = "installed/tests.rs"]
mod tests;
