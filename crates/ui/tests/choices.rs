//! Lists of choices: a control in the window and its popup, both without a window system.

use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Button, Canvas, Choice, ChoiceQuery, ClipboardAsk, Color, Dropdown, Entry, Event, FontFiles,
    Fonts, Got, Id, Key, Modifiers, MouseButton, Point, PopupId, Rect, Size, TextSize, Ui,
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
const ALT: Modifiers = Modifiers { alt: true, ..PLAIN };
const SCREEN: Size = Size::new(300, 200);
/// Longer than an application is let wait before it is asked for what was typed.
const REST: Duration = Duration::from_millis(250);
const LANDS: [&str; 14] = [
    "Austria",
    "Belgium",
    "Brazil",
    "Canada",
    "Chile",
    "Denmark",
    "Egypt",
    "Finland",
    "Fiji",
    "Guinea",
    "Hungary",
    "Papua New Guinea",
    "New Zealand",
    "Norway",
];

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Chosen(Vec<u64>),
    Text(String),
    Submitted,
    Want(ChoiceQuery),
    Other,
}

struct Desk<W> {
    ui: Ui<Message>,
    id: Id<W>,
}

fn dropdown(texts: &[&str]) -> Dropdown<Message> {
    Dropdown::new(Choice::numbered(texts.iter().copied()))
        .on_change(|keys| Message::Chosen(keys.to_vec()))
}

