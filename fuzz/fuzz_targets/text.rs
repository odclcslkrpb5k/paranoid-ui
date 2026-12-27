//! A font of arbitrary bytes, whole and as one that stands in and is read in parts, with a text of any script. Beside no panic: a line is
//! as wide as its letters, what is made to fit fits, a paragraph finds its letters where it says they are, and all is the same twice.
#![no_main]

use libfuzzer_sys::fuzz_target;
use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_ui_text::{
    Align, Fallback, FindFont, Font, RichText, Source, TextFace, TextSize, lay_out,
};

/// It has few letters, so that the others come from the font that is tried.
const FEW: &[u8] = include_bytes!("../../fixtures/fonts/no-capital-a.ttf");

/// Letters of the scripts that have rules of their own, their marks and joiners, what turns a text, emoji, and what is in any text.
const SOME: [char; 64] = [
    'a',
    'V',
    'e',
    'f',
    'i',
    '.',
    ' ',
    '(',
    '1',
    '\t',
    '\n',
    '\u{a0}',
    '\u{301}',
    '\u{323}',
    '\u{5d0}',
    '\u{5e9}',
    '\u{5dc}',
    '\u{5b7}',
    '\u{5c1}',
    '\u{627}',
    '\u{628}',
    '\u{633}',
    '\u{644}',
    '\u{645}',
    '\u{64e}',
    '\u{651}',
    '\u{661}',
    '\u{640}',
    '\u{200c}',
    '\u{200d}',
    '\u{200f}',
    '\u{202e}',
    '\u{2067}',
    '\u{2069}',
    '\u{915}',
    '\u{930}',
    '\u{937}',
    '\u{939}',
    '\u{93f}',
    '\u{940}',
    '\u{94d}',
    '\u{93c}',
    '\u{25cc}',
    '\u{e19}',
    '\u{e49}',
    '\u{e33}',
    '\u{1780}',
    '\u{17d2}',
    '\u{17c1}',
    '\u{1004}',
    '\u{103a}',
    '\u{1039}',
    '\u{d9a}',
    '\u{dca}',
    '\u{ddc}',
    '\u{4e2d}',
    '\u{ac00}',
    '\u{1100}',
    '\u{1161}',
    '\u{1f600}',
    '\u{1f468}',
    '\u{fe0f}',
    '\u{2026}',
    '\u{2192}',
];

struct Other(Vec<u8>);

impl Fallback for Other {
    fn find(&mut self, _c: char) -> Option<(Box<dyn Source>, u32)> {
        Some((Box::new(self.0.clone()), 0))
    }

    fn emoji(&mut self) -> Option<(Box<dyn Source>, u32)> {
        Some((Box::new(self.0.clone()), 0))
    }
}

struct Shelf(Font);

impl FindFont for Shelf {
    fn font(&mut self, _face: TextFace) -> Option<&mut Font> {
        Some(&mut self.0)
    }
}

/// Where a run draws, and the ink.
const AT: i32 = 20;
const INK: Color = Color::rgb(255, 255, 255);

fn try_out(font: Font, size: TextSize, text: &str, room: i32) {
    let mut shelf = Shelf(font);
    let font = &mut shelf.0;
    let width = font.width(text);
    let spans = font.spans(text, 0..text.len());
    assert_eq!(spans.iter().map(|span| span.1).sum::<i32>(), width);
    for (at, _) in text.char_indices() {
        assert!((0..=width).contains(&font.width_to(text, at)));
    }
    let most = room.max(font.width("\u{2026}"));
    for fitted in [font.shorten(text, room).into_owned(), font.cut(text, room).into_owned()] {
        assert!(font.width(&fitted) <= most, "{fitted:?}");
    }
    assert!(font.wrap(text, room, 3).len() <= 3);
    let Ok(mut canvas) = Canvas::new(Size::new(160, 60)) else { return };
    font.draw(&mut canvas, AT, AT, text, INK);
    let first = canvas.rows(Rect::of(canvas.size())).to_vec();
    let Ok(mut again) = Canvas::new(canvas.size()) else { return };
    font.draw(&mut again, AT, AT, text, INK);
    assert_eq!(first, again.rows(Rect::of(again.size())));

    let face = TextFace { family: <_>::default(), bold: false, italic: false, size };
    let rich = RichText::new(text, face, INK).align(Align::Start);
    let layout = lay_out(&rich, Some(room), &mut shelf);
    layout.draw(&mut canvas, Point::new(AT, AT), &mut shelf);
    for (at, c) in text.char_indices() {
        // A damaged font may say that its lines have no height, and then no point is in one.
        let rects = layout.rects(&(at..at + c.len_utf8())).into_iter();
        for rect in rects.filter(|rect| rect.h() > 0) {
            let found = layout.index_at(Point::new(rect.x(), rect.y()));
            assert!(found.is_some_and(|found| found <= at), "{c:?} at {at}: {found:?}");
        }
    }
    for x in [-9, 0, 40, 9999] {
        assert!(text.is_char_boundary(layout.nearest(Point::new(x, 5))));
    }
}

fuzz_target!(|data: &[u8]| {
    // How long the text is, its size, the room, and which letters; then the font.
    let Some((&[length, size, room], rest)) = data.split_first_chunk() else { return };
    let Some((letters, font)) = rest.split_at_checked(usize::from(length % 32)) else { return };
    let text: String =
        letters.iter().filter_map(|&byte| SOME.get(usize::from(byte % 64))).collect();
    let size = TextSize::pixels(u16::from(size % 40) + 1);
    let room = i32::from(room) + 1;
    if let Ok(whole) = Font::new(font, 0, size, ()) {
        try_out(whole, size, &text, room);
    }
    if let Ok(few) = Font::new(FEW, 0, size, Other(font.to_vec())) {
        try_out(few, size, &text, room);
    }
});
