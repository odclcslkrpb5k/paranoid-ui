//! Real font files, whole and damaged.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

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
/// Pillow 13.0.0, the advance of each character rounded). From "WAVE" the kerning was taken, as `HarfBuzz` has
/// it: a pixel at 13, and two at 20.
type Expected = (u16, [i32; 3], i32, i32);
const WIDTHS_13: Expected = (13, [67, 30, 70], 12, 15);
const WIDTHS_20: Expected = (20, [103, 45, 106], 19, 24);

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
struct Offer(Vec<u8>, Arc<AtomicUsize>);

impl Fallback for Offer {
    fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
        self.1.fetch_add(1, Ordering::Relaxed);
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
    assert_eq!(asked.load(Ordering::Relaxed), 2);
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

/// A font file whose reading panics after so many reads, as a parser with a bug would.
struct Panics(Vec<u8>, AtomicUsize);

#[expect(clippy::expect_used, reason = "to panic is what it is for")]
impl Source for Panics {
    fn length(&self) -> u64 {
        self.0.length()
    }

    fn read(&self, at: u64, into: &mut [u8]) -> std::io::Result<()> {
        let left = self.1.load(Ordering::Relaxed).checked_sub(1);
        self.1.store(left.expect("a bug in the parser"), Ordering::Relaxed);
        self.0.read(at, into)
    }
}

/// Offers it once.
struct Once(Option<Panics>);

impl Fallback for Once {
    fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
        Some((Box::new(self.0.take()?), 0))
    }
}

#[test]
fn a_panic_in_a_font_costs_its_letters_and_not_the_program() {
    // Other tests want to see theirs.
    let mut blank = 0;
    for reads in 0..40 {
        let once = Once(Some(Panics(REGULAR.to_vec(), AtomicUsize::new(reads))));
        let mut font = Font::new(without_a(), 0, TextSize::pixels(13), once).unwrap();
        let width = font.width("B");
        for _ in 0..2 {
            // Only the other font has it.
            if font.width("A") == 0 || inked(&mut font, "A").is_empty() {
                blank += 1;
            }
        }
        assert_eq!(font.width("B"), width, "the rest of the text is as it was");
        assert!(!inked(&mut font, "B").is_empty());
    }
    assert!(blank > 0, "no panic came while a letter was read");
}

/// Damages fonts where their tables are, for as long as asked: `FOR_SECONDS=60 FONTS=list cargo nextest
/// run -p paranoid-ui-text --run-ignored all damaged_fonts --no-capture`.
#[test]
#[ignore = "for a person: it runs for as long as they like, on every font of FONTS, a path to a line"]
fn damaged_fonts_never_panic() {
    let number =
        |bytes: &[u8]| bytes.iter().fold(0_usize, |sum, &byte| sum << 8 | usize::from(byte));
    let list = std::fs::read_to_string(std::env::var("FONTS").unwrap()).unwrap();
    let fonts: Vec<Vec<u8>> = list.lines().map(|path| std::fs::read(path).unwrap()).collect();
    let seconds = std::env::var("FOR_SECONDS").unwrap().parse().unwrap();
    // Contained or not, a panic is a bug.
    let panics = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&panics);
    std::panic::set_hook(Box::new(move |info| {
        count.fetch_add(1, Ordering::Relaxed);
        #[expect(clippy::print_stderr, reason = "a person reads it")]
        {
            eprintln!("{info}");
        }
    }));
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    let mut below = |limit: usize| {
        // Xorshift: which damage is done need not be secret.
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        usize::try_from(state >> 33).unwrap() % limit.max(1)
    };
    let (start, mut runs) = (Instant::now(), 0_u64);
    while start.elapsed() < Duration::from_secs(seconds) {
        let mut data = fonts[below(fonts.len())].clone();
        for _ in 0..=below(12) {
            // The directory starts at 12, with 16 bytes for each table: its place and length last.
            let entry = 12 + 16 * below(number(&data[4..6]));
            let (at, length) = match data.get(entry + 8..entry + 16) {
                Some(place) if below(4) > 0 => (number(&place[..4]), number(&place[4..])),
                _ => (0, 400),
            };
            let near = if below(2) == 0 { 64 } else { usize::MAX };
            let value = [0xff, 0, 0x80, u8::try_from(below(256)).unwrap()][below(4)];
            if let Some(byte) = data.get_mut(at + below(length.min(near))) {
                *byte = value;
            }
        }
        let size = TextSize::parts(u16::try_from(64 + below(64 * 60)).unwrap());
        let whole = Font::new(data.clone(), 0, size, ());
        let parts = Font::new(without_a(), 0, size, Offer(data, Arc::default()));
        for mut font in [whole, parts].into_iter().flatten() {
            inked(&mut font, "Hamburgefonstiv AVATo, \u{c5}\u{c9}V \u{436}\u{413}\u{430} & 0123");
        }
        runs += 1;
    }
    #[expect(clippy::print_stderr, reason = "a person reads it")]
    {
        eprintln!("{runs} damaged fonts");
    }
    assert_eq!(panics.load(Ordering::Relaxed), 0);
}
