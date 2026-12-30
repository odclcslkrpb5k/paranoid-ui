//! Telling the desktop that a program starts and has appeared (the startup notification protocol,
//! 0.1), so that it can show it and give the new window the keyboard.

use std::time::{Duration, Instant};

use x11rb::protocol::xproto::{Atom, ClientMessageEvent, ConnectionExt as _, EventMask};
use x11rb::rust_connection::RustConnection;

use crate::Error;

/// After this long, a program that never said it has appeared counts as if it had. GTK 3's.
const PATIENCE: Duration = Duration::from_secs(30);

/// The longest id believed. They are some 60 bytes.
const MAX_ID: usize = 1024;

/// What a message carries at a time.
const PIECE: usize = 20;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        _NET_STARTUP_INFO_BEGIN,
        _NET_STARTUP_INFO,
    }
}

/// What to tell the desktop about a program that is about to start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Starting {
    /// For people.
    pub name: String,
    /// The name of its desktop file, with `.desktop`, or a path to it.
    pub desktop_file: Option<String>,
    /// The name or path of its icon.
    pub icon: Option<String>,
    /// Its windows' `WM_CLASS`, for programs that do not know the protocol.
    pub class: Option<String>,
}

#[derive(Debug)]
pub(crate) struct Startups {
    atoms: Atoms,
    root: u32,
    screen: usize,
    /// Those announced and not known to have appeared.
    announced: Vec<(String, Instant)>,
    count: u64,
}

/// An id from another program, if it can be one.
pub(crate) fn checked(id: &str) -> Option<&str> {
    let is_plain = !id.is_empty() && id.len() <= MAX_ID && !id.chars().any(char::is_control);
    is_plain.then_some(id)
}

/// When the user did what a token of the startup notification protocol was made for, by the server's clock.
#[must_use]
pub fn time_of(id: &str) -> Option<u32> {
    let (_, time) = id.rsplit_once("_TIME")?;
    time.parse().ok().filter(|&time| time > 0)
}

/// A part of a message: a key, and its value in quotes.
fn part(message: &mut String, key: &str, value: &str) {
    message.push(' ');
    message.push_str(key);
    message.push_str("=\"");
    for c in value.chars().filter(|c| !c.is_control()) {
        if c == '"' || c == '\\' {
            message.push('\\');
        }
        message.push(c);
    }
    message.push('"');
}

impl Startups {
    pub(crate) fn new(
        connection: &RustConnection,
        root: u32,
        screen: usize,
    ) -> Result<Self, Error> {
        let atoms = Atoms::new(connection)?.reply()?;
        Ok(Self { atoms, root, screen, announced: Vec::new(), count: 0 })
    }

    /// Makes the id of a program that is about to start, for what the user did at `time`: 0 if
    /// nothing. With `starting`, everyone is told.
    pub(crate) fn begin(
        &mut self,
        connection: &RustConnection,
        window: u32,
        starting: Option<&Starting>,
        time: u32,
    ) -> Result<String, Error> {
        self.count = self.count.saturating_add(1);
        let host = rustix::system::uname().nodename().to_string_lossy().into_owned();
        let host: String = host.chars().filter(char::is_ascii_graphic).take(64).collect();
        let (process, count) = (std::process::id(), self.count);
        let id = format!("paranoid-ui-{process}-{host}-{count}_TIME{time}");
        if let Some(starting) = starting {
            let mut message = String::from("new:");
            part(&mut message, "ID", &id);
            part(&mut message, "NAME", &starting.name);
            part(&mut message, "SCREEN", &self.screen.to_string());
            part(&mut message, "TIMESTAMP", &time.to_string());
            let others = [
                ("DESKTOP", &starting.desktop_file),
                ("ICON", &starting.icon),
                ("WMCLASS", &starting.class),
            ];
            for (key, value) in others {
                if let Some(value) = value {
                    part(&mut message, key, value);
                }
            }
            self.tell(connection, window, message)?;
            let until = Instant::now().checked_add(PATIENCE).unwrap_or_else(Instant::now);
            self.announced.push((id.clone(), until));
        }
        Ok(id)
    }

    /// Tells everyone that a program we announced will not appear.
    pub(crate) fn cancel(
        &mut self,
        connection: &RustConnection,
        window: u32,
        id: &str,
    ) -> Result<(), Error> {
        let before = self.announced.len();
        self.announced.retain(|(known, _)| known != id);
        if self.announced.len() == before { Ok(()) } else { self.end(connection, window, id) }
    }

    /// Tells everyone that a program has appeared, or will not.
    pub(crate) fn end(
        &self,
        connection: &RustConnection,
        window: u32,
        id: &str,
    ) -> Result<(), Error> {
        let mut message = String::from("remove:");
        part(&mut message, "ID", id);
        self.tell(connection, window, message)
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        self.announced.iter().map(|&(_, until)| until).min()
    }

    pub(crate) fn expire(&mut self, connection: &RustConnection, window: u32) -> Result<(), Error> {
        let now = Instant::now();
        while let Some(at) = self.announced.iter().position(|&(_, until)| until <= now) {
            let (id, _) = self.announced.swap_remove(at);
            self.end(connection, window, &id)?;
        }
        Ok(())
    }

    /// Sends a message in pieces, with a NUL at its end.
    fn tell(&self, connection: &RustConnection, window: u32, message: String) -> Result<(), Error> {
        let mut bytes = message.into_bytes();
        bytes.push(0);
        let mut kind: Atom = self.atoms._NET_STARTUP_INFO_BEGIN;
        for piece in bytes.chunks(PIECE) {
            let mut data = [0; PIECE];
            for (to, from) in data.iter_mut().zip(piece) {
                *to = *from;
            }
            let event = ClientMessageEvent::new(8, window, kind, data);
            connection.send_event(false, self.root, EventMask::PROPERTY_CHANGE, event)?;
            kind = self.atoms._NET_STARTUP_INFO;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_says_when_the_user_asked() {
        assert_eq!(time_of("gimp-12-host-1_TIME345678"), Some(345_678));
        assert_eq!(time_of("a_TIME1_TIME22"), Some(22));
        for none in ["", "x", "x_TIME", "x_TIME0", "x_TIME-4", "x_TIME99999999999"] {
            assert_eq!(time_of(none), None, "{none:?}");
        }
    }

    #[test]
    fn what_cannot_be_an_id_is_none() {
        assert_eq!(checked("a b"), Some("a b"));
        let long = "a".repeat(MAX_ID + 1);
        for none in ["", "a\nb", "a\0", &long] {
            assert_eq!(checked(none), None);
        }
    }

    #[test]
    fn a_name_cannot_end_its_quotes() {
        let mut message = String::from("new:");
        part(&mut message, "NAME", "a\" ID=\"b\\\n");
        assert_eq!(message, r#"new: NAME="a\" ID=\"b\\""#);
    }
}
