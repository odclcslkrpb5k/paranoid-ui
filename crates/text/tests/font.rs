//! Real font files, whole and damaged.

use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color, Rect, Size};
use paranoid_ui_text::{Fallback, Font, FontError, MAX_FONT_BYTES, Source, TextSize};
use proptest::prelude::*;

const REGULAR: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
const WHITE: Color = Color::rgb(255, 255, 255);

/// Draws and returns the bounding box of what changed.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn inked(font: &mut Font, text: &str) -> Rect {
    let mut canvas = Canvas::new(Size::new(200, 60)).unwrap();
    font.draw(&mut canvas, 10, 10, text, WHITE);
    let mut ink = Rect::default();
    for y in 0..60 {
        for x in 0..200 {
            if canvas.pixel(x, y) != Some(Color::rgb(0, 0, 0)) {
                ink = ink.union(Rect::new(x, y, 1, 1));
            }
        }
    }
    ink
}

#[test]
fn widths_and_heights_are_freetypes() {
    for (pixels, widths, ascent, height) in [WIDTHS_13, WIDTHS_20] {
        let mut font = Font::new(REGULAR.to_vec(), 0, TextSize::pixels(pixels), ()).unwrap();
        let measured = ["Hello, world", "Save", "WAVE 0123"].map(|text| font.width(text));
        assert_eq!(measured, widths, "{pixels} px");
        assert_eq!((font.ascent(), font.line_height()), (ascent, height), "{pixels} px");
    }
}

/// Pixels per em, the widths, the ascent and the line height, all measured by `FreeType` 2 (through
/// Pillow 13.0.0, the advance of each character rounded).
type Expected = (u16, [i32; 3], i32, i32);
const WIDTHS_13: Expected = (13, [67, 30, 71], 12, 15);
const WIDTHS_20: Expected = (20, [103, 45, 108], 19, 24);

/// 10 points at 96 dots per inch, against Pango 1.52. A "w" is left out: the font's own hints, which
/// Pango does not run by default, make it 9 wide and not 10.
#[test]
fn a_size_between_whole_pixels_measures_as_pango_does() {
    let mut font = Font::new(REGULAR.to_vec(), 0, TextSize::parts(853), ()).unwrap();
    assert_eq!(font.line_height(), 16);
    let texts = ["Quick", "fox jumps over the lazy dog"];
    assert_eq!(texts.map(|text| font.width(text)), [34, 161]);
}

#[test]
fn a_letter_stands_on_the_baseline_and_a_descender_hangs_below() {
    let mut font = Font::new(REGULAR.to_vec(), 0, TextSize::pixels(20), ()).unwrap();
    let baseline = 10 + font.ascent();
    assert_eq!(inked(&mut font, "H").bottom(), baseline);
    assert!(inked(&mut font, "g").bottom() > baseline + 2);
    assert_eq!(inked(&mut font, "H").h(), 14, "Liberation's capitals are 0.69 em");
}

#[test]
fn control_characters_take_no_room_and_draw_nothing() {
    let mut font = Font::new(REGULAR.to_vec(), 0, TextSize::pixels(13), ()).unwrap();
    assert_eq!(font.width("a\n\u{1b}\0b"), font.width("ab"));
    assert!(inked(&mut font, "\n\t\u{7f}").is_empty());
    // A character the font lacks is visible as the font's sign for it.
    assert!(!inked(&mut font, "\u{4e2d}").is_empty());
}

#[test]
fn what_is_no_font_is_refused() {
    let new = |data: Vec<u8>, face, pixels| Font::new(data, face, pixels, ()).unwrap_err();
    assert_eq!(new(Vec::new(), 0, TextSize::pixels(13)), FontError::Unreadable);
    assert_eq!(new(b"GIF89a not a font".to_vec(), 0, TextSize::pixels(13)), FontError::Unreadable);
    assert_eq!(new(REGULAR.to_vec(), 1, TextSize::pixels(13)), FontError::Unreadable);
    assert_eq!(new(REGULAR.to_vec(), 0, TextSize::pixels(0)), FontError::Size(TextSize::pixels(0)));
    assert_eq!(
        new(REGULAR.to_vec(), 0, TextSize::pixels(257)),
        FontError::Size(TextSize::pixels(257))
    );
    assert_eq!(new(vec![0; MAX_FONT_BYTES + 1], 0, TextSize::pixels(13)), FontError::TooLarge);
}

#[test]
fn ever_new_characters_do_not_break_the_cache() {
    let mut font = Font::new(REGULAR.to_vec(), 0, TextSize::pixels(8), ()).unwrap();
    let before = font.width("abc");
    let many: String = ('\u{100}'..'\u{2000}').collect();
    font.width(&many);
    assert_eq!(font.width("abc"), before);
}

/// Offers one font for everything and counts how often it is asked.
struct Offer(Vec<u8>, Arc<std::sync::atomic::AtomicUsize>);

impl Fallback for Offer {
    fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
        self.1.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Some((Box::new(self.0.clone()), 0))
    }
}

/// A font with no "A" of its own: its character map says so.
fn without_a() -> Vec<u8> {
    include_bytes!("../../../fixtures/fonts/no-capital-a.ttf").to_vec()
}

#[test]
fn a_missing_character_comes_from_another_font() {
    let asked = Arc::default();
    let whole = Font::new(REGULAR.to_vec(), 0, TextSize::pixels(13), ()).unwrap();
    let mut whole = whole;
    let mut font = Font::new(
        without_a(),
        0,
        TextSize::pixels(13),
        Offer(REGULAR.to_vec(), Arc::clone(&asked)),
    )
    .unwrap();
    let mut alone = Font::new(without_a(), 0, TextSize::pixels(13), ()).unwrap();
    assert_ne!(inked(&mut alone, "A"), inked(&mut whole, "A"));
    assert_eq!(font.width("BAB"), whole.width("BAB"));
    assert_eq!(inked(&mut font, "BAB"), inked(&mut whole, "BAB"));
    assert_eq!(font.line_height(), whole.line_height());
    // Neither has this one: the sign for that, and no second question.
    for _ in 0..3 {
        assert_eq!(font.width("\u{4e2d}"), alone.width("\u{4e2d}"));
    }
    assert_eq!(asked.load(std::sync::atomic::Ordering::Relaxed), 2);
}

#[test]
fn a_fallback_that_is_no_font_is_passed_over() {
    let mut font =
        Font::new(without_a(), 0, TextSize::pixels(13), Offer(b"junk".to_vec(), Arc::default()))
            .unwrap();
    let mut alone = Font::new(without_a(), 0, TextSize::pixels(13), ()).unwrap();
    assert_eq!(font.width("A"), alone.width("A"));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    #[test]
    fn a_damaged_font_never_panics_and_keeps_lines_sane(
        damage in prop::collection::vec((0..REGULAR.len(), any::<u8>()), 1..200),
        head in prop::collection::vec((0..400_usize, any::<u8>()), 0..6),
        keep in prop_oneof![Just(REGULAR.len()), 0..REGULAR.len()],
    ) {
        let mut data = REGULAR.to_vec();
        for (at, byte) in damage.into_iter().chain(head) {
            data[at] = byte;
        }
        data.truncate(keep);
        if let Ok(mut font) = Font::new(data, 0, TextSize::pixels(13), ()) {
            prop_assert!((0..=52).contains(&font.line_height()));
            prop_assert!((0..=26 * 104).contains(&font.width("abcdefghijklmnopqrstuvwxyz")));
            inked(&mut font, "The quick brown fox, 0123456789 @&%");
        }
    }
}
