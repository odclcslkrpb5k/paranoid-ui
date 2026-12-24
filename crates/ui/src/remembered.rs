//! Which fonts fontconfig named the last time, so that a program need not wait for it to show its first
//! window. What is remembered is always checked afterwards (`Typefaces::check`), so nothing here has to
//! know when it is out of date. The files are in `~/.cache/paranoid-ui`, and may be deleted at any time.
//!
//! **What a program shows must not be found here.** It may be a password, and somebody may have cleared it
//! since. So the files depend on the fonts there are and the styles that are in use, and on nothing else: all
//! that fontconfig would use is written down, never what was needed.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::fonts::Choice;
use crate::store;

/// The first line. Another version of this format gets another, and another file name: programs of both versions
/// may be in use, and would write over each other's file at every start.
const HEAD: &str = "paranoid-ui fonts 2";
const NAME: &str = "paranoid-ui/fonts-2";
const HEAD_OF_LISTS: &str = "paranoid-ui fallbacks 1";
const NAME_OF_LISTS: &str = "fallbacks-1";

/// The file of the first version, and how it begins. It named characters that a program had shown.
const TELLTALE: &str = "fonts";
const HEAD_OF_TELLTALE: &[u8] = b"paranoid-ui fonts 1\n";

/// Bounds on the files. Each family has four entries of some 100 bytes. A font with Chinese lists its
/// characters in some 20 kB, and there may be hundreds of fonts.
const MAX_BYTES: u64 = 64 << 10;
const MAX_LISTS: u64 = 16 << 20;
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

/// A file name with these in it cannot be written down, and is asked for each time.
fn is_plain(path: &Path) -> bool {
    path.to_str().is_some_and(|path| !path.contains(char::is_control))
}

/// The file of this user. `None` without a home.
pub(crate) fn place() -> Option<PathBuf> {
    let get = |name| std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from);
    let folder = get("XDG_CACHE_HOME").or_else(|| Some(get("HOME")?.join(".cache")))?;
    folder.is_absolute().then(|| folder.join(NAME))
}

/// Removes the file beside this one that tells what was shown, if there is one. A program that was built with
/// that version makes it again. One of the same name with nothing of that in it stays.
pub(crate) fn remove_telltale(fonts: &Path) {
    let old = fonts.with_file_name(TELLTALE);
    // Opening a pipe would wait for its other end.
    if !std::fs::metadata(&old).is_ok_and(|meta| meta.is_file()) {
        return;
    }
    let mut start = [0; HEAD_OF_TELLTALE.len()];
    let read = std::fs::File::open(&old).and_then(|mut file| file.read_exact(&mut start));
    if read.is_ok() && start == HEAD_OF_TELLTALE {
        drop(std::fs::remove_file(old));
    }
}

impl Remembered {
    pub(crate) fn get(&self, pattern: &str) -> Option<&Named> {
        self.0.get(&key(pattern))
    }

    /// Remembers an answer, or with `None` that there is none.
    pub(crate) fn set(&mut self, pattern: &str, named: Option<Named>) {
        let key = key(pattern);
        let Some(named) = named.filter(|named| is_plain(&named.path)) else {
            self.0.remove(&key);
            return;
        };
        if self.0.len() >= MAX_ENTRIES && !self.0.contains_key(&key) {
            self.0.clear();
        }
        self.0.insert(key, named);
    }

    /// What the file says. A line that is not understood is passed over.
    pub(crate) fn read(file: &Path) -> Self {
        let text = store::read(file, MAX_BYTES).unwrap_or_default();
        let mut lines = text.lines();
        if lines.next() != Some(HEAD) {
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
        let mut text = format!("{HEAD}\n");
        for (key, Named { index, path }) in &self.0 {
            text.extend([format!("{key}\t{index}\t{}\n", path.display())]);
        }
        store::replace(file, &text)
    }
}

/// All fonts that fontconfig would use after the first, best first, by what was asked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Lists(BTreeMap<String, Vec<Arc<Choice>>>);

impl Lists {
    /// Beside the other file.
    pub(crate) fn place(fonts: &Path) -> PathBuf {
        fonts.with_file_name(NAME_OF_LISTS)
    }

    pub(crate) fn get(&self, pattern: &str) -> Vec<Choice> {
        let list = self.0.get(&key(pattern));
        list.map(|list| list.iter().map(|choice| Choice::clone(choice)).collect())
            .unwrap_or_default()
    }

    pub(crate) fn set(&mut self, pattern: &str, list: &[Choice]) {
        let key = key(pattern);
        if self.0.len() >= MAX_ENTRIES && !self.0.contains_key(&key) {
            self.0.clear();
        }
        let list = list.iter().filter(|choice| is_plain(&choice.path));
        self.0.insert(key, list.cloned().map(Arc::new).collect());
    }

