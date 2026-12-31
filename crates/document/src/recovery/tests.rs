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
    let Recovery { orders, thread, .. } = recovery;
    drop(orders);
    drop(thread.map(JoinHandle::join));
}

#[test]
fn what_a_stopped_program_left_is_found_once_and_goes_on() {
    let folder = empty("left");
    let nothing = |_| {};
    let recovery = Recovery::new(&folder, nothing).unwrap();
    recovery.keep(|| kept("one"));
    recovery.keep(|| kept("one two"));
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
    other.keep(|| kept("other"));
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
    recovery.keep(|| kept("secret"));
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
    recovery.keep(|| kept("secret"));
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
    let pace = Pace { quiet: Duration::from_millis(300), most: LONG, again: LONG, small: 0 };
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
    let pace = Pace { quiet: LONG, most: Duration::from_millis(100), again: LONG, small: 0 };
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
fn a_copy_is_known_to_be_there_or_tried_again_until_it_is() {
    let folder = empty("written");
    let pace = Pace { again: Duration::from_millis(50), ..PACE };
    let (recovery, news) = quick(&folder, pace).unwrap();
    let number = recovery.keep(|| kept("one"));
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Written(it)) if it == number));
    recovery.keep_now(kept("two")).unwrap();
    assert!(std::fs::read(folder.join("0.text")).unwrap().ends_with(b"two"));
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Written(it)) if it > number));
    // Something is in the way, as a full disk would be. That is told once, however often it is tried.
    let in_the_way = folder.join("0.new");
    std::fs::create_dir(&in_the_way).unwrap();
    assert!(recovery.keep_now(kept("three")).is_err());
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Failed(_))));
    let last = recovery.keep(|| kept("four"));
    assert!(news.recv_timeout(Duration::from_millis(400)).is_err());
    std::fs::remove_dir(&in_the_way).unwrap();
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Written(it)) if it == last));
    assert!(std::fs::read(folder.join("0.text")).unwrap().ends_with(b"four"));
    // What was saved meanwhile is not kept later.
    std::fs::create_dir(&in_the_way).unwrap();
    recovery.keep(|| kept("five"));
    assert!(matches!(news.recv_timeout(LONG), Ok(RecoveryNews::Failed(_))));
    recovery.clear();
    std::fs::remove_dir(&in_the_way).unwrap();
    assert!(news.recv_timeout(Duration::from_millis(400)).is_err());
    assert_eq!(on_disk(&folder), ["0.lock"]);
    recovery.finish().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn what_is_not_ours_is_passed_over() {
    let folder = empty("others");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(|| kept("ours"));
    // Its place must stay ours while the others are put beside it.
    recovery.keep_now(kept("ours")).unwrap();
    // As another user's: a lock that cannot be opened, and a text that cannot be read, whoever runs this.
    std::os::unix::fs::symlink("nowhere", folder.join("1.lock")).unwrap();
    std::fs::write(folder.join("1.text"), "theirs").unwrap();
    std::fs::create_dir(folder.join("2.text")).unwrap();
    stop(recovery);
    let found = Found::look(&folder, MOST).unwrap();
    assert_eq!(found.left.len(), 1);
    assert_eq!(found.left[0].kept, kept("ours"));
    assert_eq!(found.unreadable, [folder.join("2.text")]);
    let another = Recovery::new(&folder, |_| {}).unwrap();
    another.keep_now(kept("another")).unwrap();
    assert!(folder.join("3.text").exists());
    stop(another);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_damaged_copy_is_named_and_left() {
    let folder = empty("damaged");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(|| kept("some text"));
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
    other.keep(|| kept("other"));
    stop(other);
    assert_eq!(on_disk(&folder), ["0.lock", "0.text", "1.lock", "1.text", "notes"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_copy_cut_short_does_not_stay() {
    let folder = empty("cut");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep(|| kept("whole"));
    stop(recovery);
    std::fs::write(folder.join("0.new"), "hal").unwrap();
    std::fs::write(folder.join("3.new"), "hal").unwrap();
    let found = Found::look(&folder, MOST).unwrap();
    assert_eq!(found.left.len(), 1);
    assert_eq!(found.left[0].kept, kept("whole"));
    assert_eq!(on_disk(&folder), ["0.lock", "0.text"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

/// The bytes of a copy named `7`.
fn to_bytes(kept: &Kept) -> Vec<u8> {
    let mut to = io::Cursor::new(Vec::new());
    let Copy { about, text } = kept.clone().copy();
    file::write(&mut to, &about, text.text(), "7").unwrap();
    to.into_inner()
}

/// What to do to one text to have another, as one place.
fn differ(new: &str, old: &str) -> Option<Changes> {
    let same = |one: &mut dyn Iterator<Item = char>, other: &mut dyn Iterator<Item = char>| {
        one.zip(other).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum::<usize>()
    };
    let start = same(&mut new.chars(), &mut old.chars());
    let (new, rest) = (new.get(start..)?, old.get(start..)?);
    let end = same(&mut new.chars().rev(), &mut rest.chars().rev());
    let bytes = start..old.len().checked_sub(end)?;
    let text = new.get(..new.len().checked_sub(end)?)?.to_owned();
    Some(if bytes.is_empty() && text.is_empty() { Vec::new() } else { vec![(bytes, text)] })
}

fn changing(text: &str) -> Kept<WithChanges<String>> {
    let Kept { path, encoding, over, text } = kept(text);
    Kept { path, encoding, over, text: WithChanges { text, since: |new, old| differ(new, old) } }
}

/// What the only one that was left is.
fn left(folder: &Path) -> Kept {
    let mut found = Found::look(folder, MOST).unwrap();
    assert!(found.unreadable.is_empty() && found.left.len() == 1, "{found:?}");
    found.left.remove(0).kept
}

#[test]
fn of_a_long_text_only_the_changes_are_written() {
    let folder = empty("changes");
    let pace = Pace { small: 0, ..PACE };
    let (recovery, _news) = quick(&folder, pace).unwrap();
    let long = "a line of a long text\n".repeat(1000);
    recovery.keep_now(changing(&long)).unwrap();
    let number = |name: &str| folder.join(name).metadata().map(|state| (state.ino(), state.len()));
    let whole = number("0.text").unwrap();
    let mut text = long;
    for (at, new) in [(0, "x"), (5000, "\u{e9}\n"), (text.len(), "end")] {
        text.insert_str(at, new);
        recovery.keep_now(changing(&text)).unwrap();
        assert_eq!(number("0.text").unwrap(), whole);
    }
    let (_, length) = number("0.changes").unwrap();
    assert!(length < 400, "{length}");
    assert_eq!(folder.join("0.changes").metadata().unwrap().mode() & 0o777, 0o600);
    // The same again takes nothing, and what is more than all of it is written as a whole.
    recovery.keep_now(changing(&text)).unwrap();
    assert_eq!(number("0.changes").unwrap().1, length);
    let other = "something else\n".repeat(3000);
    recovery.keep_now(changing(&other)).unwrap();
    assert!(number("0.changes").is_err());
    // As is one with another name or encoding, and one that says nothing of changes.
    let last = number("0.text").unwrap();
    recovery.keep_now(Kept { path: None, ..changing(&other) }).unwrap();
    assert_ne!(number("0.text").unwrap(), last);
    recovery.keep_now(changing(&other)).unwrap();
    recovery.keep_now(changing(&text)).unwrap();
    stop(recovery);
    assert_eq!(left(&folder), kept(&text));
    // Once it is saved nothing is left of either.
    let mut found = Found::look(&folder, MOST).unwrap();
    let (_, recovery) = found.left.remove(0).resume(|_| {}).unwrap();
    recovery.clear();
    stop(recovery);
    assert_eq!(on_disk(&folder), ["0.lock"]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_short_text_is_always_whole() {
    let folder = empty("short");
    let recovery = Recovery::new(&folder, |_| {}).unwrap();
    recovery.keep_now(changing("short")).unwrap();
    recovery.keep_now(changing("shorter")).unwrap();
    assert_eq!(on_disk(&folder), ["0.lock", "0.text"]);
    recovery.finish().unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn changes_that_cannot_be_written_are_no_loss() {
    let folder = empty("no-changes");
    let (recovery, _news) = quick(&folder, Pace { small: 0, ..PACE }).unwrap();
    let text = "some text\n".repeat(50);
    recovery.keep_now(changing(&text)).unwrap();
    let in_the_way = folder.join("0.changes");
    std::fs::create_dir(&in_the_way).unwrap();
    assert!(recovery.keep_now(changing(&format!("{text}more"))).is_err());
    // It may be that no such file can be: all of it, then.
    recovery.keep_now(changing(&format!("{text}more"))).unwrap();
    std::fs::remove_dir(&in_the_way).unwrap();
    stop(recovery);
    assert_eq!(left(&folder).text, format!("{text}more"));
    std::fs::remove_dir_all(&folder).unwrap();
}

/// Wherever the program or the machine stops, there is the last text that was said to be there, or a newer one, and never a mixture.
#[test]
fn changes_cut_short_anywhere_leave_the_text_before() {
    let folder = empty("torn");
    let (recovery, _news) = quick(&folder, Pace { small: 0, ..PACE }).unwrap();
    let start = "0123456789\n".repeat(20);
    recovery.keep_now(changing(&start)).unwrap();
    let file = folder.join("0.changes");
    let mut texts = vec![(0, start.clone())];
    for number in 1..4 {
        let text = start.replacen('5', &format!("<{number}>\n"), number);
        recovery.keep_now(changing(&text)).unwrap();
        texts.push((std::fs::read(&file).unwrap().len(), text));
    }
    let old_text = std::fs::read(folder.join("0.text")).unwrap();
    stop(recovery);
    let all = std::fs::read(&file).unwrap();
    for end in 0..=all.len() {
        let there = texts.iter().rfind(|(length, _)| *length <= end).unwrap();
        // Not written, and written as zeros.
        for rest in [0, all.len() - end] {
            std::fs::write(&file, [&all[..end], &vec![0; rest]].concat()).unwrap();
            assert_eq!(left(&folder).text, there.1, "cut at {end}");
        }
    }
    // A new whole copy, and the changes of the one before not yet gone.
    let (recovery, _news) = quick(&folder, Pace { small: 0, ..PACE }).unwrap();
    recovery.finish().unwrap();
    let mut found = Found::look(&folder, MOST).unwrap();
    let (_, recovery) = found.left.remove(0).resume(|_| {}).unwrap();
    recovery.keep_now(changing(&start)).unwrap();
    stop(recovery);
    std::fs::write(&file, &all).unwrap();
    assert_eq!(left(&folder).text, start);
    // They go with the text, also if somebody else took that.
    std::fs::write(folder.join("0.text"), old_text).unwrap();
    assert_eq!(left(&folder).text, texts.last().unwrap().1);
    std::fs::remove_file(folder.join("0.text")).unwrap();
    assert!(Found::look(&folder, MOST).unwrap().left.is_empty());
    assert_eq!(on_disk(&folder), [""; 0]);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn changes_that_cannot_be_of_the_text_are_not_guessed_at() {
    let changes = |all: Changes| all;
    #[expect(clippy::reversed_empty_ranges, reason = "that is what is tried")]
    let backwards = changes(vec![(3..2, String::new())]);
    for wrong in [
        changes(vec![(4..5, "x".into()), (0..1, "x".into())]),
        changes(vec![(0..3, "x".into()), (2..4, "x".into())]),
        changes(vec![(0..7, String::new())]),
        backwards,
    ] {
        assert_eq!(changes::length_after(6, &wrong), None);
    }
    // Whole, and not of this text: too far, of another length, and in the middle of a character.
    let whole = "caf\u{e9}!";
    let file = |changes: &Changes, length| {
        [changes::head("7").as_bytes(), &changes::record("7", 0, changes, length)].concat()
    };
    let x = |bytes| changes(vec![(bytes, "x".into())]);
    for wrong in [file(&x(8..9), 6), file(&x(0..1), 7), file(&x(4..5), 6)] {
        assert_eq!(changes::applied(whole.into(), "7", &wrong), None);
    }
    let right = file(&x(3..5), 5);
    assert_eq!(changes::applied(whole.into(), "7", &right).unwrap(), "cafx!");
    assert_eq!(changes::applied(whole.into(), "8", &right).unwrap(), whole);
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
        prop_assert_eq!(file::parse(to_bytes(&kept)), Some((kept, Some("7".to_owned()))));
    }

    #[test]
    fn no_file_is_too_strange(mut bytes in any::<Vec<u8>>(), at in any::<prop::sample::Index>()) {
        drop(file::parse(bytes.clone()));
        let mut good = to_bytes(&kept("a text"));
        let at = at.index(good.len());
        good.splice(at..at, bytes.drain(..));
        drop(file::parse(good));
    }

    #[test]
    fn texts_come_back_from_their_changes(
        texts in proptest::collection::vec("(?s)[a\u{e9}\n]{0,12}", 1..12),
        noise in any::<Vec<u8>>(),
    ) {
        let mut file = changes::head("7").into_bytes();
        for (number, two) in texts.windows(2).enumerate() {
            let changes = differ(&two[1], &two[0]).unwrap();
            let [old, length] = [0, 1].map(|at| u64::try_from(two[at].len()).unwrap());
            prop_assert_eq!(changes::length_after(old, &changes), Some(length));
            file.extend(changes::record("7", number, &changes, length));
        }
        let last = texts.last().cloned();
        prop_assert_eq!(changes::applied(texts[0].clone(), "7", &file), last.clone());
        file.extend(noise);
        prop_assert_eq!(changes::applied(texts[0].clone(), "7", &file), last);
    }

    #[test]
    fn no_changes_are_too_strange(body in "([0-9 ]{0,6}\n?){0,6}", text in "[a\u{e9}]{0,9}") {
        let mut file = changes::head("7").into_bytes();
        file.extend(changes::record("7", 0, &Vec::new(), 0));
        drop(changes::applied(text.clone(), "7", &file));
        let length = changes::tried(&text, body.as_bytes());
        prop_assert!(length.is_none_or(|length| length <= text.len().saturating_add(body.len())));
    }
}
