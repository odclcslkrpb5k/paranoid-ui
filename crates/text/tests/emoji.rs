//! Emoji in colour, from a small part of Noto Color Emoji.

use paranoid_ui_base::{Canvas, Color, Rect, Size};
use paranoid_ui_text::{Fallback, Font, Source, TextSize};
use proptest::prelude::*;

const REGULAR: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
const EMOJI: &[u8] = include_bytes!("../../../fixtures/fonts/emoji-subset.ttf");
const PAPER: Color = Color::rgb(0, 0, 0);
const INK: Color = Color::rgb(200, 200, 200);

/// 136 of 109 pixels, at a size of 20.
const WIDE: i32 = 25;

const FACE: &str = "\u{1f600}";
const THUMB: &str = "\u{1f44d}";
const BROWN_THUMB: &str = "\u{1f44d}\u{1f3fd}";
const FLAG: &str = "\u{1f1e9}\u{1f1ea}";
const CODER: &str = "\u{1f468}\u{200d}\u{1f4bb}";
const KEY: &str = "1\u{fe0f}\u{20e3}";
const HEART: &str = "\u{2764}\u{fe0f}";

struct Colour(Vec<u8>);

impl Fallback for Colour {
    fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
        None
    }

    fn emoji(&mut self) -> Option<(Box<dyn Source>, u32)> {
        Some((Box::new(self.0.clone()), 0))
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn font(emoji: &[u8]) -> Font {
    Font::new(REGULAR, 0, TextSize::pixels(20), Colour(emoji.to_vec())).unwrap()
}

/// The text drawn at 5, 5.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn drawn(font: &mut Font, text: &str) -> Canvas {
    let mut canvas = Canvas::new(Size::new(120, 40)).unwrap();
    font.draw(&mut canvas, 5, 5, text, INK);
    canvas
}

fn pixels(canvas: &Canvas) -> &[u8] {
    canvas.rows(Rect::of(canvas.size()))
}

/// Pixels that are no shade of grey, from one column to another.
fn colours(canvas: &Canvas, from: i32, to: i32) -> usize {
    let across = usize::try_from(canvas.size().w()).unwrap_or(1);
    let columns = usize::try_from(from).unwrap_or(0)..usize::try_from(to).unwrap_or(0);
    let pixels = pixels(canvas).as_chunks::<4>().0.iter().enumerate();
    let is_coloured = |&(at, &[b, g, r, _]): &(usize, &[u8; 4])| {
        at.checked_rem(across).is_some_and(|x| columns.contains(&x)) && (r != g || g != b)
    };
    pixels.filter(is_coloured).count()
}

#[test]
fn what_is_one_emoji_is_one_picture_and_each_is_another() {
    let mut font = font(EMOJI);
    let mut seen: Vec<Vec<u8>> = Vec::new();
    for emoji in [FACE, THUMB, BROWN_THUMB, FLAG, CODER, KEY, HEART] {
        assert_eq!(font.width(emoji), WIDE, "{emoji:?}");
        let canvas = drawn(&mut font, emoji);
        // The flag is the smallest of them.
        assert!(colours(&canvas, 5, 5 + WIDE) > 200, "{emoji:?}");
        assert_eq!(colours(&canvas, 5 + WIDE, 120), 0, "{emoji:?}");
        assert!(!seen.iter().any(|other| other == pixels(&canvas)), "{emoji:?}");
        seen.push(pixels(&canvas).to_vec());
    }
}

#[test]
fn they_stand_on_the_line_among_letters() {
    let mut font = font(EMOJI);
    let letters = font.width("a");
    let text = format!("a{FACE}a");
    assert_eq!(font.width(&text), letters * 2 + WIDE);
    let canvas = drawn(&mut font, &text);
    assert_eq!(colours(&canvas, 0, 5 + letters), 0, "the letters have their colour");
    assert!(colours(&canvas, 5 + letters, 5 + letters + WIDE) > 200);
    // From a little under the baseline to a little over the capitals.
    let inked = |y: &i32| (30..34).any(|x| canvas.pixel(x - WIDE / 2 + letters, *y) != Some(PAPER));
    let rows: Vec<i32> = (0..40).filter(inked).collect();
    let base = 5 + font.ascent();
    let (top, bottom) = (rows[0], rows[rows.len() - 1]);
    assert!((base - 20..base - 13).contains(&top), "{top} {base}");
    assert!((base..base + 6).contains(&bottom), "{bottom} {base}");
}

