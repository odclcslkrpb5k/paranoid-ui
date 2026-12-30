//! Hearing of what other programs do to files. One thread waits on the folders of all documents, which sees a new file
//! put in the place of the old one as well as a file written into. There is one for all, as the system lets a user have some 128 of what it waits on.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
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
/// How soon to look again at a document that this program is just writing.
const BUSY: Duration = Duration::from_millis(50);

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
    number: u64,
    orders: Sender<Order>,
    wake: Arc<OwnedFd>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        drop(self.orders.send(Order::Stop(self.number)));
        wake(&self.wake);
    }
}

/// Wakes the thread.
fn wake(it: &OwnedFd) {
    // It counts, and is far from full.
    let _best_effort = rustix::io::write(it, &1_u64.to_ne_bytes());
}

enum Order {
    Watch(Box<Watched>),
    Stop(u64),
}

/// The thread that there is while anything is watched.
struct Hub {
    orders: Sender<Order>,
    wake: Arc<OwnedFd>,
    folders: Arc<Folders>,
    /// The number of the last watch.
    last: u64,
    thread: JoinHandle<()>,
}

static HUB: Mutex<Option<Hub>> = Mutex::new(None);

fn hub() -> MutexGuard<'static, Option<Hub>> {
    HUB.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Hub {
    fn begin() -> io::Result<Self> {
        let wake = Arc::new(eventfd(0, EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK)?);
        let events = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK)?;
        let folders = Arc::new(Folders { events, uses: Mutex::default() });
        let (orders, taken) = channel();
        let watcher =
            Watcher { wake: Arc::clone(&wake), folders: Arc::clone(&folders), all: Vec::new() };
        let thread = thread::Builder::new().name("documents".to_owned());
        let thread = thread.spawn(move || watcher.work(&taken))?;
        Ok(Self { orders, wake, folders, last: 0, thread })
    }
}

impl Document {
    /// Calls `tell` on a thread each time another program has changed the file. A save of this document is
    /// not told. What changed since the document was read is told at once.
    ///
    /// All documents of the program have the same thread, so `tell` should only pass the news on.
    ///
    /// Not heard is what another computer does on a network drive; `look` finds that.
    ///
    /// # Errors
    /// When there are too many threads, watches or open files.
    pub fn watch(&self, tell: impl FnMut(News) + Send + 'static) -> io::Result<Watch> {
        let mut there = hub();
        let mut hub = match there.take() {
            Some(hub) if !hub.thread.is_finished() => hub,
            // Or it failed, as something of an application's did when it was dropped.
            Some(_) | None => Hub::begin()?,
        };
        let places = match hub.folders.places(self.path()) {
            Ok(places) => Ok(places),
            // The folder is not there yet.
            Err(Errno::NOENT | Errno::NOTDIR) => Ok(Vec::new()),
            Err(why) => Err(why),
        };
        hub.last = hub.last.saturating_add(1);
        let number = hub.last;
        let watch = places.map(|places| {
            let watched = Watched {
                number,
                document: self.clone(),
                tell: Box::new(tell),
                // After the watch has begun, so that nothing is missed between the two.
                due: Some(Due { at: Instant::now(), first: Instant::now(), what: What::Look }),
                retry: RETRY,
                places,
            };
            drop(hub.orders.send(Order::Watch(Box::new(watched))));
            Watch { number, orders: hub.orders.clone(), wake: Arc::clone(&hub.wake) }
        });
        // Also if nothing came of it: a thread without anything to do ends.
        wake(&hub.wake);
        *there = Some(hub);
        Ok(watch?)
    }
}

/// The folders to listen to. Several documents may be in one, which the system counts once.
struct Folders {
    events: OwnedFd,
    uses: Mutex<BTreeMap<i32, usize>>,
}

/// A folder by the number that events have, and the name there that matters: the file's own, or its link's.
type Place = (i32, OsString);

