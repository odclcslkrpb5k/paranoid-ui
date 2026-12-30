//! Text files as documents, for programs that edit them: reading in several encodings, saving in one
//! step, noticing what others write, and a recovery file for accidents. It knows nothing of windows.
//!
//! Everything here may wait for a disk or a network, so call it on a thread, but for `Recovery`'s
//! `changed`, `keep` and `clear`.

mod encoding;
mod place;
mod recovery;
mod save;
mod version;
mod watch;

use std::fmt;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};

pub use encoding::{Encoding, Unencodable};
pub use recovery::{Found, Kept, Left, Recovery, RecoveryNews, recovery_folder};
pub use save::{InPlace, Over, SaveError, Saved};
pub use version::FileVersion;
pub use watch::{News, Watch};

/// How often a file is read again because somebody wrote to it meanwhile.
const TRIES: usize = 3;

/// A text as it was in its file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileText {
    /// Line ends are as they are in the file.
    pub text: String,
    /// Save with the same, and what was not edited stays the same to the byte.
    pub encoding: Encoding,
    /// The file does not say its encoding, and it is not UTF-8. Tell the user, who may know better.
    pub is_guess: bool,
    /// What a save of this text replaces.
    pub version: FileVersion,
}

/// Why there is no text.
#[derive(Debug)]
pub enum ReadError {
    /// There is no such file.
    Missing,
    /// A folder, a pipe, a device.
    NotAFile,
    /// Longer than the most that was allowed, in bytes.
    TooLong {
        most: usize,
    },
    /// Not a text, or not in the encoding that was asked for.
    NotText,
    Io(io::Error),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("the file does not exist"),
            Self::NotAFile => f.write_str("it is not a regular file"),
            Self::TooLong { most } => write!(f, "the file has more than {most} bytes"),
            Self::NotText => f.write_str("the file is not a text"),
            Self::Io(why) => why.fmt(f),
        }
    }
}

impl std::error::Error for ReadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(why) => Some(why),
            Self::Missing | Self::NotAFile | Self::TooLong { .. } | Self::NotText => None,
        }
    }
}

impl From<io::Error> for ReadError {
    fn from(why: io::Error) -> Self {
        if why.kind() == io::ErrorKind::NotFound { Self::Missing } else { Self::Io(why) }
    }
}

/// What this program last knew to be in the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Nothing,
    Unreadable,
    Is(FileVersion),
}

/// What came of a look at a file.
#[derive(Debug)]
enum Look {
    Same,
    News(News),
    Doubtful,
    /// This program is just reading or writing it.
    Busy,
}

/// What this program knows of a file.
#[derive(Clone, Copy, Debug)]
struct Known {
    seen: Seen,
    /// The encoding that the user chose, and the one of the last save.
    chosen: Option<Encoding>,
    saved: Option<Encoding>,
}

/// The file of a document. Its clones are the same one.
#[derive(Clone, Debug)]
pub struct Document {
    path: Arc<Path>,
    most: usize,
    /// Held while the file is read or written, so that a watch sees a save of ours as a whole.
    known: Arc<Mutex<Known>>,
}

impl Document {
    /// A document whose file is not read, because there is none yet or it is to be replaced. The file
    /// may have at most `most` bytes when it is read later.
    #[must_use]
    pub fn at(path: impl Into<PathBuf>, most: usize) -> Self {
        let path = path.into().into();
        let known = Known { seen: Seen::Nothing, chosen: None, saved: None };
        Self { path, most, known: Arc::new(Mutex::new(known)) }
    }

    /// Reads a file of at most `most` bytes.
    ///
    /// # Errors
    /// Why there is no text.
    pub fn open(path: impl Into<PathBuf>, most: usize) -> Result<(Self, FileText), ReadError> {
        let document = Self::at(path, most);
        let text = document.read(None)?;
        Ok((document, text))
    }

    /// Reads the file again, in the encoding that the user says it has, or in the one it seems to have.
    ///
    /// # Errors
    /// Why there is no text.
    pub fn read(&self, encoding: Option<Encoding>) -> Result<FileText, ReadError> {
        let mut known = self.known();
        let text = read(&self.path, self.most, encoding)?;
        *known = Known { seen: Seen::Is(text.version), chosen: encoding, saved: None };
        Ok(text)
    }

