//! Small text files that other programs read and write too.

use std::fs::{self, File, OpenOptions};
use std::io::{Error, ErrorKind, Read as _, Result, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

/// Reads a file of at most `max` bytes. A larger one is an error: what is cut must not be written back.
pub(crate) fn read(path: &Path, max: u64) -> Result<String> {
    // Opening a pipe would wait for its other end.
    if !fs::metadata(path)?.is_file() {
        return Err(Error::from(ErrorKind::InvalidInput));
    }
    let mut text = String::new();
    File::open(path)?.take(max.saturating_add(1)).read_to_string(&mut text)?;
    if u64::try_from(text.len()).is_ok_and(|length| length <= max) {
        Ok(text)
    } else {
        Err(Error::from(ErrorKind::FileTooLarge))
    }
}

/// Writes a file in one step, so that another program never sees half of it. A link stays one, and what
/// it leads to is replaced. A new file is for its owner only.
pub(crate) fn replace(path: &Path, text: &str) -> Result<()> {
    /// The number of the next temporary file: two threads may write at once.
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let real = path.canonicalize();
    let path = real.as_deref().unwrap_or(path);
    let folder = path.parent().ok_or(ErrorKind::InvalidInput)?;
    fs::create_dir_all(folder)?;
    let mode = fs::metadata(path).map_or(0o600, |meta| meta.permissions().mode());
    let number = NEXT.fetch_add(1, Ordering::Relaxed);
    let new = folder.join(format!(".paranoid-ui.{}.{number}", std::process::id()));
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&new)
        .and_then(|mut file| file.write_all(text.as_bytes()))
        .and_then(|()| fs::rename(&new, path));
    if written.is_err() {
        drop(fs::remove_file(&new));
    }
    written
}
