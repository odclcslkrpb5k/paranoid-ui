//! Pictures beside the file that is shown. A forme that was taken over may ask for any name, so what it gets is decided here for
//! every application: only pictures, only below one folder, and by no link.

use std::ffi::OsString;
use std::io::{self, Read as _};
use std::os::fd::OwnedFd;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use rustix::fs::{CWD, Mode, OFlags, ResolveFlags};

/// The most bytes of a picture.
const MOST: usize = 64 << 20;
/// The one name with a dot in front that is allowed: many projects have their pictures there.
const ALLOWED: &str = ".github";

/// Where a file's pictures may be: in its folder and below, or in all of its repository. Its clones are the same.
#[derive(Clone, Debug)]
pub struct Beside {
    folder: Arc<OwnedFd>,
    /// The way from there to the file's own folder.
    way: Vec<OsString>,
    has_root: bool,
}

impl Beside {
    /// For a file, and the folder of its repository if it is in one. The way to these may lead over links, as people keep projects
    /// behind one.
    ///
    /// # Errors
    /// When the folder cannot be opened, or the file is not below that of the repository.
    pub fn new(file: &Path, repository: Option<&Path>) -> io::Result<Self> {
        let own = file.canonicalize()?;
        let own = own.parent().ok_or(io::ErrorKind::IsADirectory)?;
        let root = repository.map(Path::canonicalize).transpose()?;
        let folder = root.as_deref().unwrap_or(own);
        let way = own.strip_prefix(folder).map_err(|_elsewhere| io::ErrorKind::InvalidInput)?;
        let flags = OFlags::PATH | OFlags::DIRECTORY | OFlags::CLOEXEC;
        Ok(Self {
            folder: Arc::new(rustix::fs::openat(CWD, folder, flags, Mode::empty())?),
            way: way.iter().map(OsString::from).collect(),
            has_root: root.is_some(),
        })
    }

    /// The picture of this name, as it is written in the file: `../images/logo.png`, with `%20` for a space, or `/logo.png` from the
    /// repository's root. `None` for all else, without a reason that a forme could be told. The folder may be on a network, so do it on a
    /// thread; `Chase::answer_from` does.
    #[must_use]
    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        self.read_most(name, MOST)
    }

    /// The same for a picture of at most so many bytes. With none left nothing is opened.
    pub(crate) fn read_most(&self, name: &str, most: usize) -> Option<Vec<u8>> {
        let most = most.min(MOST);
        let path = self.path(name).filter(|_| most > 0)?;
        // Without waiting for the other end of a pipe, and without any way but this one if the kernel is too old for it.
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOCTTY | OFlags::NONBLOCK;
        let how = ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_MAGICLINKS;
        let file = rustix::fs::openat2(&*self.folder, path, flags, Mode::empty(), how).ok()?;
        let file = std::fs::File::from(file);
        let limit = u64::try_from(most).ok()?;
        let about = file.metadata().ok()?;
        // One that is too long is not read at all: a forme could ask for it again and again, and keep the disk busy.
        if !about.is_file() || about.len() > limit {
            return None;
        }
        // It may grow meanwhile.
        let limit = limit.saturating_add(1);
        let mut bytes = Vec::new();
        file.take(limit).read_to_end(&mut bytes).ok()?;
        // By what was read, and not by another look at the file.
        (bytes.len() <= most && is_picture(&bytes)).then_some(bytes)
    }

    /// The path below the folder, worked out in the text alone.
    fn path(&self, name: &str) -> Option<PathBuf> {
        let name = name.split(['?', '#']).next()?;
        let name = without_escapes(name)?;
        let from_root = name.starts_with('/');
        if name.is_empty() || name.contains('\0') || from_root && !self.has_root {
            return None;
        }
        let mut path: Vec<OsString> = if from_root { Vec::new() } else { self.way.clone() };
        for part in Path::new(&name).components() {
            match part {
                Component::RootDir | Component::CurDir => {}
                // Above the folder there is nothing.
                Component::ParentDir => drop(path.pop()?),
                Component::Normal(part) => path.push(part.to_owned()),
                Component::Prefix(_) => return None,
            }
        }
        // The way to the file itself may have such names: that is where the user has it.
        let is_way = path.iter().zip(&self.way).take_while(|(part, way)| part == way).count();
        let is_hidden = |part: &OsString| {
            part.as_encoded_bytes().starts_with(b".") && part.to_str() != Some(ALLOWED)
        };
        let is_fine = !path.is_empty() && !path.iter().skip(is_way).any(is_hidden);
        is_fine.then(|| path.iter().collect())
    }
}

