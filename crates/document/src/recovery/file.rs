//! What a recovery file looks like: a few lines, an empty one, and the text in UTF-8. Whoever has no program
//! for it can still open it in any editor. What changed since is in a file beside it: `changes`.

use std::ffi::OsString;
use std::fmt::Display;
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::{About, Kept};
use crate::encoding::{Encoded, Stopped};
use crate::{Encoding, FileVersion, ReadError};

/// The first line. Another number would be another form.
const TITLE: &str = "Unsaved text, form 1";
/// The most the lines before the text may take: a path of the longest kind, and more.
const HEAD: usize = 16 << 10;

/// Where the version of the text is, which is known only when all of it was written: as long for any text.
fn line_of(version: FileVersion) -> String {
    format!("{:016x} {:020}", version.hash, version.length)
}

/// Writes a copy with this name, and says how long its text is.
pub(super) fn write(
    to: &mut (impl Write + Seek),
    about: &About,
    text: &dyn Display,
    id: &str,
) -> io::Result<u64> {
    let version = |of: FileVersion| format!("{:016x} {}", of.hash, of.length);
    let path = about.path.as_deref().map(|path| escaped(path.as_os_str().as_bytes()));
    let head = format!(
        "{TITLE}\nfile: {}\nencoding: {}\nmade from: {}\ntext: ",
        path.unwrap_or_default(),
        about.encoding.name(),
        about.over.map(version).unwrap_or_default(),
    );
    to.write_all(head.as_bytes())?;
    let place = to.stream_position()?;
    to.write_all(format!("{}\ncopy: {id}\n\n", line_of(FileVersion::EMPTY)).as_bytes())?;
    let mut version = FileVersion::EMPTY;
    let text = Encoded { text, encoding: Encoding::Utf8 };
    let written = text.each(&mut |bytes| {
        version.add(bytes);
        to.write_all(bytes)
    });
    written.map_err(|why| match why {
        Stopped::Io(why) => why,
        Stopped::Lacks(what) => io::Error::other(what),
    })?;
    to.seek(SeekFrom::Start(place))?;
    to.write_all(line_of(version).as_bytes())?;
    to.flush()?;
    Ok(version.length)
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

/// The copy, and its name if it has one. `None` for what is not whole.
pub(super) fn parse(bytes: Vec<u8>) -> Option<(Kept, Option<String>)> {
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
    // Before there were changes beside it, it had none.
    let id = line("copy").map(str::to_owned);
    let start = head.len().checked_add(2)?;
    // In its place, for it may be long.
    all.drain(..start);
    let is_whole = FileVersion::of(all.as_bytes()) == whole;
    is_whole.then_some((Kept { path, encoding, over, text: all }, id))
}

/// `None` for what is not whole, or has a text of more than `most` bytes. `changes` is the file with what came after.
pub(super) fn read(
    path: &Path,
    changes: &Path,
    most: usize,
) -> io::Result<Option<(Kept, SystemTime)>> {
    let Some(all) = bytes(path, most.saturating_add(HEAD))? else { return Ok(None) };
    let mut written = path.metadata()?.modified()?;
    let Some((mut kept, id)) = parse(all) else { return Ok(None) };
    if let Some(id) = id {
        // It is never longer than the text that it belongs to.
        match bytes(changes, most) {
            Ok(Some(file)) => {
                let Some(text) = super::changes::applied(kept.text, &id, &file) else {
                    return Ok(None);
                };
                kept.text = text;
                written = written.max(changes.metadata()?.modified()?);
            }
            Ok(None) => return Ok(None),
            Err(why) if why.kind() == io::ErrorKind::NotFound => {}
            Err(why) => return Err(why),
        }
    }
    Ok(Some((kept, written)).filter(|(kept, _)| kept.text.len() <= most))
}

fn bytes(path: &Path, most: usize) -> io::Result<Option<Vec<u8>>> {
    match crate::bytes(path, most) {
        Ok((bytes, _)) => Ok(Some(bytes)),
        Err(ReadError::Missing) => Err(io::ErrorKind::NotFound.into()),
        Err(ReadError::Io(why)) => Err(why),
        Err(ReadError::NotAFile | ReadError::TooLong { .. } | ReadError::NotText) => Ok(None),
    }
}
