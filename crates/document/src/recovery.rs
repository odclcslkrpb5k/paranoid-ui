//! A copy of what is not saved yet, for when the program or the machine stops. It is for this user's eyes
//! only, and gone once the text is saved or given up.
//!
//! Each document has two files, or three: `N.lock`, which the program holds locked for as long as it runs, and
//! `N.text`. The system gives up the lock of a program that stops, however it stops. So a text whose lock
//! is free was left behind. A copy is written as `N.new` first. That name is the lock's too, so one that was
//! cut short does not stay. Of a long text only the changes since are written after that, into `N.changes`.

mod changes;
mod disk;
mod file;

use std::any::Any;
use std::collections::BTreeSet;
use std::fmt::{self, Display};
use std::fs::{DirBuilder, File};
use std::io::{self, ErrorKind};
use std::ops::Range;
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime};

use rustix::fs::{AtFlags, FlockOperation, Mode, OFlags};
use rustix::io::Errno;

use self::disk::{Copy, Disk};
use crate::place;
use crate::{Encoding, FileVersion};

/// The most documents with a recovery file at once.
const SLOTS: u32 = 10_000;
/// How long after the last change a copy is made, and at most after the first: what may be lost.
const PACE: Pace = Pace {
    quiet: Duration::from_secs(2),
    most: Duration::from_secs(10),
    again: Duration::from_secs(5),
    small: 1 << 20,
};
/// The longest between two tries.
const AGAIN_MOST: Duration = Duration::from_secs(60);

/// What to put in the place of which bytes of a text, in its order, and none over another.
pub type Changes = Vec<(Range<usize>, String)>;

/// A text that a recovery can keep: anything that writes itself with `{}`, such as a `String`, or an editor's `TextCopy`. Of `WithChanges` it writes only what has
/// changed, if that is less.
pub trait KeptText: Any + Send {
    fn text(&self) -> &dyn Display;

    /// What to do to an earlier one to have this. `None` if that is not known, or no less than all of it.
    fn changes_since(&self, before: &dyn KeptText) -> Option<Changes>;
}

impl<T: Display + Send + 'static> KeptText for T {
    fn text(&self) -> &dyn Display {
        self
    }

    fn changes_since(&self, _before: &dyn KeptText) -> Option<Changes> {
        None
    }
}

/// A text of which changes can be kept. For an editor's: `WithChanges { text: copy, since: TextCopy::changes_since }`.
#[derive(Clone, Copy)]
pub struct WithChanges<T> {
    /// It is kept as long as it is the last on the disk, so it should be one that costs little to have, as a `TextCopy` is.
    pub text: T,
    /// What to do to the second one, which is earlier, to have the first. Bytes are counted as the text writes them, so with both bytes of a line end that has two.
    pub since: fn(&T, &T) -> Option<Changes>,
}

/// Without the text, which has no place in a log.
impl<T> fmt::Debug for WithChanges<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("WithChanges").finish_non_exhaustive()
    }
}

impl<T: Display + Send + 'static> KeptText for WithChanges<T> {
    fn text(&self) -> &dyn Display {
        &self.text
    }

    fn changes_since(&self, before: &dyn KeptText) -> Option<Changes> {
        let before: &dyn Any = before;
        (self.since)(&self.text, &before.downcast_ref::<Self>()?.text)
    }
}

/// What is kept of a document but its text.
#[derive(Clone, PartialEq, Eq)]
struct About {
    path: Option<PathBuf>,
    encoding: Encoding,
    over: Option<FileVersion>,
}

/// What is kept of a document. The text is a `String` when it comes back, and may be another `KeptText` before.
#[derive(Clone, PartialEq, Eq)]
pub struct Kept<T = String> {
    /// Its file, if it has one.
    pub path: Option<PathBuf>,
    pub encoding: Encoding,
    /// The version that the text was made from. If the file has another now, somebody changed it since.
    pub over: Option<FileVersion>,
    pub text: T,
}

impl<T: KeptText> Kept<T> {
    fn copy(self) -> Copy {
        let Self { path, encoding, over, text } = self;
        Copy { about: About { path, encoding, over }, text: Box::new(text) }
    }
}

/// Without the text, which has no place in a log.
impl<T> fmt::Debug for Kept<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Kept")
            .field("path", &self.path)
            .field("encoding", &self.encoding)
            .field("over", &self.over)
            .finish_non_exhaustive()
    }
}

/// What a recovery tells its program.
#[derive(Debug)]
pub enum RecoveryNews {
    /// It is time for a copy: call `keep` with the text as it is now.
    Wanted,
    /// The copy that `keep` gave this number is on the disk, and nothing else is needed to have that text again.
    Written(u64),
    /// The last copy could not be written, as the disk is full, say. The one before it is still there. It is told once: that copy, or a newer one, is
    /// tried again by itself, until `Written` says that all is well, or it is cleared.
    Failed(io::Error),
}

