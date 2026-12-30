//! Starting other programs so that they come up in front.

use std::fmt;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use paranoid_ui_x11::Starting;

use crate::program::{Answer, Answers, Moment};

/// Where a program finds the token it was started with: on X11, and on Wayland.
pub(crate) const VARIABLES: [&str; 2] = ["DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"];

/// A program about to be started: `Program::launch`.
#[derive(Clone, Debug)]
pub struct Launch {
    pub(crate) starting: Starting,
    pub(crate) announced: bool,
    pub(crate) moment: Option<Moment>,
}

impl Launch {
    /// `name` is for people.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        let starting = Starting { name: name.into(), ..Starting::default() };
        Self { starting, announced: false, moment: None }
    }

    /// The program says when it has appeared: its desktop file has `StartupNotify=true`. The desktop
    /// shows that it is starting until then, or for half a minute.
    #[must_use]
    pub const fn announced(mut self) -> Self {
        self.announced = true;
        self
    }

    /// The name of its desktop file, with `.desktop`, or a path to it.
    #[must_use]
    pub fn desktop_file(mut self, name: impl Into<String>) -> Self {
        self.starting.desktop_file = Some(name.into());
        self
    }

    /// The name or path of its icon, as its desktop file has it.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<String>) -> Self {
        self.starting.icon = Some(icon.into());
        self
    }

    /// What its windows call themselves: `StartupWMClass` in its desktop file.
    #[must_use]
    pub fn class(mut self, class: impl Into<String>) -> Self {
        self.starting.class = Some(class.into());
        self
    }

    /// Says what the user did that this is the answer to. Only needed when another thread was in
    /// between: see `Program::moment`.
    #[must_use]
    pub const fn answers(mut self, moment: Option<Moment>) -> Self {
        self.moment = moment;
        self
    }
}

struct Inner {
    id: String,
    is_used: AtomicBool,
    answers: Answers,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if !*self.is_used.get_mut() {
            self.answers.send(Answer::NotLaunched(std::mem::take(&mut self.id)));
        }
    }
}

/// Lets one program that is started with it come up in front. Any thread may use it. If the last copy
/// is dropped unused, the desktop hears that nothing will appear.
#[derive(Clone)]
pub struct LaunchToken(Arc<Inner>);

impl fmt::Debug for LaunchToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("LaunchToken").field(&self.0.id).finish()
    }
}

/// The same token, and not only one like it.
impl PartialEq for LaunchToken {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for LaunchToken {}

impl LaunchToken {
    pub(crate) fn new(id: String, answers: Answers) -> Self {
        Self(Arc::new(Inner { id, is_used: AtomicBool::new(false), answers }))
    }

    /// Gives it to a program, before that is started. If it then does not start, call `failed`.
    pub fn give_to(&self, command: &mut Command) {
        for name in VARIABLES {
            command.env(name, self.as_str());
        }
    }

    /// The token itself, to give in another way: D-Bus activation has a place for it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.is_used.store(true, Ordering::Relaxed);
        &self.0.id
    }

    /// The program did not start: the desktop is not to wait for it.
    pub fn failed(&self) {
        self.0.is_used.store(true, Ordering::Relaxed);
        self.0.answers.send(Answer::NotLaunched(self.0.id.clone()));
    }
}

/// The token that this process was started with, for one that hands over what the user wants to a program that runs already: give it to that, for
/// `Program::asked_by`. Such a process needs no display.
#[must_use]
pub fn given_token() -> Option<String> {
    VARIABLES.iter().find_map(|name| std::env::var(name).ok()).filter(|token| !token.is_empty())
}

/// Keeps the token that this program was started with from one it starts. Without a token of its
/// own, a program would take that for its own.
pub fn without_token(command: &mut Command) {
    for name in VARIABLES {
        command.env_remove(name);
    }
}
