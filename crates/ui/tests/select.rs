//! Text to select and not to edit, and letters to press with Alt, driven without a window.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Button, Canvas, ClipboardAsk, Color, Entry, Event, FontFiles, Fonts, Id, Key, Label, Modifiers,
    MouseButton, Point, Row, Selection, Size, TEXT, TextSize, Toggle, Ui,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SHIFT: Modifiers = Modifiers { shift: true, ..PLAIN };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const LEFT: MouseButton = MouseButton::Left;
const SCREEN: Size = Size::new(300, 200);

struct Desk {
    ui: Ui<&'static str>,
    canvas: Canvas,
    time: u32,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        Self { ui: Ui::new(fonts).unwrap(), canvas: Canvas::new(SCREEN).unwrap(), time: 0 }
    }

    fn show(&mut self) {
        self.ui.layout(SCREEN);
        self.ui.paint(&mut self.canvas);
    }

    /// A point this far along a widget, in the middle of its height.
    fn at<W>(&mut self, id: Id<W>, x: i32) -> Point {
        self.show();
        let rect = self.ui.rect(id).unwrap();
        Point::new(rect.x().saturating_add(x), rect.middle(0))
    }

    fn press<W>(&mut self, id: Id<W>, x: i32, held: Modifiers) {
        let at = self.at(id, x);
        self.ui.event(Event::Pressed(at, LEFT, held, self.time));
    }

    fn release<W>(&mut self, id: Id<W>, x: i32) {
        let at = self.at(id, x);
        self.ui.event(Event::Released(at, LEFT));
    }

    /// Selects from one place to another, after a while.
    fn drag<W>(&mut self, id: Id<W>, from: i32, to: i32) {
        self.time = self.time.wrapping_add(9999);
        self.press(id, from, PLAIN);
        let at = self.at(id, to);
        self.ui.event(Event::PointerMoved(at));
        self.release(id, to);
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Vec<&'static str> {
        self.ui.event(Event::Key(key, held));
        self.ui.take_messages()
    }

    /// What has gone to a selection since the last time.
    fn offered(&mut self, wanted: Selection) -> Vec<String> {
        let asks = self.ui.take_clipboard_asks().into_iter().filter_map(|ask| match ask {
            ClipboardAsk::Offer(selection, offer) if selection == wanted => {
                Some(String::from_utf8(offer.make(TEXT).unwrap()).unwrap())
            }
            ClipboardAsk::Offer(..) | ClipboardAsk::Read(..) => None,
        });
        asks.collect()
    }

    fn primary(&mut self) -> Vec<String> {
        self.offered(Selection::Primary)
    }

    fn pixel(&self, at: Point) -> Color {
        self.canvas.pixel(at.x, at.y).unwrap()
    }
}

/// "WWWW WWWW": each W is 12 wide, the space 4.
const WORDS: &str = "WWWW WWWW";

#[test]
fn the_mouse_selects_and_the_keyboard_and_a_menu_copy() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new()).unwrap();
    desk.ui.focus(entry).unwrap();
    let value = desk.ui.add(desk.ui.root(), Label::new(WORDS).selectable()).unwrap();
    desk.drag(value, 13, 35);
    assert_eq!(desk.primary(), ["WW"]);
    let (inside, outside) = (desk.at(value, 25), desk.at(value, 60));
    // Between the letters' strokes, at the top of the line.
    let top = |at: Point| Point::new(at.x - 1, at.y - 7);
    assert_eq!(desk.pixel(top(inside)), CLASSIC.selection);
    assert_eq!(desk.pixel(top(outside)), CLASSIC.face);
    desk.key(Key::Char('c'), CTRL);
    assert_eq!(desk.offered(Selection::Clipboard), ["WW"]);
    desk.key(Key::Right, SHIFT);
    assert_eq!(desk.primary(), ["WWW"]);
    desk.press(value, 60, SHIFT);
    desk.release(value, 60);
    assert_eq!(desk.primary(), ["WWW W"]);
    // It cannot be changed.
    for (key, held) in [
        (Key::Char('x'), CTRL),
        (Key::Char('v'), CTRL),
        (Key::Char('q'), PLAIN),
        (Key::Delete, PLAIN),
    ] {
        desk.key(key, held);
    }
    assert!(desk.ui.take_clipboard_asks().is_empty());
    desk.key(Key::Char('a'), CTRL);
    assert_eq!(desk.primary(), [WORDS]);
    let at = desk.at(value, 5);
    desk.ui.event(Event::Pressed(at, MouseButton::Right, PLAIN, 0));
    let menu = desk.ui.popups()[0].id;
    // "Copy" is the first item.
    for event in [
        Event::Pressed(Point::new(20, 10), LEFT, PLAIN, 0),
        Event::Released(Point::new(20, 10), LEFT),
    ] {
        desk.ui.popup_event(menu, event);
    }
    assert_eq!(desk.offered(Selection::Clipboard), [WORDS]);
}

