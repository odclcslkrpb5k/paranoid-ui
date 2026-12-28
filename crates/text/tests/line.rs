//! Lines of scripts whose letters join, change places or go from right to left, with small parts of Noto's fonts.

use std::process::Command;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_ui_text::{
    Align, Fallback, FindFont, Font, Layout, RichText, Source, TextFace, TextSize, lay_out,
};
use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation;

const LATIN: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
/// Has some Latin letters and nothing else.
const FEW: &[u8] = include_bytes!("../../../fixtures/fonts/no-capital-a.ttf");
const ARABIC: &[u8] = include_bytes!("../../../fixtures/fonts/arabic-subset.ttf");
const HEBREW: &[u8] = include_bytes!("../../../fixtures/fonts/hebrew-subset.ttf");
const HINDI: &[u8] = include_bytes!("../../../fixtures/fonts/devanagari-subset.ttf");
const INK: Color = Color::rgb(255, 255, 255);

/// "Shalom".
const SHALOM: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
/// "Peace", in Arabic, with letters that join and two that become one.
const SALAM: &str = "\u{633}\u{644}\u{627}\u{645}";
/// "Hindi", in Hindi: the first sign is written after its letter and stands before it.
const HINDI_WORD: &str = "\u{939}\u{93f}\u{928}\u{94d}\u{926}\u{940}";

/// Has a font for each of the scripts.
struct Others;

