//! Which fonts fontconfig named the last time, so that a program need not wait for it to show its first
//! window. What is remembered is always checked afterwards (`Typefaces::check`), so nothing here has to
//! know when it is out of date. The file is `~/.cache/paranoid-ui/fonts`, and may be deleted at any time.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

/// The first line. Another version of this format gets another.
const HEAD: &str = "paranoid-ui fonts 1";

/// Comes in a question before a character, and in no other.
pub(crate) const CHARACTER: &str = ":charset=";

/// Bounds on the file. Each family has four entries of some 100 bytes, and one for each character that
/// had a program look for another font.
const MAX_BYTES: u64 = 64 << 10;
const MAX_ENTRIES: usize = 200;

/// What the answers depend on beside the fonts and fontconfig's files.
const VARIABLES: [&str; 8] = [
    "FONTCONFIG_FILE",
    "FONTCONFIG_PATH",
    "FONTCONFIG_SYSROOT",
    "XDG_CONFIG_HOME",
    "FC_LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LANG",
];

/// A font by its file, and its number there.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Named {
    pub(crate) index: u32,
    pub(crate) path: PathBuf,
}

/// Answers by what was asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Remembered(BTreeMap<String, Named>);

/// Names a question: the pattern, with what else its answer depends on.
fn key(pattern: &str) -> String {
    let values = VARIABLES.map(|name| std::env::var(name).unwrap_or_default());
    // A field of a line: neither its end nor a tab may be in it.
    format!("{pattern};{}", values.join(";")).replace(char::is_control, " ")
}

/// The file of this user. `None` without a home.
pub(crate) fn place() -> Option<PathBuf> {
    let get = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let folder = get("XDG_CACHE_HOME").or_else(|| Some(get("HOME")?.join(".cache")))?;
    folder.is_absolute().then(|| folder.join("paranoid-ui/fonts"))
}

impl Remembered {
    pub(crate) fn get(&self, pattern: &str) -> Option<&Named> {
        self.0.get(&key(pattern))
    }

    /// Remembers an answer, or with `None` that there is none.
    pub(crate) fn set(&mut self, pattern: &str, named: Option<Named>) {
        // A file name with these in it cannot be written down, and is asked for each time.
        let is_plain =
            |path: &Path| path.to_str().is_some_and(|path| !path.contains(char::is_control));
        let key = key(pattern);
        let Some(named) = named.filter(|named| is_plain(&named.path)) else {
            self.0.remove(&key);
            return;
        };
        if self.0.len() >= MAX_ENTRIES && !self.0.contains_key(&key) {
            // Every start needs the others.
            self.0.retain(|key, _| !key.contains(CHARACTER));
        }
        if self.0.len() >= MAX_ENTRIES && !self.0.contains_key(&key) {
            self.0.clear();
        }
        self.0.insert(key, named);
    }

    /// What the file says. A line that is not understood is passed over.
    pub(crate) fn read(file: &Path) -> Self {
        let mut text = String::new();
        // Opening a pipe would wait for its other end.
        let is_file = fs::metadata(file).is_ok_and(|meta| meta.is_file());
        let read = is_file
            && fs::File::open(file)
                .is_ok_and(|file| file.take(MAX_BYTES).read_to_string(&mut text).is_ok());
        let mut lines = text.lines();
        if !read || lines.next() != Some(HEAD) {
            return Self::default();
        }
        let entry = |line: &str| {
            let mut fields = line.split('\t');
            let (key, index) = (fields.next()?, fields.next()?.parse().ok()?);
            let path = PathBuf::from(fields.next()?);
            path.is_absolute().then(|| (key.to_owned(), Named { index, path }))
        };
        Self(lines.filter_map(entry).take(MAX_ENTRIES).collect())
    }

    /// Writes the file in one step, so that another program never sees half of it.
    pub(crate) fn write(&self, file: &Path) -> std::io::Result<()> {
        let folder = file.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
        fs::create_dir_all(folder)?;
        let mut text = format!("{HEAD}\n");
        for (key, Named { index, path }) in &self.0 {
            text.extend([format!("{key}\t{index}\t{}\n", path.display())]);
        }
        let new = folder.join(format!("fonts.{}", std::process::id()));
        let written = fs::File::create(&new)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .and_then(|()| fs::rename(&new, file));
        if written.is_err() {
            drop(fs::remove_file(&new));
        }
        written
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_read_and_nonsense_is_nothing() {
        let folder = std::env::temp_dir().join(format!("paranoid-ui-fonts-{}", std::process::id()));
        let file = folder.join("deep/fonts");
        assert_eq!(Remembered::read(&file), Remembered::default());
        let mut fonts = Remembered::default();
        let named = |path: &str| Some(Named { index: 3, path: path.into() });
        fonts.set("Sans:weight=80", named("/a b/ü.ttf"));
        fonts.set("Sans:weight=200", named("/a\nb"));
        fonts.write(&file).unwrap();
        let read = Remembered::read(&file);
        assert_eq!(read, fonts);
        assert_eq!(read.get("Sans:weight=80"), named("/a b/ü.ttf").as_ref());
        assert_eq!(read.get("Sans:weight=200"), None, "it cannot be a line");
        assert_eq!(fs::read_dir(folder.join("deep")).unwrap().count(), 1, "nothing else is left");
        for text in
            ["", "other 1\na\t0\t/a\n", "paranoid-ui fonts 1\na\t0\na\tx\t/a\na\t0\tb\n\u{0}"]
        {
            fs::write(&file, text).unwrap();
            assert_eq!(Remembered::read(&file), Remembered::default(), "{text:?}");
        }
        for number in 0..=MAX_ENTRIES {
            fonts.set(&format!("Sans{CHARACTER}{number}"), named("/a"));
        }
        assert!(fonts.0.len() <= MAX_ENTRIES);
        assert!(fonts.get("Sans:weight=80").is_some(), "characters go first");
        fonts.set("Sans:weight=80", None);
        assert_eq!(fonts.get("Sans:weight=80"), None);
        for number in 0..=MAX_ENTRIES {
            fonts.set(&number.to_string(), named("/a"));
        }
        assert!(fonts.0.len() <= MAX_ENTRIES);
        fs::remove_dir_all(folder).unwrap();
    }
}