    /// Each font is there once, and then for each question the numbers of its fonts: the four styles of a
    /// family have the same, in another order.
    pub(crate) fn read(file: &Path) -> Self {
        let text = store::read(file, MAX_LISTS).unwrap_or_default();
        let mut lines = text.lines();
        if lines.next() != Some(HEAD_OF_LISTS) {
            return Self::default();
        }
        let (mut fonts, mut lists) = (Vec::new(), BTreeMap::new());
        for line in lines {
            if let Some((key, numbers)) =
                line.strip_prefix("=\t").and_then(|rest| rest.split_once('\t'))
            {
                let list = numbers.split(' ').filter_map(|number| {
                    let font: &Option<Arc<Choice>> = fonts.get(number.parse::<usize>().ok()?)?;
                    font.clone()
                });
                if lists.len() < MAX_ENTRIES {
                    lists.insert(key.to_owned(), list.collect());
                }
            } else {
                // One that is damaged keeps its number.
                let font = Choice::parse(line).filter(|font| font.path.is_absolute());
                fonts.push(font.map(Arc::new));
            }
        }
        Self(lists)
    }

    pub(crate) fn write(&self, file: &Path) -> std::io::Result<()> {
        let all: BTreeSet<&Choice> = self.0.values().flatten().map(|font| &**font).collect();
        let mut text = format!("{HEAD_OF_LISTS}\n");
        for font in &all {
            text.extend([font.to_string(), String::from("\n")]);
        }
        let numbers: BTreeMap<&Choice, usize> = all.into_iter().zip(0..).collect();
        for (key, list) in &self.0 {
            let list = list.iter().filter_map(|font| numbers.get(&**font));
            let list: Vec<String> = list.map(ToString::to_string).collect();
            text.extend(["=\t", key, "\t", &list.join(" "), "\n"]);
        }
        store::replace(file, &text)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn a_file_that_tells_what_was_shown_is_removed_and_no_other() {
        let folder = std::env::temp_dir().join(format!("paranoid-ui-old-{}", std::process::id()));
        fs::create_dir(&folder).unwrap();
        let (now, old) = (folder.join("fonts-2"), folder.join("fonts"));
        remove_telltale(&now);
        for text in ["paranoid-ui fonts 2\na\t0\t/a\n", "paranoid-ui fonts 1", ""] {
            fs::write(&old, text).unwrap();
            remove_telltale(&now);
            assert_eq!(fs::read_to_string(&old).unwrap(), text);
        }
        // However much is in it.
        fs::write(&old, ["paranoid-ui fonts 1\n", &"x".repeat(1 << 20)].concat()).unwrap();
        remove_telltale(&now);
        assert!(!old.exists());
        fs::remove_dir_all(folder).unwrap();
    }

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
            ["", "other 1\na\t0\t/a\n", "paranoid-ui fonts 2\na\t0\na\tx\t/a\na\t0\tb\n\u{0}"]
        {
            fs::write(&file, text).unwrap();
            assert_eq!(Remembered::read(&file), Remembered::default(), "{text:?}");
        }
        fonts.set("Sans:weight=80", None);
        assert_eq!(fonts.get("Sans:weight=80"), None);
        for number in 0..=MAX_ENTRIES {
            fonts.set(&number.to_string(), named("/a"));
        }
        assert!(fonts.0.len() <= MAX_ENTRIES);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn lists_are_kept_in_their_order_and_damage_costs_only_what_it_hits() {
        let folder = std::env::temp_dir().join(format!("paranoid-ui-lists-{}", std::process::id()));
        let file = Lists::place(&folder.join("fonts"));
        assert_eq!(Lists::read(&file), Lists::default());
        let font = |line: &str| Choice::parse(line).unwrap();
        let a = font("0\t/a b.ttf\tFalse\t20-7e a0");
        let b = font("65537\t/b.ttc\tFalse\t4e00-9fff");
        let bad = font("0\t/c\u{1}\tFalse\t20");
        let mut lists = Lists::default();
        lists.set("Sans:weight=80", &[b.clone(), a.clone(), bad]);
        lists.set("Sans:weight=200", &[a.clone(), b.clone()]);
        lists.write(&file).unwrap();
        let read = Lists::read(&file);
        assert_eq!(read, lists);
        assert_eq!(read.get("Sans:weight=80"), [b.clone(), a.clone()]);
        assert_eq!(read.get("Serif"), []);
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text.matches("/b.ttc").count(), 1, "{text}");
        fs::write(&file, text.replace("0\t/a b.ttf", "x\t/a b.ttf")).unwrap();
        assert_eq!(Lists::read(&file).get("Sans:weight=200"), [b]);
        for text in ["", "other", "paranoid-ui fallbacks 1\n=\t\n=\tk\t0 9 x -1\n\t\t\t"] {
            fs::write(&file, text).unwrap();
            assert_eq!(Lists::read(&file).get("Sans:weight=80"), []);
        }
        for number in 0..=MAX_ENTRIES {
            lists.set(&number.to_string(), &[]);
        }
        assert!(lists.0.len() <= MAX_ENTRIES);
        fs::remove_dir_all(folder).unwrap();
    }
}
