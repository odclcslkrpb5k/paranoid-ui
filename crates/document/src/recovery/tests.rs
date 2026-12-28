use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};

use proptest::prelude::*;

use super::*;

/// Long enough for a busy machine.
const LONG: Duration = Duration::from_secs(20);
/// The most bytes of a text here.
const MOST: usize = 1 << 20;

fn kept(text: &str) -> Kept {
    Kept {
        path: Some("/a folder/100%\n.txt".into()),
        encoding: Encoding::Utf16Be,
        over: Some(FileVersion::of(b"old")),
        text: text.to_owned(),
    }
}

fn empty(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("paranoid-recovery-{name}-{}", std::process::id()));
    drop(std::fs::remove_dir_all(&folder));
    folder
}

/// A recovery that asks at once.
fn quick(folder: &Path, pace: Pace) -> io::Result<(Recovery, Receiver<RecoveryNews>)> {
    let (sender, news) = mpsc::channel();
    let slot = Slot::free(&open_folder(folder)?)?;
    Ok((Recovery::begin(slot, pace, move |new| drop(sender.send(new)))?, news))
}

/// What is under the numbers now, locked or not.
fn on_disk(folder: &Path) -> Vec<String> {
    let names = folder.read_dir().map(|all| all.flatten().collect::<Vec<_>>()).unwrap_or_default();
    let mut names: Vec<_> =
        names.iter().map(|entry| entry.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Lets the thread do all it was told: it takes orders one after the other.
fn stop(recovery: Recovery) {
    let Recovery { orders, thread } = recovery;
    drop(orders);
    drop(thread.map(JoinHandle::join));
}

#[test]
fn what_a_stopped_program_left_is_found_once_and_goes_on() {
    let folder = empty("left");
    let nothing = |_| {};
    let recovery = Recovery::new(&folder, nothing).unwrap();
    recovery.keep(kept("one"));
    recovery.keep(kept("one two"));
    stop(recovery);
    let found = Found::look(&folder, MOST).unwrap();
    assert_eq!(found.left.len(), 1);
    assert_eq!(found.left[0].kept, kept("one two"));
    // A second program that starts just then is not offered it.
    assert!(Found::look(&folder, MOST).unwrap().left.is_empty());
    // Not wanted now, so it is there at the next start.
    drop(found);
    let left = Found::look(&folder, MOST).unwrap().left.remove(0);
    let (text, recovery) = left.resume(nothing).unwrap();
    assert_eq!(text, kept("one two"));
    // While that one is open it is nobody else's, and another document gets a place of its own.
    assert!(Found::look(&folder, MOST).unwrap().left.is_empty());
    let other = Recovery::new(&folder, nothing).unwrap();
    other.keep(kept("other"));
    stop(other);
    assert_eq!(Found::look(&folder, MOST).unwrap().left[0].kept, kept("other"));
    recovery.finish().unwrap();
    let mut found = Found::look(&folder, MOST).unwrap();
    assert_eq!(found.left.len(), 1);
    found.left.remove(0).discard().unwrap();
    assert_eq!(on_disk(&folder), [""; 0]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_saved_text_leaves_no_copy() {
    let folder = empty("saved");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(kept("secret"));
    recovery.clear();
    stop(recovery);
    assert_eq!(on_disk(&folder), ["0.lock"]);
    assert!(Found::look(&folder, MOST).unwrap().left.is_empty());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn copies_are_for_nobody_elses_eyes() {
    let folder = empty("private");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(kept("secret"));
    stop(recovery);
    let mode = |path: &Path| path.metadata().unwrap().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(&folder.join("0.text")), 0o600);
    assert!(!format!("{:?}", kept("secret")).contains("secret"));
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_copy_is_asked_for_when_typing_rests_and_when_it_never_does() {
    let folder = empty("pace");
    // Asked once for many changes.
    let pace = Pace { quiet: Duration::from_millis(300), most: LONG };
    let (recovery, news) = quick(&folder, pace).unwrap();
    for _ in 0..5 {
        recovery.changed();
    }
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Wanted)));
    assert!(news.recv_timeout(Duration::from_millis(600)).is_err());
    // Nothing to ask for once it is saved.
    recovery.changed();
    recovery.clear();
    assert!(news.recv_timeout(Duration::from_millis(600)).is_err());
    recovery.finish().unwrap();
    // Without a rest, in the end all the same.
    let pace = Pace { quiet: LONG, most: Duration::from_millis(100) };
    let (recovery, news) = quick(&folder, pace).unwrap();
    let began = Instant::now();
    while news.try_recv().is_err() {
        assert!(began.elapsed() < LONG);
        recovery.changed();
        thread::sleep(Duration::from_millis(5));
    }
    recovery.finish().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_copy_that_cannot_be_written_is_told() {
    let folder = empty("failed");
    let (recovery, news) = quick(&folder, PACE).unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    recovery.keep(kept("text"));
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Failed(_))));
}

#[test]
fn a_damaged_copy_is_named_and_left() {
    let folder = empty("damaged");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(kept("some text"));
    stop(recovery);
    let path = folder.join("0.text");
    let mut bytes = std::fs::read(&path).unwrap();
    bytes.pop();
    std::fs::write(&path, bytes).unwrap();
    std::fs::write(folder.join("notes"), "not ours").unwrap();
    let found = Found::look(&folder, MOST).unwrap();
    assert!(found.left.is_empty());
    assert_eq!(found.unreadable, [path]);
    drop(found);
    // Its place is not taken by another document.
    let other = Recovery::new(&folder, |_| {}).unwrap();
    other.keep(kept("other"));
    stop(other);
    assert_eq!(on_disk(&folder), ["0.lock", "0.text", "1.lock", "1.text", "notes"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_copy_cut_short_does_not_stay() {
    let folder = empty("cut");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(kept("whole"));
    stop(recovery);
    std::fs::write(folder.join("0.new"), "hal").unwrap();
    std::fs::write(folder.join("3.new"), "hal").unwrap();
    let found = Found::look(&folder, MOST).unwrap();
    assert_eq!(found.left.len(), 1);
    assert_eq!(found.left[0].kept, kept("whole"));
    assert_eq!(on_disk(&folder), ["0.lock", "0.text"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

proptest! {
    #[test]
    fn a_copy_comes_back_as_it_was(
        path in proptest::option::of(proptest::collection::vec(1_u8.., 1..40)),
        encoding in proptest::sample::select(&Encoding::ALL[..]),
        over in proptest::option::of(any::<Vec<u8>>()),
        text in "(?s).{0,60}",
    ) {
        use std::os::unix::ffi::OsStringExt as _;
        let path = path.map(|bytes| std::ffi::OsString::from_vec(bytes).into());
        let kept = Kept { path, encoding, over: over.map(|bytes| FileVersion::of(&bytes)), text };
        prop_assert_eq!(file::parse(file::to_bytes(&kept)), Some(kept));
    }

    #[test]
    fn no_file_is_too_strange(mut bytes in any::<Vec<u8>>(), at in any::<prop::sample::Index>()) {
        drop(file::parse(bytes.clone()));
        let mut good = file::to_bytes(&kept("a text"));
        let at = at.index(good.len());
        good.splice(at..at, bytes.drain(..));
        drop(file::parse(good));
    }
}
