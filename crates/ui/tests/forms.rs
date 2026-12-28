//! Numbers, grids, hints, lists and popup windows, driven without a window system.

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    App, Button, Canvas, Color, Entry, Event, FontFiles, Fonts, Grid, Id, Image, Key, Label, List,
    ListRow, Modifiers, MouseButton, Order, Point, Program, Rect, Size, TextSize, Ui, UiError,
    Window, WindowId,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const LEFT: MouseButton = MouseButton::Left;
const SCREEN: Size = Size::new(300, 200);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Number(i64),
    Row(usize),
    Activated(usize),
    Menu(usize, Rect),
    ActivatedWith(usize, Modifiers),
    Submitted,
    Closed,
    Other,
}

struct Desk {
    ui: Ui<Message>,
    canvas: Canvas,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
fn fonts() -> Fonts {
    Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        Self { ui: Ui::new(fonts()).unwrap(), canvas: Canvas::new(SCREEN).unwrap() }
    }

    fn show(&mut self) {
        self.ui.layout(SCREEN);
        self.ui.paint(&mut self.canvas);
    }

    fn rect<W>(&mut self, id: Id<W>) -> Rect {
        self.show();
        self.ui.rect(id).unwrap()
    }

    fn key(&mut self, key: Key) -> Vec<Message> {
        self.ui.event(Event::Key(key, PLAIN));
        self.ui.take_messages()
    }

    fn type_text(&mut self, text: &str) -> Vec<Message> {
        text.chars().flat_map(|c| self.key(Key::Char(c))).collect()
    }

    fn press(&mut self, at: Point) -> Vec<Message> {
        self.ui.event(Event::Pressed(at, LEFT, PLAIN, 0));
        self.show();
        self.ui.take_messages()
    }

    fn release(&mut self, at: Point) -> Vec<Message> {
        self.ui.event(Event::Released(at, LEFT));
        self.show();
        self.ui.take_messages()
    }

    fn pixel(&self, at: Point) -> Color {
        self.canvas.pixel(at.x, at.y).unwrap()
    }

    fn number(&mut self, range: RangeInclusive<i64>) -> Id<Entry<Message>> {
        let entry = Entry::new().number(&range).on_number(Message::Number);
        let entry = self.ui.add(self.ui.root(), entry).unwrap();
        self.ui.focus(entry).unwrap();
        entry
    }

    fn text(&self, id: Id<Entry<Message>>) -> String {
        self.ui.get(id).unwrap().text().to_owned()
    }
}

#[test]
fn a_number_is_always_one_in_its_range_whatever_is_typed() {
    let mut desk = Desk::new();
    let entry = desk.number(10..=500);
    let other = desk.ui.add(desk.ui.root(), Button::new("Other", Message::Other)).unwrap();
    assert_eq!((desk.ui.number(entry), &*desk.text(entry)), (Ok(10), "10"));
    desk.ui.event(Event::Key(Key::Char('a'), Modifiers { ctrl: true, ..PLAIN }));
    // "4" is not yet in the range, and counts as the least there is, which it was.
    assert_eq!(desk.type_text("4x-2"), [Message::Number(42)], "letters are not taken");
    assert_eq!(desk.text(entry), "42");
    assert_eq!(
        desk.type_text("99999999999999999999"),
        [Message::Number(429), Message::Number(500)]
    );
    assert_eq!(desk.ui.number(entry), Ok(500), "past all numbers is still too large");
    desk.ui.focus(other).unwrap();
    assert_eq!(desk.text(entry), "500", "written out once the user goes on");
    desk.ui.focus(entry).unwrap();
    desk.ui.set_text(entry, "").unwrap();
    assert_eq!(desk.ui.number(entry), Ok(500), "nothing is what it was");
    assert_eq!(desk.key(Key::Enter), []);
    assert_eq!(desk.text(entry), "500");
    desk.ui.set_number(entry, 3).unwrap();
    assert_eq!((desk.ui.number(entry), &*desk.text(entry)), (Ok(10), "10"));
    assert_eq!(desk.ui.take_messages(), [], "the application did that");
}