/// Whether this begins as a PNG, JPEG, GIF, WebP or SVG does. No more is looked at: this program is not locked in, and the forme, which
/// is, reads the picture itself.
fn is_picture(bytes: &[u8]) -> bool {
    /// What the formats say their files begin with.
    const BEGINNINGS: [&[u8]; 4] = [b"\x89PNG\r\n\x1a\n", b"\xff\xd8\xff", b"GIF87a", b"GIF89a"];
    let is_webp = bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP");
    BEGINNINGS.iter().any(|beginning| bytes.starts_with(beginning)) || is_webp || is_svg(bytes)
}

/// Whether the first element is `svg`, after what may come before it.
fn is_svg(bytes: &[u8]) -> bool {
    let mut rest = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    loop {
        rest = rest.trim_ascii_start();
        let after = if let Some(comment) = rest.strip_prefix(b"<!--") {
            after(comment, b"-->")
        } else if let Some(instruction) = rest.strip_prefix(b"<?") {
            after(instruction, b"?>")
        } else if let Some(kind) = rest.strip_prefix(b"<!DOCTYPE") {
            // It may have declarations of its own in brackets, which have `>` in them.
            let end = kind.iter().position(|byte| matches!(byte, b'>' | b'['));
            match end.and_then(|end| kind.split_at_checked(end)) {
                Some((_, own @ [b'[', ..])) => after(own, b"]").and_then(|own| after(own, b">")),
                Some((_, own)) => after(own, b">"),
                None => None,
            }
        } else {
            let name = rest.strip_prefix(b"<svg").and_then(<[u8]>::first);
            return name
                .is_some_and(|next| next.is_ascii_whitespace() || matches!(next, b'>' | b'/'));
        };
        match after {
            Some(after) => rest = after,
            None => return false,
        }
    }
}

/// What comes after the first of these.
fn after<'a>(bytes: &'a [u8], end: &[u8]) -> Option<&'a [u8]> {
    let place = bytes.windows(end.len()).position(|part| part == end)?;
    bytes.get(place.saturating_add(end.len())..)
}

