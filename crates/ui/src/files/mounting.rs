//! What the dialog does with drives: lists them among the places, and mounts one that is clicked.

use std::sync::Arc;

use super::drives::{Drive, DriveNews, Drives, Password};
use super::records::Place;
use super::{FileDialog, FileEvent, Step};
use crate::program::{Program, Window, WindowId};
use crate::tree::{Id, UiError};
use crate::widget::{Button, Entry, Label, Row, Toggle};

/// A drive that is on its way.
#[derive(Debug)]
struct Mounting {
    number: u64,
    volume: String,
    name: String,
    /// What was asked last when it was clicked: whoever went elsewhere meanwhile stays there.
    asked: u64,
}

/// The window that asks for a password.
#[derive(Debug)]
struct Asking<M> {
    mounting: u64,
    window: WindowId,
    password: Id<Entry<M>>,
    keep: Option<Id<Toggle<M>>>,
}

/// What the dialog knows of drives.
pub(super) struct Mounts<M> {
    service: Option<Drives>,
    drives: Arc<Vec<Drive>>,
    /// The number of the next one.
    next: u64,
    under_way: Vec<Mounting>,
    asking: Option<Asking<M>>,
}

impl<M> Default for Mounts<M> {
    fn default() -> Self {
        let (drives, under_way) = (Arc::default(), Vec::new());
        Self { service: None, drives, next: 0, under_way, asking: None }
    }
}

/// The places with the drives among them: after the disks, before the bookmarks. Each once.
pub(super) fn with_drives(places: &[Place], drives: &[Drive]) -> Vec<Place> {
    let mut all = places.to_vec();
    let is_bookmark = |place: &Place| matches!(place, Place::Folder { is_bookmark: true, .. });
    let mut at = all.iter().position(is_bookmark).unwrap_or(all.len());
    for drive in drives {
        let label = drive.name.clone();
        let place = match &drive.root {
            Some(root) => {
                let is_it =
                    |place: &Place| matches!(place, Place::Folder { path, .. } if path == root);
                if all.iter().any(is_it) {
                    continue;
                }
                Place::Folder { label, path: root.clone(), is_bookmark: false }
            }
            None => Place::Drive { label, volume: drive.volume.clone() },
        };
        all.insert(at, place);
        at = at.saturating_add(1);
    }
    all
}

