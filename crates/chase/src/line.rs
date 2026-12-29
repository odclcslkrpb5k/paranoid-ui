//! One forme, from its start to its end, on a thread of its own. The kernel ends a forme with the thread that started
//! it, so this one lives as long.
//!
//! **What a forme says is a stranger's.** Each length is read once, checked, and then used. What the forme changes in the
//! shared memory meanwhile only spoils its own picture, as that is copied and never looked at in place.

use std::fmt;
use std::io::{self, Read as _, Write as _};
use std::net::Shutdown;
use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::ExitStatusExt as _;
use std::process::{Child, ChildStderr, ExitStatus, Stdio};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use paranoid_sandbox::memfd::create_framebuffer;
use paranoid_sandbox::{lockdown, sys};
use paranoid_ui_forme::{
    Answers, Done, Frame, HEAD, Header, Moment, Nonsense, READY, Request, Said, Turn,
};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::time::{ClockId, clock_gettime};

use crate::chase::Program;
use crate::installed::command;

/// How long a forme has for one request, for one that brings a file, and at most when it says that it is working.
const PATIENCE: Duration = Duration::from_secs(5);
const PATIENCE_FILE: Duration = Duration::from_secs(20);
const PATIENCE_MOST: Duration = Duration::from_secs(60);
/// How much of what it writes to its log is kept.
const LOG: usize = 4 << 10;
/// Nanoseconds in a second.
const NS_PER_S: u64 = 1_000_000_000;

/// Ends the talk with a forme from another thread, which may be waiting for it.
#[derive(Debug, Default)]
pub(crate) struct Stop(Mutex<(bool, Option<UnixStream>)>);

impl Stop {
    pub(crate) fn stop(&self) {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        held.0 = true;
        if let Some(line) = held.1.take() {
            drop(line.shutdown(Shutdown::Both));
        }
    }

    fn is_stopped(&self) -> bool {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    /// Keeps the line for that. An error if it is over already.
    fn watch(&self, line: &UnixStream) -> io::Result<()> {
        let mut held = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if held.0 {
            return Err(io::ErrorKind::Interrupted.into());
        }
        held.1 = Some(line.try_clone()?);
        Ok(())
    }
}

/// What a forme needs to start.
#[derive(Clone, Debug)]
pub(crate) struct Start {
    pub(crate) program: Program,
    /// Sealed, as `fonts_to_bytes` writes them.
    pub(crate) fonts: Arc<OwnedFd>,
    /// The bytes of the largest picture.
    pub(crate) picture: usize,
    /// Its heap in MiB, and how many seconds of the processor it may have.
    pub(crate) heap: u32,
    pub(crate) seconds: u32,
    /// Microseconds from one refresh of the screen to the next, or 0.
    pub(crate) refresh: u32,
    pub(crate) stop: Arc<Stop>,
}

/// How a forme ended.
#[derive(Debug)]
pub enum End {
    /// By itself: a crash, a full heap, its processor time.
    Died(ExitStatus),
    /// It did not answer in time.
    Late,
    /// It said what nobody understands, or what it may not.
    Nonsense,
    /// It said that it was ready, and was not locked in.
    NotLocked,
    NotStarted(io::Error),
}

impl End {
    /// It used up what it was given, which is no fault of the program's if it had lived for long.
    pub(crate) fn is_used_up(&self) -> bool {
        /// More processor time than allowed.
        const SIGXCPU: i32 = 24;
        /// A Rust program without memory aborts, which the lock turns into this.
        const SIGSYS: i32 = 31;
        matches!(self, Self::Died(status) if matches!(status.signal(), Some(SIGXCPU | SIGSYS)))
    }
}

impl fmt::Display for End {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Died(status) => write!(f, "it stopped ({status})"),
            Self::Late => f.write_str("it does not answer"),
            Self::Nonsense => f.write_str("it said what makes no sense"),
            Self::NotLocked => f.write_str("it was not locked in"),
            Self::NotStarted(why) => write!(f, "it could not be started: {why}"),
        }
    }
}