fn chosen(keys: &[u64]) -> Vec<Message> {
    vec![Message::Chosen(keys.to_vec())]
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
fn ui() -> Ui<Message> {
    let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
    ui.set_margin(0);
    ui
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk<Dropdown<Message>> {
    /// With a button below it.
    fn new(dropdown: Dropdown<Message>) -> Self {
        let mut ui = ui();
        let column = ui.add(ui.root(), paranoid_ui::Column::new()).unwrap();
        let id = ui.add_view(column, dropdown, Size::new(100, 0)).unwrap();
        ui.add(ui.root(), Button::new("Other", Message::Other)).unwrap();
        ui.focus(id).unwrap();
        let mut desk = Self { ui, id };
        desk.ui.layout(SCREEN);
        desk
    }

    fn keys(&self) -> Vec<u64> {
        self.ui.view(self.id).unwrap().all_chosen().iter().map(Choice::key).collect()
    }

    fn supply(&mut self, query: &ChoiceQuery, keys: std::ops::Range<u64>, has_more: bool) {
        let choices = keys.map(|key| Choice::new(key, format!("Result {key}"))).collect();
        self.ui.update_view(self.id, |d| d.supply(query, choices, has_more)).unwrap();
        self.ui.layout(SCREEN);
    }
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk<Entry<Message>> {
    fn new(entry: Entry<Message>) -> Self {
        let mut ui = ui();
        let entry = entry.on_change(|text| Message::Text(text.to_owned()));
        let id = ui.add(ui.root(), entry.on_submit(Message::Submitted)).unwrap();
        ui.add(ui.root(), Button::new("Other", Message::Other)).unwrap();
        ui.focus(id).unwrap();
        let mut desk = Self { ui, id };
        desk.ui.layout(SCREEN);
        desk
    }

    fn text(&self) -> String {
        self.ui.get(self.id).unwrap().text().to_owned()
    }
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl<W> Desk<W> {
    fn event(&mut self, event: Event) -> Vec<Message> {
        self.ui.event(event);
        self.ui.layout(SCREEN);
        self.ui.take_messages()
    }

    fn key(&mut self, key: Key) -> Vec<Message> {
        self.event(Event::KeyDown(None));
        self.event(Event::Key(key, PLAIN))
    }

    fn typed(&mut self, text: &str) -> Vec<Message> {
        text.chars().flat_map(|c| self.key(Key::Char(c))).collect()
    }

    fn click(&mut self, at: Point) -> Vec<Message> {
        let mut told = self.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
        told.extend(self.event(Event::Released(at, MouseButton::Left)));
        told
    }

    fn rect(&self) -> Rect {
        self.ui.rect(self.id).unwrap()
    }

    /// The arrow of the control.
    fn arrow(&self) -> Point {
        let rect = self.rect();
        Point::new(rect.right().saturating_sub(5), rect.middle(0))
    }

    fn popup(&self) -> Option<(PopupId, Size)> {
        self.ui.popups().iter().find(|plan| !plan.is_tip).map(|plan| (plan.id, plan.size))
    }

    fn is_open(&self) -> bool {
        self.popup().is_some()
    }

    /// Clicks a row of the popup, counted from the last that has room.
    fn click_row_from_below(&mut self, row: i32) -> Vec<Message> {
        let (id, size) = self.popup().unwrap();
        let y = size.h().saturating_sub(12).saturating_sub(row.saturating_mul(21));
        let at = Point::new(30, y);
        self.ui.popup_event(id, Event::PointerMoved(at));
        self.ui.popup_event(id, Event::Pressed(at, MouseButton::Left, PLAIN, 0));
        self.ui.popup_event(id, Event::Released(at, MouseButton::Left));
        self.ui.layout(SCREEN);
        self.ui.take_messages()
    }

    fn popup_picture(&mut self) -> Vec<Option<Color>> {
        let (id, size) = self.popup().unwrap();
        let mut canvas = Canvas::new(size).unwrap();
        self.ui.popup_event(id, Event::Exposed(Rect::of(size)));
        self.ui.paint_popup(id, &mut canvas);
        pixels(&canvas)
    }

    fn picture(&mut self) -> Vec<Option<Color>> {
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        self.ui.paint(&mut canvas);
        pixels(&canvas)
    }

    fn advance(&mut self) -> Vec<Message> {
        self.ui.advance(REST);
        self.ui.layout(SCREEN);
        self.ui.take_messages()
    }
}

/// The question among what was told.
#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
fn asked(told: &[Message]) -> ChoiceQuery {
    let queries: Vec<_> = told
        .iter()
        .filter_map(|message| if let Message::Want(query) = message { Some(query) } else { None })
        .collect();
    assert_eq!(queries.len(), 1, "{told:?}");
    (*queries.first().unwrap()).clone()
}

/// Text from the clipboard.
fn text(bytes: &[u8]) -> Got {
    Got::Data { format: "text/plain".into(), bytes: bytes.to_vec() }
}

fn pixels(canvas: &Canvas) -> Vec<Option<Color>> {
    let size = canvas.size();
    (0..size.h())
        .flat_map(|y| (0..size.w()).map(move |x| (x, y)))
        .map(|(x, y)| canvas.pixel(x, y))
        .collect()
}

#[test]
fn one_is_chosen_by_the_keyboard() {
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS).choose(&[3]));
    assert_eq!(desk.key(Key::Char(' ')), []);
    assert!(desk.is_open());
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), chosen(&[4]), "the one after what was chosen");
    assert!(!desk.is_open());
    desk.key(Key::Down);
    desk.key(Key::Home);
    assert_eq!(desk.key(Key::Char(' ')), chosen(&[0]));
    // The same once more is no change, and Escape is none either.
    desk.key(Key::F(4));
    assert_eq!(desk.key(Key::Enter), []);
    desk.key(Key::F(4));
    desk.key(Key::End);
    assert_eq!(desk.key(Key::Escape), []);
    assert_eq!((desk.keys(), desk.is_open()), (vec![0], false));
    // The first letters of a word, from outside and in the list.
    desk.typed("bra");
    assert_eq!(desk.key(Key::Enter), chosen(&[2]));
    desk.typed("n");
    desk.ui.advance(Duration::from_secs(2));
    desk.typed("n");
    assert_eq!(desk.key(Key::Enter), chosen(&[13]), "the second that begins so");
    // Tab closes it and goes on.
    desk.key(Key::F(4));
    assert_eq!(desk.key(Key::Tab), []);
    assert!(!desk.is_open());
    assert_eq!(desk.key(Key::Char(' ')), [Message::Other]);
}