/// Without the `%20` of an address. `None` if that is no text.
fn without_escapes(name: &str) -> Option<String> {
    let mut parts = name.split('%');
    let mut bytes = parts.next()?.as_bytes().to_vec();
    for part in parts {
        let digits = part.split_at_checked(2);
        let byte =
            digits.and_then(|(digits, rest)| Some((u8::from_str_radix(digits, 16).ok()?, rest)));
        // A `%` that is none is one, as in browsers.
        let (byte, rest) = byte.unwrap_or((b'%', part));
        bytes.push(byte);
        bytes.extend_from_slice(rest.as_bytes());
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::symlink;

    use super::*;

    const SVG: &[u8] = b"<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'/>";

    #[test]
    fn a_picture_is_known_by_its_beginning() {
        let good: [&[u8]; 10] = [
            b"RIFF\x10\0\0\0WEBPVP8 ",
            b"\x89PNG\r\n\x1a\nrest",
            b"\xff\xd8\xff\xe0",
            b"GIF89a",
            b"<svg/>",
            b"\xef\xbb\xbf \n<svg viewBox=''>",
            b"<?xml version='1.0'?><!-- a > b --><svg>",
            b"<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\"><svg>",
            b"<!DOCTYPE svg [<!ENTITY a \"b\">]>\n<svg\t>",
            b"<!-- one --><!-- two --><svg>",
        ];
        for bytes in good {
            assert!(is_picture(bytes), "{}", String::from_utf8_lossy(bytes));
        }
        let bad: [&[u8]; 12] = [
            b"RIFF\x10\0\0\0WAVE",
            b"RIFF",
            b"",
            b"\x89PN",
            b"password <svg>",
            b"<html><svg>",
            b"<svgs>",
            b"<svg",
            b"<!-- <svg>",
            b"<?xml <svg>",
            b"<!DOCTYPE [<svg>",
            b"<!DOCTYPE",
        ];
        for bytes in bad {
            assert!(!is_picture(bytes), "{}", String::from_utf8_lossy(bytes));
        }
    }

    #[test]
    fn only_pictures_below_the_folder_are_given() {
        let all = std::env::temp_dir().join(format!("paranoid-beside-{}", std::process::id()));
        drop(fs::remove_dir_all(&all));
        let root = all.join("project");
        for folder in ["docs/a b", "images", ".github", ".git", "docs/.hidden"] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        let pictures = [
            "docs/a.svg",
            "docs/a b/c.svg",
            "images/logo.svg",
            ".github/splash.svg",
            ".git/x.svg",
            "docs/.hidden/x.svg",
            "docs/.env",
            "docs/100%.svg",
        ];
        for picture in pictures {
            fs::write(root.join(picture), SVG).unwrap();
        }
        fs::write(all.join("outside.svg"), SVG).unwrap();
        fs::write(root.join("docs/secret.svg"), "password").unwrap();
        fs::write(root.join("docs/README.md"), "text").unwrap();
        symlink(all.join("outside.svg"), root.join("docs/link.svg")).unwrap();
        symlink("a.svg", root.join("docs/near.svg")).unwrap();
        symlink(&all, root.join("docs/out")).unwrap();
        let pipe = root.join("docs/pipe.svg");
        rustix::fs::mknodat(CWD, &pipe, rustix::fs::FileType::Fifo, 0o600.into(), 0).unwrap();
        // The way to the project may be a link.
        symlink(&root, all.join("shortcut")).unwrap();
        let file = all.join("shortcut/docs/README.md");
        let beside = Beside::new(&file, Some(&all.join("shortcut"))).unwrap();
        let good = [
            "a.svg",
            "./a.svg",
            "a%20b/c.svg",
            "a b/c.svg?raw=true#top",
            "../images/logo.svg",
            "/images/logo.svg",
            "../.github/splash.svg",
            "100%.svg",
        ];
        for name in good {
            assert_eq!(beside.read(name).as_deref(), Some(SVG), "{name}");
        }
        let bad = [
            "",
            ".",
            "..",
            "/",
            "no.svg",
            "secret.svg",
            "README.md",
            ".env",
            "%2eenv",
            "../.git/x.svg",
            ".hidden/x.svg",
            "../../outside.svg",
            "%2e%2e/%2e%2e/outside.svg",
            "link.svg",
            "near.svg",
            "out/outside.svg",
            "pipe.svg",
            "a.svg%00",
            "/etc/passwd",
        ];
        for name in bad {
            assert_eq!(beside.read(name), None, "{name}");
        }
        // No more than there is room for, and with none not a look.
        assert!(beside.read_most("a.svg", SVG.len()).is_some());
        assert_eq!(beside.read_most("a.svg", SVG.len() - 1), None);
        assert_eq!(beside.read_most("a.svg", 0), None);
        // Without a repository the file's own folder is all there is.
        let beside = Beside::new(&file, None).unwrap();
        assert!(beside.read("a.svg").is_some() && beside.read("a b/c.svg").is_some());
        for name in ["../images/logo.svg", "/images/logo.svg", "/a.svg"] {
            assert_eq!(beside.read(name), None, "{name}");
        }
        assert!(Beside::new(&file, Some(&root.join("images"))).is_err());
        fs::remove_dir_all(&all).unwrap();
    }
}