#[test]
fn clicks_select_words_and_then_all() {
    let mut desk = Desk::new();
    let value = desk.ui.add(desk.ui.root(), Label::new(WORDS).selectable()).unwrap();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value(WORDS)).unwrap();
    let secret = desk.ui.add(desk.ui.root(), Entry::new().value(WORDS).secret()).unwrap();
    let click = |desk: &mut Desk, at_entry: bool| {
        desk.time += 100;
        if at_entry {
            desk.press(entry, 64, PLAIN);
            desk.release(entry, 64);
        } else {
            desk.press(value, 64, PLAIN);
            desk.release(value, 64);
        }
        desk.primary()
    };
    for at_entry in [false, true] {
        assert_eq!(click(&mut desk, at_entry), Vec::<String>::new());
        assert_eq!(click(&mut desk, at_entry), ["WWWW"], "{at_entry}");
        assert_eq!(click(&mut desk, at_entry), [WORDS], "{at_entry}");
    }
    desk.time += 9999;
    for _ in 0..2 {
        desk.press(secret, 30, PLAIN);
        desk.release(secret, 30);
    }
    desk.key(Key::Backspace, PLAIN);
    assert_eq!(
        desk.ui.get(secret).unwrap().text(),
        "",
        "all of it, or it would show where words end"
    );
    assert_eq!(desk.primary(), Vec::<String>::new());
}

#[test]
fn the_keyboard_passes_a_value_by_but_goes_on_from_it() {
    let mut desk = Desk::new();
    let root = desk.ui.root();
    let first = desk.ui.add(root, Toggle::check("first")).unwrap();
    let value = desk.ui.add(root, Label::new(WORDS).selectable()).unwrap();
    let last = desk.ui.add(root, Toggle::check("last")).unwrap();
    let close = desk.ui.add(root, Button::new("Close", "close")).unwrap();
    desk.ui.set_default(close).unwrap();
    desk.ui.focus(value).unwrap();
    desk.key(Key::Tab, PLAIN);
    desk.key(Key::Char(' '), PLAIN);
    assert!(desk.ui.get(first).unwrap().is_on(), "the first stop is the check box");
    desk.key(Key::Tab, PLAIN);
    desk.key(Key::Char(' '), PLAIN);
    assert!(desk.ui.get(last).unwrap().is_on(), "the value was passed by");
    desk.drag(value, 0, 13);
    assert_eq!(desk.key(Key::Enter, PLAIN), ["close"], "the default button still hears Enter");
    desk.key(Key::Tab, PLAIN);
    desk.key(Key::Char(' '), PLAIN);
    assert!(!desk.ui.get(last).unwrap().is_on(), "the next stop after the value");
    desk.drag(value, 0, 13);
    desk.key(Key::Tab, SHIFT);
    desk.key(Key::Char(' '), PLAIN);
    assert!(!desk.ui.get(first).unwrap().is_on(), "and the one before it");
}

#[test]
fn a_shortened_value_gives_what_it_left_out_and_strange_characters_too() {
    let mut desk = Desk::new();
    let path = "/home/some\none/a-long-way-down/to-the/very-last-of-them.txt";
    let value = Label::new(path).shortened(150).selectable();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    let value = desk.ui.add(row, value).unwrap();
    desk.show();
    let rect = desk.ui.rect(value).unwrap();
    assert!(rect.w() <= 150 && rect.h() == 15, "one line");
    desk.drag(value, 0, 500);
    assert_eq!(desk.primary(), [path]);
    // A press on the ellipsis is before or after it, never within what it stands for.
    let mut parts = Vec::new();
    for x in 0..rect.w() {
        desk.drag(value, 0, x);
        parts.extend(desk.primary());
    }
    parts.dedup();
    let lengths: Vec<usize> = parts.iter().map(String::len).collect();
    // "/home/som" and "f-them.txt" are what is shown, and between them there is nothing to stop at.
    let shown: Vec<usize> = (1..=9).chain(47..=path.len()).collect();
    assert_eq!(lengths, shown);
    // The same text again changes nothing; another one starts over.
    desk.drag(value, 0, 500);
    desk.primary();
    desk.ui.set_text(value, path).unwrap();
    desk.key(Key::Char('c'), CTRL);
    assert_eq!(desk.offered(Selection::Clipboard), [path]);
    desk.ui.set_text(value, "other").unwrap();
    desk.key(Key::Char('c'), CTRL);
    assert_eq!(desk.offered(Selection::Clipboard), Vec::<String>::new());
}

