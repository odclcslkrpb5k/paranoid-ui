//! What is shared with other programs: byte for byte, and as `GLib` itself reads and writes it.

use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};

use proptest::prelude::*;

use super::*;
use crate::files::tests::Folder;

fn records(folder: &Folder) -> Records {
    let at = |name: &str| {
        let path = folder.0.join(name);
        fs::create_dir_all(&path).unwrap();
        Some(path)
    };
    let shared = at("shared").unwrap();
    fs::create_dir(shared.join("mime")).unwrap();
    let types = "# Not to be edited\n50:text/markdown:*.md\n50:application/x-tar:*.tar\n\
                 60:application/x-bad type:*.md\n50:application/x-compressed-tar:*.tar.gz\n\
                 50:application/gzip:*.gz\n10:text/x-readme:readme*\n";
    fs::write(shared.join("mime/globs2"), types).unwrap();
    Records {
        home: at("home"),
        config: at("config"),
        data: at("data"),
        state: at("state"),
        shared: vec![shared],
        mounts: folder.0.join("mounts"),
        bus: None,
        program: String::from("a/<b>"),
    }
}

#[test]
fn places_are_those_of_the_desktop() {
    let folder = Folder::new();
    let records = records(&folder);
    let config = records.config.clone().unwrap();
    let dirs = "# Written by xdg-user-dirs\nXDG_MUSIC_DIR=\"/srv/music\"\nXDG_DESKTOP_DIR=\"$HOME/Bureau\"\n\
                XDG_VIDEOS_DIR=\"$HOME/\"\nXDG_DOWNLOAD_DIR=Downloads\n";
    fs::write(config.join("user-dirs.dirs"), dirs).unwrap();
    fs::create_dir(config.join("gtk-3.0")).unwrap();
    let bookmarks = "file:///srv/a%20b\nfile:///srv/c My c\nsftp://host/d\nnonsense\nfile:///%zz\n\
                     file:///srv/music/ Songs\nfile:///srv/c Again\nfile:///mnt\n";
    fs::write(config.join("gtk-3.0/bookmarks"), bookmarks).unwrap();
    let mounts = "22 28 0:21 / /proc rw - proc proc rw\n30 28 8:1 / /media/me/USB\\040STICK rw - vfat x rw\n\
                  31 28 8:2 / /mnt rw - ext4 x rw\n32 28 8:2 / /mntx rw - ext4 x rw\nshort\n";
    fs::write(&records.mounts, mounts).unwrap();
    let shown = |places: Vec<Place>| -> Vec<String> {
        let text = |place| match place {
            Place::Drive { label, .. } => label,
            Place::Recent => String::from("recent"),
            Place::Folder { label, path, is_bookmark } => {
                format!("{label}={}{}", path.display(), if is_bookmark { "*" } else { "" })
            }
        };
        places.into_iter().map(text).collect()
    };
    let home = records.home.clone().unwrap().display().to_string();
    let wanted = [
        "recent",
        &format!("Home={home}"),
        &format!("Bureau={home}/Bureau"),
        "music=/srv/music",
        "File System=/",
        "USB STICK=/media/me/USB STICK",
        "mnt=/mnt",
        "a b=/srv/a b*",
        "My c=/srv/c*",
    ];
    assert_eq!(shown(records.places(true)), wanted);
    let nothing = Records::default();
    assert_eq!(shown(nothing.places(false)), ["File System=/"]);
}

#[test]
fn a_bookmark_comes_and_goes_and_the_others_stay() {
    let folder = Folder::new();
    let records = records(&folder);
    let config = records.config.clone().unwrap();
    let (new, file) = (PathBuf::from("/srv/ü x"), config.join("gtk-3.0/bookmarks"));
    records.bookmark(&new, true).unwrap();
    assert_eq!(fs::read_to_string(&file).unwrap(), "file:///srv/%C3%BC%20x\n");
    // Some keep their settings elsewhere, with a link here.
    let real = folder.0.join("dotfiles");
    fs::write(&real, "sftp://host/d  Far\nfile:///srv/%c3%bc%20x Old\nfile:///z").unwrap();
    fs::set_permissions(&real, fs::Permissions::from_mode(0o640)).unwrap();
    fs::remove_file(&file).unwrap();
    symlink(&real, &file).unwrap();
    records.bookmark(&new, false).unwrap();
    assert_eq!(fs::read_to_string(&real).unwrap(), "sftp://host/d  Far\nfile:///z\n");
    assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
    assert_eq!(fs::metadata(&real).unwrap().permissions().mode() & 0o777, 0o640);
    // What cannot be read is not written over.
    fs::write(&real, b"\xff").unwrap();
    assert!(records.bookmark(&new, true).is_err());
    assert_eq!(fs::read(&real).unwrap(), b"\xff");
}

