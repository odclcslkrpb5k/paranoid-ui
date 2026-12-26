//! What the user has besides folders: places to go to, files used lately, and where the dialog was the
//! last time. Bookmarks, recent files and the standard folders are those of the desktop, in the files that
//! GTK's own dialog reads and writes. All of this is done on threads.

use std::ffi::OsString;
use std::io::{Error, ErrorKind, Write as _};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use paranoid_dbus::Address;
use paranoid_xml::{Kind, Options, Reader};

use super::{ROOT, text_of};
use crate::store;

/// Bounds on what is read. Thousands of recent files take some 2 MB.
const MAX_BOOKMARKS: u64 = 1 << 20;
const MAX_RECENT: u64 = 8 << 20;
const MAX_TYPES: u64 = 8 << 20;
const MAX_SMALL: u64 = 1 << 16;

/// The most recent files shown. Older ones are looked for in their folders.
const SHOWN: usize = 100;

/// Dates asked of one `date`: what it is told and what it says then both fit in a pipe, so neither side
/// waits for the other.
const DATES: usize = 2000;

/// The standard folders, in the order they are shown.
const STANDARD: [&str; 6] = ["DESKTOP", "DOCUMENTS", "DOWNLOAD", "MUSIC", "PICTURES", "VIDEOS"];

/// An empty list of recent files.
const NO_RECENT: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<xbel version="1.0"
      xmlns:bookmark="http://www.freedesktop.org/standards/desktop-bookmarks"
      xmlns:mime="http://www.freedesktop.org/standards/shared-mime-info"
>
</xbel>"#;

/// Somewhere to go with one click.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Recent,
    Folder {
        label: String,
        path: PathBuf,
        is_bookmark: bool,
    },
    /// A disk that is not mounted.
    Drive {
        label: String,
        volume: String,
    },
}

/// What files are sorted by.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum By {
    #[default]
    Name,
    Changed,
    Size,
}

impl By {
    pub(super) const ALL: [Self; 3] = [Self::Name, Self::Changed, Self::Size];

    /// What a click on the button makes of it: the next, and after the last the first.
    pub(super) const fn next(self) -> Self {
        match self {
            Self::Name => Self::Changed,
            Self::Changed => Self::Size,
            Self::Size => Self::Name,
        }
    }

    const fn word(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Changed => "changed",
        }
    }
}

/// How this program's dialog was left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Habit {
    pub(super) folder: Option<PathBuf>,
    pub(super) by: By,
}

/// Where the files are that all this is kept in.
#[derive(Clone, Debug, Default)]
pub(super) struct Records {
    pub(super) home: Option<PathBuf>,
    pub(super) config: Option<PathBuf>,
    pub(super) data: Option<PathBuf>,
    pub(super) state: Option<PathBuf>,
    /// Where the kinds of files are described.
    pub(super) shared: Vec<PathBuf>,
    /// What is mounted, as the kernel tells it.
    pub(super) mounts: PathBuf,
    /// Where the desktop's services are. A test has its own, or none.
    pub(super) bus: Option<Address>,
    pub(super) program: String,
}

impl Records {
    pub(super) fn of_user() -> Self {
        let get = |name| {
            let value = std::env::var_os(name).map(PathBuf::from);
            value.filter(|path| path.is_absolute())
        };
        let home = get("HOME");
        let or = |name, usual: &str| get(name).or_else(|| Some(home.as_ref()?.join(usual)));
        let shared = std::env::var_os("XDG_DATA_DIRS").filter(|dirs| !dirs.is_empty());
        let shared = shared.unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
        let program = std::env::current_exe().ok();
        let program = program.as_ref().and_then(|path| path.file_name());
        Self {
            config: or("XDG_CONFIG_HOME", ".config"),
            data: or("XDG_DATA_HOME", ".local/share"),
            state: or("XDG_STATE_HOME", ".local/state"),
            shared: std::env::split_paths(&shared).collect(),
            mounts: PathBuf::from("/proc/self/mountinfo"),
            bus: Address::session(),
            program: program.map(text_of).unwrap_or_default(),
            home,
        }
    }

