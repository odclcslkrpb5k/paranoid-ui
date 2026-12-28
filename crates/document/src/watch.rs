//! Hearing of what other programs do to the file. A thread waits on its folder, which sees a new file
//! put in the place of the old one as well as a file written into.

use std::ffi::{OsStr, OsString};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use rustix::event::{EventfdFlags, PollFd, PollFlags, Timespec, eventfd, poll};
use rustix::fs::inotify::{self, CreateFlags, ReadFlags, WatchFlags};
use rustix::io::Errno;

use crate::{Document, FileText, Look, ReadError, place};

/// Room for a few hundred events at once.
const BUFFER: usize = 16 << 10;
/// How long to wait for more after what ends a save, and after a mere write.
const SETTLE: Duration = Duration::from_millis(200);
const SETTLE_WRITING: Duration = Duration::from_secs(2);
/// The most to wait after the first change, or a file that is written to all the time would never be read.
const MOST: Duration = Duration::from_secs(1);
/// How long an empty or missing file may be so before it is told: some programs save in two steps.
const CONFIRM: Duration = Duration::from_millis(500);
/// How often to look whether a folder that went away is back: the first time, and at most.
const RETRY: Duration = Duration::from_secs(1);
const RETRY_MOST: Duration = Duration::from_secs(30);

/// What another program did to the file.
#[derive(Debug)]
pub enum News {
    /// There is another text in it, or it is back.
    Changed(FileText),
    Gone,
    /// It is there and is no text that could be shown.
    Unreadable(ReadError),
}

/// A watch on a document's file. When it is dropped it stops, after what it is telling just then.
#[derive(Debug)]
pub struct Watch {
    stop: Arc<OwnedFd>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        // It counts, and is far from full.
        let _best_effort = rustix::io::write(&*self.stop, &1_u64.to_ne_bytes());
    }
}

impl Document {
    /// Calls `tell` on a thread each time another program has changed the file. A save of this document is
    /// not told. What changed since the document was read is told at once.
    ///
    /// Not heard is what another computer does on a network drive; `look` finds that.
    ///
    /// # Errors
    /// When there are too many threads, watches or open files.
    pub fn watch(&self, tell: impl FnMut(News) + Send + 'static) -> io::Result<Watch> {
        let stop = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
        let mut watcher = Watcher { document: self.clone(), stop: Arc::clone(&stop), tell };
        let places = match places(self.path()) {
            Ok(places) => Some(places),
            // The folder is not there yet.
            Err(Errno::NOENT | Errno::NOTDIR) => None,
            Err(why) => return Err(why.into()),
        };
        thread::Builder::new().name("document".to_owned()).spawn(move || watcher.work(places))?;
        Ok(Watch { stop })
    }
}

/// The folders to listen to, and the names there that matter: the file's own, and its link's.
struct Places {
    events: OwnedFd,
    names: Vec<(i32, OsString)>,
}

fn places(path: &Path) -> Result<Places, Errno> {
    let io = |why: io::Error| Errno::from_io_error(&why).unwrap_or(Errno::NOENT);
    let (folder, name) = place::target(path).map_err(io)?;
    let mut all = vec![(folder, name)];
    if let Some(name) = path.file_name() {
        let folder = path.parent().filter(|folder| !folder.as_os_str().is_empty());
        let folder: PathBuf =
            folder.unwrap_or_else(|| Path::new(".")).canonicalize().map_err(io)?;
        if all.iter().all(|(there, called)| (there, called.as_os_str()) != (&folder, name)) {
            all.push((folder, name.to_owned()));
        }
    }
    let events = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
    let kinds = WatchFlags::CLOSE_WRITE
        | WatchFlags::MODIFY
        | WatchFlags::CREATE
        | WatchFlags::DELETE
        | WatchFlags::MOVED_TO
        | WatchFlags::MOVED_FROM
        | WatchFlags::MOVE_SELF
        | WatchFlags::ONLYDIR;
    let names = all
        .into_iter()
        .map(|(folder, name)| Ok((inotify::add_watch(&events, folder, kinds)?, name)))
        .collect::<Result<_, Errno>>()?;
    Ok(Places { events, names })
}

/// Whether this may be a save half done: a program that empties a file before it fills it, or removes it first.
fn is_doubtful(news: &News) -> bool {
    match news {
        News::Changed(text) => text.text.is_empty(),
        News::Gone => true,
        News::Unreadable(_) => false,
    }
}

/// What a change means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Change {
    /// A save has ended, or the file is gone.
    Done,
    /// Written, and more may come.
    Writing,
}

/// How long to wait yet.
fn delay(change: Change, first: Instant, now: Instant) -> Duration {
    let settle = match change {
        Change::Done => SETTLE,
        Change::Writing => SETTLE_WRITING,
    };
    settle.min(MOST.saturating_sub(now.saturating_duration_since(first)))
}

/// Why waiting has ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Woken {
    Changed,
    /// A folder is gone, or has another name.
    Moved,
    Stopped,
}

struct Watcher<F> {
    document: Document,
    stop: Arc<OwnedFd>,
    tell: F,
}