#[test]
fn a_letter_with_alt_clicks_or_goes_to_what_a_label_names() {
    let mut desk = Desk::new();
    let root = desk.ui.root();
    let label = desk.ui.add(root, Label::new("New name").letter('n')).unwrap();
    let entry = desk.ui.add(root, Entry::new().value("old")).unwrap();
    desk.ui.set_label_for(label, entry).unwrap();
    let toggle = Toggle::check("Apply to all").letter('A').on_change(|_| "toggled");
    let toggle = desk.ui.add(root, toggle).unwrap();
    let skip = desk.ui.add(root, Button::new("Skip", "skip").letter('s')).unwrap();
    assert_eq!(desk.key(Key::Char('s'), ALT), ["skip"]);
    assert_eq!(desk.key(Key::Char('S'), Modifiers { shift: true, ..ALT }), ["skip"]);
    assert_eq!(desk.key(Key::Char('a'), ALT), ["toggled"]);
    for held in [PLAIN, CTRL, Modifiers { ctrl: true, ..ALT }] {
        assert_eq!(desk.key(Key::Char('s'), held), Vec::<&str>::new(), "{held:?}");
    }
    desk.key(Key::Char('n'), ALT);
    desk.key(Key::Char('x'), PLAIN);
    assert_eq!(desk.ui.get(entry).unwrap().text(), "x", "all of it was selected");
    // Typing in the entry does not take the letters away.
    assert_eq!(desk.key(Key::Char('s'), ALT), ["skip"]);
    desk.ui.set_enabled(skip, false).unwrap();
    assert_eq!(desk.key(Key::Char('s'), ALT), Vec::<&str>::new());
    desk.ui.set_visible(toggle, false).unwrap();
    assert_eq!(desk.key(Key::Char('a'), ALT), Vec::<&str>::new());
    desk.ui.remove(entry).unwrap();
    assert_eq!(desk.key(Key::Char('n'), ALT), Vec::<&str>::new());
}

#[test]
fn a_letter_that_several_have_clicks_none_of_them() {
    let mut desk = Desk::new();
    let root = desk.ui.root();
    for name in ["Copy", "Cancel"] {
        desk.ui.add(root, Button::new(name, name).letter('c')).unwrap();
    }
    for name in ["Copy", "Cancel", "Copy"] {
        assert_eq!(desk.key(Key::Char('c'), ALT), Vec::<&str>::new());
        assert_eq!(desk.key(Key::Enter, PLAIN), [name], "the keyboard is there");
    }
}

#[test]
fn a_letter_is_underlined_where_the_text_has_it() {
    let mut desk = Desk::new();
    let plain = desk.ui.add(desk.ui.root(), Label::new("WWW")).unwrap();
    let letter = desk.ui.add(desk.ui.root(), Label::new("WiW").letter('I')).unwrap();
    let none = desk.ui.add(desk.ui.root(), Label::new("WWW").letter('q')).unwrap();
    desk.show();
    // The line below the baseline: 12 down to that, and one more.
    let under = |desk: &Desk, y: i32| -> Vec<i32> {
        (0..40).filter(|x| desk.pixel(Point::new(10 + x, y + 13)) == CLASSIC.text).collect()
    };
    let rows = [desk.ui.rect(plain), desk.ui.rect(letter), desk.ui.rect(none)];
    let rows = rows.map(|rect| under(&desk, rect.unwrap().y()));
    assert_eq!(rows, [vec![], vec![12, 13, 14], vec![]]);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn whatever_is_selected_is_a_part_of_the_text(
        text in "\\PC{0,60}|[a-z/. \n\u{301}]{0,60}",
        most in 0..200_u16,
        presses in prop::collection::vec((-20..220_i32, -20..220_i32, 0..500_u32), 1..8),
    ) {
        let mut desk = Desk::new();
        let value = Label::new(&*text).shortened(most).selectable();
        let value = desk.ui.add(desk.ui.root(), value).unwrap();
        for (from, to, wait) in presses {
            desk.time = desk.time.saturating_add(wait);
            desk.press(value, from, PLAIN);
            let at = desk.at(value, to);
            desk.ui.event(Event::PointerMoved(at));
            desk.release(value, to);
            desk.show();
            for part in desk.primary() {
                prop_assert!(!part.is_empty() && text.contains(&part));
            }
        }
    }
}