#[test]
fn files_used_are_added_to_the_list_of_all_programs() {
    let folder = Folder::new();
    let records = records(&folder);
    let file = records.data.clone().unwrap().join("recently-used.xbel");
    let paths = ["/x/a & 'b'.md", "/x/c.TAR.GZ", "/x/README"].map(PathBuf::from);
    records.use_files(&paths).unwrap();
    assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    let text = fs::read_to_string(&file).unwrap();
    for part in [
        "href=\"file:///x/a%20&amp;%20&apos;b&apos;.md\"",
        "type=\"text/markdown\"",
        "type=\"application/x-compressed-tar\"",
        "type=\"application/octet-stream\"",
        "name=\"a/&lt;b&gt;\"",
    ] {
        assert!(text.contains(part), "{part} in {text}");
    }
    let mut all = records.recent_files();
    all.sort();
    let mut wanted = paths.to_vec();
    wanted.sort();
    assert_eq!(all, wanted);
    // One that is known gets a new time, and nothing else changes.
    let old = "2020-01-02T03:04:05.123456Z";
    let now = "2030-01-01T00:00:00Z";
    let list = |time: &str| {
        format!(
            "<?xml version='1.0'?><!-- x > y --><xbel xmlns:m='m'><bookmark href=\"file:///x/a\" \
             added=\"{old}\" modified=\"{time}\" visited=\"{time}\"><title>A &gt; B</title></bookmark>\
             <bookmark href=\"file:///x/p\" modified=\"9\"><info><metadata><m:private/></metadata></info>\
             </bookmark></xbel>\n"
        )
    };
    assert_eq!(with_file(&list(old), Path::new("/x/a"), ("p", "k", now)), Some(list(now)));
    fs::write(&file, list(old)).unwrap();
    assert_eq!(records.recent_files(), [Path::new("/x/a")], "what is private stays so");
    // A list that is damaged is left alone.
    let damaged = list(old).replace("</xbel>", "");
    fs::write(&file, &damaged).unwrap();
    assert!(records.use_files(&paths).is_err());
    assert_eq!(fs::read_to_string(&file).unwrap(), damaged);
    assert_eq!(with_file("<xbel/>", Path::new("/x"), ("p", "k", now)), None);
}

#[test]
fn nothing_is_added_if_the_user_turned_that_off() {
    let folder = Folder::new();
    let records = records(&folder);
    let config = records.config.clone().unwrap().join("gtk-3.0");
    fs::create_dir(&config).unwrap();
    fs::write(config.join("settings.ini"), "[Settings]\ngtk-recent-files-enabled = false\n")
        .unwrap();
    records.use_files(&[PathBuf::from("/x/a")]).unwrap();
    assert!(!records.data.clone().unwrap().join("recently-used.xbel").exists());
}

#[test]
fn a_program_finds_its_dialog_as_it_left_it() {
    let folder = Folder::new();
    let records = records(&folder);
    assert_eq!(records.habit(), Habit::default());
    let path = PathBuf::from(OsString::from_vec(b"/x/\xff\n=y".to_vec()));
    let habit = Habit { folder: Some(path), by: By::Changed };
    records.keep_habit(&habit).unwrap();
    assert_eq!(records.habit(), habit);
    let state = records.state.clone().unwrap().join("paranoid-ui");
    fs::write(state.join("files-a_<b>"), "sort=colour\nfolder=x\nreversed=yes\n\0").unwrap();
    assert_eq!(records.habit(), Habit::default());
}

#[test]
fn dates_are_those_of_the_clock_on_the_wall() {
    assert_eq!(
        dates(&[0, 951_782_400, -1], true),
        ["1970-01-01T00:00:00Z", "2000-02-29T00:00:00Z", "1969-12-31T23:59:59Z"]
    );
    let many: Vec<i64> = (0..4500).collect();
    let dates = dates(&many, true);
    assert_eq!((dates.len(), &*dates[4499]), (4500, "1970-01-01T01:14:59Z"));
}

/// `GLib` reads the list we wrote and adds to it, and we read that. It writes addresses as we do.
#[test]
fn glib_reads_what_we_write_and_we_what_it_writes() {
    const SCRIPT: &str = r#"
import sys
from gi.repository import GLib
file = GLib.BookmarkFile()
file.load_from_file(sys.argv[1])
for uri in file.get_uris():
    print(uri, file.get_mime_type(uri), file.get_applications(uri), file.get_app_info(uri, "p\"&")[1:3])
file.set_mime_type("file:///y/new%20one", "text/plain")
file.add_application("file:///y/new%20one", "other", "other %u")
file.to_file(sys.argv[1])
print(GLib.filename_to_uri("/" + "".join(map(chr, range(1, 127))) + "ü"))
"#;
    let folder = Folder::new();
    let records = Records { program: String::from("p\"&"), ..records(&folder) };
    let file = records.data.clone().unwrap().join("recently-used.xbel");
    records.use_files(&[PathBuf::from("/x/a & b.md")]).unwrap();
    let python = std::env::var("GTK_PYTHON").unwrap_or_else(|_| String::from("python3"));
    let output = Command::new(python).args(["-c", SCRIPT]).arg(&file).output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    let why = String::from_utf8_lossy(&output.stderr);
    let mut lines = said.lines();
    let ours = lines.next().unwrap_or_else(|| panic!("{why}"));
    assert!(ours.starts_with("file:///x/a%20&%20b.md text/markdown ['p\"&'] "), "{ours} {why}");
    let all: String = (1..127).map(char::from).chain(['ü']).collect();
    assert_eq!(lines.next(), Some(&*uri_of(Path::new(&format!("/{all}")))), "{why}");
    let mut known = records.recent_files();
    known.sort();
    assert_eq!(known, [Path::new("/x/a & b.md"), Path::new("/y/new one")]);
    records.use_files(&[PathBuf::from("/y/new one")]).unwrap();
    assert_eq!(records.recent_files().len(), 2);
}

proptest! {
    #[test]
    fn any_path_survives_as_an_address(bytes in prop::collection::vec(1_u8.., 0..60)) {
        let path = PathBuf::from(OsString::from_vec([b"/".to_vec(), bytes].concat()));
        prop_assert_eq!(path_of(&uri_of(&path)), Some(path));
    }

    #[test]
    fn no_list_is_too_odd(text in "(<|>|/|xbel|bookmark|href=\"file:///a\"| modified=\"|\"|&|ü){0,40}") {
        drop(entries(&text));
        drop(with_file(&text, Path::new("/a"), ("p", "k", "n")));
        drop(path_of(&text));
        drop(disks(&text));
    }
}