#[test]
fn arrows_and_keys_step_a_number_and_holding_goes_on() {
    let mut desk = Desk::new();
    let entry = Entry::new().number(&(-20..=20)).step(3).value("1").on_number(Message::Number);
    let entry = desk.ui.add(desk.ui.root(), entry).unwrap();
    let beside = desk.ui.add(desk.ui.root(), Label::new("x")).unwrap();
    let rect = desk.rect(entry);
    // The arrows are 15 wide, inside an edge of 1.
    let up = Point::new(rect.right() - 8, rect.y() + 5);
    let down = Point::new(up.x, rect.bottom() - 5);
    assert_eq!(desk.press(up), [Message::Number(4)]);
    assert_eq!(desk.pixel(Point::new(rect.right() - 14, rect.y() + 3)), CLASSIC.active);
    let hold = |desk: &mut Desk, milliseconds| {
        desk.ui.advance(Duration::from_millis(milliseconds));
        desk.ui.take_messages()
    };
    assert_eq!(hold(&mut desk, 390), []);
    assert_eq!(hold(&mut desk, 10), [Message::Number(7)]);
    assert_eq!(hold(&mut desk, 50), [Message::Number(10)]);
    // Off the arrow it waits, and at the end of the range it stays.
    let away = desk.rect(beside);
    desk.ui.event(Event::PointerMoved(Point::new(away.x(), away.y())));
    assert_eq!(hold(&mut desk, 500), []);
    desk.ui.event(Event::PointerMoved(up));
    let later = (0..9).flat_map(|_| hold(&mut desk, 50)).collect::<Vec<_>>();
    assert_eq!(later, [13, 16, 19, 20].map(Message::Number));
    desk.release(up);
    assert_eq!(hold(&mut desk, 500), []);
    assert_eq!(desk.ui.next_due(), None);
    assert_eq!(desk.press(down), [Message::Number(17)]);
    desk.release(down);
    assert_eq!(desk.key(Key::Up), [Message::Number(20)]);
    assert_eq!(desk.key(Key::PageDown), [Message::Number(-10)]);
    assert_eq!(desk.text(entry), "-10");
    // The wheel only where the keyboard is.
    let wheel = |desk: &mut Desk| {
        desk.ui.event(Event::Wheel(up, 120, PLAIN));
        desk.ui.take_messages()
    };
    assert_eq!(wheel(&mut desk), [Message::Number(-13)]);
    let other = desk.ui.add(desk.ui.root(), Button::new("Other", Message::Other)).unwrap();
    desk.ui.focus(other).unwrap();
    assert_eq!(wheel(&mut desk), []);
    desk.ui.set_enabled(entry, false).unwrap();
    assert_eq!(desk.press(up), []);
}

proptest! {
    #[test]
    fn no_typing_leads_out_of_the_range(
        ends in any::<(i64, i64)>(),
        keys in prop::collection::vec("[0-9-]", 0..30),
        steps in prop::collection::vec(any::<bool>(), 0..5),
    ) {
        let range = ends.0.min(ends.1)..=ends.0.max(ends.1);
        let mut desk = Desk::new();
        let entry = desk.number(range.clone());
        for key in keys {
            for message in desk.type_text(&key) {
                prop_assert!(matches!(message, Message::Number(n) if range.contains(&n)));
            }
            prop_assert!(range.contains(&desk.ui.number(entry).unwrap()));
        }
        let before = desk.ui.number(entry).unwrap();
        desk.key(Key::Enter);
        prop_assert_eq!(desk.text(entry), before.to_string());
        for up in steps {
            desk.key(if up { Key::PageUp } else { Key::PageDown });
            prop_assert!(range.contains(&desk.ui.number(entry).unwrap()));
        }
    }
}

