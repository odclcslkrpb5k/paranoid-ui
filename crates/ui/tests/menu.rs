//! Menus and the clipboard, driven without a window.

use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Button, Canvas, ClipboardAsk, Entry, Event, FontFiles, Fonts, Got, Id, Key, Menu, MenuItem,
    Modifiers, MouseButton, Offer, Point, PopupId, Rect, Selection, Size, TEXT, TextSize, Ui, Want,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const LEFT: MouseButton = MouseButton::Left;
/// The height of a menu's item: a line of 15 and twice the padding of 4.
const ROW: i32 = 23;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Did(&'static str),
    Dismissed,
    Edited(String),
    Pasted(Got),
}
use Message::{Did, Dismissed, Edited, Pasted};

fn menu() -> Menu<Message> {
    let deep = Menu::new().item(MenuItem::new("Deep", Did("deep")));
    let with = Menu::new()
        .item(MenuItem::new("Cartouche", Did("cartouche")))
        .item(MenuItem::submenu("More", deep));
    Menu::new()
        .item(MenuItem::new("Open", Did("open")).shortcut("Enter"))
        .item(MenuItem::submenu("Open With", with))
        .separator()
        .item(MenuItem::new("Paste", Did("paste")).enabled(false))
        .item(MenuItem::new("Hidden Files", Did("hidden")).check(true))
        .item(MenuItem::new("Properties", Did("properties")))
        .on_dismiss(Dismissed)
}

struct Desk {
    ui: Ui<Message>,
    canvas: Canvas,
}

/// The middle of item `n` of a menu without lines before it.
const fn item(n: i32) -> Point {
    Point::new(20, n.saturating_mul(ROW).saturating_add(ROW / 2))
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        Self { ui, canvas: Canvas::new(Size::new(300, 200)).unwrap() }
    }

    /// With the menu open by the pointer.
    fn with_menu() -> Self {
        let mut desk = Self::new();
        desk.show();
        desk.ui.event(Event::PointerMoved(Point::new(100, 50)));
        desk.ui.open_menu(menu());
        desk
    }

    fn show(&mut self) {
        self.ui.layout(self.canvas.size());
        self.ui.paint(&mut self.canvas);
    }

    fn popup(&self, level: usize) -> PopupId {
        self.ui.popups().get(level).unwrap().id
    }

    fn at(&mut self, level: usize, event: Event) -> Vec<Message> {
        let id = self.popup(level);
        self.ui.popup_event(id, event);
        self.ui.take_messages()
    }

    fn click(&mut self, level: usize, at: Point) -> Vec<Message> {
        let mut messages = self.at(level, Event::Pressed(at, LEFT, PLAIN, 0));
        messages.extend(self.at(level, Event::Released(at, LEFT)));
        messages
    }

    fn key(&mut self, key: Key) -> Vec<Message> {
        self.ui.event(Event::Key(key, PLAIN));
        self.ui.take_messages()
    }

    fn wait(&mut self, milliseconds: u64) {
        self.ui.advance(Duration::from_millis(milliseconds));
    }

    fn levels(&self) -> usize {
        self.ui.popups().len()
    }

    fn entry(&mut self, entry: Entry<Message>) -> Id<Entry<Message>> {
        let entry = entry.on_change(|text| Edited(text.into()));
        let id = self.ui.add(self.ui.root(), entry).unwrap();
        self.show();
        self.ui.focus(id).unwrap();
        id
    }

    fn ctrl(&mut self, letter: char) {
        self.ui.event(Event::Key(Key::Char(letter), CTRL));
    }

    /// What was offered, as text.
    fn offered(&mut self) -> Vec<(Selection, String)> {
        let asks = self.ui.take_clipboard_asks().into_iter();
        let texts = asks.map(|ask| match ask {
            ClipboardAsk::Offer(selection, offer) => {
                (selection, String::from_utf8(offer.make(TEXT).unwrap()).unwrap())
            }
            ClipboardAsk::Read(..) => (Selection::Clipboard, String::from("(read)")),
        });
        texts.collect()
    }
}