impl Fallback for Others {
    fn find(&mut self, c: char) -> Option<(Box<dyn Source>, u32)> {
        let font = match c {
            '\u{590}'..='\u{5ff}' => HEBREW,
            '\u{600}'..='\u{6ff}' => ARABIC,
            '\u{900}'..='\u{97f}' => HINDI,
            _ => return None,
        };
        Some((Box::new(font.to_vec()), 0))
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn font(size: u16) -> Font {
    Font::new(LATIN, 0, TextSize::pixels(size), Others).unwrap()
}

/// The text drawn at 10, 10, as how dark each pixel is.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn drawn(draw: impl FnOnce(&mut Canvas)) -> Vec<u8> {
    let mut canvas = Canvas::new(Size::new(400, 60)).unwrap();
    draw(&mut canvas);
    canvas.rows(Rect::of(canvas.size())).as_chunks::<4>().0.iter().map(|pixel| pixel[0]).collect()
}

fn line(font: &mut Font, text: &str) -> Vec<u8> {
    drawn(|canvas| font.draw(canvas, 10, 10, text, INK))
}

/// The columns from one to another of what was drawn.
fn columns(pixels: &[u8], from: i32, to: i32) -> Vec<Vec<u8>> {
    let columns = usize::try_from(from).unwrap_or(0)..usize::try_from(to).unwrap_or(0);
    let part = |row: &[u8]| row.get(columns.clone()).unwrap_or_default().to_vec();
    pixels.chunks(400).map(part).collect()
}

struct Shelf(Font);

impl FindFont for Shelf {
    fn font(&mut self, _face: TextFace) -> Option<&mut Font> {
        Some(&mut self.0)
    }
}

fn paragraph(text: &str, room: Option<i32>, align: Align) -> Layout {
    let size = TextSize::pixels(20);
    let face = TextFace { family: <_>::default(), bold: false, italic: false, size };
    let rich = RichText::new(text, face, INK).align(align);
    lay_out(&rich, room, &mut Shelf(font(20)))
}

#[test]
fn words_are_as_wide_as_harfbuzz_makes_them() {
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let arabic = "\u{645}\u{631}\u{62d}\u{628}\u{627}";
    let vowels = "\u{645}\u{64f}\u{62d}\u{64e}\u{645}\u{651}\u{64e}\u{62f}";
    let points = "\u{5e9}\u{5c1}\u{5b8}\u{5dc}\u{5d5}\u{5b9}\u{5dd}";
    let hindi = "\u{915}\u{94d}\u{937}\u{924}\u{94d}\u{930}\u{93f}\u{92f}";
    for (file, data, words) in [
        ("arabic-subset.ttf", ARABIC, [SALAM, arabic, vowels]),
        ("hebrew-subset.ttf", HEBREW, [SHALOM, points, "\u{5d0}"]),
        ("devanagari-subset.ttf", HINDI, [HINDI_WORD, hindi, "\u{915}\u{93f}"]),
    ] {
        let script = format!("{root}/crates/text/tests/harfbuzz_widths.py");
        let path = format!("{root}/fixtures/fonts/{file}");
        let output = Command::new("python3").arg(script).arg(path).args(words).output().unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let widths = String::from_utf8(output.stdout).unwrap();
        assert_eq!(widths.lines().count(), words.len());
        for (word, em) in words.iter().zip(widths.lines()) {
            let mut own = Font::new(data, 0, TextSize::pixels(100), ()).unwrap();
            let expected = em.parse::<f32>().unwrap() * 100.0;
            let width = f32::from(i16::try_from(own.width(word)).unwrap());
            assert!((width - expected).abs() <= 0.51, "{word}: {width} and not {expected}");
            // The same from a font that stands in, of which only parts are read.
            let mut latin = Font::new(FEW, 0, TextSize::pixels(100), Others).unwrap();
            assert_eq!(latin.width(word), own.width(word), "{word}");
        }
    }
}

#[test]
fn letters_join_and_signs_change_places() {
    let mut font = font(30);
    // Alone each has its own form, which is wider.
    let apart: i32 = SALAM.chars().map(|c| font.width(c.encode_utf8(&mut [0; 4]))).sum();
    assert!(font.width(SALAM) < apart, "{} {apart}", font.width(SALAM));
    // There is ink in every column between two that join: no seam.
    let (seen, meem) = ("\u{633}", "\u{645}");
    let joined = line(&mut font, &[seen, meem].concat());
    let inked = |x: usize| joined.chunks(400).any(|row| row[x] > 100);
    let across: Vec<usize> = (0..400).filter(|&x| inked(x)).collect();
    assert_eq!(across.len(), across[across.len() - 1] - across[0] + 1, "{across:?}");
    // The sign for "i" is written after "h" and stands before it. It is one with it for a caret.
    let whole = font.width("\u{939}\u{93f}");
    assert_eq!(font.width_to("\u{939}\u{93f}", 3), whole);
    let begins = |font: &mut Font, text: &str| columns(&line(font, text), 0, 10 + whole / 3);
    assert_ne!(begins(&mut font, "\u{939}\u{93f}"), begins(&mut font, "\u{939}"));
}

/// The middle of a word's ink is where it is in letters four times as large. On whole pixels each letter would be up to three
/// quarters of one away from its place, and what joins would show it.
#[test]
fn letters_that_join_stand_between_pixels() {
    let middle = |size: u16| {
        let pixels = line(&mut font(size), &"\u{633}".repeat(7));
        let ink = |(at, &dark): (usize, &u8)| (at % 400 * usize::from(dark), usize::from(dark));
        let ink: Vec<(usize, usize)> = pixels.iter().enumerate().map(ink).collect();
        let far: u32 = ink.iter().map(|ink| ink.0).sum::<usize>().try_into().unwrap();
        let all: u32 = ink.iter().map(|ink| ink.1).sum::<usize>().try_into().unwrap();
        f64::from(far) / f64::from(all) - 9.5
    };
    for size in [7, 8, 10] {
        let away = middle(size) - middle(size * 4) / 4.0;
        assert!(away.abs() < 0.1, "{away} at {size}");
    }
}

#[test]
fn what_goes_from_right_to_left_does_and_numbers_do_not() {
    let mut font = font(20);
    let text = format!("ab {SHALOM} cd 12");
    let pixels = line(&mut font, &text);
    // The word stands where it would, and is the same as by itself.
    let left = font.width("ab ");
    let word = font.width(SHALOM);
    let alone = line(&mut font, SHALOM);
    assert_eq!(font.spans(&text, 3..11), [(left, word)]);
    let there = columns(&pixels, 10 + left, 10 + left + word);
    assert_eq!(there, columns(&alone, 10, 10 + word));
    // Its first letter is its last one from the left, where the caret before it is too.
    let first = font.width("\u{5e9}");
    assert_eq!(font.spans(&text, 3..5), [(left + word - first, first)]);
    assert_eq!(font.width_to(&text, 3), left + word);
    assert_eq!(font.width_to(&text, 5), left + word - first);
    assert_eq!(font.width_to(&text, 0), 0);
    assert_eq!(font.width_to(&text, text.len()), font.width(&text));
    // From the "b" into the word is in two places.
    assert_eq!(font.spans(&text, 1..5).len(), 2);
    // A line that begins with it goes that way as a whole: the word is on the right of the number, and brackets turn.
    let line = format!("{SHALOM} (12)");
    let all = font.width(&line);
    assert_eq!(font.spans(&line, 0..8), [(all - word, word)]);
    let bracket = font.width("(");
    assert_eq!(font.spans(&line, 12..13), [(0, bracket)]);
    let number = font.width("12");
    assert_eq!(font.spans(&line, 10..12), [(bracket, number)]);
}

#[test]
fn an_accent_stands_on_its_letter() {
    let mut font = font(20);
    // As macOS writes names, and as others do.
    let (parts, whole) = ("Cafe\u{301}.txt", "Caf\u{e9}.txt");
    assert_eq!(font.width(parts), font.width(whole));
    assert_eq!(line(&mut font, parts), line(&mut font, whole));
}

/// `photo[...]gpj.exe` must not look like `photoexe.jpg`.
#[test]
fn a_name_cannot_turn_itself_around() {
    let mut font = font(20);
    let plain = line(&mut font, "photogpj.exe");
    for sign in ['\u{202e}', '\u{202b}', '\u{2067}', '\u{200f}', '\u{61c}', '\u{2068}', '\u{202d}']
    {
        let name = format!("photo{sign}gpj.exe");
        assert_eq!(line(&mut font, &name), plain, "{sign:?}");
        let name = format!("{sign}photogpj{sign}.exe");
        assert_eq!(line(&mut font, &name), plain, "{sign:?}");
    }
    // Nor in a paragraph can letters be turned.
    let mut shelf = Shelf(font);
    let of = |text: &str, shelf: &mut Shelf| {
        let layout = paragraph(text, None, Align::Left);
        drawn(|canvas| layout.draw(canvas, Point::new(10, 10), shelf))
    };
    for end in ["", " \u{5d0}"] {
        let turned = of(&format!("photo\u{202e}gpj.exe{end}"), &mut shelf);
        assert_eq!(turned, of(&format!("photogpj.exe{end}"), &mut shelf));
    }
}

#[test]
fn a_paragraph_begins_where_its_language_does() {
    let mut font = font(20);
    let text = format!("{SHALOM} ab {SHALOM}\nab {SHALOM}");
    let layout = paragraph(&text, Some(300), Align::Start);
    let word = font.width(SHALOM);
    // The first on the right, with its first word there; the second on the left.
    let rects = layout.rects(&(0..8));
    assert_eq!((rects.len(), rects[0].x(), rects[0].right()), (1, 300 - word, 300));
    assert_eq!(layout.rects(&(9..11))[0].right(), 300 - word - font.width(" "));
    assert_eq!(layout.rects(&(21..23))[0].x(), 0);
    let left = paragraph(&text, Some(300), Align::Left);
    assert_eq!(left.rects(&(12..20))[0].x(), 0, "its last word is the leftmost");
    // A point finds the letters where they are: the first is on the right.
    let first = font.width("\u{5e9}");
    assert_eq!(layout.index_at(Point::new(299, 5)), Some(0));
    assert_eq!(layout.index_at(Point::new(299 - first, 5)), Some(2));
    assert_eq!(layout.nearest(Point::new(400, 5)), 0, "beside it is before its start");
    assert_eq!(layout.nearest(Point::new(-5, 5)), 20, "and after its end");
    assert_eq!(layout.nearest(Point::new(300 - first + 1, 5)), 2);
    // A selection from the middle of one into the other is in two places.
    assert_eq!(layout.rects(&(4..10)).len(), 2);
    // It is drawn as a line of its own is.
    let layout = paragraph(SALAM, None, Align::Start);
    let mut shelf = Shelf(font);
    let own = line(&mut shelf.0, SALAM);
    assert_eq!(drawn(|canvas| layout.draw(canvas, Point::new(10, 10), &mut shelf)), own);
}

#[test]
fn the_space_that_a_line_ends_with_hangs_out_of_it() {
    let mut font = font(20);
    let word = font.width(SHALOM);
    let text = format!("{SHALOM} {SHALOM}");
    let layout = paragraph(&text, Some(word + 1), Align::Start);
    assert_eq!(layout.line_count(), 2);
    assert_eq!((layout.size().w(), layout.rects(&(0..8))[0].x()), (word, 1));
    // Hebrew in a paragraph that goes to the right: the space is on the right of it.
    let text = format!("a {SHALOM} a");
    let layout = paragraph(&text, Some(font.width("a ") + word + 1), Align::Start);
    assert_eq!(layout.line_count(), 2);
    assert_eq!(layout.rects(&(2..10))[0].x(), font.width("a "));
    assert_eq!(layout.rects(&(10..11))[0].x(), font.width("a ") + word);
}

fn mixed() -> impl Strategy<Value = String> {
    "([a-c ().1-3-]|[\u{5d0}-\u{5d5}\u{5b7}\u{5bc}]|[\u{627}\u{628}\u{633}\u{644}\u{645}\u{64e}\u{660}-\u{663}]|[\u{915}\u{928}\u{926}\u{93f}\u{940}\u{94d}]|[\u{200b}-\u{200f}\u{202a}-\u{202e}\u{2066}-\u{2069}\u{301}]|\u{1f600}){0,40}"
}

/// The letter before a cut is the last of its word there, and may be wider than it was.
#[test]
fn joined_letters_made_to_fit_fit() {
    let mut font = font(20);
    let least = font.width("\u{2026}");
    let long = [SALAM, SHALOM, HINDI_WORD, SALAM].join(" - ");
    // Found by the test of any text below.
    let mixed = "\u{1f600} \u{1f600}\u{5d0}\u{5d1}\u{1f600}\u{627}\u{301}\u{2066}";
    let marks = "\u{938}\u{93e}\u{93f} -\u{93f}\u{64e}";
    for text in [&*long, mixed, marks] {
        for room in least..font.width(text) {
            for fitted in [font.shorten(text, room).into_owned(), font.cut(text, room).into_owned()]
            {
                assert!(fitted.contains('\u{2026}'));
                assert!(font.width(&fitted) <= room, "{fitted:?} in {room}");
            }
        }
    }
}

proptest! {
    #[test]
    fn a_line_is_as_wide_as_its_letters(text in mixed(), at in 0..40_usize) {
        let mut font = font(20);
        let width = font.width(&text);
        let at = text.floor_char_boundary(at);
        let all: i32 = font.spans(&text, 0..text.len()).iter().map(|span| span.1).sum();
        prop_assert_eq!(all, width);
        let parts = [font.spans(&text, 0..at), font.spans(&text, at..text.len())].concat();
        prop_assert_eq!(parts.iter().map(|span| span.1).sum::<i32>(), width);
        prop_assert!((0..=width).contains(&font.width_to(&text, at)));
    }

    #[test]
    fn a_line_made_to_fit_fits(text in mixed(), room in 15..200_i32) {
        let mut font = font(20);
        for fitted in [font.shorten(&text, room).into_owned(), font.cut(&text, room).into_owned()] {
            prop_assert!(font.width(&fitted) <= room.max(font.width("\u{2026}")), "{fitted:?}");
            let is_cut = fitted.contains('\u{2026}');
            prop_assert!(fitted == text || is_cut);
        }
        let lines = font.wrap(&text, room, usize::MAX);
        let shown = |text: &str| text.chars().filter(|c| *c != ' ').collect::<String>();
        prop_assert_eq!(shown(&lines.concat()), shown(&text));
    }

    /// What a paragraph says of its letters agrees with itself, whatever the text.
    #[test]
    fn a_paragraph_finds_its_letters(text in mixed(), room in 30..300_i32) {
        let layout = paragraph(&text, Some(room), Align::Start);
        let mut shelf = Shelf(font(20));
        drop(drawn(|canvas| layout.draw(canvas, Point::new(10, 10), &mut shelf)));
        for (at, c) in text.grapheme_indices(true) {
            let rects = layout.rects(&(at..at.saturating_add(c.len())));
            prop_assert!(rects.len() <= 1);
            for rect in rects {
                let inside = Point::new(rect.x(), rect.y());
                prop_assert_eq!(layout.index_at(inside), Some(at), "{:?}", c);
            }
        }
        for x in [-9, 0, 40, 999] {
            prop_assert!(text.is_char_boundary(layout.nearest(Point::new(x, 5))));
        }
    }
}