/// Rows of a picture that are other than before.
pub(crate) struct Patch {
    pub(crate) frame: Frame,
    /// The first row, and all of them, as wide as the picture.
    pub(crate) top: u32,
    pub(crate) bytes: Vec<u8>,
}

impl fmt::Debug for Patch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Patch({:?}, {}, {} bytes)", self.frame, self.top, self.bytes.len())
    }
}

/// What the thread tells.
#[derive(Debug)]
pub(crate) enum Heard {
    /// All that was said to the last request.
    Answer {
        said: Vec<Said>,
        done: Done,
        patch: Option<Patch>,
        wake: Option<Duration>,
        /// It said that a long step goes on.
        is_working: bool,
    },
    /// It has ended, with what it wrote to its log. Nothing follows.
    Ended(End, String),
}

/// The time that formes are told: the monotonic clock's.
fn now() -> u64 {
    let time = clock_gettime(ClockId::Monotonic);
    let part = |part: i64| u64::try_from(part).unwrap_or(0);
    part(time.tv_sec).saturating_mul(NS_PER_S).saturating_add(part(time.tv_nsec))
}

/// Why nothing more is to be had from it, but for how it died.
enum Broken {
    HungUp,
    Late,
    Nonsense,
}

impl From<Nonsense> for Broken {
    fn from(_: Nonsense) -> Self {
        Self::Nonsense
    }
}

/// A forme that runs. Dropped, it is ended, and waited for.
struct Running {
    child: Child,
    line: UnixStream,
    log: Option<ChildStderr>,
    logged: Vec<u8>,
    picture: OwnedFd,
    size: usize,
    refresh: u32,
    /// How long the last answer took.
    took: Duration,
    /// The pixels of the room that it was told last.
    room: Option<(u32, u32)>,
}

impl Drop for Running {
    fn drop(&mut self) {
        // It has nothing that could be lost.
        drop(self.child.kill());
        drop(self.child.wait());
    }
}

/// Starts a forme and passes it what comes, one request at a time, until the sender is gone or the forme is.
pub(crate) fn serve(start: &Start, requests: &Receiver<Request>, tell: impl Fn(Heard) -> bool) {
    let mut running = match Running::start(start) {
        Ok(running) => running,
        Err(why) => {
            tell(Heard::Ended(End::NotStarted(why), String::new()));
            return;
        }
    };
    let end = match running.be_ready() {
        // Nobody waits for its last word.
        Err(_) if start.stop.is_stopped() => return,
        Err(broken) => running.end(&broken),
        Ok(false) => End::NotLocked,
        Ok(true) => loop {
            let Ok(request) = requests.recv() else { return };
            match running.ask(&request) {
                Ok(answer) => {
                    if !tell(answer) {
                        return;
                    }
                }
                Err(_) if start.stop.is_stopped() => return,
                Err(broken) => break running.end(&broken),
            }
        },
    };
    if start.stop.is_stopped() {
        return;
    }
    let log = running.log();
    drop(running);
    tell(Heard::Ended(end, log));
}

