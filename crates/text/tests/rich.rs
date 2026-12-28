//! Texts of mixed styles, laid out with the fonts of the repository.

use std::collections::BTreeMap;
use std::ops::Range;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_ui_text::{
    Align, Family, FindFont, Font, Layout, Mark, RichText, TextFace, TextSize, lay_out,
};
use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation;

const REGULAR: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf");
const INK: Color = Color::rgb(200, 10, 20);
const PAPER: Color = Color::rgb(0, 0, 0);
const FACE: TextFace =
    TextFace { family: Family::Interface, bold: false, italic: false, size: TextSize::pixels(16) };

#[derive(Default)]
struct Shelf(BTreeMap<TextFace, Font>);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl FindFont for Shelf {
    fn font(&mut self, face: TextFace) -> Option<&mut Font> {
        let data = if face.bold { BOLD } else { REGULAR };
        Some(self.0.entry(face).or_insert_with(|| Font::new(data, 0, face.size, ()).unwrap()))
    }
}

fn rich(text: &str) -> RichText {
    RichText::new(text, FACE, INK)
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn width(text: &str) -> i32 {
    Shelf::default().font(FACE).unwrap().width(text)
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn line_height() -> i32 {
    Shelf::default().font(FACE).unwrap().line_height()
}

/// The text of each line, found by asking what is where.
fn lines(layout: &Layout) -> Vec<&str> {
    let mut lines: BTreeMap<i32, Range<usize>> = BTreeMap::new();
    for (at, letter) in layout.text().char_indices() {
        let end = at.saturating_add(letter.len_utf8());
        if let [rect] = layout.rects(&(at..end))[..] {
            lines.entry(rect.y()).and_modify(|line| line.end = end).or_insert(at..end);
        }
    }
    lines.into_values().filter_map(|line| layout.text().get(line)).collect()
}

#[test]
fn lines_break_where_unicode_says_and_spaces_hang() {
    let lay = |text: &str, room| lay_out(&rich(text), Some(room), &mut Shelf::default());
    // The space after the second word has no room, and needs none.
    let layout = lay("one two three", width("one two"));
    assert_eq!(lines(&layout), ["one two ", "three"]);
    assert_eq!(layout.size(), Size::new(width("one two"), 2 * line_height()));
    assert_eq!(lines(&lay("one two three", width("one two") - 1)), ["one ", "two ", "three"]);
    // Not before a bracket or a comma, after a hyphen, and never at a space that forbids it.
    assert_eq!(lines(&lay("aaa (bbb), ccc", width("aaa (bbb)"))), ["aaa ", "(bbb), ", "ccc"]);
    assert_eq!(lines(&lay("well-known", width("well-kn"))), ["well-", "known"]);
    assert_eq!(lines(&lay("a 10\u{a0}km b", width("10\u{a0}km"))), ["a ", "10\u{a0}km ", "b"]);
    // A word too long for any line breaks anywhere, and starts on a line of its own.
    let layout = lay("a wwwwwwww b", width("wwww"));
    assert_eq!(lines(&layout), ["a ", "wwww", "wwww ", "b"]);
    assert_eq!(lines(&lay("ab", 1)), ["a", "b"]);
}

#[test]
fn a_letter_with_its_accents_stays_whole() {
    let text = "we\u{301}e\u{301}e\u{301}";
    let layout = lay_out(&rich(text), Some(1), &mut Shelf::default());
    assert_eq!(layout.line_count(), 4);
    // An accent on a space: a line may end after a space, but not between those two.
    let layout = lay_out(&rich(" \u{301}b"), Some(1), &mut Shelf::default());
    assert_eq!(layout.line_count(), 2);
    assert_eq!(layout.nearest(Point::new(999, 0)), 3, "the first line has both");
    // A mark that ends between the two covers both, and one within a letter's bytes all of it.
    let shows = |bytes| {
        let layout = lay_out(&rich(text).mark(bytes, Mark::Rise(9)), None, &mut Shelf::default());
        layout.size().h() > line_height()
    };
    assert!(shows(1..2) && shows(2..3) && shows(3..4));
    assert!(!shows(4..4) && !shows(99..100));
}

#[test]
fn line_ends_are_kept_and_not_shown() {
    let count = |text: &str| {
        let layout = lay_out(&rich(text), None, &mut Shelf::default());
        assert_eq!(layout.size().h(), i32::try_from(layout.line_count()).unwrap() * line_height());
        (layout.line_count(), layout.size().w())
    };
    assert_eq!(count(""), (1, 0));
    assert_eq!(count("ab"), (1, width("ab")));
    assert_eq!(count("ab\n"), (2, width("ab")));
    assert_eq!(count("a\r\n\r\nab"), (3, width("ab")));
    assert_eq!(count("\u{2028}"), (2, 0));
}

#[test]
fn a_tab_goes_to_the_next_eighth_space() {
    let mut shelf = Shelf::default();
    let layout = lay_out(&rich("\ta\tb"), None, &mut shelf);
    let stop = 8 * width(" ");
    let x = |at: usize| layout.rects(&(at..at + 1))[0].x();
    assert_eq!((x(1), x(3)), (stop, 2 * stop));
    // The tab itself is one thing with a place.
    assert_eq!(layout.index_at(Point::new(stop - 1, 3)), Some(0));
}

#[test]
fn a_point_finds_the_letter_under_it() {
    let layout = lay_out(&rich("some words"), Some(width("some ")), &mut Shelf::default());
    let at = |x, y| layout.index_at(Point::new(x, y));
    let second = width("s");
    assert_eq!((at(0, 0), at(second - 1, 0), at(second, 0)), (Some(0), Some(0), Some(1)));
    assert_eq!((at(0, line_height() - 1), at(0, line_height())), (Some(0), Some(5)));
    assert_eq!((at(-1, 0), at(0, -1), at(0, 2 * line_height())), (None, None, None));
    assert_eq!(at(width("some "), 0), None, "beside the line");
}

#[test]
fn a_selection_can_start_anywhere_and_takes_words() {
    let text = "some words\r\n\r\nlast, one\n";
    let layout = lay_out(&rich(text), Some(width("some ")), &mut Shelf::default());
    let line = line_height();
    let near = |x, y: i32| layout.nearest(Point::new(x, y * line + 1));
    let s = width("s");
    assert_eq!((near(-9, -3), near(s / 2 - 1, 0), near(s / 2 + 1, 0)), (0, 0, 1));
    assert_eq!(near(999, 0), 5, "past the end of a line");
    assert_eq!((near(999, 1), near(5, 2), near(0, 3)), (10, 12, 14), "a line with nothing in it");
    assert_eq!((near(0, 5), near(0, 99)), (text.len(), text.len()));
    // Across lines, one rectangle each, and none for the empty one.
    let tops: Vec<i32> = layout.rects(&(2..18)).iter().map(|rect| rect.y() / line).collect();
    assert_eq!(tops, [0, 1, 3]);
    let word = |byte| text.get(layout.word_at(byte)).unwrap();
    assert_eq!((word(0), word(3), word(4), word(5)), ("some", "some", " ", "words"));
    assert_eq!((word(17), word(18), word(20), word(99)), ("last", ",", "one", ""));
}

/// A stranger's file may be made to take long. Each of these took seconds when every mark looked for
/// the start of its character again.
#[test]
fn what_is_one_character_without_end_takes_no_longer_than_other_text() {
    let joined = "\u{1f468}\u{200d}".repeat(20_000);
    let flags = "\u{1f1e9}\u{1f1ea}".repeat(20_000);
    for text in [joined, flags, "e\u{301}".repeat(50_000)] {
        let marks = 0..2000_usize;
        let part = text.len() / marks.len();
        let text = marks.fold(rich(&text), |text, number| {
            text.mark(number * part..number * part + 9, Mark::Bold)
        });
        let start = std::time::Instant::now();
        lay_out(&text, Some(700), &mut Shelf::default());
        // Some 10 ms in a release build.
        assert!(start.elapsed().as_millis() < 1500, "{:?}", start.elapsed());
    }
}

#[test]
fn styles_change_widths_and_heights_and_the_last_mark_wins() {
    let mut shelf = Shelf::default();
    let bold = TextFace { bold: true, size: TextSize::pixels(48), ..FACE };
    // 300 percent of the size, then half of that and double again.
    let text = rich("small LARGE")
        .mark(6..11, Mark::Scale(300))
        .mark(0..5, Mark::Color(PAPER))
        .mark(6..99, Mark::Bold)
        .mark(6..8, Mark::Scale(50))
        .mark(6..8, Mark::Scale(200));
    let layout = lay_out(&text, None, &mut shelf);
    let font = shelf.font(bold).unwrap();
    let expected = Size::new(width("small ") + font.width("LARGE"), font.line_height());
    assert_eq!(layout.size(), expected);
    // Both stand on one baseline: the small text is lower than the top of the line.
    let mut canvas = Canvas::new(expected).unwrap();
    layout.draw(&mut canvas, Point::new(0, 0), &mut shelf);
    let rows = |x: Range<i32>| {
        let inked = |y: &i32| x.clone().any(|x| canvas.pixel(x, *y) != Some(PAPER));
        let rows: Vec<i32> = (0..expected.h()).filter(inked).collect();
        (rows.first().copied(), rows.last().copied())
    };
    let ascent = shelf.font(bold).unwrap().ascent();
    assert_eq!(rows(0..width("small ")), (None, None), "drawn in the colour of the paper");
    let (first, last) = rows(width("small ")..expected.w());
    assert!(first.unwrap() < ascent / 2, "capitals are high");
    // The G hangs over the baseline by a pixel at most.
    assert!((ascent - 1..=ascent).contains(&last.unwrap()), "{last:?} {ascent}");
}

#[test]
fn what_is_behind_under_and_through_text_is_drawn() {
    let mut shelf = Shelf::default();
    let back = Color::rgb(0, 0, 90);
    let text = rich("ii  ii   ")
        .mark(0..9, Mark::Behind(back))
        .mark(4..9, Mark::Underline)
        .mark(4..9, Mark::Strike)
        .mark(4..9, Mark::Color(Color::rgb(0, 250, 0)));
    let layout = lay_out(&text, None, &mut shelf);
    let mut canvas = Canvas::new(Size::new(200, 40)).unwrap();
    layout.draw(&mut canvas, Point::new(3, 5), &mut shelf);
    let shown = 3 + width("ii  ii");
    assert_eq!(canvas.pixel(3, 5), Some(back));
    assert_eq!(canvas.pixel(3, 5 + line_height() - 1), Some(back));
    assert_eq!(canvas.pixel(3, 5 + line_height()), Some(PAPER));
    assert_eq!(canvas.pixel(shown - 1, 5), Some(back));
    assert_eq!(canvas.pixel(shown, 5), Some(PAPER), "the spaces at the end show nothing");
    // Rows of nothing but the text's colour, all the way across.
    let from = 3 + width("ii  ");
    let full = |y: &i32| (from..shown).all(|x| canvas.pixel(x, *y) == Some(Color::rgb(0, 250, 0)));
    let rules: Vec<i32> = (0..40).filter(full).collect();
    let base = 5 + shelf.font(FACE).unwrap().ascent();
    assert!(rules.iter().any(|&y| y < base - 2) && rules.iter().any(|&y| y >= base), "{rules:?}");
}

#[test]
fn room_for_a_picture_stands_on_the_line_and_breaks_like_a_word() {
    let mut shelf = Shelf::default();
    let size = Size::new(50, 40);
    let text = rich("ab \u{fffc} cd").mark(3..6, Mark::Room(size));
    let layout = lay_out(&text, None, &mut shelf);
    let ascent = shelf.font(FACE).unwrap().ascent();
    let place = Rect::new(width("ab "), 0, 50, 40);
    assert_eq!(layout.rooms().collect::<Vec<_>>(), [(3..6, place)]);
    assert_eq!(layout.size().h(), 40 + line_height() - ascent);
    assert_eq!(layout.index_at(Point::new(place.x() + 49, 1)), Some(3));
    let narrow = lay_out(&text, Some(50), &mut shelf);
    assert_eq!(narrow.line_count(), 3);
    assert_eq!(narrow.rooms().next().unwrap().1, Rect::new(0, line_height(), 50, 40));
}

#[test]
fn lines_stand_left_in_the_middle_or_right() {
    let mut shelf = Shelf::default();
    let mut left = |align, room| {
        let layout = lay_out(&rich("wide line\nx ").align(align), room, &mut shelf);
        layout.rects(&(10..11))[0].x()
    };
    assert_eq!(left(Align::Left, Some(300)), 0);
    assert_eq!(left(Align::Right, Some(300)), 300 - width("x"));
    assert_eq!(left(Align::Center, Some(300)), (300 - width("x")) / 2);
    assert_eq!(left(Align::Right, None), width("wide line") - width("x"));
}

#[test]
fn a_raised_part_makes_its_line_higher() {
    let mut shelf = Shelf::default();
    let height = |rise| {
        let text = rich("x2").mark(1..2, Mark::Rise(rise));
        lay_out(&text, None, &mut Shelf::default()).size().h()
    };
    assert_eq!(height(5), line_height() + 5);
    assert_eq!(height(-4), line_height() + 4);
    // A small one that stays within the line changes nothing.
    let text = rich("x2").mark(1..2, Mark::Rise(3)).mark(1..2, Mark::Scale(50));
    assert_eq!(lay_out(&text, None, &mut shelf).size().h(), line_height());
}

#[test]
fn only_what_the_clip_shows_is_drawn_and_it_is_the_same() {
    let mut shelf = Shelf::default();
    let layout = lay_out(&rich(&"some words ".repeat(60)), Some(150), &mut shelf);
    let size = Size::new(150, layout.size().h());
    let (mut whole, mut parts) = (Canvas::new(size).unwrap(), Canvas::new(size).unwrap());
    layout.draw(&mut whole, Point::new(0, 0), &mut shelf);
    for y in (0..size.h()).step_by(7) {
        parts.clipped(Rect::new(0, y, 150, 7), |canvas| {
            layout.draw(canvas, Point::new(0, 0), &mut shelf);
        });
    }
    assert_eq!(whole.rows(Rect::of(size)), parts.rows(Rect::of(size)));
}

/// The accent is kept from the space by an invisible sign, which also makes the line go from right to left.
#[test]
fn a_space_hangs_out_of_its_line_whatever_has_no_width_after_it() {
    let layout = lay_out(&rich("( \u{200f}\u{300}"), Some(3), &mut Shelf::default());
    let bracket = layout.rects(&(0..1));
    assert_eq!(bracket.iter().map(|rect| rect.x()).collect::<Vec<_>>(), [0]);
}

fn any_mark() -> impl Strategy<Value = Mark> {
    prop_oneof![
        Just(Mark::Bold),
        Just(Mark::Italic),
        Just(Mark::Underline),
        Just(Mark::Behind(INK)),
        any::<u16>().prop_map(Mark::Scale),
        any::<i32>().prop_map(Mark::Rise),
        (0..90_i32).prop_map(Mark::Rise),
        (any::<i32>(), any::<i32>()).prop_map(|(w, h)| Mark::Room(Size::new(w, h))),
        (0..60_i32, 0..60_i32).prop_map(|(w, h)| Mark::Room(Size::new(w, h))),
    ]
}

proptest! {
    /// Any text and marks, however wrong: every line fits, and each character that shows is found
    /// again where it is said to be.
    #[test]
    fn any_text_is_laid_out_within_its_room(
        text in "([a-z \t\n,()-]|[\u{300}-\u{304}\u{200b}-\u{200f}\u{4e00}-\u{4e09}\u{2028}😀]){0,40}",
        marks in prop::collection::vec((0..60_usize, 0..60_usize, any_mark()), 0..6),
        // No rectangle is further to the right than that, where a text may stand that begins there.
        room in prop_oneof![1..200_i32, any::<i32>().prop_map(|room| room.min(1 << 28))],
    ) {
        let mut shelf = Shelf::default();
        let mut styled = rich(&text);
        let mut tame = true;
        for (from, to, mark) in marks {
            tame &= !matches!(mark, Mark::Rise(_) | Mark::Room(_) | Mark::Scale(_));
            styled = styled.mark(from..to, mark);
        }
        let layout = lay_out(&styled, Some(room), &mut shelf);
        let mut canvas = Canvas::new(Size::new(80, 80)).unwrap();
        layout.draw(&mut canvas, Point::new(0, 0), &mut shelf);
        let anywhere = layout.index_at(Point::new(5, 5));
        prop_assert!(anywhere.is_none_or(|at| text.is_char_boundary(at)));
        for y in [-5, 5, 30, 70, 9999] {
            let nearest = layout.nearest(Point::new(y, y));
            prop_assert!(text.is_char_boundary(nearest));
        }
        for (at, letter) in text.grapheme_indices(true) {
            let bytes = at..at.saturating_add(letter.len());
            let rects = layout.rects(&bytes);
            prop_assert!(layout.word_at(at).contains(&at));
            prop_assert!(rects.len() <= 1, "one character is on one line");
            if let [rect] = rects[..] && tame {
                let found = layout.index_at(Point::new(rect.x(), rect.y()));
                prop_assert!(found.is_some_and(|found| found <= at) || at == 0);
                let fits = rect.right() <= room || letter.starts_with([' ', '\t']);
                prop_assert!(fits || rect.x() == 0, "{rect:?} {room}");
            }
        }
    }
}