#[test]
fn a_key_that_is_held_opens_and_chooses_nothing_more() {
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS));
    desk.key(Key::Char(' '));
    desk.event(Event::KeyRepeats);
    assert_eq!(desk.event(Event::Key(Key::Char(' '), PLAIN)), []);
    assert!(desk.is_open());
    // Enter is not for it while it is closed: a dialog may want it.
    desk.key(Key::Escape);
    desk.key(Key::Enter);
    assert!(!desk.is_open());
}

#[test]
fn one_is_chosen_by_the_mouse_and_a_wheel_changes_nothing() {
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS));
    let on = Point::new(20, desk.rect().middle(0));
    desk.event(Event::Wheel(on, 240, PLAIN));
    assert_eq!((desk.keys(), desk.is_open()), (vec![], false));
    for at in [on, desk.arrow()] {
        desk.click(at);
        assert!(desk.is_open());
        desk.click(at);
        assert!(!desk.is_open(), "the second press closes it");
    }
    // One beside it closes it, and does nothing else.
    desk.click(on);
    assert_eq!(desk.click(Point::new(150, 190)), []);
    assert!(!desk.is_open());
    desk.click(on);
    assert_eq!(desk.click_row_from_below(0), chosen(&[9]), "the tenth is the last in sight");
    assert!(!desk.is_open());
    // So does one beside the popup, and the window going to the back.
    desk.click(on);
    let (id, size) = desk.popup().unwrap();
    let beside = Point::new(size.w() + 5, 5);
    desk.ui.popup_event(id, Event::Pressed(beside, MouseButton::Left, PLAIN, 0));
    assert!(!desk.is_open());
    desk.click(on);
    desk.event(Event::Active(false));
    assert!(!desk.is_open());
}

type Way = dyn Fn(&mut Desk<Dropdown<Message>>);

#[test]
fn a_list_goes_with_its_control() {
    let disable = |desk: &mut Desk<_>| desk.ui.set_enabled(desk.id, false).unwrap();
    let remove = |desk: &mut Desk<_>| desk.ui.remove(desk.id).unwrap();
    let hide = |desk: &mut Desk<_>| desk.ui.set_visible(desk.id, false).unwrap();
    let ways: [&Way; 3] = [&disable, &remove, &hide];
    for way in ways {
        let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS));
        desk.key(Key::F(4));
        way(&mut desk);
        assert!(!desk.is_open());
        assert_eq!(desk.key(Key::Enter), []);
    }
}

#[test]
fn what_is_typed_searches() {
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS).searchable());
    // The first letter opens it and is the first of the search.
    desk.typed("guin");
    assert_eq!(desk.key(Key::Enter), chosen(&[9]), "what begins so comes first");
    desk.typed("guin");
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), chosen(&[11]));
    desk.typed("new z");
    assert_eq!(desk.key(Key::Enter), chosen(&[12]), "a space is a part of it");
    // The keys of a field are for that.
    desk.typed("xfi");
    desk.key(Key::Home);
    desk.key(Key::Delete);
    assert_eq!(desk.key(Key::Enter), chosen(&[7]), "Finland");
    // Nothing is found, and nothing is chosen.
    desk.typed("zzz");
    assert_eq!(desk.key(Key::Enter), []);
    assert_eq!(desk.keys(), [7]);
    // It begins anew each time.
    desk.key(Key::F(4));
    desk.key(Key::Up);
    assert_eq!(desk.key(Key::Enter), chosen(&[6]), "the one before what is chosen");
}

