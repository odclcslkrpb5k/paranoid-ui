//! How an application is started for a view, and what it is asked to show.

use std::ffi::OsString;
use std::io;
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;

use paranoid_ui_guest::{Address, Bytes, Host, Question, Side, Spot, Text};

use super::absolute;
use crate::launch::without_token;

/// An application that can be embedded, and how it is started for that. The arguments are never those that open a window of its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Application {
    program: PathBuf,
    arguments: Vec<OsString>,
}

impl Application {
    /// The program has to be an absolute path: it is never looked for.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self { program: program.into(), arguments: Vec::new() }
    }

    #[must_use]
    pub fn argument(mut self, argument: impl Into<OsString>) -> Self {
        self.arguments.push(argument.into());
        self
    }

    /// Starts it with a line as its standard input. It may hand that on to one that runs already, and end.
    pub(crate) fn start(&self, pictures: u64) -> io::Result<Host> {
        if !self.program.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "its path is not absolute"));
        }
        let (host, line) = Host::new(pictures)?;
        let mut command = Command::new(&self.program);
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
        // Whoever starts a program has to wait for it, or it stays in the list of processes when it has ended.
        let waiting = thread::Builder::new().name("embedded".into());
        drop(waiting.spawn(move || drop(child.wait())));
        Ok(host)
    }
}

/// What an application is asked to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EmbedFile {
    path: PathBuf,
    media: String,
    spot: Spot,
    token: String,
}

impl EmbedFile {
    /// A file of this machine, by its absolute path, and its type, such as `text/markdown`.
    #[must_use]
    pub fn new(path: impl Into<PathBuf>, media: impl Into<String>) -> Self {
        Self { path: path.into(), media: media.into(), spot: Spot::Anywhere, token: String::new() }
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

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// `None` if the path is not absolute, or too long.
    pub(crate) fn question(&self, width: Side, height: Side) -> Option<Question> {
        Some(Question::Open {
            path: Bytes::new(absolute(&self.path)?)?,
            media: Text::cut(&self.media),
            spot: self.spot.clone(),
            token: Text::new(self.token.as_str()).unwrap_or_default(),
            width,
            height,
        })
    }
}
