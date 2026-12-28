//! What an input method makes, in the widgets that are written in. Without a window, and without one of those programs.

use paranoid_ui::{
    Canvas, Choice, Column, Composed, Dropdown, Editor, Entry, EntryId, Event, FontFiles, Fonts,
    Id, Key, Modifiers, MouseButton, Point, Rect, Size, TextSize, Ui, WriteSpot, Written,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const SCREEN: Size = Size::new(300, 200);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Text(String),
    Edited,
    Chosen(u64),
}

struct Desk {
    ui: Ui<Message>,
    entry: EntryId<Message>,
    other: EntryId<Message>,
    editor: Id<Editor<Message>>,
}

fn making(text: &str, is_kept: bool) -> Written {
    Written::Composing(Composed::new(text, text.chars().count(), 0..0, is_kept))
}

fn text(text: &str) -> Written {
    Written::Text(text.to_owned())
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let column = ui.add(ui.root(), Column::new()).unwrap();
        let entry = Entry::new().on_change(|text| Message::Text(text.to_owned()));
        let entry = ui.add(column, entry).unwrap();
        let other = ui.add(column, Entry::new()).unwrap();
        let editor = Editor::new().on_change(|| Message::Edited);
        let editor = ui.add_view(column, editor, Size::new(200, 100)).unwrap();
        ui.event(Event::Active(true));
        ui.focus(entry).unwrap();
        ui.layout(SCREEN);
        Self { ui, entry, other, editor }
    }

    fn key(&mut self, key: Key, held: Modifiers) {
        self.ui.event(Event::Key(key, held));
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(Key::Char(c), PLAIN);
        }
        drop(self.ui.take_messages());
    }

    fn text(&self) -> &str {
        self.ui.get(self.entry).unwrap().text()
    }

    fn picture(&mut self) -> Canvas {
        self.ui.layout(SCREEN);
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.paint(&mut canvas);
        canvas
    }

    fn spot(&self) -> WriteSpot {
        self.ui.write_spot().unwrap()
    }
}

/// The rectangle in which two pictures differ.
fn difference(one: &Canvas, other: &Canvas) -> Rect {
    let all = (0..SCREEN.h()).flat_map(|y| (0..SCREEN.w()).map(move |x| (x, y)));
    all.filter(|&(x, y)| one.pixel(x, y) != other.pixel(x, y))
        .fold(Rect::default(), |all, (x, y)| all.union(Rect::new(x, y, 1, 1)))
}

#[test]
fn what_is_being_made_is_seen_and_not_in_the_text_yet() {
    let mut desk = Desk::new();
    desk.type_text("ab");
    desk.key(Key::Left, PLAIN);
    let (plain, start) = (desk.picture(), desk.spot().caret());
    desk.ui.write(making("nihao", false));
    assert_eq!(desk.text(), "ab");
    assert_eq!(desk.ui.take_messages(), []);
    let (made, after) = (desk.picture(), desk.spot());
    // From the caret on, and that moves to the end of it.
    let part = difference(&plain, &made);
    assert!(part.x() >= start.x() && part.w() > 20, "{part:?} {start:?}");
    assert!(after.caret().x() > start.x() + 20 && after.caret().x() < part.right());
    // It looks as what is typed does, but for the line below it.
    let mut typed = Desk::new();
    typed.type_text("anihaob");
    typed.key(Key::Left, PLAIN);
    let below = difference(&typed.picture(), &made);
    assert_eq!((below.h(), below.x()), (1, start.x()), "{below:?}");
    // Something else in its place, and then the text.
    desk.ui.write(making("x", false));
    desk.ui.write(text("\u{4f60}\u{597d}"));
    assert_eq!(desk.text(), "a\u{4f60}\u{597d}b");
    assert_eq!(desk.ui.take_messages(), [Message::Text("a\u{4f60}\u{597d}b".into())]);
    desk.ui.write(making("x", false));
    desk.ui.write(making("", false));
    assert_eq!(desk.text(), "a\u{4f60}\u{597d}b", "given up");
    assert!(!desk.ui.take_composing_ended(), "not by the user");
}

#[test]
fn it_takes_the_place_of_what_is_selected() {
    let mut desk = Desk::new();
    desk.type_text("abc");
    desk.key(Key::Char('a'), CTRL);
    desk.ui.write(making("n", false));
    assert_eq!(desk.text(), "");
    desk.ui.write(text("\u{4f60}"));
    assert_eq!(desk.text(), "\u{4f60}");
}

type Turn = fn(&mut Desk);