#[test]
fn a_search_can_be_pasted() {
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS).searchable());
    desk.key(Key::F(4));
    desk.event(Event::Key(Key::Char('v'), CTRL));
    let asks = desk.ui.take_clipboard_asks();
    let [ClipboardAsk::Read(number, ..)] = asks[..] else { panic!("{asks:?}") };
    desk.ui.clipboard_answer(number, text(b"hung"));
    assert_eq!(desk.key(Key::Enter), chosen(&[10]));
    // One that comes when the list is closed goes nowhere.
    desk.key(Key::F(4));
    desk.event(Event::Key(Key::Char('v'), CTRL));
    let asks = desk.ui.take_clipboard_asks();
    let [ClipboardAsk::Read(number, ..)] = asks[..] else { panic!("{asks:?}") };
    desk.key(Key::Escape);
    desk.key(Key::F(4));
    desk.ui.clipboard_answer(number, text(b"chile"));
    assert_eq!(desk.key(Key::Enter), [], "Hungary still");
}

#[test]
fn an_entry_suggests_and_takes_any_text() {
    let mut desk = Desk::<Entry<_>>::new(Entry::new().choices(Choice::numbered(LANDS)));
    let text = |text: &str| Message::Text(text.into());
    assert_eq!(desk.typed("fi"), [text("f"), text("fi")]);
    assert!(desk.is_open());
    // Nobody chose anything: the text is meant as it is.
    assert_eq!(desk.key(Key::Enter), [Message::Submitted]);
    assert_eq!((desk.text(), desk.is_open()), ("fi".into(), false));
    // Without a match there is no list.
    desk.typed("n");
    assert!(desk.is_open());
    desk.typed("x");
    assert!(!desk.is_open());
    desk.key(Key::Backspace);
    assert!(desk.is_open());
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), [text("Finland")]);
    assert_eq!((desk.text(), desk.is_open()), ("Finland".into(), false));
    // The arrow shows all, whatever the text is, and begins at that.
    desk.click(desk.arrow());
    desk.key(Key::Up);
    assert_eq!(desk.key(Key::Enter), [text("Egypt")]);
    // The mouse chooses too.
    desk.event(Event::Key(Key::Char('a'), CTRL));
    desk.key(Key::Delete);
    assert!(!desk.is_open());
    desk.click(desk.arrow());
    assert_eq!(desk.click_row_from_below(0), [text("Guinea")]);
    desk.click(desk.arrow());
    assert!(desk.is_open());
    desk.click(desk.arrow());
    assert!(!desk.is_open());
    // A press in the text leaves the list, and moves the caret.
    desk.key(Key::F(4));
    desk.click(Point::new(8, desk.rect().middle(0)));
    assert!(desk.is_open());
    desk.typed("P");
    assert_eq!(desk.text(), "PGuinea");
}

#[test]
fn a_secret_is_not_sent_to_ask_for_choices() {
    let secret = Entry::new().secret().choices(Choice::numbered(LANDS)).on_want(Message::Want);
    let mut desk = Desk::<Entry<_>>::new(secret);
    assert_eq!(desk.typed("f"), [Message::Text("f".into())]);
    desk.key(Key::Down);
    desk.key(Key::F(4));
    assert_eq!(desk.advance(), []);
    assert!(!desk.is_open());
}

fn fetched() -> Dropdown<Message> {
    dropdown(&[]).on_want(Message::Want)
}

#[test]
fn choices_are_fetched_when_they_are_wanted() {
    let mut desk = Desk::<Dropdown<_>>::new(fetched().searchable());
    assert_eq!(desk.advance(), [], "not before");
    let told = desk.key(Key::F(4));
    let first = asked(&told);
    assert_eq!((&*first.text, first.from), ("", 0));
    let waiting = desk.popup_picture();
    // Three letters are one question, about all three.
    let mut told = desk.typed("ab");
    told.extend(desk.typed("c"));
    assert_eq!(told, []);
    let second = asked(&desk.advance());
    assert_eq!(second.text, "abc");
    // What was asked first comes now, and is not shown for the second.
    desk.supply(&first, 0..5, false);
    assert_eq!(desk.key(Key::Enter), []);
    let third = asked(&desk.key(Key::F(4)));
    desk.supply(&third, 0..30, true);
    assert_ne!(desk.popup_picture(), waiting);
    assert_eq!(desk.key(Key::Down), []);
    for _ in 0..2 {
        assert_eq!(desk.key(Key::PageDown), [], "there are some left below");
    }
    // Before the end those that follow are asked for, once.
    let told = desk.key(Key::PageDown);
    let fourth = asked(&told);
    assert_eq!((&*fourth.text, fourth.from), ("", 30));
    assert_eq!(desk.key(Key::PageDown), []);
    desk.supply(&fourth, 28..32, false);
    for _ in 0..9 {
        assert_eq!(desk.key(Key::PageDown), []);
    }
    assert_eq!(desk.key(Key::Enter), chosen(&[31]), "each once");
    assert_eq!(desk.ui.view(desk.id).unwrap().all_chosen()[0].text(), "Result 31");
}