/// `$XDG_STATE_HOME/PROGRAM/recovery`, or `~/.local/state/PROGRAM/recovery`. `None` without a home.
#[must_use]
pub fn recovery_folder(program: &str) -> Option<PathBuf> {
    let folder = |name| std::env::var_os(name).map(PathBuf::from).filter(|path| path.is_absolute());
    let state = folder("XDG_STATE_HOME").or_else(|| Some(folder("HOME")?.join(".local/state")))?;
    Some(state.join(program).join("recovery"))
}

/// When a copy is wanted.
#[derive(Clone, Copy, Debug)]
struct Pace {
    quiet: Duration,
    most: Duration,
    /// How long after a copy could not be written it is tried again, the first time.
    again: Duration,
    /// A text of fewer bytes is always written as a whole: that is as quick, and any editor can open it.
    small: u64,
}

/// A place in the folder for one document, which is ours for as long as this lives.
#[derive(Debug)]
struct Slot {
    folder: OwnedFd,
    number: u32,
    _lock: File,
}

impl Slot {
    fn lock_name(number: u32) -> String {
        format!("{number}.lock")
    }

    fn text_name(&self) -> String {
        format!("{}.text", self.number)
    }

    fn new_name(&self) -> String {
        format!("{}.new", self.number)
    }

    fn changes_name(&self) -> String {
        format!("{}.changes", self.number)
    }

    /// Takes a place, unless another program has it.
    fn take(folder: &OwnedFd, number: u32) -> io::Result<Option<Self>> {
        let flags = OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let name = Self::lock_name(number);
        let lock = match rustix::fs::openat(folder, name, flags, Mode::from_raw_mode(0o600)) {
            Ok(lock) => File::from(lock),
            // Another user's, such as root's after `sudo`, or no file at all: that place is taken, and the others are not.
            Err(Errno::ACCESS | Errno::PERM | Errno::LOOP | Errno::ISDIR | Errno::NXIO) => {
                return Ok(None);
            }
            Err(why) => return Err(why.into()),
        };
        match rustix::fs::flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => {}
            Err(Errno::WOULDBLOCK) => return Ok(None),
            Err(why) => return Err(why.into()),
        }
        // Whoever had it may have removed it since it was opened, and then it keeps nobody out.
        if lock.metadata()?.nlink() == 0 {
            return Ok(None);
        }
        let slot = Self { folder: folder.try_clone()?, number, _lock: lock };
        slot.remove_name(&slot.new_name())?;
        Ok(Some(slot))
    }

    fn has_text(&self) -> bool {
        place::state(&self.folder, self.text_name().as_ref()).is_some()
    }

    fn free(folder: &OwnedFd) -> io::Result<Self> {
        for number in 0..SLOTS {
            match Self::take(folder, number)? {
                // Left behind, and somebody may want it yet.
                Some(slot) if slot.has_text() => {}
                Some(slot) => return Ok(slot),
                None => {}
            }
        }
        Err(ErrorKind::QuotaExceeded.into())
    }

    fn clear(&self) -> io::Result<()> {
        // Without the text the changes mean nothing.
        self.remove_name(&self.text_name())?;
        self.remove_name(&self.changes_name())
    }

    fn remove_name(&self, name: &str) -> io::Result<()> {
        match rustix::fs::unlinkat(&self.folder, name, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => Ok(()),
            Err(why) => Err(why.into()),
        }
    }

    /// Removes all files, the text first: a lock alone means nothing.
    fn remove(self) -> io::Result<()> {
        self.clear()?;
        Ok(rustix::fs::unlinkat(&self.folder, Self::lock_name(self.number), AtFlags::empty())?)
    }
}

fn open_folder(folder: &Path) -> io::Result<OwnedFd> {
    DirBuilder::new().recursive(true).mode(0o700).create(folder)?;
    place::folder(folder)
}

/// What the thread is told.
enum Order {
    Changed,
    Keep(u64, Box<dyn FnOnce() -> Copy + Send>),
    /// And this is to be told what came of it.
    KeepNow(u64, Copy, Sender<io::Result<()>>),
    Clear,
    Finish,
}

/// Keeps a copy of one document's unsaved text. Call `changed` at every change, answer
/// `RecoveryNews::Wanted` with `keep`, and call `clear` once all is saved.
///
/// **Dropping it leaves the copy,** as a program that fails drops everything. `finish` removes it: call it
/// when the document is closed.
#[derive(Debug)]
pub struct Recovery {
    orders: Sender<Order>,
    /// The number of the last copy.
    last: AtomicU64,
    thread: Option<JoinHandle<Slot>>,
}

