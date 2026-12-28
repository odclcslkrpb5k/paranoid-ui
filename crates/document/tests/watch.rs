//! What a watch tells, and what not.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use paranoid_ui_document::{Document, Encoding, FileText, News, Over, Watch};

/// Long enough for a busy machine.
const LONG: Duration = Duration::from_secs(20);
/// Longer than a change waits to be told.
const QUIET: Duration = Duration::from_millis(1500);
/// The most bytes of a file here.
const MOST: usize = 1 << 10;

#[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("paranoid-watch-{name}-{}", std::process::id()));
    drop(fs::remove_dir_all(&folder));
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
fn watched(path: &Path) -> (Document, FileText, Watch, Receiver<News>) {
    let (document, text) = Document::open(path, MOST).unwrap();
    let (sender, news) = mpsc::channel();
    let watch = document.watch(move |new| drop(sender.send(new))).unwrap();
    (document, text, watch, news)
}

/// Waits until this is the text, by way of others if it must be.
fn becomes(news: &Receiver<News>, wanted: &str) -> bool {
    std::iter::from_fn(|| news.recv_timeout(LONG).ok())
        .any(|new| matches!(new, News::Changed(text) if text.text == wanted))
}

#[test]
fn others_are_heard_however_they_save_and_this_program_is_not() {
    let folder = folder("saves");
    let path = folder.join("a.txt");
    fs::write(&path, "one").unwrap();
    let (document, text, _watch, news) = watched(&path);
    // Our own, and another file.
    let saved = document.save("ours", text.encoding, Over::Version(text.version)).unwrap();
    fs::write(folder.join("b.txt"), "other").unwrap();
    assert!(news.recv_timeout(QUIET).is_err());
    // Written into, and put in its place.
    fs::write(&path, "two").unwrap();
    assert!(becomes(&news, "two"));
    fs::write(folder.join("new"), "three").unwrap();
    fs::rename(folder.join("new"), &path).unwrap();
    let Ok(News::Changed(text)) = news.recv_timeout(LONG) else { panic!("not told") };
    assert_eq!(text.text, "three");
    // Keeping one's own text over the one that was told.
    assert!(document.save("ours", text.encoding, Over::Version(saved.version)).is_err());
    document.save("ours", text.encoding, Over::Version(text.version)).unwrap();
    // The same text again is none.
    fs::write(&path, "ours").unwrap();
    assert!(news.recv_timeout(QUIET).is_err());
    fs::remove_file(&path).unwrap();
    assert!(matches!(news.recv_timeout(LONG), Ok(News::Gone)));
    fs::write(&path, b"\0\0").unwrap();
    assert!(matches!(news.recv_timeout(LONG), Ok(News::Unreadable(_))));
    fs::write(&path, "back").unwrap();
    assert!(becomes(&news, "back"));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn what_came_before_the_watch_is_told() {
    let folder = folder("before");
    let path = folder.join("a.txt");
    fs::write(&path, "one").unwrap();
    let (document, _) = Document::open(&path, MOST).unwrap();
    fs::write(&path, "two").unwrap();
    let (sender, news) = mpsc::channel();
    let watch = document.watch(move |new| drop(sender.send(new))).unwrap();
    assert!(becomes(&news, "two"));
    // And by asking, once.
    drop(watch);
    fs::write(&path, "three").unwrap();
    assert!(matches!(document.look(), Some(News::Changed(text)) if text.text == "three"));
    assert!(document.look().is_none());
    // A stopped watch says no more, and gives back what `tell` had.
    assert!(matches!(news.recv_timeout(LONG), Err(mpsc::RecvTimeoutError::Disconnected)));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_folder_that_went_away_is_heard_again() {
    let folder = folder("away");
    let inner = folder.join("inner");
    fs::create_dir(&inner).unwrap();
    let path = inner.join("a.txt");
    fs::write(&path, "one").unwrap();
    let (_document, _, _watch, news) = watched(&path);
    fs::rename(&inner, folder.join("old")).unwrap();
    assert!(matches!(news.recv_timeout(LONG), Ok(News::Gone)));
    fs::create_dir(&inner).unwrap();
    fs::write(&path, "two").unwrap();
    assert!(becomes(&news, "two"));
    fs::write(&path, "three").unwrap();
    assert!(becomes(&news, "three"));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_link_is_followed_where_it_leads_and_when_it_leads_elsewhere() {
    let folder = folder("link");
    let (one, two) = (folder.join("one"), folder.join("two"));
    let link = folder.join("links/a.txt");
    for path in [&one, &two, &folder.join("links")] {
        fs::create_dir(path).unwrap();
    }
    fs::write(one.join("a"), "one").unwrap();
    fs::write(two.join("a"), "two").unwrap();
    symlink("../one/a", &link).unwrap();
    let (_document, _, _watch, news) = watched(&link);
    fs::write(one.join("a"), "one more").unwrap();
    assert!(becomes(&news, "one more"));
    symlink("../two/a", folder.join("links/new")).unwrap();
    fs::rename(folder.join("links/new"), &link).unwrap();
    assert!(becomes(&news, "two"));
    fs::write(two.join("a"), "two more").unwrap();
    assert!(becomes(&news, "two more"));
    fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn an_encoding_once_chosen_is_kept() {
    let folder = folder("encoding");
    let path = folder.join("a.txt");
    fs::write(&path, b"caf\xe9").unwrap();
    let (document, text) = Document::open(&path, MOST).unwrap();
    assert!(text.is_guess);
    document.save("café!", Encoding::Windows1252, Over::Version(text.version)).unwrap();
    fs::write(&path, b"caf\xe9s").unwrap();
    let Some(News::Changed(text)) = document.look() else { panic!("not seen") };
    assert_eq!((text.text.as_str(), text.is_guess), ("cafés", false));
    // Another program made it UTF-8, which cannot be a mistake.
    fs::write(&path, "cafés, thé").unwrap();
    let Some(News::Changed(text)) = document.look() else { panic!("not seen") };
    assert_eq!((text.text.as_str(), text.encoding), ("cafés, thé", Encoding::Utf8));
    fs::remove_dir_all(&folder).unwrap();
}