#[test]
fn what_could_not_be_fetched_is_said_and_tried_again() {
    let mut desk = Desk::<Dropdown<_>>::new(fetched());
    let query = asked(&desk.key(Key::F(4)));
    let waiting = desk.popup_picture();
    desk.ui.update_view(desk.id, |d| d.refuse(&query, "No network")).unwrap();
    assert_ne!(desk.popup_picture(), waiting);
    let again = asked(&desk.key(Key::Enter));
    assert!(desk.is_open());
    desk.supply(&again, 0..3, false);
    assert_eq!(desk.key(Key::Enter), chosen(&[0]));
    // They are here now.
    assert_eq!(desk.key(Key::F(4)), []);
}

#[test]
fn an_entry_fetches_what_it_suggests() {
    let mut desk = Desk::<Entry<_>>::new(Entry::new().on_want(Message::Want));
    let told = desk.typed("a");
    let first = asked(&told);
    assert_eq!(first.text, "a");
    desk.typed("b");
    let second = asked(&desk.advance());
    assert_eq!(second.text, "ab");
    desk.ui.supply_choices(desk.id, &first, vec![Choice::new(1, "axe")], false).unwrap();
    desk.ui.supply_choices(desk.id, &second, vec![Choice::new(2, "abbot")], false).unwrap();
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), [Message::Text("abbot".into())]);
    // Nothing to suggest: no list.
    let told = desk.typed("x");
    let query = asked(&told);
    assert!(desk.is_open());
    desk.ui.supply_choices(desk.id, &query, vec![], false).unwrap();
    assert!(!desk.is_open());
}

/// Three that need two lines in this window, and a fourth.
fn several(keys: &[u64]) -> Desk<Dropdown<Message>> {
    let texts =
        ["Belgium and Luxembourg", "Germany and Austria", "Norway", "Iceland and Greenland"];
    Desk::<Dropdown<_>>::new(dropdown(&texts).several().lines(2).choose(keys))
}

#[test]
fn several_are_chosen_and_the_list_stays() {
    let mut desk = several(&[]);
    let height = desk.rect().h();
    desk.key(Key::F(4));
    assert_eq!(desk.key(Key::Enter), chosen(&[0]));
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Char(' ')), chosen(&[0, 1]));
    desk.key(Key::Down);
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), chosen(&[0, 1, 3]));
    assert_eq!(desk.key(Key::Enter), chosen(&[0, 1]), "and off again");
    assert!(desk.is_open());
    // The list is below it, so it grows only once that is closed.
    assert_eq!(desk.rect().h(), height);
    desk.key(Key::Escape);
    assert!(desk.rect().h() > height, "{height}");
}

#[test]
fn the_search_keeps_the_keyboard_after_a_click() {
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS).several().searchable());
    desk.key(Key::F(4));
    assert_eq!(desk.click_row_from_below(0), chosen(&[9]));
    desk.typed("chi");
    assert_eq!(desk.key(Key::Enter), chosen(&[9, 4]));
}