#[test]
fn whoever_turns_to_something_else_keeps_what_is_to_be_kept() {
    for is_kept in [true, false] {
        let made = if is_kept { "abni" } else { "ab" };
        let turns: [Turn; 4] = [
            |desk| desk.key(Key::Home, PLAIN),
            |desk| desk.ui.focus(desk.other).unwrap(),
            |desk| desk.ui.event(Event::Active(false)),
            |desk| {
                let at = desk.ui.rect(desk.other).unwrap();
                let at = Point::new(at.x() + 5, at.y() + 5);
                desk.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
            },
        ];
        for turn in turns {
            let mut desk = Desk::new();
            desk.type_text("ab");
            desk.ui.write(making("ni", is_kept));
            turn(&mut desk);
            assert_eq!(desk.text(), made);
            assert!(desk.ui.take_composing_ended(), "its maker has to know");
            assert!(!desk.ui.take_composing_ended(), "once");
        }
    }
}

#[test]
fn no_secret_and_no_number_is_written_so() {
    let mut desk = Desk::new();
    let root = desk.ui.root();
    let secret = desk.ui.add(root, Entry::new().secret()).unwrap();
    let number = desk.ui.add(root, Entry::new().number(&(0..=9))).unwrap();
    desk.ui.focus(secret).unwrap();
    assert_eq!(desk.ui.write_spot(), None);
    desk.ui.write(making("ni", true));
    desk.ui.write(text("ni"));
    assert_eq!(desk.ui.get(secret).unwrap().text(), "");
    desk.ui.focus(number).unwrap();
    assert_eq!(desk.ui.write_spot(), None);
    // Nor a window that does not have the keyboard.
    desk.ui.focus(desk.entry).unwrap();
    let first = desk.spot();
    desk.ui.event(Event::Active(false));
    assert_eq!(desk.ui.write_spot(), None);
    desk.ui.event(Event::Active(true));
    assert!(desk.spot().is_same_widget(&first));
    desk.ui.focus(desk.other).unwrap();
    assert!(!desk.spot().is_same_widget(&first));
}

#[test]
fn an_editor_shows_it_within_the_line() {
    let mut desk = Desk::new();
    desk.ui.focus(desk.editor).unwrap();
    desk.type_text("one two");
    for _ in 0..3 {
        desk.key(Key::Left, PLAIN);
    }
    let start = desk.spot().caret();
    desk.ui.write(making("nihao ", false));
    let editor = |desk: &Desk| desk.ui.view(desk.editor).unwrap().text();
    assert_eq!((editor(&desk), desk.ui.take_messages()), ("one two".to_owned(), vec![]));
    let made = desk.picture();
    assert!(desk.spot().caret().x() > start.x() + 20);
    let mut typed = Desk::new();
    typed.ui.focus(typed.editor).unwrap();
    typed.type_text("one nihao two");
    for _ in 0..3 {
        typed.key(Key::Left, PLAIN);
    }
    let below = difference(&typed.picture(), &made);
    assert!(below.h() <= 2 && below.x() == start.x(), "only a line below: {below:?}");
    // So long that it needs another line, which moves what is below.
    desk.ui.write(making(&"nihao ".repeat(12), false));
    assert!(desk.spot().caret().y() > start.y());
    desk.ui.write(text("\u{4f60}\n\u{597d}\u{7}"));
    assert_eq!(editor(&desk), "one \u{4f60}\n\u{597d}two");
    assert_eq!(desk.ui.take_messages(), [Message::Edited]);
    desk.key(Key::Char('z'), CTRL);
    assert_eq!(editor(&desk), "one two", "one step");
}

#[test]
fn a_list_is_searched_so() {
    let mut desk = Desk::new();
    let choices = Choice::numbered(["\u{4e2d}\u{6587}", "English"]);
    let list = Dropdown::new(choices).searchable().on_change(|keys| Message::Chosen(keys[0]));
    let list = desk.ui.add_view(desk.ui.root(), list, Size::new(100, 0)).unwrap();
    desk.ui.focus(list).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(desk.ui.write_spot(), None);
    desk.key(Key::Down, PLAIN);
    let plan = desk.ui.popups()[0];
    desk.ui.popup_resized(plan.id, plan.size);
    assert_eq!(desk.spot().popup(), Some(plan.id));
    desk.ui.write(making("zhong", false));
    desk.ui.write(text("\u{4e2d}"));
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.ui.take_messages(), [Message::Chosen(0)]);
}

#[test]
fn what_another_program_says_is_not_believed() {
    let (from, to) = (7, 3);
    let made = Composed::new("a\u{1b}\u{4f60}b", 2, from..to, false);
    assert_eq!((made.text(), made.caret()), ("a\u{fffd}\u{4f60}b", 4));
    assert!(made.lit().is_empty());
    let long = Composed::new(&"\u{4f60}".repeat(5000), usize::MAX, 1..usize::MAX, false);
    assert_eq!((long.text().len(), long.caret(), long.lit()), (3000, 3000, &(3..3000)));
    assert_eq!(format!("{made:?} {:?}", text("secret")), "Composed { bytes: 8, .. } Text");
}