impl Folders {
    fn uses(&self) -> MutexGuard<'_, BTreeMap<i32, usize>> {
        self.uses.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins to listen where a file is.
    fn places(&self, path: &Path) -> Result<Vec<Place>, Errno> {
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
        let kinds = WatchFlags::CLOSE_WRITE
            | WatchFlags::MODIFY
            | WatchFlags::CREATE
            | WatchFlags::DELETE
            | WatchFlags::MOVED_TO
            | WatchFlags::MOVED_FROM
            | WatchFlags::MOVE_SELF
            | WatchFlags::ONLYDIR;
        // Held meanwhile, or another document's could be taken away between the two steps.
        let mut uses = self.uses();
        let mut places = Vec::new();
        for (folder, name) in all {
            match inotify::add_watch(&self.events, folder, kinds) {
                Ok(number) => {
                    let count = uses.entry(number).or_default();
                    *count = count.saturating_add(1);
                    places.push((number, name));
                }
                Err(why) => {
                    drop(uses);
                    self.leave(places);
                    return Err(why);
                }
            }
        }
        Ok(places)
    }

    /// Stops listening there, unless others do.
    fn leave(&self, places: Vec<Place>) {
        let mut uses = self.uses();
        for (number, _) in places {
            let left = uses.get(&number).map_or(0, |count| count.saturating_sub(1));
            if left == 0 {
                uses.remove(&number);
                // The system may have done so already, with the folder.
                let _best_effort = inotify::remove_watch(&self.events, number);
            } else {
                uses.insert(number, left);
            }
        }
    }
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

/// What is to be done with a document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Look,
    /// Its folder is another now, or may be.
    Move,
    /// Look once more, and believe it.
    Confirm,
}

#[derive(Clone, Copy, Debug)]
struct Due {
    at: Instant,
    /// When the first change was seen.
    first: Instant,
    what: What,
}

/// A document that is watched.
struct Watched {
    number: u64,
    document: Document,
    tell: Box<dyn FnMut(News) + Send>,
    /// None if its folder is not there.
    places: Vec<Place>,
    due: Option<Due>,
    retry: Duration,
}

impl Watched {
    /// The file was changed.
    fn hears(&mut self, change: Change, now: Instant) {
        // What is to be confirmed is read then as it is, with all that came until then.
        if self.due.is_some_and(|due| due.what != What::Look) {
            return;
        }
        let first = self.due.map_or(now, |due| due.first);
        let at = now.checked_add(delay(change, first, now)).unwrap_or(now);
        self.due = Some(Due { at, first, what: What::Look });
    }

    fn is_due(&self, now: Instant) -> bool {
        self.due.is_some_and(|due| due.at <= now)
    }

    /// Does this after some time.
    fn after(&mut self, now: Instant, time: Duration, what: What) {
        self.due = Some(Due { at: now.checked_add(time).unwrap_or(now), first: now, what });
    }

    /// Does what is due. False if it is of no use any more, as whoever is told failed.
    fn work(&mut self, folders: &Folders) -> bool {
        let Some(due) = self.due.take() else { return true };
        if due.what != What::Confirm {
            // Each time anew, as a link may lead elsewhere now. The new one first: then nothing is missed.
            let places = folders.places(self.document.path()).unwrap_or_default();
            folders.leave(std::mem::replace(&mut self.places, places));
        }
        let now = Instant::now();
        if self.places.is_empty() {
            self.after(now, self.retry, What::Move);
            self.retry = self.retry.saturating_mul(2).min(RETRY_MOST);
        } else {
            self.retry = RETRY;
        }
        let believes = due.what == What::Confirm;
        match self.document.look_unless(|news| !believes && is_doubtful(news)) {
            Look::Same => true,
            Look::Busy => {
                self.after(now, BUSY, due.what);
                true
            }
            Look::Doubtful => {
                self.after(now, CONFIRM, What::Confirm);
                true
            }
            Look::News(news) => catch_unwind(AssertUnwindSafe(|| (self.tell)(news))).is_ok(),
        }
    }
}

/// The thread.
struct Watcher {
    wake: Arc<OwnedFd>,
    folders: Arc<Folders>,
    all: Vec<Watched>,
}

impl Watcher {
    fn work(mut self, orders: &Receiver<Order>) {
        loop {
            for order in orders.try_iter() {
                self.take(order);
            }
            if self.all.is_empty() && self.ends(orders) {
                return;
            }
            let now = Instant::now();
            let folders = &self.folders;
            self.all.retain_mut(|watched| {
                let stays = !watched.is_due(now) || watched.work(folders);
                if !stays {
                    folders.leave(std::mem::take(&mut watched.places));
                }
                stays
            });
            if self.wait().is_err() {
                // Nothing more can be heard, and the next watch begins anew.
                *hub() = None;
                return;
            }
        }
    }

