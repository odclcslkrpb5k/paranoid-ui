//! Letters that stand nearer than usual, against `HarfBuzz`, which GTK uses.

use std::process::Command;

use paranoid_ui_base::{Canvas, Color, Point, Size};
use paranoid_ui_text::{Align, Family, FindFont, Font, RichText, TextFace, TextSize, lay_out};
use proptest::prelude::*;

const FONT: &str =
    concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/fonts/LiberationSans-Regular.ttf");
const LETTERS: &str = "AFLPTVWYafkrtvwy.,-:'\u{2019}\u{e9}\u{c4}\u{df}10\u{413}\u{422}\u{430}\u{434}\u{391}\u{3a5}\u{3bf}";

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn font(path: &str, size: u16) -> Font {
    Font::new(std::fs::read(path).unwrap(), 0, TextSize::pixels(size), ()).unwrap()
}

/// The pairs whose kerning is another than `HarfBuzz`'s, and how many have any.
#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "a test helper: a panic is the failure"
)]
fn compare(path: &str, letters: &str) -> (Vec<String>, usize) {
    let python = std::env::var("GTK_PYTHON").unwrap_or_else(|_| String::from("python3"));
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/harfbuzz_kerning.py");
    let output = Command::new(python).args([script, path, letters]).output().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    let mut font = font(path, 256);
    let (mut wrong, mut count) = (Vec::new(), 0);
    assert_eq!(
        said.lines().count(),
        letters.chars().count(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for (first, row) in letters.chars().zip(said.lines()) {
        for (second, theirs) in letters.chars().zip(row.split(' ')) {
            let theirs: f32 = theirs.parse().unwrap();
            let pair: String = [first, second].iter().collect();
            let alone = font.width(&first.to_string()) + font.width(&second.to_string());
            let ours = f32::from(i16::try_from(font.width(&pair) - alone).unwrap());
            count += usize::from(theirs != 0.0);
            // Rounded, and a hair more for what is just between two pixels.
            if (ours - theirs).abs() > 0.501 {
                wrong.push(format!("{pair}: {ours}, not {theirs}"));
            }
        }
    }
    (wrong, count)
}

/// `Liberation Sans` lists each pair. The other two were made for this: one with classes of letters, several
/// tables of which one has the say, and other pairs for each script, and one with the table there was before.
#[test]
fn pairs_stand_as_harfbuzz_has_them() {
    let made = "AVWTo\u{e9}\u{435}\u{422}\u{413}\u{430}\u{391}\u{3a5}\u{3bf}.,";
    for (name, letters, least) in
        [("LiberationSans-Regular", LETTERS, 40), ("kern-classes", made, 14), ("kern-old", made, 5)]
    {
        let path = format!("{}/../../fixtures/fonts/{name}.ttf", env!("CARGO_MANIFEST_DIR"));
        let (wrong, count) = compare(&path, letters);
        assert_eq!(wrong, Vec::<String>::new(), "{name}");
        assert!(count >= least, "{count} pairs of {name} have any");
    }
}

/// The one style that these tests set.
struct One(Font);

impl FindFont for One {
    fn font(&mut self, _face: TextFace) -> Option<&mut Font> {
        Some(&mut self.0)
    }
}

/// Where each pixel that is not black is.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn drawn(draw: impl FnOnce(&mut Canvas)) -> Vec<(i32, i32)> {
    let size = Size::new(600, 40);
    let mut canvas = Canvas::new(size).unwrap();
    draw(&mut canvas);
    let all = (0..size.h()).flat_map(|y| (0..size.w()).map(move |x| (x, y)));
    all.filter(|&(x, y)| canvas.pixel(x, y) != Some(Color::rgb(0, 0, 0))).collect()
}

const WHITE: Color = Color::rgb(255, 255, 255);

#[test]
fn a_letter_stands_nearer_and_the_caret_is_told_so() {
    let mut font = font(FONT, 40);
    let apart = font.width("A") + font.width("V");
    let near = font.width("AV");
    assert!(near < apart, "{near} {apart}");
    assert_eq!(font.width_to("AV", 1), near - font.width("V"), "the V begins there");
    assert_eq!((font.width_to("AV", 0), font.width_to("AV", 2)), (0, near));
    let left = |ink: &[(i32, i32)]| ink.iter().map(|ink| ink.0).min();
    let alone = drawn(|canvas| font.draw(canvas, near, 0, "V", WHITE));
    // The A is hidden, and only the V drawn.
    let start = font.width_to("AV", 1);
    let both = drawn(|canvas| font.draw(canvas, 0, 0, "AV", WHITE));
    let shifted = alone.iter().map(|&(x, y)| (x - near + start, y));
    assert!(shifted.into_iter().all(|ink| both.contains(&ink)), "{:?}", left(&both));
}

/// Draws a layout, and then each of its letters by itself where the layout says that it is.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn in_one_piece_and_in_many(text: &str) -> [Vec<(i32, i32)>; 2] {
    let mut fonts = One(font(FONT, 20));
    let size = TextSize::pixels(20);
    let face = TextFace { family: Family::Sans, bold: false, italic: false, size };
    let rich = RichText::new(text, face, WHITE).align(Align::Left);
    let layout = lay_out(&rich, None, &mut fonts);
    let whole = drawn(|canvas| layout.draw(canvas, Point::new(0, 0), &mut fonts));
    let apart = drawn(|canvas| {
        for (at, c) in text.char_indices().filter(|(_, c)| *c != ' ') {
            let bytes = at..at.checked_add(c.len_utf8()).unwrap();
            if let Some(rect) = layout.rects(&bytes).first() {
                fonts.0.draw(canvas, rect.x(), rect.y(), &c.to_string(), WHITE);
            }
        }
    });
    [whole, apart]
}

/// A line may break after the dash, so what follows is measured by itself, and `-T` not kerned.
#[test]
fn what_is_measured_in_parts_is_drawn_so() {
    for text in ["AVA-TAV To-To", "L-Ty-V.-W", "AV AV"] {
        let [whole, apart] = in_one_piece_and_in_many(text);
        assert!(whole == apart, "{text}");
    }
}

proptest! {
    #[test]
    fn a_layout_draws_each_letter_where_it_says(text in "[AVTLWoy.,\u{413}\u{430} -]{1,30}") {
        let [whole, apart] = in_one_piece_and_in_many(&text);
        prop_assert_eq!(whole, apart);
    }

    #[test]
    fn a_width_is_the_same_however_it_is_asked(text in "[AVTo.\u{e9}\u{1f600}\u{413} ]{0,20}", at in 0..40_usize) {
        let mut font = font(FONT, 20);
        prop_assert_eq!(font.width_to(&text, text.len()), font.width(&text));
        prop_assert!(font.width_to(&text, at) <= font.width(&text));
    }
}

#[test]
#[ignore = "takes the fonts of this computer: FONTS, one a line"]
fn pairs_of_many_fonts_stand_as_harfbuzz_has_them() {
    let ascii: String = ('!'..='~').collect();
    let letters = [&*ascii, "\u{e9}\u{fc}\u{df}\u{141}\u{201c}\u{2019}\u{2014}\u{413}\u{422}\u{43e}\u{434}\u{391}\u{3a5}\u{3bf}\u{3ac}"].concat();
    let mut failed = Vec::new();
    for path in std::env::var("FONTS").unwrap().lines() {
        let (wrong, count) = compare(path, &letters);
        failed.push(format!(
            "{path}: {count} pairs, {} wrong {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(6)]
        ));
    }
    panic!("{}", failed.join("\n"));
}
