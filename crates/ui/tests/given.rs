//! Fonts that a program is given, because it can open no files.

use std::sync::Arc;

use paranoid_ui::{Canvas, Editor, Event, Family, Fonts, GivenFont, Rect, Size, TextSize, Ui};

/// The size of the window.
const ROOM: Size = Size::new(200, 60);

fn font(name: &str) -> Arc<[u8]> {
    let path = format!("{}/../../fixtures/fonts/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(path).unwrap_or_default().into()
}

fn face(name: &str, family: Family, bold: bool) -> GivenFont {
    GivenFont { data: font(name), index: 0, family, bold, italic: false }
}

#[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
fn fonts(further: &[&str]) -> Fonts {
    let faces = [
        face("LiberationSans-Regular.ttf", Family::Interface, false),
        face("LiberationSans-Bold.ttf", Family::Interface, true),
    ];
    let further = further.iter().map(|name| (font(name), 0)).collect();
    Fonts::given(&faces, further, TextSize::pixels(13)).unwrap()
}

#[expect(clippy::unwrap_used, reason = "a test cannot go on without")]
fn picture(ui: &mut Ui<()>) -> Vec<u8> {
    let mut canvas = Canvas::new(ROOM).unwrap();
    ui.layout(ROOM);
    ui.event(Event::Exposed(Rect::of(ROOM)));
    ui.paint(&mut canvas);
    canvas.rows(Rect::of(ROOM)).to_vec()
}

#[test]
fn what_no_font_has_is_told_and_shown_once_there_is_one() {
    let mut ui: Ui<()> = Ui::new(fonts(&[])).unwrap();
    let editor = Editor::new().with_text("a \u{4e2d} \u{1f600}");
    ui.add_view(ui.root(), editor, Size::new(10, 10)).unwrap();
    let without = picture(&mut ui);
    let missing = ui.take_missing();
    assert!(missing.contains(&'\u{4e2d}') && missing.contains(&'\u{1f600}'), "{missing:?}");
    assert!(!missing.contains(&'a'));
    assert_eq!(ui.take_missing(), [], "each is told once");
    ui.set_fonts(fonts(&["cjk-subset.otf"]));
    let with = picture(&mut ui);
    assert_ne!(with, without);
    assert_eq!(ui.take_missing(), ['\u{1f600}'], "the other is there now");
    ui.set_fonts(fonts(&["emoji-subset.ttf", "cjk-subset.otf"]));
    assert_ne!(picture(&mut ui), with, "in colour");
    assert_eq!(ui.take_missing(), []);
}

#[test]
fn a_style_that_was_not_given_is_the_next_best() {
    // No family but one, and no italic: that is no error, and nothing is looked for.
    let mut ui: Ui<()> = Ui::new(fonts(&[])).unwrap();
    let mono = Editor::new().family(Family::Mono).with_text("text");
    ui.add_view(ui.root(), mono, Size::new(10, 10)).unwrap();
    assert!(picture(&mut ui).iter().any(|byte| *byte != 0));
    assert!(Fonts::given(&[], Vec::new(), TextSize::pixels(13)).is_err());
    let nonsense =
        GivenFont { data: b"no font".as_slice().into(), ..face("", Family::Mono, false) };
    assert!(Fonts::given(&[nonsense], Vec::new(), TextSize::pixels(13)).is_err());
}