    /// Everything to go to: files used lately, home and the folders in it, the disks, and the bookmarks,
    /// each once. None of them is looked at: one on a network could take minutes.
    pub(super) fn places(&self, with_recent: bool) -> Vec<Place> {
        let mut places = Vec::new();
        if with_recent {
            places.push(Place::Recent);
        }
        let folder = |label: &str, path: PathBuf, is_bookmark| {
            let label = if label.is_empty() {
                text_of(path.file_name().unwrap_or(path.as_os_str()))
            } else {
                text_of(label.as_ref())
            };
            Place::Folder { label, path, is_bookmark }
        };
        places.extend(self.home.clone().map(|home| folder("Home", home, false)));
        places.extend(self.standard().into_iter().map(|path| folder("", path, false)));
        places.push(folder(ROOT, PathBuf::from("/"), false));
        let mounts = store::read(&self.mounts, MAX_BOOKMARKS).unwrap_or_default();
        places.extend(disks(&mounts).into_iter().map(|path| folder("", path, false)));
        let bookmarks = self.bookmarks().and_then(|file| store::read(&file, MAX_BOOKMARKS).ok());
        let bookmarks = bookmarks.unwrap_or_default();
        // Many desktops write the standard folders there too.
        for line in bookmarks.lines() {
            let (uri, label) = line.split_once(' ').unwrap_or((line, ""));
            let Some(path) = path_of(uri) else {
                continue;
            };
            let is_it =
                |place: &Place| matches!(place, Place::Folder { path: old, .. } if *old == path);
            if !places.iter().any(is_it) {
                places.push(folder(label.trim(), path, true));
            }
        }
        places
    }

    /// Desktop, Documents and so on, whatever they are called here.
    fn standard(&self) -> Vec<PathBuf> {
        let (Some(home), Some(config)) = (&self.home, &self.config) else {
            return Vec::new();
        };
        let text = store::read(&config.join("user-dirs.dirs"), MAX_SMALL).unwrap_or_default();
        let find = |name: &str| {
            let value = text.lines().find_map(|line| {
                line.trim().strip_prefix("XDG_")?.strip_prefix(name)?.strip_prefix("_DIR=")
            });
            let value = value?.strip_prefix('"')?.strip_suffix('"')?;
            let path = match value.strip_prefix("$HOME") {
                Some(rest) => home.join(rest.trim_start_matches('/')),
                None => PathBuf::from(value),
            };
            // One that the user does not want is said to be home itself.
            (path.is_absolute() && path != *home).then_some(path)
        };
        STANDARD.iter().filter_map(|name| find(name)).collect()
    }

    /// GTK 4 uses this one too.
    fn bookmarks(&self) -> Option<PathBuf> {
        Some(self.config.as_ref()?.join("gtk-3.0/bookmarks"))
    }

    /// Adds a bookmark, or takes it away. All other lines stay as they are.
    pub(super) fn bookmark(&self, folder: &Path, add: bool) -> std::io::Result<()> {
        let file = self.bookmarks().ok_or(ErrorKind::NotFound)?;
        let text = existing(store::read(&file, MAX_BOOKMARKS))?.unwrap_or_default();
        let is_other = |line: &&str| {
            let uri = line.split_once(' ').map_or(*line, |(uri, _)| uri);
            path_of(uri).is_none_or(|path| path != folder)
        };
        let mut new: String = text.lines().filter(is_other).flat_map(|line| [line, "\n"]).collect();
        if add {
            new.extend([uri_of(folder), String::from("\n")]);
        }
        store::replace(&file, &new)
    }

    fn recent(&self) -> Option<PathBuf> {
        Some(self.data.as_ref()?.join("recently-used.xbel"))
    }

    /// The files used lately, the last first. Whether they are still there is not looked at.
    pub(super) fn recent_files(&self) -> Vec<PathBuf> {
        let text = self.recent().and_then(|file| store::read(&file, MAX_RECENT).ok());
        let mut used = entries(&text.unwrap_or_default()).0;
        used.retain(|entry| !entry.is_private);
        // Of two at the same second the one further down came later.
        used.reverse();
        used.sort_by(|a, b| b.modified.cmp(&a.modified));
        used.into_iter().filter_map(|entry| path_of(&entry.uri)).take(SHOWN).collect()
    }

    /// Whether the user wants files to be remembered, as GTK's settings have it.
    fn wants_recent(&self) -> bool {
        let file = self.config.as_ref().map(|config| config.join("gtk-3.0/settings.ini"));
        let text = file.and_then(|file| store::read(&file, MAX_SMALL).ok()).unwrap_or_default();
        !text.lines().filter_map(|line| line.split_once('=')).any(|(name, value)| {
            let value = value.trim();
            name.trim() == "gtk-recent-files-enabled" && (value == "0" || value == "false")
        })
    }

    /// Puts files in the list of those used lately, for all programs.
    pub(super) fn use_files(&self, files: &[PathBuf]) -> std::io::Result<()> {
        if files.is_empty() || !self.wants_recent() {
            return Ok(());
        }
        let file = self.recent().ok_or(ErrorKind::NotFound)?;
        let mut text = existing(store::read(&file, MAX_RECENT))?;
        if text.as_ref().is_some_and(|text| text.trim().is_empty()) {
            text = None;
        }
        let mut text = text.unwrap_or_else(|| NO_RECENT.to_owned());
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        let now = i64::try_from(now).unwrap_or(i64::MAX);
        let now = dates(&[now], true).pop().filter(|now| !now.is_empty());
        let now = now.ok_or(ErrorKind::NotFound)?;
        let types = self.types();
        for path in files.iter().take(SHOWN) {
            let kind = kind_of(path, &types);
            text = with_file(&text, path, (&self.program, kind, &now))
                .ok_or_else(|| Error::from(ErrorKind::InvalidData))?;
        }
        store::replace(&file, &text)
    }