#[test]
fn an_empty_entry_shows_its_hint() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().hint("Search")).unwrap();
    let inked = |desk: &mut Desk| {
        let rect = desk.rect(entry).inset(2);
        let points =
            (rect.y()..rect.bottom()).flat_map(|y| (rect.x()..rect.right()).map(move |x| (x, y)));
        points.filter(|&(x, y)| desk.pixel(Point::new(x, y)) != CLASSIC.field).count()
    };
    assert!(inked(&mut desk) > 50);
    assert_eq!(desk.text(entry), "");
    desk.ui.set_text(entry, " ").unwrap();
    assert_eq!(inked(&mut desk), 0);
}

#[test]
fn a_grid_lines_up_its_columns_and_leaves_hidden_places_empty() {
    let mut desk = Desk::new();
    let grid = desk.ui.add(desk.ui.root(), Grid::new(3).spacing(10)).unwrap();
    let mut cells = Vec::new();
    for text in ["i", "WWW", "end", "WWWW", "W", "e", "last"] {
        cells.push(desk.ui.add(grid, Label::new(text)).unwrap());
    }
    let rects: Vec<Rect> = cells.iter().map(|&cell| desk.rect(cell)).collect();
    // "WWWW" is 48 wide and "WWW" 36, in lines of 15.
    let corners: Vec<(i32, i32)> = rects.iter().map(|rect| (rect.x(), rect.y())).collect();
    let rows = [(10, 10), (68, 10), (114, 10), (10, 35), (68, 35), (114, 35), (10, 60)];
    assert_eq!(corners, rows);
    assert_eq!(rects[0].size(), Size::new(48, 15), "each fills its place");
    desk.ui.set_visible(cells[1], false).unwrap();
    assert_eq!(
        desk.rect(cells[2]).x(),
        10 + 48 + 10 + 12 + 10,
        "the column is as wide as the rest"
    );
    assert_eq!(desk.rect(cells[0]).y(), 10);
}

#[test]
fn a_column_of_a_grid_takes_the_room_left() {
    let mut desk = Desk::new();
    let grid = desk.ui.add(desk.ui.root(), Grid::new(3)).unwrap();
    desk.ui.add(grid, Label::new("WWWW")).unwrap();
    let wide = desk.ui.add_expanding(grid, Entry::new().columns(2)).unwrap();
    let end = desk.ui.add(grid, Label::new("W")).unwrap();
    assert_eq!(desk.rect(end).right(), SCREEN.w() - 10);
    assert_eq!(desk.rect(wide).w(), 280 - 48 - 12 - 2 * 6);
}

/// Rows of 15 and 6 around it, and the third with a picture 40 high.
fn rows() -> Vec<ListRow> {
    let rows = (0..20).map(|n| ListRow::new(format!("Row {n}")).detail("detail"));
    rows.enumerate()
        .map(|(n, row)| if n == 2 { row.picture_room(Size::new(40, 40)) } else { row })
        .collect()
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn list(&mut self, list: List<Message>) -> Id<List<Message>> {
        let list = list.on_select(Message::Row).on_activate(Message::Activated);
        let id = self.ui.add_view(self.ui.root(), list, Size::new(0, 100)).unwrap();
        self.ui.update_view(id, |list| list.set_rows(rows())).unwrap();
        self.show();
        id
    }

    fn selected(&self, id: Id<List<Message>>) -> Option<usize> {
        self.ui.view(id).unwrap().selected()
    }
}