/// The middles of all crosses, by their shape: four dark pixels with a dark one at each corner, and none beside them.
#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
fn crosses(desk: &mut Desk<Dropdown<Message>>) -> Vec<Point> {
    let picture = desk.picture();
    let ink = |x: i32, y: i32| {
        let at = usize::try_from(y * SCREEN.w() + x).unwrap();
        picture.get(at) == Some(&Some(CLASSIC.text))
    };
    let is_cross = |x: i32, y: i32| {
        let dark = [(0, 0), (1, 0), (0, 1), (1, 1), (-1, -1), (2, -1), (-1, 2), (2, 2)];
        let light = [(0, -1), (-1, 0), (2, 0), (0, 2)];
        dark.iter().all(|by| ink(x + by.0, y + by.1))
            && !light.iter().any(|by| ink(x + by.0, y + by.1))
    };
    let all = (4..90).flat_map(|y| (4..SCREEN.w() - 24).map(move |x| (x, y)));
    all.filter(|&(x, y)| is_cross(x, y)).map(|(x, y)| Point::new(x, y)).collect()
}

#[test]
fn a_chip_has_a_cross_to_take_it_away() {
    let mut desk = several(&[0, 1, 2]);
    let all = crosses(&mut desk);
    assert_eq!(all.len(), 3, "{all:?}");
    assert_eq!(desk.click(all[0]), chosen(&[1, 2]));
    assert!(!desk.is_open(), "a cross opens nothing");
    // Let go elsewhere, it was not meant.
    let all = crosses(&mut desk);
    desk.event(Event::Pressed(all[0], MouseButton::Left, PLAIN, 0));
    desk.event(Event::PointerMoved(Point::new(150, 150)));
    assert_eq!(desk.event(Event::Released(Point::new(150, 150), MouseButton::Left)), []);
    // Also while the list is open, which stays and shows it.
    desk.key(Key::F(4));
    let before = desk.popup_picture();
    let all = crosses(&mut desk);
    assert_eq!(desk.click(all[0]), chosen(&[2]));
    assert!(desk.is_open());
    assert_ne!(desk.popup_picture(), before);
}

#[test]
fn chips_stay_in_sight_when_another_has_no_room() {
    let texts = ["Belgium", "Germany", "Norway", "The Federated States of Micronesia"];
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&texts).several().choose(&[0, 1, 2]));
    let before = crosses(&mut desk);
    desk.key(Key::F(4));
    desk.key(Key::End);
    assert_eq!(desk.key(Key::Enter), chosen(&[0, 1, 2, 3]));
    let now = crosses(&mut desk);
    assert!(now.len() >= 2 && before.starts_with(&now), "{before:?} {now:?}");
    desk.key(Key::Escape);
    assert_eq!(crosses(&mut desk).len(), 4, "there is room again");
}

#[test]
fn chips_go_by_the_keyboard_at_the_second_press() {
    let mut desk = several(&[0, 1, 2]);
    assert_eq!(desk.key(Key::Backspace), [], "it shows which");
    assert_eq!(desk.key(Key::Backspace), chosen(&[0, 1]));
    assert_eq!(desk.key(Key::Left), []);
    assert_eq!(desk.key(Key::Delete), chosen(&[1]));
    desk.key(Key::Right);
    assert_eq!(desk.key(Key::Delete), [], "behind the last there is none");
    desk.key(Key::Left);
    assert_eq!(desk.key(Key::Delete), chosen(&[]));
    assert_eq!([desk.key(Key::Backspace), desk.key(Key::Backspace)].concat(), []);
}

#[test]
fn chips_without_room_are_counted() {
    let texts: Vec<String> = (0..40).map(|n| format!("Number {n}")).collect();
    let texts: Vec<&str> = texts.iter().map(|text| &**text).collect();
    let keys: Vec<u64> = (0..40).collect();
    let one = Desk::<Dropdown<_>>::new(dropdown(&texts).several().lines(1).choose(&keys));
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&texts).several().lines(3).choose(&keys));
    assert!(desk.rect().h() > one.rect().h() * 2 && desk.rect().h() < 80, "{:?}", desk.rect());
    let shown = crosses(&mut desk).len();
    assert!((4..15).contains(&shown), "{shown}");
    // The rest are named when the pointer rests on their number.
    let rect = desk.rect();
    let mut tips = 0;
    for x in (0..280).step_by(20) {
        desk.event(Event::PointerLeft);
        desk.event(Event::PointerMoved(Point::new(x, rect.bottom() - 12)));
        desk.ui.advance(Duration::from_secs(1));
        tips += desk.ui.popups().len();
    }
    assert!(tips > 0);
}

