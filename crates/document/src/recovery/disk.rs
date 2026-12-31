//! What of a document is on the disk, and what has to be written to have it there as it is now.

use std::fmt;
use std::fs::File;
use std::io::{self, BufWriter, ErrorKind};
use std::os::unix::fs::FileExt as _;
use std::time::SystemTime;

use rustix::fs::{Mode, OFlags};

use super::{About, KeptText, Slot, changes, file};
use crate::version::ROOM;

/// So many changes are kept beside a whole copy: then to find them all again takes no time to speak of.
const MOST_CHANGES: usize = 4096;

/// A document as it is to be on the disk.
pub(super) struct Copy {
    pub(super) about: About,
    pub(super) text: Box<dyn KeptText>,
}

/// The whole copy that was written last, and what has been written since.
struct Last {
    /// What all of that comes to.
    copy: Copy,
    id: String,
    /// The bytes of the whole copy, and of the text now.
    whole: u64,
    length: u64,
    /// The file of the changes, if there is one yet, and where it ends.
    file: Option<File>,
    end: u64,
    records: usize,
    changes: usize,
}

/// A document's part of the disk.
pub(super) struct Disk<'a> {
    pub(super) slot: &'a Slot,
    /// A text shorter than this is always written as a whole.
    small: u64,
    last: Option<Last>,
}

impl fmt::Debug for Disk<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Disk").field("slot", &self.slot).finish_non_exhaustive()
    }
}

/// What is to be added to the changes.
struct More {
    record: Vec<u8>,
    length: u64,
    changes: usize,
}

impl Last {
    /// What to write for this copy, if less will do than all of it.
    fn more(&self, copy: &Copy, small: u64) -> Option<More> {
        if self.copy.about != copy.about || self.whole < small {
            return None;
        }
        let changes = copy.text.changes_since(&*self.copy.text)?;
        let length = changes::length_after(self.length, &changes)?;
        let count = self.changes.checked_add(changes.len())?;
        let record = if changes.is_empty() {
            Vec::new()
        } else {
            changes::record(&self.id, self.records, &changes, length)
        };
        let end = self.end.checked_add(u64::try_from(record.len()).ok()?)?;
        // Then a whole one is as good, and the disk never has more than twice the text.
        (count <= MOST_CHANGES && end <= self.whole).then_some(More {
            record,
            length,
            changes: count,
        })
    }

    fn add(&mut self, slot: &Slot, more: &More) -> io::Result<()> {
        if more.record.is_empty() {
            return Ok(());
        }
        let file = if let Some(file) = &self.file {
            file
        } else {
            let file = slot.create(&slot.changes_name())?;
            let head = changes::head(&self.id);
            file.write_all_at(head.as_bytes(), 0)?;
            self.end = u64::try_from(head.len()).unwrap_or(u64::MAX);
            slot.sync();
            self.file.insert(file)
        };
        // What was cut short the last time goes.
        file.set_len(self.end)?;
        file.write_all_at(&more.record, self.end)?;
        file.sync_data()?;
        let length = u64::try_from(more.record.len()).unwrap_or(u64::MAX);
        self.end = self.end.saturating_add(length);
        self.records = self.records.saturating_add(1);
        (self.length, self.changes) = (more.length, more.changes);
        Ok(())
    }
}

impl<'a> Disk<'a> {
    pub(super) const fn new(slot: &'a Slot, small: u64) -> Self {
        Self { slot, small, last: None }
    }

    /// When this comes back the text is there, whatever happens. If not, what was there is, and the copy comes back too, to be tried again.
    pub(super) fn write(&mut self, copy: Copy) -> Result<(), (io::Error, Copy)> {
        if let Some(last) = &mut self.last
            && let Some(more) = last.more(&copy, self.small)
        {
            if let Err(why) = last.add(self.slot, &more) {
                // A full disk may have room for a little again. With anything else the file may be no good.
                if !matches!(why.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded) {
                    self.last = None;
                }
                return Err((why, copy));
            }
            last.copy = copy;
            return Ok(());
        }
        let id = id();
        match self.write_whole(&copy, &id) {
            Ok(whole) => {
                self.last = Some(Last {
                    copy,
                    id,
                    whole,
                    length: whole,
                    file: None,
                    end: 0,
                    records: 0,
                    changes: 0,
                });
                Ok(())
            }
            Err(why) => Err((why, copy)),
        }
    }

    fn write_whole(&self, copy: &Copy, id: &str) -> io::Result<u64> {
        let slot = self.slot;
        let write = || -> io::Result<u64> {
            let mut new = BufWriter::with_capacity(ROOM, slot.create(&slot.new_name())?);
            let length = file::write(&mut new, &copy.about, copy.text.text(), id)?;
            new.into_inner().map_err(io::IntoInnerError::into_error)?.sync_all()?;
            Ok(length)
        };
        let written = write();
        if written.is_err() {
            // It may have failed for want of room.
            slot.remove_name(&slot.new_name())?;
        }
        let length = written?;
        slot.rename(&slot.new_name(), &slot.text_name())?;
        slot.sync();
        // They are of the copy before, and this one's name is not in them. So it does no harm if they stay.
        let _best_effort = slot.remove_name(&slot.changes_name());
        Ok(length)
    }

    pub(super) fn clear(&mut self) -> io::Result<()> {
        self.last = None;
        self.slot.clear()
    }
}

/// A name for a copy, which none before it had: changes are only ever put into the text that they were made to.
fn id() -> String {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    format!("{:x}", now.as_nanos())
}

impl Slot {
    /// A new file for this user's eyes only, in the place of one of ours.
    fn create(&self, name: &str) -> io::Result<File> {
        let flags = OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW;
        self.remove_name(name)?;
        let mode = Mode::from_raw_mode(0o600);
        Ok(File::from(rustix::fs::openat(&self.folder, name, flags | OFlags::CLOEXEC, mode)?))
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        Ok(rustix::fs::renameat(&self.folder, from, &self.folder, to)?)
    }

    /// The names, too, if the file system can.
    fn sync(&self) {
        let _best_effort = rustix::fs::fsync(&self.folder);
    }
}