#[test]
fn a_list_of_uneven_rows_is_clicked_and_walked() {
    let mut desk = Desk::new();
    let list = desk.list(List::new());
    let rect = desk.rect(list);
    let at = |y: i32| Point::new(rect.x() + 20, rect.y() + 1 + y);
    assert_eq!(desk.selected(list), Some(0));
    // The third ends at 21 + 21 + 46.
    assert_eq!(desk.press(at(87)), [Message::Row(2)]);
    assert_eq!(desk.release(at(87)), []);
    assert_eq!(desk.press(at(87)), [Message::Activated(2)], "a second click");
    desk.release(at(87));
    assert_eq!(desk.press(at(88)), [Message::Row(3)]);
    desk.release(at(88));
    assert_eq!(desk.key(Key::End), [Message::Row(19)]);
    desk.show();
    assert_eq!(desk.press(at(rect.h() - 4)), [], "the last one has come in sight");
    desk.release(at(rect.h() - 4));
    assert_eq!(desk.key(Key::Down), []);
    assert_eq!(desk.key(Key::Enter), [Message::Activated(19)]);
    assert_eq!(desk.key(Key::Home), [Message::Row(0)]);
    // Fewer rows than the selected one.
    desk.key(Key::End);
    desk.ui.update_view(list, |list| list.set_rows(rows().into_iter().take(3).collect())).unwrap();
    assert_eq!(desk.selected(list), Some(2));
    desk.ui.update_view(list, |list| list.set_rows(Vec::new())).unwrap();
    desk.show();
    assert_eq!(desk.selected(list), None);
    assert_eq!(desk.press(at(5)), []);
    assert_eq!(desk.key(Key::Enter), []);
}

#[test]
fn a_row_of_a_list_asks_for_its_menu() {
    let mut desk = Desk::new();
    let list = desk.list(List::new().several().on_menu(Message::Menu));
    let rect = desk.rect(list);
    let press = |desk: &mut Desk, y: i32, time: u32| {
        let at = Point::new(rect.x() + 20, rect.y() + 1 + y);
        desk.ui.event(Event::Pressed(at, MouseButton::Right, PLAIN, time));
        desk.ui.event(Event::Released(at, MouseButton::Right));
        desk.ui.take_messages()
    };
    let part = Rect::new(19, 30, 1, 1);
    assert_eq!(press(&mut desk, 30, 0), [Message::Row(1), Message::Menu(1, part)]);
    desk.ui.event(Event::Key(Key::Char('a'), Modifiers { ctrl: true, ..PLAIN }));
    assert_eq!(desk.ui.take_messages().len(), 1);
    assert_eq!(press(&mut desk, 30, 9000), [Message::Menu(1, part)], "about all");
    assert_eq!(desk.ui.view(list).unwrap().chosen().len(), 20);
    desk.key(Key::Home);
    // The first is 21 high.
    let told = desk.key(Key::Menu);
    assert!(matches!(told[..], [Message::Menu(0, part)] if part.h() == 21), "{told:?}");
    desk.ui.update_view(list, |list| list.set_rows(Vec::new())).unwrap();
    desk.show();
    assert_eq!(press(&mut desk, 5, 20_000), []);
    assert_eq!(desk.key(Key::Menu), []);
}

#[test]
fn several_rows_are_selected_with_ctrl_and_shift() {
    let mut desk = Desk::new();
    let list = desk.list(List::new().several());
    let rect = desk.rect(list);
    let mut click = |row: usize, held: Modifiers| {
        // The first two rows are 21 high, and the third 46.
        let at = Point::new(rect.x() + 20, rect.y() + 6 + [0, 21, 42, 88][row]);
        desk.ui.event(Event::Pressed(at, LEFT, held, 0));
        desk.release(at);
        desk.ui.view(list).unwrap().chosen()
    };
    let (ctrl, shift) = (Modifiers { ctrl: true, ..PLAIN }, Modifiers { shift: true, ..PLAIN });
    assert_eq!(click(1, PLAIN), [1]);
    assert_eq!(click(3, ctrl), [1, 3]);
    assert_eq!(click(1, ctrl), [3], "once more takes it away");
    assert_eq!(click(3, shift), [1, 2, 3], "from the last one clicked");
    assert_eq!(click(0, shift), [0, 1], "from the same one again");
    assert_eq!(click(0, ctrl), [1]);
    assert_eq!(click(1, ctrl), [0; 0], "none is possible");
    assert_eq!(click(2, PLAIN), [2]);
    desk.ui.event(Event::Key(Key::Char('a'), ctrl));
    assert_eq!(desk.ui.view(list).unwrap().chosen().len(), 20);
    desk.ui.update_view(list, |list| list.set_rows(rows().into_iter().take(2).collect())).unwrap();
    assert_eq!(desk.ui.view(list).unwrap().chosen(), [1], "what was selected is gone");
}

