//! Saving: what is replaced, what is not, and what of the file stays.

use std::fs::{self, Permissions};
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};

use paranoid_ui_document::{Document, Encoding, InPlace, Over, ReadError, SaveError};
use rustix::fs::{XattrFlags, getxattr, setxattr};

/// The most bytes of a file here.
const MOST: usize = 1 << 20;

/// An empty folder that is gone after the test.
struct Folder(PathBuf);

impl Folder {
    #[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
    fn new(name: &str) -> Self {
        // Beside the program, as the usual place for such things may keep no attributes.
        let folder = std::env::current_exe()
            .unwrap()
            .with_file_name(format!("save-{name}-{}", std::process::id()));
        drop(fs::remove_dir_all(&folder));
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    #[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
    fn file(&self, text: &str) -> PathBuf {
        let path = self.0.join("a.txt");
        fs::write(&path, text).unwrap();
        path
    }

    #[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
    fn names(&self) -> Vec<String> {
        let names = fs::read_dir(&self.0).unwrap().map(|entry| entry.unwrap().file_name());
        let mut names: Vec<_> = names.map(|name| name.to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

#[test]
fn a_save_replaces_the_file_and_the_next_one_that() {
    let folder = Folder::new("replaces");
    let path = folder.file("one\r\ntwo\n");
    let (document, text) = Document::open(&path, MOST).unwrap();
    assert_eq!(
        (text.text.as_str(), text.encoding, text.is_guess),
        ("one\r\ntwo\n", Encoding::Utf8, false)
    );
    let old = fs::metadata(&path).unwrap().ino();
    let saved = document.save("1", text.encoding, Over::Version(text.version)).unwrap();
    assert_eq!(saved.in_place, None);
    assert_ne!(fs::metadata(&path).unwrap().ino(), old);
    let saved = document.save("12", text.encoding, Over::Version(saved.version)).unwrap();
    assert_eq!(read(&path), "12");
    // To nothing, and from it.
    let saved = document.save("", text.encoding, Over::Version(saved.version)).unwrap();
    document.save("3", text.encoding, Over::Version(saved.version)).unwrap();
    assert_eq!(read(&path), "3");
    assert_eq!(folder.names(), ["a.txt"]);
}

#[test]
fn what_somebody_else_wrote_is_not_replaced() {
    let folder = Folder::new("changed");
    let path = folder.file("one");
    let (document, text) = Document::open(&path, MOST).unwrap();
    // As long as before, and longer, which is not read to its end.
    for other in ["two", "three"] {
        fs::write(&path, other).unwrap();
        let refused = document.save("mine", text.encoding, Over::Version(text.version));
        assert!(matches!(refused, Err(SaveError::Changed)));
        assert_eq!(read(&path), other);
    }
    // The same again is no change, whenever it was written.
    fs::write(&path, "one").unwrap();
    document.save("mine", text.encoding, Over::Version(text.version)).unwrap();
    // The user was asked.
    fs::write(&path, "theirs").unwrap();
    document.save("mine", text.encoding, Over::Whatever).unwrap();
    assert_eq!(read(&path), "mine");
    fs::remove_file(&path).unwrap();
    let refused = document.save("mine", text.encoding, Over::Version(text.version));
    assert!(matches!(refused, Err(SaveError::Gone)));
    assert_eq!(folder.names(), [""; 0]);
}

#[test]
fn a_new_file_replaces_none() {
    let folder = Folder::new("new");
    let path = folder.0.join("a.txt");
    let document = Document::at(&path, MOST);
    document.save("one", Encoding::Utf8, Over::Nothing).unwrap();
    assert!(matches!(document.save("two", Encoding::Utf8, Over::Nothing), Err(SaveError::Exists)));
    assert_eq!(read(&path), "one");
    // As any new file of this user's.
    fs::write(folder.0.join("b.txt"), "").unwrap();
    let mode = |name| fs::metadata(folder.0.join(name)).unwrap().mode();
    assert_eq!(mode("a.txt"), mode("b.txt"));
    let nowhere = Document::at(folder.0.join("no/a.txt"), MOST);
    assert!(matches!(nowhere.save("", Encoding::Utf8, Over::Nothing), Err(SaveError::Io(_))));
}

#[test]
fn permissions_and_attributes_stay() {
    let folder = Folder::new("permissions");
    let path = folder.file("#!/bin/sh");
    for mode in [0o755, 0o640, 0o600] {
        fs::set_permissions(&path, Permissions::from_mode(mode)).unwrap();
        // A file system without attributes has none to lose.
        let has_attributes = setxattr(&path, "user.note", b"kept", XattrFlags::empty()).is_ok();
        let (document, text) = Document::open(&path, MOST).unwrap();
        document.save("new", text.encoding, Over::Version(text.version)).unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o7777, mode);
        if has_attributes {
            let mut value = [0; 8];
            assert_eq!(getxattr(&path, "user.note", &mut value).unwrap(), 4);
            assert_eq!(value[..4], *b"kept");
        }
    }
}

#[test]
fn a_link_stays_one_and_its_file_is_saved() {
    let folder = Folder::new("link");
    let path = folder.file("one");
    let link = folder.0.join("link");
    symlink("a.txt", &link).unwrap();
    let (document, text) = Document::open(&link, MOST).unwrap();
    document.save("two", text.encoding, Over::Version(text.version)).unwrap();
    assert_eq!(read(&path), "two");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    // One that leads nowhere is no place for a file.
    fs::remove_file(&path).unwrap();
    assert!(matches!(document.save("x", text.encoding, Over::Whatever), Err(SaveError::NotAFile)));
}

#[test]
fn a_file_with_two_names_keeps_both() {
    let folder = Folder::new("names");
    let path = folder.file("a long text");
    let other = folder.0.join("other");
    fs::hard_link(&path, &other).unwrap();
    let (document, text) = Document::open(&path, MOST).unwrap();
    let saved = document.save("short", text.encoding, Over::Version(text.version)).unwrap();
    assert_eq!(saved.in_place, Some(InPlace::OtherNames));
    assert_eq!((read(&path), read(&other)), ("short".into(), "short".into()));
}

#[test]
fn a_character_the_encoding_lacks_is_named_and_nothing_written() {
    let folder = Folder::new("lacks");
    let path = folder.0.join("a.txt");
    fs::write(&path, b"caf\xe9").unwrap();
    let (document, text) = Document::open(&path, MOST).unwrap();
    assert_eq!(
        (text.text.as_str(), text.encoding, text.is_guess),
        ("café", Encoding::Windows1252, true)
    );
    let refused = document.save("café 日", text.encoding, Over::Version(text.version));
    let Err(SaveError::Unencodable(what)) = refused else { panic!("saved") };
    assert_eq!((what.character, what.at), ('日', 6));
    assert_eq!(fs::read(&path).unwrap(), b"caf\xe9");
    document.save("cafés", text.encoding, Over::Version(text.version)).unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"caf\xe9s");
}

#[test]
fn what_is_no_text_file_is_refused() {
    let folder = Folder::new("refused");
    let path = folder.file("1234");
    let why = |path: &Path, most| Document::open(path, most).map(|_| ()).unwrap_err();
    assert!(matches!(why(&path, 3), ReadError::TooLong { most: 3 }));
    assert!(Document::open(&path, 4).is_ok());
    assert!(matches!(why(&folder.0, MOST), ReadError::NotAFile));
    assert!(matches!(why(&folder.0.join("no"), MOST), ReadError::Missing));
    fs::write(&path, b"\x7fELF\0\0").unwrap();
    assert!(matches!(why(&path, MOST), ReadError::NotText));
    // Nobody writes to it, and nothing waits for that.
    let pipe = folder.0.join("pipe");
    rustix::fs::mknodat(rustix::fs::CWD, &pipe, rustix::fs::FileType::Fifo, 0o600.into(), 0)
        .unwrap();
    assert!(matches!(why(&pipe, MOST), ReadError::NotAFile));
    let onto = Document::at(&pipe, MOST).save("", Encoding::Utf8, Over::Whatever);
    assert!(matches!(onto, Err(SaveError::NotAFile)));
}

/// Root may do everything, so this says something only for others; the image's gate runs as one.
#[test]
fn what_may_not_be_written_is_said() {
    let folder = Folder::new("read-only");
    let path = folder.file("one");
    let (document, text) = Document::open(&path, MOST).unwrap();
    if fs::metadata("/proc/self").unwrap().uid() == 0 {
        return;
    }
    fs::set_permissions(&path, Permissions::from_mode(0o444)).unwrap();
    let refused = document.save("two", text.encoding, Over::Version(text.version));
    assert!(matches!(refused, Err(SaveError::ReadOnly)));
    // The file may be, and its folder not.
    fs::set_permissions(&path, Permissions::from_mode(0o644)).unwrap();
    fs::set_permissions(&folder.0, Permissions::from_mode(0o555)).unwrap();
    let saved = document.save("two", text.encoding, Over::Version(text.version)).unwrap();
    assert_eq!(saved.in_place, Some(InPlace::Folder));
    assert_eq!(read(&path), "two");
    fs::set_permissions(&folder.0, Permissions::from_mode(0o755)).unwrap();
}

/// Two programs save over the same version again and again: of each pair one is refused, so no text is
/// lost without anybody hearing of it.
#[test]
fn of_two_who_save_at_once_one_is_told() {
    let folder = Folder::new("two");
    let path = folder.file("0");
    for round in 1..200 {
        let (one, text) = Document::open(&path, MOST).unwrap();
        let (two, _) = Document::open(&path, MOST).unwrap();
        let over = Over::Version(text.version);
        let texts = [format!("one {round}"), format!("two {round}")];
        let saved = std::thread::scope(|scope| {
            let other = scope.spawn(|| two.save(&texts[1], Encoding::Utf8, over).is_ok());
            [one.save(&texts[0], Encoding::Utf8, over).is_ok(), other.join().unwrap()]
        });
        let there = read(&path);
        // The one whose text is not there was told so.
        for (text, saved) in texts.iter().zip(saved) {
            assert!(*text == there || !saved, "{text} was lost to {there}");
        }
        assert_eq!(folder.names(), ["a.txt"]);
    }
}

#[test]
fn whether_a_save_writes_into_the_file_is_known_before() {
    let folder = std::env::temp_dir().join(format!("paranoid-in-place-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join("a.txt");
    let document = Document::at(&path, 100);
    assert_eq!(document.in_place().unwrap(), None, "there is none yet");
    std::fs::write(&path, "text").unwrap();
    assert_eq!(document.in_place().unwrap(), None);
    std::fs::hard_link(&path, folder.join("b.txt")).unwrap();
    assert_eq!(document.in_place().unwrap(), Some(InPlace::OtherNames));
    // It was only looked at, and what it says is what comes.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 2);
    let saved = document.save("new", Encoding::Utf8, Over::Whatever).unwrap();
    assert_eq!(saved.in_place, Some(InPlace::OtherNames));
    std::fs::remove_dir_all(&folder).unwrap();
}