impl<M: Clone + Send + 'static> FileDialog<M> {
    /// Hears of the drives from now on, if the desktop has a service for them.
    pub(super) fn watch_drives(&mut self, program: &Program<M>, with_recent: bool) {
        let Some(address) = self.records.bus.clone() else {
            return;
        };
        let (proxy, wrap, dialog) = (program.proxy(), Arc::clone(&self.wrap), self.number);
        let records = Arc::clone(&self.records);
        let tell = move |news| {
            let step = match news {
                // What the kernel says has changed as well.
                DriveNews::List(drives) => {
                    Step::Drives(Arc::new(records.places(with_recent)), Arc::new(drives))
                }
                news @ (DriveNews::Password { .. }
                | DriveNews::Unasked(_)
                | DriveNews::Ended { .. }) => Step::Drive(news),
            };
            proxy.send(wrap(FileEvent { dialog, step })).is_ok()
        };
        // Without a thread there are the disks that are mounted.
        self.mounts.service = Drives::watch(address, tell).ok();
    }

    pub(super) fn known_drives(&self) -> &[Drive] {
        &self.mounts.drives
    }

    #[cfg(test)]
    pub(super) const fn mounts_done(&self) -> bool {
        self.mounts.under_way.is_empty()
    }

    pub(super) fn set_drives(&mut self, drives: Arc<Vec<Drive>>) {
        self.mounts.drives = drives;
    }

    /// Mounts a drive, to go to it then.
    pub(super) fn mount(
        &mut self,
        program: &mut Program<M>,
        volume: String,
        name: String,
    ) -> Result<(), UiError> {
        self.leave(program, &format!("Opening {name} ..."))?;
        // What is still being looked for is not wanted any more.
        self.asked = self.asked.saturating_add(1);
        let (asked, mounts) = (self.asked, &mut self.mounts);
        if let Some(mounting) = mounts.under_way.iter_mut().find(|other| other.volume == volume) {
            mounting.asked = asked;
            return Ok(());
        }
        let number = mounts.next;
        mounts.next = number.saturating_add(1);
        if let Some(service) = &mounts.service {
            service.mount(number, volume.clone());
            mounts.under_way.push(Mounting { number, volume, name, asked });
        }
        Ok(())
    }

    pub(super) fn drive_news(
        &mut self,
        program: &mut Program<M>,
        news: DriveNews,
    ) -> Result<(), UiError> {
        match news {
            DriveNews::Password { mounting, can_keep } => {
                self.ask_for_password(program, mounting, can_keep)
            }
            DriveNews::Unasked(mounting) => {
                self.stop_asking(program, mounting);
                Ok(())
            }
            DriveNews::Ended { mounting, end } => {
                self.stop_asking(program, mounting);
                let under_way = &mut self.mounts.under_way;
                let Some(at) = under_way.iter().position(|other| other.number == mounting) else {
                    return Ok(());
                };
                let done = under_way.remove(at);
                let is_wanted = done.asked == self.asked;
                match end {
                    Ok(root) if is_wanted => self.read(program, root),
                    Ok(_) => Ok(()),
                    Err(why) if why.is_empty() && !is_wanted => Ok(()),
                    Err(why) => {
                        let Some(ui) = program.window(self.window) else {
                            return Ok(());
                        };
                        let name = done.name;
                        let text = if why.is_empty() { why } else { format!("{name}: {why}") };
                        ui.set_text(self.handles.status, &text)
                    }
                }
            }
            DriveNews::List(_) => Ok(()),
        }
    }

    /// Its window is closed without an answer: whoever asked does not wait for one.
    fn stop_asking(&mut self, program: &mut Program<M>, mounting: u64) {
        if let Some(asking) = self.mounts.asking.take_if(|asking| asking.mounting == mounting) {
            program.close(asking.window);
        }
    }

    fn ask_for_password(
        &mut self,
        program: &mut Program<M>,
        mounting: u64,
        can_keep: bool,
    ) -> Result<(), UiError> {
        let drive = self.mounts.under_way.iter().find(|other| other.number == mounting);
        let Some(name) = drive.map(|drive| drive.name.clone()) else {
            return Ok(());
        };
        if self.mounts.asking.is_some() {
            // One question at a time. This one can be clicked again.
            self.reply(mounting, None);
            return Ok(());
        }
        let event = |step| (self.wrap)(FileEvent { dialog: self.number, step });
        let window = Window::new("Unlock Drive").follows(self.window).modal().fixed();
        let window = window.on_closed(event(Step::Locked(mounting)));
        let opened = program.open(window, |ui| {
            // In our words: what is said in the service's was chosen by whoever formatted the drive.
            let text = format!("\u{201c}{name}\u{201d} is encrypted.");
            ui.add(ui.root(), Label::new(text))?;
            let row = ui.add(ui.root(), Row::new())?;
            let label = ui.add(row, Label::new("Password:").letter('p'))?;
            let password = ui.add_expanding(row, Entry::new().secret())?;
            ui.set_label_for(label, password)?;
            let keep = Toggle::check("Remember it").letter('r');
            let keep = if can_keep { Some(ui.add(ui.root(), keep)?) } else { None };
            let row = ui.add(ui.root(), Row::new())?;
            ui.add_expanding(row, Label::default())?;
            // Closing says that there is none.
            ui.add(row, Button::new("Cancel", event(Step::Move(0))).closes())?;
            let unlock = Button::new("Unlock", event(Step::Unlock(mounting))).closes();
            let unlock = ui.add(row, unlock)?;
            ui.set_default(unlock)?;
            ui.focus(password)?;
            Ok((password, keep))
        })?;
        match opened {
            Some((window, (password, keep))) => {
                self.mounts.asking = Some(Asking { mounting, window, password, keep });
            }
            None => self.reply(mounting, None),
        }
        Ok(())
    }

    /// The user has given a password. Its window closes only after this.
    pub(super) fn unlock(
        &mut self,
        program: &mut Program<M>,
        mounting: u64,
    ) -> Result<(), UiError> {
        let asking = self.mounts.asking.take_if(|asking| asking.mounting == mounting);
        let Some((asking, ui)) = asking.and_then(|a| program.window(a.window).map(|ui| (a, ui)))
        else {
            return Ok(());
        };
        let is_kept = match asking.keep {
            Some(keep) => ui.get(keep)?.is_on(),
            None => false,
        };
        let text = ui.get(asking.password)?.text().to_owned();
        self.reply(mounting, Some(Password { text, is_kept }));
        Ok(())
    }

    /// The window for a password has closed. Without an answer, there is none.
    pub(super) fn locked(&mut self, mounting: u64) {
        if self.mounts.asking.take_if(|asking| asking.mounting == mounting).is_some() {
            self.reply(mounting, None);
        }
    }

    fn reply(&self, mounting: u64, password: Option<Password>) {
        if let Some(service) = &self.mounts.service {
            service.reply(mounting, password);
        }
    }
}