#[test]
fn a_list_steered_from_elsewhere_looks_alive_and_takes_one_click() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().on_submit(Message::Submitted)).unwrap();
    desk.ui.focus(entry).unwrap();
    let list = desk.list(List::new().driven().at_one_click());
    let rect = desk.rect(list);
    assert_eq!(desk.pixel(Point::new(rect.x() + 2, rect.y() + 2)), CLASSIC.selected);
    desk.ui.update_view(list, |list| list.step(1)).unwrap();
    desk.ui.update_view(list, |list| list.step(-9)).unwrap();
    assert_eq!(desk.selected(list), Some(0));
    assert_eq!(desk.ui.take_messages(), []);
    let at = |y: i32| Point::new(rect.x() + 20, rect.y() + 1 + y);
    assert_eq!(desk.press(at(30)), [Message::Row(1)]);
    assert_eq!(desk.release(at(80)), [], "let go on another row");
    desk.press(at(30));
    assert_eq!(desk.release(at(30)), [Message::Activated(1)]);
}

/// People let go of Shift just before the button.
#[test]
fn a_click_says_what_was_held_when_the_button_went_down() {
    let mut desk = Desk::new();
    let list = List::new().at_one_click().on_activate_with(Message::ActivatedWith);
    let id = desk.ui.add_view(desk.ui.root(), list, Size::new(0, 100)).unwrap();
    desk.ui.update_view(id, |list| list.set_rows(rows())).unwrap();
    let rect = desk.rect(id);
    let at = |y: i32| Point::new(rect.x() + 20, rect.y() + 1 + y);
    let shift = Modifiers { shift: true, ..PLAIN };
    let press = |desk: &mut Desk, held| {
        desk.ui.event(Event::Pressed(at(5), LEFT, held, 0));
        drop(desk.ui.take_messages());
    };
    press(&mut desk, shift);
    assert_eq!(desk.release(at(5)), [Message::ActivatedWith(0, shift)]);
    // Neither a press let go elsewhere nor a cancelled one leaves anything behind.
    press(&mut desk, shift);
    assert_eq!(desk.release(at(30)), []);
    assert_eq!(desk.release(at(5)), []);
    press(&mut desk, shift);
    desk.ui.event(Event::Active(false));
    desk.ui.event(Event::Active(true));
    assert_eq!(desk.release(at(5)), []);
    press(&mut desk, PLAIN);
    assert_eq!(desk.release(at(5)), [Message::ActivatedWith(0, PLAIN)]);
    desk.ui.focus(id).unwrap();
    desk.ui.event(Event::Key(Key::Enter, shift));
    assert_eq!(desk.ui.take_messages(), [Message::ActivatedWith(0, shift)]);
}

/// Enter must not act on what is out of sight.
#[test]
fn a_row_selected_with_new_rows_comes_in_sight_by_their_heights() {
    let mut desk = Desk::new();
    let list = desk.list(List::new());
    let tall = |count: usize| {
        let row = |n: usize| ListRow::new(format!("Tall {n}")).picture_room(Size::new(40, 70));
        (0..count).map(row).collect::<Vec<_>>()
    };
    let rect = desk.rect(list);
    let bright = |desk: &Desk| {
        let inside = rect.inset(CLASSIC.bevel.into());
        let color = |y: i32| desk.pixel(Point::new(inside.x() + 1, y));
        let is_lit = |&y: &i32| [CLASSIC.selected, CLASSIC.selected_inactive].contains(&color(y));
        (inside.y()..inside.bottom()).filter(is_lit).count()
    };
    // Within the old rows, and past them.
    for (row, count) in [(15, 20), (45, 50), (0, 50)] {
        let change = |list: &mut List<Message>| {
            drop(list.set_rows(tall(count)));
            list.select(row)
        };
        desk.ui.update_view(list, change).unwrap();
        desk.show();
        assert_eq!(desk.selected(list), Some(row));
        // All of its 70 pixels and what is around them.
        assert!(bright(&desk) >= 70, "row {row}: {}", bright(&desk));
        desk.ui.update_view(list, |list| list.set_rows(rows())).unwrap();
        desk.show();
    }
}