#[test]
fn a_menu_opens_by_the_pointer_and_a_click_chooses() {
    let mut desk = Desk::with_menu();
    let plan = desk.ui.popups()[0];
    assert_eq!((plan.anchor, plan.beside, plan.parent), (Rect::new(101, 50, 1, 1), false, None));
    assert_eq!(plan.size.h(), 5 * ROW + 10 + 2);
    assert_eq!(desk.click(0, item(0)), [Did("open")]);
    assert_eq!(desk.levels(), 0);
}

#[test]
fn the_click_that_opened_a_menu_chooses_nothing_but_a_drag_does() {
    let mut desk = Desk::with_menu();
    desk.wait(299);
    assert_eq!(desk.at(0, Event::Released(item(0), LEFT)), []);
    assert_eq!(desk.levels(), 1);
    desk.wait(1);
    assert_eq!(desk.at(0, Event::Released(item(0), LEFT)), [Did("open")]);
}

#[test]
fn a_press_elsewhere_dismisses_and_does_nothing_else() {
    let mut desk = Desk::new();
    let button = desk.ui.add(desk.ui.root(), Button::new("Save", Did("save"))).unwrap();
    desk.show();
    let rect = desk.ui.rect(button).unwrap();
    let on_button = Point::new(rect.center(0), rect.middle(0));
    desk.ui.open_menu_by(button, None, menu()).unwrap();
    assert_eq!(desk.ui.popups()[0].anchor, rect);
    for event in [Event::Pressed(on_button, LEFT, PLAIN, 0), Event::Released(on_button, LEFT)] {
        desk.ui.event(event);
    }
    assert_eq!(desk.ui.take_messages(), [Dismissed]);
    // The popup hears of a press outside every window of ours.
    desk.ui.open_menu(menu());
    let outside = Event::Pressed(Point::new(-300, 5), LEFT, PLAIN, 0);
    assert_eq!(desk.at(0, outside), [Dismissed]);
    // So it does when the window is closed or left.
    for event in [Event::Active(false), Event::CloseRequested] {
        desk.ui.open_menu(menu());
        desk.ui.event(event);
        assert_eq!(desk.ui.take_messages(), [Dismissed]);
    }
}

#[test]
fn what_is_disabled_or_a_line_cannot_be_chosen() {
    let mut desk = Desk::with_menu();
    let line = Point::new(20, 1 + 2 * ROW + 5);
    let disabled = Point::new(20, 1 + 2 * ROW + 10 + 5);
    for at in [line, disabled] {
        assert_eq!(desk.click(0, at), []);
        assert_eq!(desk.levels(), 1);
    }
}

#[test]
fn a_menu_in_a_menu_opens_after_a_rest_and_closes_after_one_elsewhere() {
    let mut desk = Desk::with_menu();
    desk.at(0, Event::PointerMoved(item(1)));
    assert_eq!(desk.ui.next_due(), Some(Duration::from_millis(200)));
    desk.wait(199);
    assert_eq!(desk.levels(), 1);
    desk.wait(1);
    let plan = desk.ui.popups()[1];
    assert_eq!((plan.parent, plan.beside), (Some(desk.popup(0)), true));
    assert_eq!(plan.anchor.y(), 1 + ROW);
    // Across a neighbour on the way there: it stays.
    desk.at(0, Event::PointerMoved(item(0)));
    desk.wait(150);
    desk.at(1, Event::PointerMoved(item(0)));
    desk.wait(500);
    assert_eq!(desk.levels(), 2);
    desk.at(0, Event::PointerMoved(item(0)));
    desk.wait(200);
    assert_eq!(desk.levels(), 1);
    assert_eq!(desk.ui.next_due(), None);
    // A click need not wait, and does not close the menu.
    assert_eq!(desk.click(0, item(1)), []);
    assert_eq!(desk.levels(), 2);
    assert_eq!(desk.click(1, item(0)), [Did("cartouche")]);
    assert_eq!(desk.levels(), 0);
}

