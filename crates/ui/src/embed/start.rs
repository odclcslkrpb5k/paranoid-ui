//! How an application is started for a view, and what it is asked to show.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt as _;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::thread;

use paranoid_ui_guest::{Address, Bytes, Host, Question, Said, Side, Spot, Text};

use rustix::process::{Pid, PidfdFlags, pidfd_open};

use super::installed::command;
use crate::launch::without_token;

/// An application that can be embedded, and how it is started for that. The arguments are never those that open a window of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    name: String,
    pub(super) program: PathBuf,
    arguments: Vec<OsString>,
    /// The root of the system in which it is installed. Then it is checked again before each start.
    pub(super) installed: Option<PathBuf>,
}

impl Application {
    /// Its name for the user, and its program by an absolute path: it is never looked for. One that the user or the developer names, and that nobody checks;
    /// `AllInstalled` has those that are installed.
    #[must_use]
    pub fn new(name: impl Into<String>, program: impl Into<PathBuf>) -> Self {
        Self { name: name.into(), program: program.into(), arguments: Vec::new(), installed: None }
    }

    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub fn argument(mut self, argument: impl Into<OsString>) -> Self {
        self.arguments.push(argument.into());
        self
    }

    /// Starts it with a line as its standard input. It may hand that on to one that runs already, and end.
    /// Gives the process too, for as long as nobody knows whether it knows what to do with a line.
    pub(crate) fn start(&self, pictures: u64) -> io::Result<(Host, Option<OwnedFd>)> {
        if !self.program.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "its path is not absolute"));
        }
        let (host, line) = Host::new(pictures)?;
        // What was checked must stay open until it has started.
        let (mut command, _checked) = command(self)?;
        command.args(&self.arguments).stdin(line).stdout(Stdio::null()).stderr(Stdio::null());
        // It lives longer than this program, if it has to: a Ctrl+C in our terminal is not meant for it.
        command.process_group(0);
        without_token(&mut command);
        for (name, _) in std::env::vars_os() {
            if name.as_encoded_bytes().starts_with(b"GIT_") {
                command.env_remove(name);
            }
        }
        let mut child = command.spawn()?;
        // Before anybody waits for it, its number is its own.
        let process = pidfd_open(Pid::from_child(&child), PidfdFlags::empty()).ok();
        // Whoever starts a program has to wait for it, or it stays in the list of processes when it has ended.
        let waiting = thread::Builder::new().name("embedded".into());
        drop(waiting.spawn(move || drop(child.wait())));
        Ok((host, process))
    }
}

/// What an application is asked to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedFile {
    path: Bytes<4096>,
    media: String,
    spot: Spot,
    token: String,
}

impl EmbedFile {
    /// A file of this machine, by its path, and its type, such as `text/markdown`. `None` if the path is not absolute, or longer than the system takes.
    #[must_use]
    pub fn new(path: &Path, media: impl Into<String>) -> Option<Self> {
        let path = Bytes::new(path.is_absolute().then(|| path.as_os_str().as_bytes())?)?;
        Some(Self { path, media: media.into(), spot: Spot::Anywhere, token: String::new() })
    }

    /// To begin at a heading: `install` for a link to `other.md#install`. One that is too long is left out.
    #[must_use]
    pub fn at_heading(mut self, heading: &str) -> Self {
        self.spot = Address::new(heading).map_or(Spot::Anywhere, Spot::Heading);
        self
    }

    /// To begin there. Both count from 1.
    #[must_use]
    pub fn at_line(mut self, line: u32, column: u32) -> Self {
        self.spot = Spot::Line { line, column };
        self
    }

    /// The token of the user's click, for a window of the application's own to come to the front.
    #[must_use]
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.token = token.into();
        self
    }

    /// The same with another type: a view that wants another file opened doesn't say one.
    #[must_use]
    pub fn media(mut self, media: impl Into<String>) -> Self {
        self.media = media.into();
        self
    }

    /// It shows another file now, from the beginning.
    pub(crate) fn change_path(&mut self, path: Bytes<4096>) {
        if self.path != path {
            (self.path, self.spot) = (path, Spot::Anywhere);
        }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        Path::new(OsStr::from_bytes(self.path.as_slice()))
    }

    /// What a view has named, if its path is absolute.
    pub(crate) fn from_guest(path: Bytes<4096>, spot: Spot) -> Option<Self> {
        let is_whole = Path::new(OsStr::from_bytes(path.as_slice())).is_absolute();
        is_whole.then(|| Self { path, media: String::new(), spot, token: String::new() })
    }

    pub(crate) fn to_host(&self, ask: u32) -> Said {
        Said::OpenOther { ask, path: self.path.clone(), spot: self.spot.clone() }
    }

    pub(crate) fn question(&self, width: Side, height: Side) -> Question {
        Question::Open {
            path: self.path.clone(),
            media: Text::cut(&self.media),
            spot: self.spot.clone(),
            token: Text::new(self.token.as_str()).unwrap_or_default(),
            width,
            height,
        }
    }
}
