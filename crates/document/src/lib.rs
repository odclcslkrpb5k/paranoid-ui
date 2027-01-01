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
use std::time::SystemTime;

use encoding::Encoded;
use place::Stamp;

pub use encoding::{Encoding, Unencodable};
pub use recovery::{
    Changes, Found, Kept, KeptText, Left, Recovery, RecoveryNews, WithChanges, recovery_folder,
};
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
    /// Of the file when that was seen, if any change since would show in it.
    stamp: Option<Stamp>,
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
        let known = Known { seen: Seen::Nothing, stamp: None, chosen: None, saved: None };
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
        let Read { text, stamp } = read(&self.path, self.most, encoding);
        let text = text?;
        *known = Known { seen: Seen::Is(text.version), stamp, chosen: encoding, saved: None };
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
    /// The text can be a `str` or a `String`, or anything else that writes itself with `{}`, such as an editor's `TextCopy`: it is written
    /// as it comes, and never put together. It has to write the same each time, as it is asked twice.
    ///
    /// # Errors
    /// Why it is not saved. The file is as it was, but for `SaveError::Damaged`.
    pub fn save(
        &self,
        text: &(impl fmt::Display + ?Sized),
        encoding: Encoding,
        over: Over,
    ) -> Result<Saved, SaveError> {
        // Read once more than it must be, so that a character that cannot be saved is found before anything is touched.
        let text = Encoded { text: &text, encoding };
        let length = text.length()?;
        let mut known = self.known();
        let saved = save::save(&self.path, text, length, over)?;
        *known = Known {
            seen: Seen::Is(saved.version),
            // Somebody may write in the same tick of the clock.
            stamp: None,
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
    /// For when a window gets the focus: a watch hears nothing of what another computer does. A file that the system says is the same is not read.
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
        if self.is_same(known) {
            return Look::Same;
        }
        known.stamp = None;
        let mut read = read(&self.path, self.most, None);
        let said = match &read.text {
            Ok(text) if text.is_guess => known.chosen.or(known.saved),
            // Only the user can know that it is one all the same.
            Err(ReadError::NotText) => known.chosen,
            Ok(_) | Err(_) => None,
        };
        if said.is_some() {
            // Not both at once, for they may be long.
            read.text = Err(ReadError::NotText);
            read = self::read(&self.path, self.most, said);
        }
        let Read { text: read, stamp } = read;
        let (now, news) = match read {
            Ok(text) => (Seen::Is(text.version), News::Changed(text)),
            Err(ReadError::Missing) => (Seen::Nothing, News::Gone),
            Err(why) => (Seen::Unreadable, News::Unreadable(why)),
        };
        if known.seen != now && is_doubtful(&news) {
            return Look::Doubtful;
        }
        known.stamp = stamp;
        if known.seen == now {
            return Look::Same;
        }
        known.seen = now;
        Look::News(news)
    }

    /// Whether the file is what it was, without holding what is in it. Then it notes the stamp, to know that by it the next time.
    fn is_same(&self, known: &mut Known) -> bool {
        let began = SystemTime::now();
        let Ok(state) = self.path.metadata() else { return false };
        let stamp = Stamp::of(&state);
        if known.stamp == Some(stamp) {
            return true;
        }
        let Seen::Is(version) = known.seen else { return false };
        // What is longer or shorter is another text.
        if !state.is_file() || state.len() != version.length {
            return false;
        }
        let there = place::open(&self.path).and_then(|file| {
            let there = FileVersion::read(&file, version.length.saturating_add(1))?;
            Ok((there, Stamp::of(&file.metadata()?)))
        });
        // Not if somebody wrote to it meanwhile.
        if !there.is_ok_and(|there| there == (version, stamp)) {
            return false;
        }
        known.stamp = Some(stamp).filter(|stamp| stamp.is_sure(version.length, began));
        true
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What came of reading a file, and its stamp, if that is of use.
#[derive(Debug)]
struct Read {
    text: Result<FileText, ReadError>,
    stamp: Option<Stamp>,
}

fn read(path: &Path, most: usize, encoding: Option<Encoding>) -> Read {
    let (bytes, stamp) = match bytes(path, most) {
        Ok(read) => read,
        Err(why) => return Read { text: Err(why), stamp: None },
    };
    let version = FileVersion::of(&bytes);
    let text = encoding::decode(bytes, encoding)
        .map(|(text, encoding, is_guess)| FileText { text, encoding, is_guess, version })
        .ok_or(ReadError::NotText);
    Read { text, stamp }
}

/// What is in a file, of one moment if whoever writes to it lets it be.
fn bytes(path: &Path, most: usize) -> Result<(Vec<u8>, Option<Stamp>), ReadError> {
    let mut all = Vec::new();
    let limit = u64::try_from(most).unwrap_or(u64::MAX);
    for _ in 0..TRIES {
        let began = SystemTime::now();
        let file = place::open(path)?;
        let before = file.metadata()?;
        if !before.is_file() {
            return Err(ReadError::NotAFile);
        }
        if before.len() > limit {
            return Err(ReadError::TooLong { most });
        }
        all.clear();
        // At once and no more than that: a vector that grows takes twice as much for a while.
        let room = usize::try_from(before.len()).unwrap_or(most).saturating_add(1);
        all.try_reserve_exact(room).map_err(io::Error::from)?;
        // One more than allowed, to know of it. A file of the system's may be longer than it says.
        (&file).take(limit.saturating_add(1)).read_to_end(&mut all)?;
        if all.len() > most {
            return Err(ReadError::TooLong { most });
        }
        if place::is_same(&before, &file.metadata()?) {
            let stamp = Stamp::of(&before);
            let length = u64::try_from(all.len()).unwrap_or(u64::MAX);
            let is_sure = stamp.is_sure(length, began);
            return Ok((all, is_sure.then_some(stamp)));
        }
    }
    Ok((all, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What comes of something that has to be over within a tick: a busy machine may stop in the middle of it, and then it is done once more.
    fn at_once<T>(mut act: impl FnMut() -> T) -> T {
        for _ in 0..100 {
            let began = std::time::Instant::now();
            let done = act();
            if began.elapsed().saturating_mul(2) < place::TICK {
                return done;
            }
        }
        panic!("the machine is too slow for this");
    }

    #[test]
    fn a_file_that_the_system_says_is_the_same_is_not_read() {
        let path = std::env::temp_dir().join(format!("paranoid-look-{}", std::process::id()));
        let document = at_once(|| {
            std::fs::write(&path, "one").unwrap();
            Document::open(&path, 100).unwrap().0
        });
        assert!(document.known().stamp.is_none(), "it was written just now");
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(document.look().is_none());
        let stamp = document.known().stamp;
        assert_eq!(stamp, Some(Stamp::of(&path.metadata().unwrap())));
        // It would see that there is something else, if it read it.
        document.known().seen = Seen::Is(FileVersion::of(b"two"));
        assert!(document.look().is_none());
        // Once more in its place, and as long: then it is read.
        let news = at_once(|| {
            std::fs::write(&path, "two").unwrap();
            document.look()
        });
        assert!(news.is_none());
        assert!(document.known().stamp.is_none());
        std::fs::write(&path, "six").unwrap();
        assert!(matches!(document.look(), Some(News::Changed(text)) if text.text == "six"));
        std::fs::remove_file(&path).unwrap();
    }
}