#[test]
fn the_keyboard_reaches_everything() {
    use Key::{Char, Down, End, Enter, Escape, Home, Right, Up};
    let mut desk = Desk::with_menu();
    let keys = |desk: &mut Desk, keys: &[Key]| -> Vec<Message> {
        keys.iter().flat_map(|&key| desk.key(key)).collect()
    };
    assert_eq!(keys(&mut desk, &[Down, Down, Right, Down, Enter, Enter]), [Did("deep")]);
    for (path, chosen) in [
        // Past the line and what is disabled, and round the end.
        (&[Down, Down, Down, Enter][..], "hidden"),
        (&[Up, Enter], "properties"),
        (&[Down, Down, Down, Down, Down, Enter], "open"),
        (&[End, Up, Enter], "hidden"),
        (&[End, Home, Char(' ')], "open"),
        (&[Char('p'), Enter], "properties"),
        // The second "O" opens a menu, whose first item is lit.
        (&[Char('o'), Char('O'), Enter, Enter], "cartouche"),
        (&[Down, Down, Right, Key::Left, Up, Enter], "open"),
    ] {
        desk.ui.open_menu(menu());
        assert_eq!(keys(&mut desk, path), [Did(chosen)], "{path:?}");
    }
    desk.ui.open_menu(menu());
    assert_eq!(keys(&mut desk, &[Down, Down, Right, Escape]), []);
    assert_eq!(desk.levels(), 1);
    assert_eq!(keys(&mut desk, &[Escape]), [Dismissed]);
}

#[test]
fn a_second_menu_replaces_the_first_and_an_empty_one_never_opens() {
    let mut desk = Desk::with_menu();
    let first = desk.popup(0);
    desk.ui.open_menu(menu());
    assert_eq!(desk.ui.take_messages(), [Dismissed]);
    assert_ne!(desk.popup(0), first);
    desk.ui.popup_event(first, Event::Released(item(0), LEFT));
    assert_eq!(desk.levels(), 1, "what was on its way to the old one is dropped");
    desk.ui.open_menu(Menu::new().on_dismiss(Did("empty")));
    assert_eq!(desk.ui.take_messages(), [Dismissed, Did("empty")]);
    assert_eq!(desk.levels(), 0);
}

#[test]
fn a_menu_cut_short_by_the_screen_scrolls_to_what_is_lit() {
    let mut desk = Desk::with_menu();
    let id = desk.popup(0);
    desk.ui.popup_resized(id, Size::new(150, 60));
    let mut canvas = Canvas::new(Size::new(150, 60)).unwrap();
    desk.key(Key::End);
    desk.ui.paint_popup(id, &mut canvas);
    assert_eq!(canvas.pixel(140, 56), Some(CLASSIC.selected), "the last item, all of it");
    assert_eq!(canvas.pixel(140, 59), Some(CLASSIC.shade), "the edge stays");
    assert_eq!(desk.click(0, Point::new(20, 50)), [Did("properties")]);
}

#[test]
fn a_lit_item_is_slate_and_only_it_is_drawn_again() {
    let mut desk = Desk::with_menu();
    let plan = desk.ui.popups()[0];
    let mut canvas = Canvas::new(plan.size).unwrap();
    assert_eq!(desk.ui.paint_popup(plan.id, &mut canvas), Rect::of(plan.size));
    assert_eq!(canvas.pixel(0, 0), Some(CLASSIC.light));
    assert_eq!(canvas.pixel(2, 2), Some(CLASSIC.face));
    desk.at(0, Event::PointerMoved(item(0)));
    let drawn = desk.ui.paint_popup(plan.id, &mut canvas);
    assert_eq!(drawn, Rect::new(1, 1, plan.size.w() - 2, ROW));
    assert_eq!(canvas.pixel(2, 2), Some(CLASSIC.selected));
    desk.at(0, Event::PointerMoved(Point::new(-5, -5)));
    desk.ui.paint_popup(plan.id, &mut canvas);
    assert_eq!(canvas.pixel(2, 2), Some(CLASSIC.face));
}