impl<F: FnMut(News)> Watcher<F> {
    fn work(&mut self, mut places: Option<Places>) {
        let mut retry = RETRY;
        loop {
            // After the watch has begun, so that nothing is missed between the two.
            if self.look().is_none() {
                return;
            }
            let woken = match &places {
                Some(places) => self.wait(places),
                None if self.is_stopped_within(retry) => Woken::Stopped,
                None => {
                    retry = retry.saturating_mul(2).min(RETRY_MOST);
                    Woken::Moved
                }
            };
            if woken == Woken::Stopped {
                return;
            }
            // Each time anew, as a link may lead elsewhere now.
            places = self::places(self.document.path()).ok();
            if places.is_some() {
                retry = RETRY;
            }
        }
    }

    /// Tells what has changed; nothing when it is to stop.
    fn look(&mut self) -> Option<()> {
        let mut seen = self.document.look_unless(is_doubtful);
        if matches!(seen, Look::Doubtful) {
            if self.is_stopped_within(CONFIRM) {
                return None;
            }
            seen = self.document.look_unless(|_| false);
        }
        if let Look::News(news) = seen {
            (self.tell)(news);
        }
        Some(())
    }

    fn is_stopped_within(&self, time: Duration) -> bool {
        let end = Instant::now().checked_add(time);
        loop {
            let left = end.map(|end| end.saturating_duration_since(Instant::now()));
            let mut on = [PollFd::new(&*self.stop, PollFlags::IN)];
            match poll(&mut on, left.and_then(|left| Timespec::try_from(left).ok()).as_ref()) {
                Ok(0) => return false,
                Err(Errno::INTR) => {}
                Ok(_) | Err(_) => return true,
            }
        }
    }

    /// Waits until the file is worth reading.
    fn wait(&self, places: &Places) -> Woken {
        // When it is to be read, and when the first change was seen.
        let mut due: Option<(Instant, Instant)> = None;
        loop {
            let left = due.map(|(at, _)| at.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                return Woken::Changed;
            }
            let left = left.and_then(|left| Timespec::try_from(left).ok());
            let mut on = [
                PollFd::new(&*self.stop, PollFlags::IN),
                PollFd::new(&places.events, PollFlags::IN),
            ];
            match poll(&mut on, left.as_ref()) {
                Ok(_) | Err(Errno::INTR) => {}
                Err(_) => return Woken::Stopped,
            }
            if on.first().is_some_and(|stop| !stop.revents().is_empty()) {
                return Woken::Stopped;
            }
            match changes(places) {
                Ok(None) => {}
                Ok(Some(change)) => {
                    let now = Instant::now();
                    let first = due.map_or(now, |(_, first)| first);
                    due = Some((now.checked_add(delay(change, first, now)).unwrap_or(now), first));
                }
                Err(_) => return Woken::Moved,
            }
        }
    }
}

/// The last change of the file among the events that wait. An error when a folder is no longer there.
fn changes(places: &Places) -> Result<Option<Change>, Errno> {
    let mut buffer = [MaybeUninit::uninit(); BUFFER];
    let mut reader = inotify::Reader::new(&places.events, &mut buffer);
    let mut last = None;
    loop {
        match reader.next() {
            Ok(event) => {
                let what = event.events();
                if what.intersects(ReadFlags::IGNORED | ReadFlags::MOVE_SELF) {
                    return Err(Errno::NOENT);
                }
                let name = event.file_name().map(|name| OsStr::from_bytes(name.to_bytes()));
                let is_ours = name.is_some_and(|name| {
                    places.names.iter().any(|(watch, ours)| *watch == event.wd() && ours == name)
                });
                // Too many to keep: ours may have been among them.
                if is_ours || what.contains(ReadFlags::QUEUE_OVERFLOW) {
                    let is_writing = what.contains(ReadFlags::MODIFY);
                    last = Some(if is_writing { Change::Writing } else { Change::Done });
                }
            }
            Err(Errno::AGAIN) => return Ok(last),
            Err(Errno::INTR) => {}
            Err(why) => return Err(why),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The watch waits for a save of ours to end, and reads just when somebody has emptied the file to fill it again.
    #[test]
    fn a_file_that_is_empty_for_a_moment_is_not_told() {
        let path = std::env::temp_dir().join(format!("paranoid-empty-{}", std::process::id()));
        std::fs::write(&path, "text").unwrap();
        let (document, _) = Document::open(&path, 100).unwrap();
        let (sender, news) = std::sync::mpsc::channel();
        let _watch = document.watch(move |new| drop(sender.send(new))).unwrap();
        thread::sleep(SETTLE);
        let held = document.known();
        std::fs::write(&path, "text").unwrap();
        // By now it wants to read.
        thread::sleep(SETTLE * 2);
        std::fs::write(&path, "").unwrap();
        drop(held);
        thread::sleep(CONFIRM / 4);
        std::fs::write(&path, "text").unwrap();
        assert!(news.recv_timeout(CONFIRM * 3).is_err());
        // One that stays empty is told.
        std::fs::write(&path, "").unwrap();
        let new = news.recv_timeout(Duration::from_secs(20));
        assert!(matches!(new, Ok(News::Changed(text)) if text.text.is_empty()));
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_save_is_read_soon_a_write_later_and_neither_waits_long() {
        let first = Instant::now();
        let at = |ms| first + Duration::from_millis(ms);
        assert_eq!(delay(Change::Done, first, first), SETTLE);
        assert_eq!(delay(Change::Writing, first, first), MOST);
        assert_eq!(delay(Change::Done, first, at(900)), Duration::from_millis(100));
        assert_eq!(delay(Change::Writing, first, at(400)), Duration::from_millis(600));
        assert_eq!(delay(Change::Writing, first, at(1500)), Duration::ZERO);
    }
}
