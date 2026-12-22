//! Real font files, whole and damaged.

use paranoid_ui_base::{Canvas, Color, Rect, Size};
use paranoid_ui_text::{Font, FontError, MAX_FONT_BYTES};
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
        let mut font = Font::new(REGULAR.to_vec(), 0, pixels).unwrap();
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

#[test]
fn a_letter_stands_on_the_baseline_and_a_descender_hangs_below() {
    let mut font = Font::new(REGULAR.to_vec(), 0, 20).unwrap();
    let baseline = 10 + font.ascent();
    assert_eq!(inked(&mut font, "H").bottom(), baseline);
    assert!(inked(&mut font, "g").bottom() > baseline + 2);
    assert_eq!(inked(&mut font, "H").h(), 14, "Liberation's capitals are 0.69 em");
}

#[test]
fn control_characters_take_no_room_and_draw_nothing() {
    let mut font = Font::new(REGULAR.to_vec(), 0, 13).unwrap();
    assert_eq!(font.width("a\n\u{1b}\0b"), font.width("ab"));
    assert!(inked(&mut font, "\n\t\u{7f}").is_empty());
    // A character the font lacks is visible as the font's sign for it.
    assert!(!inked(&mut font, "\u{4e2d}").is_empty());
}

#[test]
fn what_is_no_font_is_refused() {
    let new = |data: Vec<u8>, face, pixels| Font::new(data, face, pixels).unwrap_err();
    assert_eq!(new(Vec::new(), 0, 13), FontError::Unreadable);
    assert_eq!(new(b"GIF89a not a font".to_vec(), 0, 13), FontError::Unreadable);
    assert_eq!(new(REGULAR.to_vec(), 1, 13), FontError::Unreadable);
    assert_eq!(new(REGULAR.to_vec(), 0, 0), FontError::Size(0));
    assert_eq!(new(REGULAR.to_vec(), 0, 257), FontError::Size(257));
    assert_eq!(new(vec![0; MAX_FONT_BYTES + 1], 0, 13), FontError::TooLarge);
}

#[test]
fn ever_new_characters_do_not_break_the_cache() {
    let mut font = Font::new(REGULAR.to_vec(), 0, 8).unwrap();
    let before = font.width("abc");
    let many: String = ('\u{100}'..'\u{2000}').collect();
    font.width(&many);
    assert_eq!(font.width("abc"), before);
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
        if let Ok(mut font) = Font::new(data, 0, 13) {
            prop_assert!((0..=52).contains(&font.line_height()));
            prop_assert!((0..=26 * 104).contains(&font.width("abcdefghijklmnopqrstuvwxyz")));
            inked(&mut font, "The quick brown fox, 0123456789 @&%");
        }
    }
}
