//! Shortened and wrapped text, measured with a real font.

use paranoid_ui_text::{Font, TextSize};
use proptest::prelude::*;

const REGULAR: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn font() -> Font {
    Font::new(REGULAR.to_vec(), 0, TextSize::pixels(13), ()).unwrap()
}

#[test]
fn a_long_name_loses_its_middle_and_keeps_its_ending() {
    let mut font = font();
    let name = "holiday-photographs-from-the-coast-2026.tar.gz";
    assert_eq!(font.shorten(name, 1000), name);
    let short = font.shorten(name, 120);
    assert!(short.starts_with("holiday") && short.ends_with(".tar.gz"), "{short}");
    assert_eq!(font.shorten(name, 5), "\u{2026}");
}

#[test]
fn a_text_is_cut_at_its_end_and_as_little_as_will_do() {
    let mut font = font();
    let text = "https://example.org/a/very long address";
    let whole = font.width(text);
    assert_eq!(font.cut(text, whole), text);
    let cut = font.cut(text, whole - 1);
    assert_eq!(cut, "https://example.org/a/very long addre\u{2026}");
    // No space before the sign.
    let room = font.width("https://example.org/a/very \u{2026}");
    assert_eq!(font.cut(text, room), "https://example.org/a/very\u{2026}");
}

#[test]
fn a_perceived_character_is_never_split() {
    let mut font = font();
    let name = "e\u{301}".repeat(30);
    let short = font.shorten(&name, 60);
    let (start, end) = short.split_once('\u{2026}').unwrap();
    for part in [start, end] {
        assert_eq!(part, "e\u{301}".repeat(part.chars().count() / 2));
    }
}

#[test]
fn lines_break_after_spaces_and_punctuation_and_within_long_words() {
    let mut font = font();
    let room = font.width("a long-name");
    assert_eq!(font.wrap("a long-name here", room, 9), ["a long-name", "here"]);
    assert_eq!(font.wrap("a long-names here", room, 9), ["a long-", "names here"]);
    assert_eq!(font.wrap("one\ntwo", room, 9), ["one", "two"]);
    let ws = font.width("WWW");
    assert_eq!(font.wrap("WWWWWWWW", ws, 9), ["WWW", "WWW", "WW"]);
    assert_eq!(font.wrap("", room, 2), [""]);
}

#[test]
fn the_last_line_is_shortened_to_hold_the_rest() {
    let mut font = font();
    let room = font.width("a report from");
    let lines = font.wrap("a report from the north sea, final version.pdf", room, 2);
    assert_eq!(lines.len(), 2);
    assert_eq!(lines[0], "a report from");
    assert!(lines[1].contains('\u{2026}') && lines[1].ends_with("n.pdf"), "{lines:?}");
}

proptest! {
    #[test]
    fn what_is_made_to_fit_fits(text in "[a-zA-Z .\\-_\u{e9}\u{301}W\n]{0,60}", room in 20..300_i32, lines in 1..5_usize) {
        let mut font = font();
        let short = font.shorten(&text, room);
        prop_assert!(font.width(&short) <= room, "{short:?}");
        let cut = font.cut(&text, room);
        prop_assert!(font.width(&cut) <= room, "{cut:?}");
        if let Some(start) = cut.strip_suffix('\u{2026}') {
            prop_assert!(text.starts_with(start) && font.width(&text) > room);
        } else {
            prop_assert_eq!(&*cut, &*text);
        }
        let wrapped = font.wrap(&text, room, lines);
        prop_assert!((1..=lines).contains(&wrapped.len()));
        for line in &wrapped {
            prop_assert!(font.width(line) <= room, "{line:?}");
        }
        // Nothing but spaces and line ends is lost when there is room for all of it.
        let all = font.wrap(&text, room, 99);
        let ink = |s: &str| s.chars().filter(|c| !" \n".contains(*c)).collect::<String>();
        prop_assert_eq!(ink(&all.concat()), ink(&text));
    }
}