    /// The endings of file names, and what kind of file they mean (shared-mime-info).
    fn types(&self) -> String {
        let read = |folder: &PathBuf| store::read(&folder.join("mime/globs2"), MAX_TYPES).ok();
        self.data.iter().chain(&self.shared).filter_map(read).collect()
    }

    fn habits(&self) -> Option<PathBuf> {
        // A file name of one part, whatever the program is called.
        let program = self.program.replace('/', "_");
        Some(self.state.as_ref()?.join(format!("paranoid-ui/files-{program}")))
    }

    pub(super) fn habit(&self) -> Habit {
        let text = self.habits().and_then(|file| store::read(&file, MAX_SMALL).ok());
        let mut habit = Habit::default();
        for (name, value) in
            text.iter().flat_map(|text| text.lines()).filter_map(|line| line.split_once('='))
        {
            match name {
                "folder" => habit.folder = path_of(value),
                "sort" => {
                    habit.by =
                        By::ALL.into_iter().find(|by| by.word() == value).unwrap_or_default();
                }
                _ => {}
            }
        }
        habit
    }

    pub(super) fn keep_habit(&self, habit: &Habit) -> std::io::Result<()> {
        let file = self.habits().ok_or(ErrorKind::NotFound)?;
        let mut text = format!("sort={}\n", habit.by.word());
        if let Some(folder) = &habit.folder {
            text.extend(["folder=", &uri_of(folder), "\n"]);
        }
        store::replace(&file, &text)
    }
}

/// `None` for a file that is not there. One that cannot be read must not be replaced.
fn existing(read: std::io::Result<String>) -> std::io::Result<Option<String>> {
    match read {
        Ok(text) => Ok(Some(text)),
        Err(why) if why.kind() == ErrorKind::NotFound => Ok(None),
        Err(why) => Err(why),
    }
}

/// The address of a file, written just as `GLib` does: programs compare them as text.
pub(super) fn uri_of(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"!$&'()*+,-./:=@_~".contains(&byte) {
            uri.push(char::from(byte));
        } else {
            uri.extend([format!("%{byte:02X}")]);
        }
    }
    uri
}

/// The path of a file on this computer.
pub(super) fn path_of(uri: &str) -> Option<PathBuf> {
    let rest = uri.trim().strip_prefix("file://")?;
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let path = unescaped(path, b'%', 16, 2)?;
    path.is_absolute().then_some(path)
}

/// A path in which `sign` and some digits after it stand for a byte.
fn unescaped(text: &str, sign: u8, base: u32, digits: usize) -> Option<PathBuf> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut from = text.bytes();
    while let Some(byte) = from.next() {
        bytes.push(if byte == sign {
            let code = (0..digits).try_fold(0_u32, |code, _| {
                let digit = char::from(from.next()?).to_digit(base)?;
                Some(code.saturating_mul(base).saturating_add(digit))
            });
            // No file name has a zero in it.
            u8::try_from(code?).ok().filter(|&code| code != 0)?
        } else {
            byte
        });
    }
    Some(PathBuf::from(OsString::from_vec(bytes)))
}

/// The folders where disks, sticks and cards are, out of `/proc/self/mountinfo`.
fn disks(mounts: &str) -> Vec<PathBuf> {
    let mut disks = Vec::new();
    // The kernel writes a blank and the like as three octal digits.
    let paths = mounts.lines().filter_map(|line| unescaped(line.split(' ').nth(4)?, b'\\', 8, 3));
    for path in paths {
        let is_disk = path == Path::new("/mnt")
            || ["/media/", "/run/media/", "/mnt/"].iter().any(|parent| path.starts_with(parent));
        if is_disk && !disks.contains(&path) {
            disks.push(path);
        }
    }
    disks
}

/// One file in the list of those used lately.
#[derive(Debug, Default)]
struct Used {
    uri: String,
    /// The time as text, whose order is that of time.
    modified: String,
    is_private: bool,
    /// Where its start tag begins and ends, and what that has beside the times.
    tag: (usize, usize),
}

