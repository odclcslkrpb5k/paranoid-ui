//! Texts of mixed styles, as a view and a thread beside it get them.

use paranoid_ui::{
    Color, Family, FontFiles, Fonts, Mark, Measure, RichText, TextFace, TextSize, Typesetter,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};

fn text(size: TextSize) -> RichText {
    let face = TextFace { family: Family::Sans, bold: false, italic: false, size };
    RichText::new("Some words, some of them WIDE", face, Color::rgb(0, 0, 0))
        .mark(25..29, Mark::Bold)
        .mark(25..29, Mark::Scale(150))
}

#[test]
fn a_thread_lays_out_just_what_the_window_does() {
    let mut fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
    let mut measure = Measure::new(&mut fonts);
    let faces = measure.typefaces();
    assert_eq!(faces.size(), TextSize::pixels(13));
    let here = measure.lay_out(&text(faces.size()), Some(90));
    let there = std::thread::spawn(move || {
        Typesetter::new(faces.clone()).lay_out(&text(faces.size()), Some(90))
    });
    assert_eq!(there.join().unwrap(), here);
    assert!(here.line_count() > 1 && here.size().w() <= 90);
}

/// Zooming asks for ever new sizes, and none may break those before.
#[test]
fn any_number_of_sizes_may_be_asked_for() {
    let mut fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
    let mut measure = Measure::new(&mut fonts);
    let first = measure.lay_out(&text(TextSize::pixels(13)), None);
    let mut last = 0;
    for pixels in 5..90 {
        let height = measure.lay_out(&text(TextSize::pixels(pixels)), None).size().h();
        assert!(height > last, "{pixels}");
        last = height;
    }
    assert_eq!(measure.lay_out(&text(TextSize::pixels(13)), None), first);
    // A size that no font takes is no text, and no failure.
    let face =
        TextFace { size: TextSize::pixels(900), family: Family::Mono, bold: false, italic: false };
    let huge = RichText::new("Some words", face, Color::rgb(0, 0, 0));
    assert_eq!(measure.lay_out(&huge, None).size().w(), 0);
}