#[test]
fn the_application_can_choose_and_change_the_choices() {
    let mut desk = several(&[0]);
    desk.key(Key::F(4));
    desk.ui
        .update_view(desk.id, |d| d.set_chosen(vec![Choice::new(77, "From elsewhere")]))
        .unwrap();
    assert_eq!(desk.keys(), [77], "it need not be in the list");
    desk.ui.update_view(desk.id, |d| d.set_choices(Choice::numbered(["A", "B"]))).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(desk.ui.take_messages(), []);
    desk.key(Key::Home);
    assert_eq!(desk.key(Key::Enter), chosen(&[77, 0]));
    // Without `several` there is one.
    let mut desk = Desk::<Dropdown<_>>::new(dropdown(&LANDS).choose(&[1, 2]));
    assert_eq!(desk.keys(), [1]);
    desk.event(Event::Key(Key::Down, ALT));
    assert!(desk.is_open());
    desk.event(Event::Key(Key::Up, ALT));
    assert!(!desk.is_open());
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Key(Key),
    Click(i32, i32),
    InPopup(i32, i32),
    Wheel(i32),
    Wait,
}

fn step() -> impl Strategy<Value = Step> {
    let keys = vec![
        Key::Down,
        Key::Up,
        Key::PageDown,
        Key::Enter,
        Key::Escape,
        Key::F(4),
        Key::Backspace,
        Key::Left,
        Key::Tab,
        Key::Char('n'),
        Key::Char('a'),
        Key::Char(' '),
        Key::Delete,
    ];
    prop_oneof![
        6 => prop::sample::select(keys).prop_map(Step::Key),
        3 => (0..300_i32, 0..70_i32).prop_map(|(x, y)| Step::Click(x, y)),
        3 => (-5..300_i32, -5..260_i32).prop_map(|(x, y)| Step::InPopup(x, y)),
        1 => (-500..500_i32).prop_map(Step::Wheel),
        1 => Just(Step::Wait),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, ..ProptestConfig::default() })]

    /// Whatever happens: what is drawn again is enough, in the window and in the popup.
    #[test]
    fn partial_drawing_of_choices_equals_drawing_everything(
        steps in prop::collection::vec(step(), 1..25),
        is_several in any::<bool>(),
        is_searchable in any::<bool>(),
    ) {
        let one = dropdown(&LANDS).choose(&[2, 5, 9]);
        let one = if is_several { one.several() } else { one };
        let mut desk = Desk::<Dropdown<_>>::new(if is_searchable { one.searchable() } else { one });
        let mut canvas = Canvas::new(SCREEN).unwrap();
        let mut popup: Option<(PopupId, Canvas)> = None;
        desk.ui.paint(&mut canvas);
        for step in steps {
            match step {
                Step::Key(key) => drop(desk.key(key)),
                Step::Click(x, y) => drop(desk.click(Point::new(x, y))),
                Step::InPopup(x, y) => {
                    if let Some((id, _)) = desk.popup() {
                        let at = Point::new(x, y);
                        desk.ui.popup_event(id, Event::PointerMoved(at));
                        desk.ui.popup_event(id, Event::Pressed(at, MouseButton::Left, PLAIN, 0));
                        desk.ui.popup_event(id, Event::Released(at, MouseButton::Left));
                    }
                }
                Step::Wheel(by) => {
                    if let Some((id, _)) = desk.popup() {
                        desk.ui.popup_event(id, Event::Wheel(Point::new(30, 60), by, PLAIN));
                    }
                }
                Step::Wait => desk.ui.advance(REST),
            }
            desk.ui.layout(SCREEN);
            desk.ui.paint(&mut canvas);
            prop_assert!(pixels(&canvas) == desk.picture(), "the window after {step:?}");
            popup = desk.popup().map(|(id, size)| match popup.take() {
                Some((old, canvas)) if old == id => (id, canvas),
                _ => (id, Canvas::new(size).unwrap()),
            });
            if let Some((id, canvas)) = &mut popup {
                desk.ui.paint_popup(*id, canvas);
                let part = pixels(canvas);
                prop_assert!(part == desk.popup_picture(), "the popup after {step:?}");
            }
            let count = desk.keys().len();
            let most = if is_several { LANDS.len() } else { 1 };
            prop_assert!(count <= most);
        }
    }
}

