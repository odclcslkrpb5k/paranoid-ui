//! What a recovery file looks like: a few lines, an empty one, and the text in UTF-8. Whoever has no program
//! for it can still open it in any editor.

use std::ffi::OsString;
use std::io;
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::Kept;
use crate::{Encoding, FileVersion, ReadError};

/// The first line. Another number would be another form.
const TITLE: &str = "Unsaved text, form 1";
/// The most the lines before the text may take: a path of the longest kind, and more.
const HEAD: usize = 16 << 10;

pub(super) fn to_bytes(kept: &Kept) -> Vec<u8> {
    let version = |of: FileVersion| format!("{:016x} {}", of.hash, of.length);
    let path = kept.path.as_deref().map(|path| escaped(path.as_os_str().as_bytes()));
    let head = format!(
        "{TITLE}\nfile: {}\nencoding: {}\nmade from: {}\ntext: {}\n\n",
        path.unwrap_or_default(),
        kept.encoding.name(),
        kept.over.map(version).unwrap_or_default(),
        version(FileVersion::of(kept.text.as_bytes())),
    );
    [head.as_bytes(), kept.text.as_bytes()].concat()
}

/// A path in one line: what is not a plain character of ASCII is `%` and two digits.
fn escaped(path: &[u8]) -> String {
    path.iter()
        .map(|byte| match byte {
            b'%' | ..=0x1f | 0x7f.. => format!("%{byte:02x}"),
            plain => char::from(*plain).to_string(),
        })
        .collect()
}

fn unescaped(path: &str) -> Option<PathBuf> {
    let mut parts = path.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let (digits, rest) = part.split_at_checked(2)?;
        bytes.push(u8::from_str_radix(digits, 16).ok()?);
        bytes.extend_from_slice(rest.as_bytes());
    }
    Some(OsString::from_vec(bytes).into())
}

fn version(of: &str) -> Option<FileVersion> {
    let (hash, length) = of.split_once(' ')?;
    Some(FileVersion { hash: u64::from_str_radix(hash, 16).ok()?, length: length.parse().ok()? })
}

/// `None` for what is not whole.
pub(super) fn parse(bytes: Vec<u8>) -> Option<Kept> {
    let mut all = String::from_utf8(bytes).ok()?;
    let (head, _) = all.split_once("\n\n")?;
    let mut lines = head.split('\n');
    if lines.next()? != TITLE {
        return None;
    }
    let mut line = |name: &str| lines.next()?.strip_prefix(name)?.strip_prefix(": ");
    let path = line("file")?;
    let path = if path.is_empty() { None } else { Some(unescaped(path)?) };
    let name = line("encoding")?;
    let encoding = Encoding::ALL.into_iter().find(|encoding| encoding.name() == name)?;
    let over = line("made from")?;
    let over = if over.is_empty() { None } else { Some(version(over)?) };
    let whole = version(line("text")?)?;
    let start = head.len().checked_add(2)?;
    let text = all.split_off(start);
    (FileVersion::of(text.as_bytes()) == whole).then_some(Kept { path, encoding, over, text })
}

/// `None` for what is not whole, or has a text of more than `most` bytes.
pub(super) fn read(path: &Path, most: usize) -> io::Result<Option<(Kept, SystemTime)>> {
    let bytes = match crate::bytes(path, most.saturating_add(HEAD)) {
        Ok(bytes) => bytes,
        Err(ReadError::Missing) => return Err(io::ErrorKind::NotFound.into()),
        Err(ReadError::Io(why)) => return Err(why),
        Err(ReadError::NotAFile | ReadError::TooLong { .. } | ReadError::NotText) => {
            return Ok(None);
        }
    };
    let written = path.metadata()?.modified()?;
    Ok(parse(bytes).filter(|kept| kept.text.len() <= most).map(|kept| (kept, written)))
}