#[test]
fn a_key_says_what_a_row_stands_for_whatever_it_looks_like() {
    let mut desk = Desk::new();
    let list = desk.list(List::new().at_one_click());
    let rect = desk.rect(list);
    let at = Point::new(rect.x() + 20, rect.y() + 6);
    let row = |text: &str, key: u64| vec![ListRow::new(text).key(key)];
    for (before, after, counts) in [
        (row("Image", 1), row("Image 1920x1080", 1), true),
        (row("Image", 1), row("Image", 2), false),
        (row("Image", 1), vec![ListRow::new("Image")], true),
    ] {
        desk.ui.update_view(list, |list| list.set_rows(before)).unwrap();
        desk.show();
        desk.press(at);
        desk.ui.update_view(list, |list| list.set_rows(after)).unwrap();
        let wanted: &[Message] = if counts { &[Message::Activated(0)] } else { &[] };
        assert_eq!(desk.release(at), wanted);
    }
}

/// Until the next frame the user sees the old rows.
#[test]
fn a_click_before_new_rows_are_drawn_is_for_those_that_are_still_the_same() {
    let mut desk = Desk::new();
    let list = desk.list(List::new().at_one_click());
    let rect = desk.rect(list);
    let click = |desk: &mut Desk, row: i32| {
        let at = Point::new(rect.x() + 20, rect.y() + 6 + row * 21);
        desk.ui.event(Event::Pressed(at, LEFT, PLAIN, 0));
        desk.ui.event(Event::Released(at, LEFT));
        desk.ui.take_messages()
    };
    let new = |at: usize| {
        let mut rows = rows();
        rows.insert(at, ListRow::new("New"));
        rows
    };
    desk.ui.update_view(list, |list| list.set_rows(new(1))).unwrap();
    assert_eq!(click(&mut desk, 1), []);
    assert_eq!(click(&mut desk, 0), [Message::Activated(0)]);
    // Set again, it is still not drawn.
    desk.ui.update_view(list, |list| list.set_rows(new(1))).unwrap();
    assert_eq!(click(&mut desk, 1), []);
    desk.show();
    assert_eq!(click(&mut desk, 1), [Message::Row(1), Message::Activated(1)]);
}

/// A new entry comes in at the top just then: what is there now is not what was meant.
#[test]
fn a_click_does_not_end_on_a_row_that_came_in_between() {
    let mut desk = Desk::new();
    let list = desk.list(List::new().at_one_click());
    let rect = desk.rect(list);
    let at = Point::new(rect.x() + 20, rect.y() + 6);
    desk.press(at);
    desk.ui.update_view(list, |list| list.set_rows(rows())).unwrap();
    assert_eq!(desk.release(at), [Message::Activated(0)], "the same again");
    desk.press(at);
    let new = std::iter::once(ListRow::new("New")).chain(rows());
    desk.ui.update_view(list, |list| list.set_rows(new.collect())).unwrap();
    assert_eq!(desk.release(at), []);
}

#[test]
fn a_picture_that_comes_late_moves_nothing() {
    let mut desk = Desk::new();
    let list = desk.list(List::new());
    let red = Image::new(Size::new(20, 60), vec![[255, 0, 0, 255]; 1200]).unwrap();
    let rect = desk.rect(list);
    let picture = Arc::new(red);
    desk.ui.update_view(list, |list| list.set_picture(2, Arc::clone(&picture))).unwrap();
    let before = desk.ui.view(list).unwrap().selected();
    desk.show();
    let is_red = |y: i32| {
        let row = (0..60).map(|x| desk.pixel(Point::new(rect.x() + x, rect.y() + 1 + y)));
        row.filter(|&color| color == Color::rgb(255, 0, 0)).count()
    };
    // In the middle of its room, 40 high after an edge of 3, and what is higher is cut.
    assert_eq!([44, 45, 84, 85].map(is_red), [0, 20, 20, 0]);
    assert_eq!(before, Some(0));
    desk.ui.update_view(list, |list| list.set_picture(99, picture)).unwrap();
}