#[test]
fn signs_of_text_stay_text_unless_asked_for() {
    let mut font = font(EMOJI);
    // Liberation Sans has the digit, and no heart: then the picture is better than a sign for nothing.
    for text in ["1", "1\u{fe0f}", "\u{1f600}\u{fe0e}", "\u{a9}", "na\u{ef}ve \u{201c}x\u{201d}"] {
        let canvas = drawn(&mut font, text);
        assert_eq!(colours(&canvas, 0, 120), 0, "{text:?}");
    }
    assert!(colours(&drawn(&mut font, "\u{2764}"), 0, 120) > 200);
    assert_eq!(font.width("a\u{200d}\u{fe0f}b\u{feff}"), font.width("ab"), "nothing to see");
}

#[test]
fn what_the_font_has_no_one_picture_for_stands_side_by_side() {
    let mut font = font(EMOJI);
    let text = "\u{1f600}\u{200d}\u{1f4bb}";
    assert_eq!(font.width(text), 2 * WIDE);
    let canvas = drawn(&mut font, text);
    assert!(colours(&canvas, 5, 5 + WIDE) > 200 && colours(&canvas, 5 + WIDE, 5 + 2 * WIDE) > 200);
    // One it has nothing of is the usual sign.
    let mut none = Font::new(REGULAR, 0, TextSize::pixels(20), ()).unwrap();
    assert_eq!(font.width("\u{1f680}"), none.width("\u{1f680}"));
    assert_eq!(colours(&drawn(&mut none, FACE), 0, 120), 0);
    // As many as anyone likes joined to one: letters again, and soon done.
    let long = "\u{1f468}\u{200d}".repeat(50_000);
    assert!(font.width(&long) > 0);
}

#[test]
fn only_a_part_of_one_may_be_drawn() {
    let mut font = font(EMOJI);
    let whole = drawn(&mut font, FACE);
    let mut parts = Canvas::new(whole.size()).unwrap();
    for x in (0..120).step_by(7) {
        parts.clipped(Rect::new(x, 0, 7, 40), |canvas| font.draw(canvas, 5, 5, FACE, INK));
    }
    assert_eq!(pixels(&whole), pixels(&parts));
}

proptest! {
    /// A font file is outside data. Whatever is wrong with it costs a picture, and not the program.
    #[test]
    fn a_damaged_font_costs_pictures_at_most(
        damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>(), 0..400_usize), 1..12),
        keep in 0..=EMOJI.len(),
    ) {
        let mut data = EMOJI.get(..keep.max(EMOJI.len() / 2)).unwrap_or_default().to_vec();
        for (at, value, head) in damage {
            // As often where the tables are as anywhere.
            let length = if head % 2 == 0 { data.len() } else { 6000.min(data.len()) };
            data[at.index(length)] = value;
        }
        let mut font = font(&data);
        for emoji in [FACE, BROWN_THUMB, FLAG, CODER, KEY, HEART] {
            prop_assert!((0..=2000).contains(&font.width(emoji)));
            drop(drawn(&mut font, emoji));
        }
    }
}

#[test]
#[ignore = "for a person: every sequence in EMOJI_TEST, Unicode's emoji-test.txt, with the font in EMOJI_FONT"]
fn every_emoji_of_unicode_is_one_picture() {
    let list = std::fs::read_to_string(std::env::var("EMOJI_TEST").unwrap()).unwrap();
    let mut font = font(&std::fs::read(std::env::var("EMOJI_FONT").unwrap()).unwrap());
    let mut count = 0;
    for line in list.lines().filter(|line| !line.starts_with('#') && line.contains(';')) {
        let codes = line.split(';').next().unwrap().split_whitespace();
        let emoji: String = codes
            .map(|code| char::from_u32(u32::from_str_radix(code, 16).unwrap()).unwrap())
            .collect();
        // Without the sign that asks for a picture some are signs of text, if a font has those.
        if emoji.contains('\u{fe0f}') || line.contains("fully-qualified") {
            assert_eq!(font.width(&emoji), WIDE, "{line}");
            let canvas = drawn(&mut font, &emoji);
            let inked = pixels(&canvas)
                .as_chunks::<4>()
                .0
                .iter()
                .any(|&[b, g, r, _]| (b, g, r) != (0, 0, 0));
            assert!(inked, "{line}");
            count += 1;
        }
    }
    assert!(count > 3000, "{count}");
}
