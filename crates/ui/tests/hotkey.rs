//! The button that records a hotkey, driven without a window.

use std::time::Duration;

use paranoid_ui::{
    Button, Canvas, Entry, Event, FontFiles, Fonts, Hotkey, Id, Key, Modifiers, MouseButton, Point,
    Size, TextSize, Ui,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Recorded(Hotkey),
    Default,
    Other(Key),
}

struct Desk {
    ui: Ui<Message>,
    canvas: Canvas,
    button: Id<Button<Message>>,
    other: Id<Entry<Message>>,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    /// A button for a hotkey that is `Super+H`, a field, and what Enter presses.
    fn new() -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        let button = Button::hotkey("<Super>h".parse().ok(), Message::Recorded);
        let button = ui.add(ui.root(), button).unwrap();
        let other = ui.add(ui.root(), Entry::new()).unwrap();
        let default = ui.add(ui.root(), Button::new("OK", Message::Default)).unwrap();
        ui.set_default(default).unwrap();
        ui.on_key(|key, _| (key != Key::Enter).then_some(Message::Other(key)));
        let mut desk =
            Self { ui, canvas: Canvas::new(Size::new(300, 200)).unwrap(), button, other };
        desk.show();
        desk
    }

    fn show(&mut self) {
        self.ui.layout(self.canvas.size());
        self.ui.paint(&mut self.canvas);
    }

    /// Presses a key as the window system tells it.
    fn key(&mut self, name: &str, key: Option<Key>, held: Modifiers) -> Vec<Message> {
        self.ui.event(Event::KeyDown(name.parse().ok()));
        if let Some(key) = key {
            self.ui.event(Event::Key(key, held));
        }
        self.ui.take_messages()
    }

    fn click(&mut self) {
        self.show();
        let rect = self.ui.rect(self.button).unwrap();
        let at = Point::new(rect.center(0), rect.middle(0));
        self.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
        self.ui.event(Event::Released(at, MouseButton::Left));
    }

    fn wait(&mut self, milliseconds: u64) {
        self.ui.advance(Duration::from_millis(milliseconds));
    }

    fn now(&self) -> String {
        self.ui.hotkey(self.button).unwrap().map_or_else(String::new, |key| key.to_string())
    }

    /// Whether the next key is taken for a hotkey, and which it is.
    fn is_waiting(&mut self) -> bool {
        self.wait(5000);
        let before = self.now();
        let messages = self.key("<Alt>F9", None, PLAIN);
        let is_it = !messages.is_empty();
        self.ui.set_hotkey(self.button, before.parse().ok()).unwrap();
        self.wait(5000);
        is_it
    }
}

fn recorded(name: &str) -> Vec<Message> {
    name.parse().ok().map(Message::Recorded).into_iter().collect()
}

#[test]
fn after_a_click_the_next_keys_are_the_hotkey_whatever_they_are() {
    let mut desk = Desk::new();
    assert_eq!(desk.now(), "<Super>h");
    let size = desk.ui.natural_size();
    for (name, key) in [
        ("<Primary><Alt>v", Some(Key::Char('v'))),
        ("<Primary>Tab", Some(Key::Tab)),
        ("<Primary>Escape", Some(Key::Escape)),
        ("F5", Some(Key::F(5))),
        ("Print", None),
        ("Return", Some(Key::Enter)),
    ] {
        desk.wait(5000);
        desk.click();
        assert_eq!(desk.ui.natural_size(), size, "nothing moves");
        // Ctrl goes down first, and is not all of it.
        assert_eq!(desk.key("", None, PLAIN), []);
        assert_eq!(desk.key(name, key, CTRL), recorded(name));
        assert_eq!(desk.now(), name);
    }
}

#[test]
fn a_key_that_is_held_does_nothing_twice() {
    let mut desk = Desk::new();
    desk.ui.focus(desk.button).unwrap();
    // Enter begins it, and comes again while it is held.
    let enter = |desk: &mut Desk| desk.key("Return", Some(Key::Enter), PLAIN);
    assert_eq!(enter(&mut desk), []);
    for _ in 0..50 {
        desk.wait(500);
        assert_eq!(enter(&mut desk), [], "it is not the hotkey");
    }
    // Once let go it may be.
    desk.wait(5000);
    assert_eq!(enter(&mut desk), recorded("Return"));
    for _ in 0..50 {
        desk.wait(500);
        assert_eq!(enter(&mut desk), [], "and does not begin it again");
    }
    let escape = |desk: &mut Desk| desk.key("Escape", Some(Key::Escape), PLAIN);
    desk.wait(5000);
    desk.click();
    assert_eq!(escape(&mut desk), [], "only an end");
    desk.wait(500);
    assert_eq!(escape(&mut desk), [], "still down: a dialog stays open");
    assert_eq!(desk.key("a", Some(Key::Char('a')), PLAIN), [Message::Other(Key::Char('a'))]);
    assert_eq!(escape(&mut desk), [Message::Other(Key::Escape)]);
    assert_eq!(desk.now(), "Return");
}

#[test]
fn whatever_takes_the_keyboard_away_ends_it_and_nothing_is_changed() {
    let ways: [fn(&mut Desk); 6] = [
        Desk::click,
        |desk| desk.ui.event(Event::Active(false)),
        |desk| desk.ui.focus(desk.other).unwrap(),
        |desk| {
            desk.ui.set_enabled(desk.button, false).unwrap();
            desk.ui.set_enabled(desk.button, true).unwrap();
        },
        |desk| desk.ui.event(Event::Pressed(Point::new(1, 1), MouseButton::Left, PLAIN, 0)),
        |desk| desk.ui.set_hotkey(desk.button, "<Super>h".parse().ok()).unwrap(),
    ];
    for (number, way) in ways.into_iter().enumerate() {
        let mut desk = Desk::new();
        desk.click();
        assert!(desk.is_waiting(), "before {number}");
        desk.click();
        way(&mut desk);
        assert_eq!(desk.ui.take_messages(), []);
        assert!(!desk.is_waiting(), "after {number}");
        assert_eq!(desk.now(), "<Super>h");
    }
}

#[test]
fn the_application_may_refuse_one_and_wait_for_the_next() {
    let mut desk = Desk::new();
    desk.click();
    assert_eq!(desk.key("h", Some(Key::Char('h')), PLAIN), recorded("h"));
    desk.ui.set_hotkey(desk.button, None).unwrap();
    assert_eq!(desk.now(), "");
    desk.ui.record_hotkey(desk.button).unwrap();
    assert_eq!(desk.key("h", Some(Key::Char('h')), PLAIN), [], "the same press, still held");
    assert_eq!(desk.key("<Super>g", Some(Key::Char('g')), PLAIN), recorded("<Super>g"));
}