#[test]
fn an_entry_copies_cuts_and_pastes() {
    let mut desk = Desk::new();
    let entry = desk.entry(Entry::new().value("some text"));
    desk.ctrl('c');
    assert_eq!(desk.offered(), [], "nothing is selected");
    desk.ctrl('a');
    assert_eq!(desk.offered(), [(Selection::Primary, String::from("some text"))]);
    desk.ctrl('C');
    assert_eq!(desk.offered(), [(Selection::Clipboard, String::from("some text"))]);
    desk.ctrl('x');
    assert_eq!(desk.offered().len(), 1);
    assert_eq!(desk.ui.take_messages(), [Edited(String::new())]);
    desk.ctrl('v');
    let asks = desk.ui.take_clipboard_asks();
    let [ClipboardAsk::Read(number, Selection::Clipboard, want)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!(*want, Want::text());
    let bytes = b"two\nlines \xff\x1b[31m".to_vec();
    let got = Got::Data { format: TEXT.into(), bytes };
    desk.ui.clipboard_answer(*number, got.clone());
    assert_eq!(desk.ui.take_messages(), [Edited("twolines \u{fffd}[31m".into())]);
    desk.ui.clipboard_answer(*number, got);
    assert_eq!(desk.ui.take_messages(), [], "an answer counts once");
    assert_eq!(desk.ui.get(entry).unwrap().text(), "twolines \u{fffd}[31m");
}

#[test]
fn a_secret_is_never_given_away() {
    let mut desk = Desk::new();
    desk.entry(Entry::new().value("hunter2").secret());
    for letter in ['a', 'c', 'x'] {
        desk.ctrl(letter);
    }
    assert_eq!(desk.offered(), []);
    assert_eq!(desk.ui.take_messages(), [], "and not cut either");
    // Nor when it is shown: by the last item of its menu.
    desk.show();
    desk.key(Key::Menu);
    desk.key(Key::Up);
    desk.key(Key::Enter);
    desk.ui.layout(desk.canvas.size());
    assert!(!desk.ui.paint(&mut desk.canvas).is_empty(), "it looks different");
    for letter in ['a', 'c', 'x'] {
        desk.ctrl(letter);
    }
    assert_eq!(desk.offered(), []);
    assert_eq!(desk.ui.take_messages(), []);
}

#[test]
fn the_mouse_selects_for_the_middle_button_to_paste() {
    let mut desk = Desk::new();
    let entry = desk.entry(Entry::new().value("abc"));
    let rect = desk.ui.rect(entry).unwrap();
    let (start, end) = (Point::new(0, rect.middle(0)), Point::new(200, rect.middle(0)));
    desk.ui.event(Event::Pressed(Point::new(rect.x() + 2, start.y), LEFT, PLAIN, 0));
    desk.ui.event(Event::PointerMoved(end));
    assert_eq!(desk.offered(), []);
    desk.ui.event(Event::Released(end, LEFT));
    assert_eq!(desk.offered(), [(Selection::Primary, String::from("abc"))]);
    desk.ui.event(Event::Pressed(Point::new(100, start.y), MouseButton::Middle, PLAIN, 0));
    let asks = desk.ui.take_clipboard_asks();
    assert!(matches!(asks[..], [ClipboardAsk::Read(_, Selection::Primary, _)]), "{asks:?}");
}

#[test]
fn an_entry_has_a_menu_of_its_own() {
    let mut desk = Desk::new();
    let entry = desk.entry(Entry::new().value("abc"));
    let rect = desk.ui.rect(entry).unwrap();
    let on_it = Point::new(rect.center(0), rect.middle(0));
    desk.ui.on_key(|_, _| Some(Did("key")));
    desk.ui.event(Event::Pressed(on_it, MouseButton::Right, PLAIN, 0));
    // Cut and Copy have nothing to work on: Paste is the first.
    assert_eq!([desk.key(Key::Down), desk.key(Key::Enter)].concat(), []);
    assert_eq!(desk.offered(), [(Selection::Clipboard, String::from("(read)"))]);
    assert_eq!(desk.key(Key::Menu), [], "the application does not see the key");
    assert_eq!(desk.ui.popups()[0].anchor, rect);
    assert_eq!([desk.key(Key::End), desk.key(Key::Enter)].concat(), []);
    desk.ui.take_clipboard_asks().clear();
    desk.key(Key::Menu);
    desk.key(Key::Home);
    desk.key(Key::Enter);
    assert_eq!(desk.offered(), [(Selection::Clipboard, String::from("abc"))]);
    assert_eq!(desk.ui.get(entry).unwrap().text(), "", "Select All, then Cut");
}

#[test]
fn an_application_offers_several_formats_and_pastes_the_one_it_wants() {
    let mut desk = Desk::new();
    let made = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = std::rc::Rc::clone(&made);
    let own = move || {
        count.set(count.get() + 1);
        b"own".to_vec()
    };
    desk.ui.copy(Offer::new().format("application/x-own", own).text("text"));
    let asks = desk.ui.take_clipboard_asks();
    let [ClipboardAsk::Offer(Selection::Clipboard, offer)] = &asks[..] else {
        panic!("{asks:?}");
    };
    assert_eq!(offer.formats().collect::<Vec<_>>(), ["application/x-own", TEXT]);
    assert_eq!(made.get(), 0, "made only when asked for");
    assert_eq!(offer.make("application/x-own"), Some(b"own".to_vec()));
    assert_eq!((made.get(), offer.make("image/png")), (1, None));

    desk.ui.paste(Want::Formats, Pasted);
    desk.ui.paste(Want::text(), Pasted);
    let asks = desk.ui.take_clipboard_asks();
    let [ClipboardAsk::Read(first, ..), ClipboardAsk::Read(second, ..)] = asks[..] else {
        panic!("{asks:?}");
    };
    desk.ui.clipboard_answer(second, Got::Nothing);
    desk.ui.clipboard_answer(first, Got::Formats(vec![TEXT.into()]));
    let formats = Pasted(Got::Formats(vec![TEXT.into()]));
    assert_eq!(desk.ui.take_messages(), [Pasted(Got::Nothing), formats]);
}

#[test]
fn text_is_read_by_the_format_it_came_in() {
    let data =
        |format: &str, bytes: &[u8]| Got::Data { format: format.into(), bytes: bytes.into() };
    assert_eq!(data(TEXT, "é".as_bytes()).text().as_deref(), Some("é"));
    assert_eq!(data("STRING", b"\xe9").text().as_deref(), Some("é"));
    assert_eq!(data("text/plain", b"\xe9").text().as_deref(), Some("\u{fffd}"));
    assert_eq!(data("image/png", b"x").text(), None);
    assert_eq!(Got::Nothing.text(), None);
}

fn any_event() -> impl Strategy<Value = Event> {
    let point = || (-30..220_i32, -30..220_i32).prop_map(|(x, y)| Point::new(x, y));
    let keys = vec![Key::Up, Key::Down, Key::Left, Key::Right, Key::Home, Key::End, Key::Char('o')];
    prop_oneof![
        6 => point().prop_map(Event::PointerMoved),
        1 => (0..160_i32, 0..100_i32).prop_map(|(x, y)| Event::Pressed(Point::new(x, y), LEFT, PLAIN, 0)),
        1 => (point(), -300..300_i32).prop_map(|(at, by)| Event::Wheel(at, by, PLAIN)),
        4 => prop::sample::select(keys).prop_map(|key| Event::Key(key, PLAIN)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn partial_drawing_of_menus_equals_drawing_everything(
        height in 30..200_i32,
        steps in prop::collection::vec((0..3_usize, any_event(), 0..300_u64), 1..30),
    ) {
        let mut desk = Desk::with_menu();
        let mut canvases: Vec<(PopupId, Canvas)> = Vec::new();
        for (level, event, wait) in steps {
            let Some(plan) = desk.ui.popups().get(level).copied() else { continue };
            desk.ui.popup_event(plan.id, event);
            desk.wait(wait);
            for plan in desk.ui.popups() {
                if !canvases.iter().any(|(id, _)| *id == plan.id) {
                    let size = Size::new(plan.size.w(), plan.size.h().min(height));
                    desk.ui.popup_resized(plan.id, size);
                    canvases.push((plan.id, Canvas::new(size).unwrap()));
                }
                let canvas = canvases.iter_mut().find(|(id, _)| *id == plan.id);
                let canvas = &mut canvas.unwrap().1;
                desk.ui.paint_popup(plan.id, canvas);
                let all = Rect::of(canvas.size());
                let partial = canvas.rows(all).to_vec();
                desk.ui.popup_event(plan.id, Event::Exposed(all));
                desk.ui.paint_popup(plan.id, canvas);
                prop_assert!(partial == canvas.rows(all), "stale pixels are left in a menu");
            }
        }
    }
}