impl Recovery {
    /// For a document in this folder, which is made if need be; `recovery_folder` has the usual one. `tell`
    /// is called on a thread.
    ///
    /// # Errors
    /// When the folder cannot be written.
    pub fn new(folder: &Path, tell: impl FnMut(RecoveryNews) + Send + 'static) -> io::Result<Self> {
        Self::begin(Slot::free(&open_folder(folder)?)?, PACE, tell)
    }

    fn begin(
        slot: Slot,
        pace: Pace,
        tell: impl FnMut(RecoveryNews) + Send + 'static,
    ) -> io::Result<Self> {
        let (orders, taken) = mpsc::channel();
        let work = move || {
            let mut tell = tell;
            work(&slot, pace, &taken, &mut tell);
            slot
        };
        let thread = thread::Builder::new().name("recovery".to_owned()).spawn(work)?;
        Ok(Self { orders, last: AtomicU64::new(0), thread: Some(thread) })
    }

    /// The text has changed. Costs nothing, whatever its length.
    pub fn changed(&self) {
        self.tell(Order::Changed);
    }

    /// Writes a copy, on a thread, on which it is made as well: a long text is put together there and not here. Returns its number, for
    /// `RecoveryNews::Written`.
    ///
    /// Of `Kept { text: WithChanges { .. }, .. }` with a mebibyte or more it writes only what changed since the last copy, now and then all of it.
    pub fn keep<T: KeptText>(&self, make: impl FnOnce() -> Kept<T> + Send + 'static) -> u64 {
        let number = self.number();
        self.tell(Order::Keep(number, Box::new(|| make().copy())));
        number
    }

    /// Writes a copy and waits until it is on the disk: before a save that writes into the file, or before the program ends.
    ///
    /// # Errors
    /// Why it is not there. The one before it still is, and it is tried again.
    pub fn keep_now(&self, kept: Kept<impl KeptText>) -> io::Result<()> {
        let (sender, done) = mpsc::channel();
        self.tell(Order::KeepNow(self.number(), kept.copy(), sender));
        done.recv().unwrap_or_else(|_ended| Err(ErrorKind::BrokenPipe.into()))
    }

    fn number(&self) -> u64 {
        self.last.fetch_add(1, Ordering::Relaxed).saturating_add(1)
    }

    /// All is saved, or undone: the copy goes, until the next `changed`.
    pub fn clear(&self) {
        self.tell(Order::Clear);
    }

    /// The document is closed, saved or given up. Removes the copy, and waits for the disk.
    ///
    /// # Errors
    /// When it could not be removed. It would be offered again at the next start.
    pub fn finish(mut self) -> io::Result<()> {
        self.tell(Order::Finish);
        let slot = self.thread.take().and_then(|thread| thread.join().ok());
        slot.map_or_else(|| Err(ErrorKind::BrokenPipe.into()), Slot::remove)
    }

    /// The thread ends only with `finish`, or if `tell` panicked, which `finish` reports.
    fn tell(&self, order: Order) {
        drop(self.orders.send(order));
    }
}

/// A copy that could not be written yet.
struct Unwritten {
    number: u64,
    copy: Copy,
    at: Instant,
    pause: Duration,
}

/// The copies of a document, as its thread writes them.
struct Copies<'a, F> {
    disk: Disk<'a>,
    pace: Pace,
    tell: &'a mut F,
    unwritten: Option<Unwritten>,
}

impl<F: FnMut(RecoveryNews)> Copies<'_, F> {
    /// Writes one, or notes that it is to be tried again. Says why it was not written.
    fn write(&mut self, number: u64, copy: Copy, pause: Duration) -> io::Result<()> {
        let had_failed = self.unwritten.take().is_some();
        let Err((why, copy)) = self.disk.write(copy) else {
            (self.tell)(RecoveryNews::Written(number));
            return Ok(());
        };
        let at = Instant::now().checked_add(pause).unwrap_or_else(Instant::now);
        self.unwritten = Some(Unwritten { number, copy, at, pause });
        // It has the kind and the words, and not the source, of which there is none.
        let same =
            why.raw_os_error().map_or_else(|| why.kind().into(), io::Error::from_raw_os_error);
        if !had_failed {
            (self.tell)(RecoveryNews::Failed(same));
        }
        Err(why)
    }

    fn write_again(&mut self) {
        if let Some(Unwritten { number, copy, pause, .. }) = self.unwritten.take() {
            // So that it is not told as new.
            let pause = pause.saturating_mul(2).min(AGAIN_MOST);
            let at = Instant::now();
            match self.disk.write(copy) {
                Ok(()) => (self.tell)(RecoveryNews::Written(number)),
                Err((_, copy)) => {
                    let at = at.checked_add(pause).unwrap_or(at);
                    self.unwritten = Some(Unwritten { number, copy, at, pause });
                }
            }
        }
    }
}