/// "Subtitles off" was cut in the font that the owner has (Capstan, 2026-12-28).
#[test]
fn a_fitting_one_is_as_wide_as_its_widest_choice() {
    let width = |desk: &mut Desk<Dropdown<Message>>| {
        desk.ui.layout(SCREEN);
        desk.ui.rect(desk.id).unwrap().w()
    };
    // Given no more than it needs.
    let desk = |dropdown: Dropdown<Message>, pixels: u16| {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(pixels)).unwrap()).unwrap();
        ui.set_margin(0);
        let row = ui.add(ui.root(), paranoid_ui::Row::new()).unwrap();
        let id = ui.add_view(row, dropdown, Size::new(60, 0)).unwrap();
        ui.limit_width(id, 0).unwrap();
        ui.layout(SCREEN);
        Desk { ui, id }
    };
    // Its tip would say what is cut.
    let is_whole = |desk: &mut Desk<Dropdown<Message>>| {
        let place = desk.ui.rect(desk.id).unwrap();
        desk.ui.event(Event::PointerMoved(Point::new(place.x() + 10, place.y() + 8)));
        desk.ui.advance(Duration::from_secs(2));
        desk.ui.popups().is_empty()
    };
    let texts = ["Off", "Subtitles off", "English"];
    let one = || dropdown(&texts).choose(&[1]);
    assert_eq!(width(&mut desk(one(), 13)), 60, "only when it is asked for");
    assert!(!is_whole(&mut desk(one(), 13)));
    let mut small = desk(one().fitting(250), 13);
    let mut large = desk(one().fitting(250), 20);
    assert!(is_whole(&mut small) && is_whole(&mut large));
    let (narrow, wide) = (width(&mut small), width(&mut large));
    assert!(60 < narrow && narrow < wide && wide < 250, "{narrow} {wide}");
    // Not a pixel more than it needs.
    assert!(!is_whole(&mut desk(one().fitting(narrow - 1), 13)));
    assert!(is_whole(&mut desk(one().fitting(narrow), 13)));
    // What is chosen does not change it, other choices do, and no stranger's text makes it wider than it may be.
    small.ui.update_view(small.id, |view| view.set_chosen(vec![Choice::new(0, "Off")])).unwrap();
    assert_eq!(width(&mut small), narrow);
    let more = |text: &str| Choice::numbered(["Off", text]);
    small.ui.update_view(small.id, |view| view.set_choices(more("English for all"))).unwrap();
    assert!((narrow + 1..250).contains(&width(&mut small)));
    small.ui.update_view(small.id, |view| view.set_choices(more(&"W".repeat(5000)))).unwrap();
    assert_eq!(width(&mut small), 250);
    small.ui.update_view(small.id, |view| view.set_choices(more("On"))).unwrap();
    assert_eq!(width(&mut small), 60, "the least it was told");
}

#[test]
fn a_fitting_one_has_room_for_its_widest_chip() {
    let mut desk =
        Desk::<Dropdown<Message>>::new(dropdown(&LANDS).several().choose(&[11]).fitting(280));
    let place = desk.ui.rect(desk.id).unwrap();
    assert!(place.w() > 100);
    desk.ui.event(Event::PointerMoved(Point::new(place.x() + 12, place.y() + 10)));
    desk.ui.advance(Duration::from_secs(2));
    assert!(desk.ui.popups().is_empty(), "nothing is cut");
}
