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

/// The system gives a user 128 of what a program waits with: one for each file would leave none for the last of these.
#[test]
fn any_number_of_files_is_watched_with_one() {
    let folder = folder("many");
    let (sender, news) = mpsc::channel();
    let path = |number: usize| folder.join(format!("{}/{number}.txt", number % 3));
    for part in 0..3 {
        fs::create_dir(folder.join(part.to_string())).unwrap();
    }
    let mut watches: Vec<Watch> = (0..200)
        .map(|number| {
            fs::write(path(number), "one").unwrap();
            let (document, _) = Document::open(path(number), MOST).unwrap();
            let sender = sender.clone();
            document.watch(move |new| drop(sender.send((number, new)))).unwrap()
        })
        .collect();
    let waits = || {
        let links = fs::read_dir("/proc/self/fd").unwrap().flatten();
        let targets = links.filter_map(|link| fs::read_link(link.path()).ok());
        targets.filter(|target| target.to_string_lossy().contains("inotify")).count()
    };
    assert_eq!(waits(), 1);
    // The first ones go, with whatever they shared their folders with staying.
    drop(watches.drain(..100));
    for number in [0, 99, 100, 199] {
        fs::write(path(number), "two").unwrap();
    }
    let mut heard: Vec<usize> = (0..2).map(|_| news.recv_timeout(LONG).unwrap().0).collect();
    heard.sort_unstable();
    assert_eq!(heard, [100, 199]);
    assert!(news.recv_timeout(QUIET).is_err());
    // With the last one all ends, and the next begins anew.
    drop(watches);
    let began = std::time::Instant::now();
    while waits() > 0 {
        assert!(began.elapsed() < LONG);
        std::thread::sleep(Duration::from_millis(5));
    }
    let (_document, _, _watch, news) = watched(&path(5));
    fs::write(path(5), "two").unwrap();
    assert!(becomes(&news, "two"));
    fs::remove_dir_all(&folder).unwrap();
}

/// Whoever is told of one document and fails takes no other with it.
#[test]
fn one_that_fails_ends_only_itself() {
    let folder = folder("fails");
    let (one, two) = (folder.join("one"), folder.join("two"));
    fs::write(&one, "1").unwrap();
    fs::write(&two, "1").unwrap();
    let (_document, _, _watch, news) = watched(&two);
    let (document, _) = Document::open(&one, MOST).unwrap();
    let (sender, failing) = mpsc::channel::<()>();
    let _failing = document.watch(move |_| {
        let _held = &sender;
        panic!("as it is meant to")
    });
    fs::write(&one, "2").unwrap();
    assert!(matches!(failing.recv_timeout(LONG), Err(mpsc::RecvTimeoutError::Disconnected)));
    fs::write(&two, "2").unwrap();
    assert!(becomes(&news, "2"));
    // Not even if it fails when it is dropped, which ends the thread: the next watch has a new one.
    let (dropped, is_dropped) = mpsc::channel();
    let bomb = Bomb(dropped);
    let watch = document.watch(move |_| assert!(bomb.0.send(()).is_ok())).unwrap();
    drop(watch);
    assert!(is_dropped.recv_timeout(LONG).is_ok());
    std::thread::sleep(Duration::from_millis(300));
    let (_document, _, _watch, news) = watched(&two);
    fs::write(&two, "3").unwrap();
    assert!(becomes(&news, "3"));
    fs::remove_dir_all(&folder).unwrap();
}

/// Fails when it is dropped, and says that it was.
struct Bomb(mpsc::Sender<()>);

impl Drop for Bomb {
    fn drop(&mut self) {
        assert!(self.0.send(()).is_err(), "as it is meant to");
    }
}