fn work(slot: &Slot, pace: Pace, orders: &Receiver<Order>, tell: &mut impl FnMut(RecoveryNews)) {
    // The first and the last change since the last copy was asked for.
    let mut changed: Option<(Instant, Instant)> = None;
    let mut copies = Copies { disk: Disk::new(slot, pace.small), pace, tell, unwritten: None };
    loop {
        let now = Instant::now();
        let wanted = changed.map(|(first, last)| {
            let quiet = pace.quiet.saturating_sub(now.saturating_duration_since(last));
            quiet.min(pace.most.saturating_sub(now.saturating_duration_since(first)))
        });
        let again = copies.unwritten.as_ref().map(|it| it.at.saturating_duration_since(now));
        let order = match wanted.into_iter().chain(again).min() {
            None => orders.recv().map_err(|_ended| RecvTimeoutError::Disconnected),
            Some(time) => orders.recv_timeout(time),
        };
        match order {
            Ok(Order::Changed) => {
                let now = Instant::now();
                changed = Some((changed.map_or(now, |(first, _)| first), now));
            }
            // What is wrong was told.
            Ok(Order::Keep(number, make)) => {
                copies.write(number, make(), copies.pace.again).unwrap_or(());
            }
            Ok(Order::KeepNow(number, copy, done)) => {
                drop(done.send(copies.write(number, copy, copies.pace.again)));
            }
            Ok(Order::Clear) => {
                (changed, copies.unwritten) = (None, None);
                if let Err(why) = copies.disk.clear() {
                    (copies.tell)(RecoveryNews::Failed(why));
                }
            }
            Err(RecvTimeoutError::Timeout) if again.is_some() && again <= wanted.or(again) => {
                copies.write_again();
            }
            Err(RecvTimeoutError::Timeout) => {
                changed = None;
                (copies.tell)(RecoveryNews::Wanted);
            }
            Ok(Order::Finish) | Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// A text that a program left behind when it stopped. No other program is offered it while this lives, and
/// dropping it leaves it for the next start.
#[derive(Debug)]
pub struct Left {
    pub kept: Kept,
    /// When the copy was made.
    pub written: SystemTime,
    slot: Slot,
}

impl Left {
    /// Goes on with this document. The copy stays until it is saved.
    ///
    /// # Errors
    /// When there are too many threads. The copy is left for the next start.
    pub fn resume(
        self,
        tell: impl FnMut(RecoveryNews) + Send + 'static,
    ) -> io::Result<(Kept, Recovery)> {
        Ok((self.kept, Recovery::begin(self.slot, PACE, tell)?))
    }

    /// The user does not want it.
    ///
    /// # Errors
    /// When it could not be removed.
    pub fn discard(self) -> io::Result<()> {
        self.slot.remove()
    }
}

/// What was left behind.
#[derive(Debug, Default)]
pub struct Found {
    /// The newest first.
    pub left: Vec<Left>,
    /// Copies that are damaged or longer than allowed. They stay where they are, for the user to look at.
    pub unreadable: Vec<PathBuf>,
}

impl Found {
    /// Looks for what was left in a folder, texts of at most `most` bytes. Call it at the start.
    ///
    /// # Errors
    /// When the folder cannot be read. That it does not exist is no error.
    pub fn look(folder: &Path, most: usize) -> io::Result<Self> {
        let listing = match folder.read_dir() {
            Ok(listing) => listing,
            Err(why) if why.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(why) => return Err(why),
        };
        let open = place::folder(folder)?;
        let mut found = Self::default();
        // Each number once, though it may have several files.
        let mut numbers = BTreeSet::new();
        for entry in listing {
            let name = entry?.file_name();
            let parts = name.to_str().and_then(|name| name.split_once('.'));
            if let Some((number, "text" | "new" | "changes")) = parts {
                numbers.extend(number.parse::<u32>());
            }
        }
        for number in numbers {
            let Some(slot) = Slot::take(&open, number)? else { continue };
            let path = folder.join(slot.text_name());
            match file::read(&path, &folder.join(slot.changes_name()), most) {
                Ok(Some((kept, written))) => found.left.push(Left { kept, written, slot }),
                // It was given up between the listing and the lock.
                Err(why) if why.kind() == ErrorKind::NotFound => slot.remove()?,
                // Damaged, another user's, or on a part of the disk that is broken. The others can be read all the same.
                Ok(None) | Err(_) => found.unreadable.push(path),
            }
        }
        found.left.sort_by_key(|left| std::cmp::Reverse(left.written));
        Ok(found)
    }
}

#[cfg(test)]
mod tests;