    fn take(&mut self, order: Order) {
        match order {
            Order::Watch(watched) => self.all.push(*watched),
            Order::Stop(number) => {
                for gone in self.all.extract_if(.., |watched| watched.number == number) {
                    self.folders.leave(gone.places);
                }
            }
        }
    }

    /// Whether there is nothing to do, and nobody just now brings something.
    fn ends(&mut self, orders: &Receiver<Order>) -> bool {
        let mut hub = hub();
        for order in orders.try_iter() {
            self.take(order);
        }
        if self.all.is_empty() {
            *hub = None;
        }
        self.all.is_empty()
    }

    /// Waits for an order, for a change of a folder, or until something is due.
    fn wait(&mut self) -> Result<(), Errno> {
        let due = self.all.iter().filter_map(|watched| Some(watched.due?.at)).min();
        let left = due.map(|due| due.saturating_duration_since(Instant::now()));
        let left = left.and_then(|left| Timespec::try_from(left).ok());
        let mut on = [
            PollFd::new(&*self.wake, PollFlags::IN),
            PollFd::new(&self.folders.events, PollFlags::IN),
        ];
        match poll(&mut on, left.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(why) => return Err(why),
        }
        // How often it was woken is nothing to know.
        let _count = rustix::io::read(&*self.wake, &mut [0_u8; 8]);
        self.hear()
    }

    /// Passes the events that wait on to the documents that they are about.
    fn hear(&mut self) -> Result<(), Errno> {
        let mut buffer = [MaybeUninit::uninit(); BUFFER];
        let mut reader = inotify::Reader::new(&self.folders.events, &mut buffer);
        let now = Instant::now();
        loop {
            let event = match reader.next() {
                Ok(event) => event,
                Err(Errno::AGAIN) => return Ok(()),
                Err(Errno::INTR) => continue,
                Err(why) => return Err(why),
            };
            let what = event.events();
            let is_gone = what.intersects(ReadFlags::IGNORED | ReadFlags::MOVE_SELF);
            let change =
                if what.contains(ReadFlags::MODIFY) { Change::Writing } else { Change::Done };
            let name = event.file_name().map(|name| OsStr::from_bytes(name.to_bytes()));
            for watched in &mut self.all {
                let here = || watched.places.iter().filter(|place| place.0 == event.wd());
                if is_gone && here().next().is_some() {
                    watched.after(now, Duration::ZERO, What::Move);
                } else if what.contains(ReadFlags::QUEUE_OVERFLOW)
                    || name.is_some_and(|name| here().any(|(_, ours)| ours == name))
                {
                    // Too many to keep: ours may have been among them.
                    watched.hears(change, now);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It is looked at just when somebody has emptied it to fill it again. Step by step, as no clock would hit that moment each time.
    #[test]
    fn a_file_that_is_empty_for_a_moment_is_not_told() {
        let path = std::env::temp_dir().join(format!("paranoid-empty-{}", std::process::id()));
        std::fs::write(&path, "text").unwrap();
        let (document, _) = Document::open(&path, 100).unwrap();
        let events = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).unwrap();
        let folders = Folders { events, uses: Mutex::default() };
        let (sender, news) = channel();
        let mut watched = Watched {
            number: 1,
            document: document.clone(),
            tell: Box::new(move |new| drop(sender.send(new))),
            places: Vec::new(),
            due: None,
            retry: RETRY,
        };
        let mut look = |what| {
            watched.after(Instant::now(), Duration::ZERO, what);
            assert!(watched.work(&folders));
            watched.due.map(|due| due.what)
        };
        std::fs::write(&path, "").unwrap();
        assert_eq!(look(What::Look), Some(What::Confirm));
        assert!(news.try_recv().is_err());
        std::fs::write(&path, "text").unwrap();
        assert_eq!(look(What::Confirm), None);
        assert!(news.try_recv().is_err());
        // One that stays empty is told.
        std::fs::write(&path, "").unwrap();
        assert_eq!(look(What::Look), Some(What::Confirm));
        assert_eq!(look(What::Confirm), None);
        assert!(matches!(news.try_recv(), Ok(News::Changed(text)) if text.text.is_empty()));
        // While this program saves, it looks again a little later.
        std::fs::write(&path, "new").unwrap();
        let held = document.known();
        assert_eq!(look(What::Look), Some(What::Look));
        assert!(news.try_recv().is_err());
        drop(held);
        assert_eq!(look(What::Look), None);
        assert!(matches!(news.try_recv(), Ok(News::Changed(text)) if text.text == "new"));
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