#[derive(Default)]
struct Log(Vec<(Option<WindowId>, Message)>);

impl App for Log {
    type Message = Message;

    fn update(
        &mut self,
        _: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        self.0.push((from, message));
        Ok(())
    }
}

#[test]
fn a_popup_that_gets_no_keyboard_closes_unless_the_program_wants_to_know() {
    let (mut program, mut log) = (Program::new(fonts(), CLASSIC).unwrap(), Log::default());
    let popup = || Window::new("Popup").popup().on_closed(Message::Closed);
    let id = program.open(popup(), |_| Ok(())).unwrap().unwrap().0;
    program.event(&mut log, id, Event::NoHold, None).unwrap();
    assert_eq!(log.0.pop(), Some((Some(id), Message::Closed)));
    let id = program.open(popup().on_no_hold(Message::Other), |_| Ok(())).unwrap().unwrap().0;
    program.event(&mut log, id, Event::NoHold, None).unwrap();
    assert_eq!(log.0.pop(), Some((Some(id), Message::Other)));
    assert!(program.is_open(id));
}

#[test]
fn a_popup_window_closes_at_whatever_leads_away_from_it() {
    let (mut program, mut log) = (Program::new(fonts(), CLASSIC).unwrap(), Log::default());
    let open = |program: &mut Program<Message>, window: Window<Message>| {
        let window = window.on_closed(Message::Closed);
        let build = |ui: &mut Ui<Message>| {
            let button = ui.add(ui.root(), Button::new("Button", Message::Other))?;
            ui.focus(button)
        };
        let id = program.open(window, build).unwrap().unwrap().0;
        program.window(id).unwrap().layout(Size::new(100, 80));
        id
    };
    let file = open(&mut program, Window::new("File"));
    let popup = || Window::new("Popup").popup();
    let press = |x, y| Event::Pressed(Point::new(x, y), LEFT, PLAIN, 0);
    let inside = [press(50, 5), Event::Key(Key::Enter, PLAIN)];
    for away in [press(-1, 5), press(100, 5), press(5, 80), Event::Key(Key::Escape, PLAIN)] {
        let id = open(&mut program, popup());
        for event in inside {
            program.event(&mut log, id, event, None).unwrap();
        }
        assert_eq!(log.0.pop(), Some((Some(id), Message::Other)));
        assert!(program.is_open(id));
        program.event(&mut log, id, away, None).unwrap();
        assert_eq!(log.0.pop(), Some((Some(id), Message::Closed)), "{away:?}");
    }
    let mut canvas = Canvas::new(Size::new(100, 80)).unwrap();
    for (window, edge) in [(popup(), CLASSIC.light), (Window::new("Other"), CLASSIC.face)] {
        let id = open(&mut program, window);
        program.window(id).unwrap().paint(&mut canvas);
        assert_eq!(canvas.pixel(0, 40), Some(edge), "only the popup draws its own edge");
        program.close(id);
    }
    program.settle(&mut log, None).unwrap();
    log.0.clear();
    // Another window of ours hears of the mouse too, and does nothing about it but that.
    let id = open(&mut program, popup());
    program.event(&mut log, file, Event::Key(Key::Enter, PLAIN), None).unwrap();
    assert_eq!(log.0, []);
    program.event(&mut log, file, press(50, 20), None).unwrap();
    program.event(&mut log, file, Event::Released(Point::new(50, 20), LEFT), None).unwrap();
    assert_eq!(log.0, [(Some(id), Message::Closed)]);
    log.0.clear();
    let first = open(&mut program, popup());
    let second = open(&mut program, popup());
    assert!(!program.is_open(first) && program.is_open(second));
    drop(program.take_orders());
    open(&mut program, Window::new("Other"));
    assert!(!program.is_open(second));
    let orders = program.take_orders();
    assert!(matches!(orders[..], [Order::Close(_), Order::Open(..)]), "{orders:?}");
}