    /// Where the file is, as it was given.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Writes the text, if the file is still what `over` says. It is then all there or not at all, even if
    /// the machine stops, but for the cases that `InPlace` names.
    ///
    /// # Errors
    /// Why it is not saved. The file is as it was, but for `SaveError::Damaged`.
    pub fn save(&self, text: &str, encoding: Encoding, over: Over) -> Result<Saved, SaveError> {
        let bytes = encoding.encode(text)?;
        let mut known = self.known();
        let saved = save::save(&self.path, &bytes, over)?;
        *known = Known {
            seen: Seen::Is(saved.version),
            chosen: known.chosen.filter(|chosen| *chosen == encoding),
            saved: Some(encoding),
        };
        Ok(saved)
    }

    /// Whether a save would have to write into the file itself, and why: then the file may be half of each text if the machine stops at that
    /// moment. Wait for a recovery copy first: `Recovery::keep_now`. It tries that out without touching the file.
    ///
    /// # Errors
    /// When the file or its folder cannot be looked at. That there is no file is no error.
    pub fn in_place(&self) -> io::Result<Option<InPlace>> {
        save::in_place(&self.path)
    }

    /// Whether another program has changed the file since this one read or wrote it, or was last told.
    /// For when a window gets the focus: a watch hears nothing of what another computer does.
    ///
    /// A text that does not say its encoding is read in the one that the user chose, or that it was saved in.
    #[must_use]
    pub fn look(&self) -> Option<News> {
        match self.look_with(&mut self.known(), |_| false) {
            Look::News(news) => Some(news),
            Look::Same | Look::Doubtful | Look::Busy => None,
        }
    }

    /// The same, but news that is doubtful is not taken for known: it is to be looked at again. It does not wait for a save of this program's.
    fn look_unless(&self, is_doubtful: impl Fn(&News) -> bool) -> Look {
        match self.known.try_lock() {
            Ok(mut known) => self.look_with(&mut known, is_doubtful),
            Err(TryLockError::Poisoned(known)) => {
                self.look_with(&mut known.into_inner(), is_doubtful)
            }
            Err(TryLockError::WouldBlock) => Look::Busy,
        }
    }

    fn look_with(&self, known: &mut Known, is_doubtful: impl Fn(&News) -> bool) -> Look {
        let read = read(&self.path, self.most, None);
        let said = match &read {
            Ok(text) if text.is_guess => known.chosen.or(known.saved),
            // Only the user can know that it is one all the same.
            Err(ReadError::NotText) => known.chosen,
            Ok(_) | Err(_) => None,
        };
        let read = if said.is_some() { self::read(&self.path, self.most, said) } else { read };
        let (now, news) = match read {
            Ok(text) => (Seen::Is(text.version), News::Changed(text)),
            Err(ReadError::Missing) => (Seen::Nothing, News::Gone),
            Err(why) => (Seen::Unreadable, News::Unreadable(why)),
        };
        if known.seen == now {
            return Look::Same;
        }
        if is_doubtful(&news) {
            return Look::Doubtful;
        }
        known.seen = now;
        Look::News(news)
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn read(path: &Path, most: usize, encoding: Option<Encoding>) -> Result<FileText, ReadError> {
    let bytes = bytes(path, most)?;
    let version = FileVersion::of(&bytes);
    let (text, encoding, is_guess) = encoding::decode(bytes, encoding).ok_or(ReadError::NotText)?;
    Ok(FileText { text, encoding, is_guess, version })
}

/// What is in a file, of one moment if whoever writes to it lets it be.
fn bytes(path: &Path, most: usize) -> Result<Vec<u8>, ReadError> {
    let mut all = Vec::new();
    for _ in 0..TRIES {
        let file = place::open(path)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Err(ReadError::NotAFile);
        }
        // One more than allowed, to know of it. A file of the system's may be longer than it says.
        let limit = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
        all.clear();
        (&file).take(limit).read_to_end(&mut all)?;
        if all.len() > most {
            return Err(ReadError::TooLong { most });
        }
        if place::is_same(&before, &file.metadata()?) {
            break;
        }
    }
    Ok(all)
}