impl Running {
    fn start(start: &Start) -> io::Result<Self> {
        /// Where a forme finds the memory for its picture.
        const PICTURE: i32 = 3;
        let failed = |why: &dyn fmt::Debug| io::Error::other(format!("{why:?}"));
        let picture = create_framebuffer(b"forme\0", start.picture).map_err(|why| failed(&why))?;
        let (line, theirs) = UnixStream::pair()?;
        line.set_nonblocking(true)?;
        start.stop.watch(&line)?;
        // What was checked must stay open until it has started.
        let (mut command, _checked) = command(&start.program)?;
        command
            .args(["--parent", &std::process::id().to_string()])
            .args(["--arena-mib", &start.heap.to_string()])
            .args(["--cpu-seconds", &start.seconds.to_string()])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::from(start.fonts.try_clone()?))
            .stdout(Stdio::from(OwnedFd::from(theirs)))
            .stderr(Stdio::piped());
        sys::give_descriptor(&mut command, picture.as_fd(), PICTURE);
        let mut child = command.spawn()?;
        // With it goes this program's copy of the other end, or the line would never be closed.
        drop(command);
        let log = child.stderr.take();
        Ok(Self {
            child,
            line,
            log,
            logged: Vec::new(),
            picture,
            size: start.picture,
            refresh: start.refresh,
            took: Duration::ZERO,
            room: None,
        })
    }

    /// Waits until it says that it is ready, and sees whether it is locked in.
    fn be_ready(&mut self) -> Result<bool, Broken> {
        let mut ready = [0; READY.len()];
        self.read(&mut ready, Instant::now().checked_add(PATIENCE))?;
        if ready == READY {
            Ok(lockdown::is_confined(self.child.id()))
        } else {
            Err(Broken::Nonsense)
        }
    }

    fn ask(&mut self, request: &Request) -> Result<Heard, Broken> {
        if let Request::Room { width, height } = request {
            self.room = Some((width.pixels(), height.pixels()));
        }
        let moment = Moment {
            now: now(),
            refresh: self.refresh,
            took: u32::try_from(self.took.as_micros()).unwrap_or(u32::MAX),
        };
        let begun = Instant::now();
        let is_file = matches!(request, Request::File { .. });
        let patience = if is_file { PATIENCE_FILE } else { PATIENCE };
        let mut until = begun.checked_add(patience);
        self.write(&request.to_bytes(moment), until)?;
        let (mut answers, mut is_working) = (Answers::new(), false);
        loop {
            let mut head = [0; HEAD];
            self.read(&mut head, until)?;
            let header: Header = answers.header(head)?;
            let mut body = vec![0; header.length()];
            self.read(&mut body, until)?;
            match answers.read(header, &body)? {
                Turn::More => {}
                Turn::Working { .. } => {
                    is_working = true;
                    let more = Instant::now().checked_add(PATIENCE);
                    until = until.max(more).min(begun.checked_add(PATIENCE_MOST));
                }
                Turn::Done(said, done) => {
                    self.took = begun.elapsed();
                    let patch = done.frame.map(|frame| self.copy(frame)).transpose()?;
                    let wake = (done.wake != 0)
                        .then(|| Duration::from_nanos(done.wake.saturating_sub(now())));
                    return Ok(Heard::Answer { said, done, patch, wake, is_working });
                }
            }
        }
    }

    /// Copies the rows of a picture that have changed. It may not be larger than the room that this forme was told last.
    fn copy(&self, frame: Frame) -> Result<Patch, Broken> {
        let (width, height) = (frame.width.pixels(), frame.height.pixels());
        let (most_wide, most_high) = self.room.ok_or(Broken::Nonsense)?;
        if width > most_wide || height > most_high {
            return Err(Broken::Nonsense);
        }
        let row = |row: i64| u32::try_from(row.clamp(0, height.into())).unwrap_or(0);
        let (y, high) = (i64::from(frame.changed.y), i64::from(frame.changed.height.max(0)));
        let (top, bottom) = (row(y), row(y.saturating_add(high)));
        let bytes = |rows: u32| {
            let pixels = u64::from(rows).checked_mul(width.into())?;
            usize::try_from(pixels.checked_mul(4)?).ok()
        };
        let start = bytes(top).ok_or(Broken::Nonsense)?;
        let end = bytes(bottom).filter(|end| *end <= self.size).ok_or(Broken::Nonsense)?;
        let mut rows = vec![0; end.saturating_sub(start)];
        let mut filled = 0_usize;
        while let Some(rest) = rows.get_mut(filled..).filter(|rest| !rest.is_empty()) {
            let at = u64::try_from(start.saturating_add(filled)).unwrap_or(u64::MAX);
            match rustix::io::pread(&self.picture, rest, at) {
                Ok(count) if count > 0 => filled = filled.saturating_add(count),
                Ok(_) | Err(_) => return Err(Broken::Nonsense),
            }
        }
        Ok(Patch { frame, top, bytes: rows })
    }

    /// Waits until the line can be read or written. Its log is emptied all the while, or it would hang in that.
    fn wait(&mut self, wanted: PollFlags, until: Option<Instant>) -> Result<PollFlags, Broken> {
        loop {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            if left == Some(Duration::ZERO) {
                return Err(Broken::Late);
            }
            let left = left.and_then(|left| Timespec::try_from(left).ok());
            let (line, log) = {
                let mut on = vec![PollFd::new(&self.line, wanted)];
                on.extend(self.log.as_ref().map(|log| PollFd::new(log, PollFlags::IN)));
                match poll(&mut on, left.as_ref()) {
                    Ok(_) | Err(rustix::io::Errno::INTR) => {}
                    Err(_) => return Err(Broken::HungUp),
                }
                let flags = |at: usize| on.get(at).map_or(PollFlags::empty(), PollFd::revents);
                (flags(0), flags(1))
            };
            if !log.is_empty() {
                self.read_log();
            }
            if !line.is_empty() {
                return Ok(line);
            }
        }
    }

    /// Takes what is there of its log, of which the first part is kept.
    fn read_log(&mut self) {
        let mut some = [0; 1024];
        match self.log.as_mut().map(|log| log.read(&mut some)) {
            Some(Ok(count)) if count > 0 => {
                let room = LOG.saturating_sub(self.logged.len()).min(count);
                self.logged.extend(some.iter().take(room));
            }
            Some(Err(why)) if why.kind() == io::ErrorKind::Interrupted => {}
            // Closed.
            Some(_) | None => self.log = None,
        }
    }

    fn write(&mut self, mut bytes: &[u8], until: Option<Instant>) -> Result<(), Broken> {
        while !bytes.is_empty() {
            let can = self.wait(PollFlags::OUT | PollFlags::IN, until)?;
            if can.contains(PollFlags::IN) {
                // It speaks before it was asked all, or it has hung up.
                let mut one = [0];
                return Err(match self.line.read(&mut one) {
                    Ok(1) => Broken::Nonsense,
                    Ok(_) | Err(_) => Broken::HungUp,
                });
            }
            match self.line.write(bytes) {
                Ok(count) => bytes = bytes.get(count..).unwrap_or_default(),
                Err(why) if is_later(&why) => {}
                Err(_) => return Err(Broken::HungUp),
            }
        }
        Ok(())
    }

    fn read(&mut self, mut into: &mut [u8], until: Option<Instant>) -> Result<(), Broken> {
        while !into.is_empty() {
            self.wait(PollFlags::IN, until)?;
            match self.line.read(into) {
                Ok(0) => return Err(Broken::HungUp),
                Ok(count) => into = into.get_mut(count..).unwrap_or_default(),
                Err(why) if is_later(&why) => {}
                Err(_) => return Err(Broken::HungUp),
            }
        }
        Ok(())
    }

    /// Ends it, and says how it did.
    fn end(&mut self, broken: &Broken) -> End {
        match broken {
            Broken::Late => End::Late,
            Broken::Nonsense => End::Nonsense,
            Broken::HungUp => {
                // It closed the line, so it is about to end. One that is not is ended.
                let until = Instant::now().checked_add(Duration::from_millis(500));
                loop {
                    match self.child.try_wait() {
                        Ok(Some(status)) => return End::Died(status),
                        Ok(None) if until.is_some_and(|until| Instant::now() < until) => {
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Ok(None) | Err(_) => return End::Late,
                    }
                }
            }
        }
    }

    /// What it has written to its log. A program that is no forme may have left another behind that keeps the pipe open, so
    /// this waits a moment and no longer.
    fn log(&mut self) -> String {
        drop(self.child.kill());
        let until = Instant::now().checked_add(Duration::from_millis(500));
        while let Some(log) = &self.log {
            let left = until.map(|until| until.saturating_duration_since(Instant::now()));
            // Also while there is more: somebody may write for ever.
            if left.is_none_or(|left| left.is_zero()) {
                break;
            }
            let left = left.and_then(|left| Timespec::try_from(left).ok());
            match poll(&mut [PollFd::new(log, PollFlags::IN)], left.as_ref()) {
                Ok(0) | Err(_) => break,
                Ok(_) => self.read_log(),
            }
        }
        String::from_utf8_lossy(&self.logged).into_owned()
    }
}

fn is_later(why: &io::Error) -> bool {
    matches!(why.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
}