/// The files in the list, and where its last tag begins if all of it could be read.
fn entries(text: &str) -> (Vec<Used>, Option<usize>) {
    let mut reader = Reader::new(text, Options::default());
    let (mut all, mut end): (Vec<Used>, _) = (Vec::new(), 0);
    let mut is_open = false;
    loop {
        let event = match reader.next_event() {
            Ok(Some(event)) => event,
            Ok(None) => return (all, Some(end)),
            Err(_) => return (all, None),
        };
        if is_open && let Some(last) = all.last_mut() {
            last.tag.1 = event.at;
        }
        is_open = false;
        match event.kind {
            Kind::Start(start) if start.name().local == "bookmark" => {
                let get = |name| start.attribute(None, name).unwrap_or_default().to_owned();
                let (uri, modified) = (get("href"), get("modified"));
                all.push(Used { uri, modified, is_private: false, tag: (event.at, event.at) });
                is_open = true;
            }
            Kind::Start(start) if start.name().local == "private" => {
                if let Some(last) = all.last_mut() {
                    last.is_private = true;
                }
            }
            Kind::End(_) => end = event.at,
            Kind::Start(_)
            | Kind::Text(_)
            | Kind::Comment(_)
            | Kind::Instruction { .. }
            | Kind::Doctype(_) => {}
        }
    }
}

fn escaped(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

/// The list with one file more, or with a new time if it is there already. Everything else stays as it
/// is, to the byte. `None` for a list that cannot be read to its end.
fn with_file(text: &str, path: &Path, (program, kind, now): (&str, &str, &str)) -> Option<String> {
    let (all, end) = entries(text);
    // An empty list may have no last tag of its own.
    let end = end.filter(|&end| text.get(end..).is_some_and(|rest| rest.starts_with("</")))?;
    let uri = uri_of(path);
    let known = all.iter().find(|used| used.uri == uri);
    if let Some(Used { tag: (from, to), .. }) = known {
        let mut tag = text.get(*from..*to)?.to_owned();
        for name in ["modified", "visited"] {
            let start = tag.find(&format!(" {name}=\""));
            let value = start?.checked_add(name.len())?.checked_add(3)?;
            let length = tag.get(value..)?.find('"')?;
            tag.replace_range(value..value.checked_add(length)?, now);
        }
        return Some([text.get(..*from)?, &tag, text.get(*to..)?].concat());
    }
    let (uri, program) = (escaped(&uri), escaped(program));
    let entry = format!(
        r#"  <bookmark href="{uri}" added="{now}" modified="{now}" visited="{now}">
    <info>
      <metadata owner="http://freedesktop.org">
        <mime:mime-type type="{kind}"/>
        <bookmark:applications>
          <bookmark:application name="{program}" exec="&apos;{program} %u&apos;" modified="{now}" count="1"/>
        </bookmark:applications>
      </metadata>
    </info>
  </bookmark>
"#
    );
    Some([text.get(..end)?, &entry, text.get(end..)?].concat())
}

/// What kind of file a name means: the heaviest rule for its ending counts, and of those the longest.
fn kind_of<'a>(path: &Path, types: &'a str) -> &'a str {
    let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
    let rules = types.lines().filter_map(|line| {
        let mut fields = line.split(':');
        let (weight, kind, rule) =
            (fields.next()?.parse::<u32>().ok()?, fields.next()?, fields.next()?);
        let end = rule.strip_prefix('*')?;
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "/-+._".contains(c);
        (name.ends_with(end) && kind.chars().all(is_plain)).then_some((weight, end.len(), kind))
    });
    rules
        .max_by_key(|&(weight, length, _)| (weight, length))
        .map_or("application/octet-stream", |(.., kind)| kind)
}

/// Times as text: as the clock here shows them, or as computers write them. `date` knows the time zone
/// and its history. Where it does not answer, the text is empty.
pub(super) fn dates(times: &[i64], for_computers: bool) -> Vec<String> {
    let format = if for_computers { "+%Y-%m-%dT%H:%M:%SZ" } else { "+%Y-%m-%d %H:%M" };
    let mut dates = Vec::with_capacity(times.len());
    for times in times.chunks(DATES) {
        let said = ask_date(times, for_computers, format).unwrap_or_default();
        let lines: Vec<String> = said.lines().map(str::to_owned).collect();
        // With a line missing, nobody knows which is whose.
        let is_whole = lines.len() == times.len();
        dates.extend(if is_whole { lines } else { vec![String::new(); times.len()] });
    }
    dates
}

fn ask_date(times: &[i64], is_utc: bool, format: &str) -> std::io::Result<String> {
    let mut date = Command::new("date")
        .args(is_utc.then_some("-u"))
        .args(["-f", "-", format])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let asked: String = times
        .iter()
        .flat_map(|time| [String::from("@"), time.to_string(), String::from("\n")])
        .collect();
    let told = date.stdin.take().map_or(Ok(()), |mut input| input.write_all(asked.as_bytes()));
    let output = date.wait_with_output()?;
    told?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests;
