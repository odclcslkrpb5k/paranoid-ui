//! A table, driven without a window.

use std::cell::RefCell;
use std::ops::Range;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Canvas, Event, FontFiles, Fonts, Id, Image, Key, Modifiers, MouseButton, Pager, Pages, Paging,
    Point, Pointer, Rect, Response, Size, Table, TableCell, TableColumn, TableData, TextSize, Ui,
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
const SCREEN: Size = Size::new(400, 200);
/// The edge of the view.
const EDGE: i32 = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Selected(usize),
    Opened(usize),
    Menu(usize, Rect),
    Sort(usize),
    Turn(usize),
    Arranged,
    Sight(Range<usize>),
    Paged(usize),
}

/// Numbers in some order, which are their own keys if they are to have some.
struct Numbers {
    rows: Vec<u64>,
    has_keys: bool,
    asked: RefCell<Vec<(usize, usize)>>,
    picture: Image,
}

impl TableData for Numbers {
    fn rows(&self) -> usize {
        self.rows.len()
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        self.asked.borrow_mut().push((row, column));
        let number = self.rows.get(row).copied().unwrap_or(u64::MAX);
        match column {
            0 => TableCell::new(format!("Number {number}")).picture(&self.picture),
            1 => TableCell::from(number.to_string()).dim(),
            _ => TableCell::new("Is it even, and what else is there to say of it?")
                .check(number.is_multiple_of(2))
                .bold(),
        }
    }

    fn key(&self, row: usize) -> Option<u64> {
        self.rows.get(row).copied().filter(|_| self.has_keys)
    }

    fn find(&self, key: u64) -> Option<usize> {
        self.rows.iter().position(|&row| row == key)
    }
}

type Numbered = Table<Numbers, Message>;

struct Desk {
    ui: Ui<Message>,
    table: Id<Numbered>,
}

fn numbers(rows: Vec<u64>, has_keys: bool) -> Numbers {
    let picture = Image::new(Size::new(4, 4), vec![[9, 9, 200, 255]; 16]).unwrap_or_default();
    Numbers { rows, has_keys, asked: RefCell::default(), picture }
}

/// Three columns, 150, 60 and 100 wide.
fn table(rows: Vec<u64>, has_keys: bool) -> Numbered {
    let columns = vec![
        TableColumn::new("Name").width(150).sorts(),
        TableColumn::new("Number").width(60).right().sorts(),
        TableColumn::new("Even").width(100),
    ];
    Table::new(columns, numbers(rows, has_keys))
        .on_select(Message::Selected)
        .on_activate(|row, _| Message::Opened(row))
        .on_sort(Message::Sort)
        .on_arrange(|| Message::Arranged)
        .on_turn_column(Message::Turn)
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(table: Numbered) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let table = ui.add_view(ui.root(), table, Size::new(100, 80)).unwrap();
        ui.focus(table).unwrap();
        let mut desk = Self { ui, table };
        desk.ui.layout(SCREEN);
        desk
    }

    fn view(&self) -> &Numbered {
        self.ui.view(self.table).unwrap()
    }

    fn change(&mut self, change: impl FnOnce(&mut Numbered) -> Response<Message>) {
        self.ui.update_view(self.table, change).unwrap();
    }

    /// The heights of the headings and of a row.
    fn heights() -> (i32, i32) {
        let line = {
            let mut fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
            let mut measure = paranoid_ui::Measure::new(&mut fonts);
            let regular = measure.line_height(paranoid_ui::TextStyle::Regular);
            regular.max(measure.line_height(paranoid_ui::TextStyle::Bold))
        };
        (line + 6 + 2 * i32::from(CLASSIC.bevel), line + 6)
    }

    /// The middle of the nth row in sight.
    fn row(row: i32) -> Point {
        let (head, height) = Self::heights();
        Point::new(30, EDGE + head + row * height + height / 2)
    }

    fn head(x: i32) -> Point {
        Point::new(EDGE + x, 8)
    }

    fn event(&mut self, event: Event) -> Vec<Message> {
        self.ui.event(event);
        self.ui.take_messages()
    }

    /// Clicks at a time of its own, or right after the last.
    fn click(&mut self, at: Point, held: Modifiers, time: u32) -> Vec<Message> {
        let mut told = self.event(Event::Pressed(at, MouseButton::Left, held, time));
        told.extend(self.event(Event::Released(at, MouseButton::Left)));
        told
    }

    fn drag(&mut self, from: Point, to: Point, time: u32) -> Vec<Message> {
        self.event(Event::Pressed(from, MouseButton::Left, PLAIN, time));
        self.event(Event::PointerMoved(to));
        self.event(Event::Released(to, MouseButton::Left))
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Vec<Message> {
        self.event(Event::Key(key, held))
    }

    fn picture(&mut self) -> Vec<Option<paranoid_ui::Color>> {
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.layout(SCREEN);
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        self.ui.paint(&mut canvas);
        pixels(&canvas)
    }

    /// The columns shown and their widths.
    fn columns(&self) -> Vec<(usize, i32)> {
        let shown = self.view().arrangement().into_iter().filter(|column| column.is_shown);
        shown.map(|one| (one.column, one.width.unwrap())).collect()
    }

    /// The numbers selected, by what is in the rows now.
    fn chosen(&self) -> Vec<u64> {
        let rows = self.view().chosen().into_iter().flatten();
        rows.map(|row| self.view().data().rows[row]).collect()
    }
}

fn pixels(canvas: &Canvas) -> Vec<Option<paranoid_ui::Color>> {
    (0..SCREEN.h()).flat_map(|y| (0..SCREEN.w()).map(move |x| canvas.pixel(x, y))).collect()
}

#[test]
fn only_the_cells_in_sight_are_asked_for() {
    let mut desk = Desk::new(table((0..1_000_000).collect(), true));
    desk.picture();
    let (head, height) = Desk::heights();
    let most = usize::try_from((SCREEN.h() - head) / height + 2).unwrap() * 3;
    for _ in 0..2 {
        desk.view().data().asked.borrow_mut().clear();
        desk.picture();
        let asked = desk.view().data().asked.borrow().clone();
        assert!(!asked.is_empty() && asked.len() <= most, "{}", asked.len());
        // And at the very end.
        desk.key(Key::Home, PLAIN);
        assert_eq!(desk.key(Key::End, PLAIN), [Message::Selected(999_999)]);
    }
    assert!(desk.view().data().asked.borrow().iter().any(|&(row, _)| row == 999_999));
}

#[test]
fn rows_are_chosen_and_opened_as_in_a_list() {
    let mut desk = Desk::new(table((0..100).collect(), true).several());
    let (one, three, five) = (Desk::row(1), Desk::row(3), Desk::row(5));
    assert_eq!(desk.click(one, PLAIN, 0), [Message::Selected(1)]);
    assert_eq!(desk.click(one, PLAIN, 100), [Message::Opened(1)]);
    assert_eq!(desk.click(three, SHIFT, 5000), [Message::Selected(3)]);
    assert_eq!(desk.chosen(), [1, 2, 3]);
    desk.click(five, CTRL, 10_000);
    let two = Desk::row(2);
    desk.click(two, CTRL, 15_000);
    assert_eq!(desk.chosen(), [1, 3, 5]);
    // The right button selects what the menu will be about, and leaves what is selected.
    desk.event(Event::Pressed(three, MouseButton::Right, PLAIN, 20_000));
    desk.event(Event::Released(three, MouseButton::Right));
    assert_eq!(desk.chosen(), [1, 3, 5]);
    let four = Desk::row(4);
    desk.event(Event::Pressed(four, MouseButton::Right, PLAIN, 25_000));
    assert_eq!(desk.chosen(), [4]);
    desk.event(Event::Released(four, MouseButton::Right));
    desk.key(Key::Char('a'), CTRL);
    assert_eq!(desk.view().chosen(), Table::chosen(desk.view()));
    assert_eq!(desk.chosen().len(), 100);
    assert_eq!(desk.key(Key::Home, PLAIN), [Message::Selected(0)]);
    assert_eq!(desk.key(Key::Down, SHIFT), [Message::Selected(1)]);
    assert_eq!(desk.key(Key::Enter, PLAIN), [Message::Opened(1)]);
    assert_eq!(desk.chosen(), [0, 1]);
}

#[test]
fn a_row_asks_for_its_menu_and_is_selected_by_then() {
    let mut desk = Desk::new(table((0..100).collect(), true).several().on_menu(Message::Menu));
    let press = |desk: &mut Desk, at: Point| {
        let said = desk.event(Event::Pressed(at, MouseButton::Right, PLAIN, 0));
        desk.event(Event::Released(at, MouseButton::Right));
        said
    };
    let (two, three) = (Desk::row(2), Desk::row(3));
    let at = |place: Point| Rect::new(place.x - EDGE, place.y - EDGE, 1, 1);
    let asked = [Message::Selected(2), Message::Menu(2, at(two))];
    assert_eq!(press(&mut desk, two), asked);
    desk.click(three, CTRL, 5000);
    assert_eq!(press(&mut desk, two), [Message::Menu(2, at(two))], "about both");
    assert_eq!(desk.chosen(), [2, 3]);
    // By the keyboard it opens at the row, which is brought in sight if it was not.
    desk.key(Key::Home, PLAIN);
    let first = desk.key(Key::Menu, PLAIN);
    let [Message::Menu(0, top)] = first[..] else { panic!("{first:?}") };
    assert!(top.contains(Point::new(Desk::row(0).x - EDGE, Desk::row(0).y - EDGE)), "{top:?}");
    desk.event(Event::Wheel(two, 1200, PLAIN));
    assert_eq!(desk.key(Key::F(10), SHIFT), first);
    // One that Ctrl has just let go is selected again: the menu is about it.
    desk.click(two, PLAIN, 10_000);
    desk.click(two, CTRL, 20_000);
    assert_eq!(desk.chosen(), [0_u64; 0]);
    assert!(matches!(desk.key(Key::Menu, PLAIN)[..], [.., Message::Menu(2, _)]));
    assert_eq!(desk.chosen(), [2]);
    // Without rows there is nothing to ask for.
    desk.change(|table| table.change(|data| data.rows.clear()));
    assert_eq!(desk.key(Key::Menu, PLAIN), []);
    assert_eq!(press(&mut desk, two), []);
}

#[test]
fn what_is_selected_stays_so_when_rows_are_sorted_and_go() {
    let mut desk = Desk::new(table((0..50).collect(), true).several());
    let (one, three) = (Desk::row(1), Desk::row(3));
    desk.click(one, PLAIN, 0);
    desk.click(three, CTRL, 5000);
    desk.change(|table| table.change(|data| data.rows.reverse()));
    assert_eq!((desk.chosen(), desk.view().selected()), (vec![3, 1], Some(46)));
    desk.change(|table| table.change(|data| data.rows.retain(|&row| row != 3)));
    assert_eq!((desk.chosen(), desk.view().selected()), (vec![1], Some(46)));
    // Those that came since were not selected.
    desk.key(Key::Char('a'), CTRL);
    desk.change(|table| {
        table.change(|data| {
            data.rows.truncate(5);
            data.rows.extend(100..200);
        })
    });
    assert_eq!(desk.chosen(), [49, 48, 47, 46, 45]);
    desk.change(|table| table.change(|data| data.rows.clear()));
    assert_eq!((desk.chosen(), desk.view().selected()), (vec![], None));
    desk.ui.layout(SCREEN);
    let row = Desk::row(0);
    assert_eq!(desk.click(row, PLAIN, 90_000), []);
    assert_eq!(desk.key(Key::Enter, PLAIN), []);

    // Without keys there are only numbers to go by.
    let mut desk = Desk::new(table((0..50).collect(), false).several());
    desk.click(one, PLAIN, 0);
    desk.click(three, CTRL, 5000);
    desk.change(|table| table.change(|data| data.rows.reverse()));
    assert_eq!(desk.view().chosen(), [1..2, 3..4]);
    desk.change(|table| table.change(|data| data.rows.truncate(2)));
    assert_eq!(
        (desk.view().chosen(), desk.view().selected()),
        (vec![Range { start: 1, end: 2 }], Some(1))
    );
}

#[test]
fn a_click_counts_for_what_the_user_saw() {
    let reverse = |desk: &mut Desk| {
        desk.change(|table| table.change(|data| data.rows.reverse()));
    };
    let mut desk = Desk::new(table((0..5).collect(), true));
    let (one, two) = (Desk::row(1), Desk::row(2));
    // The rows were turned round, and are not drawn yet: only the one in the middle is where it was.
    reverse(&mut desk);
    assert_eq!(desk.click(one, PLAIN, 0), []);
    assert_eq!(desk.click(two, PLAIN, 5000), [Message::Selected(2)]);
    desk.ui.layout(SCREEN);
    // Between two clicks another row came to be there.
    assert_eq!(desk.click(one, PLAIN, 10_000), [Message::Selected(1)]);
    reverse(&mut desk);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.click(one, PLAIN, 10_100), [Message::Selected(1)], "it opens nothing");
    assert_eq!(desk.click(one, PLAIN, 20_000), []);
    assert_eq!(desk.click(one, PLAIN, 20_100), [Message::Opened(1)]);
}

#[test]
fn a_heading_asks_for_sorting_and_shows_it() {
    let mut desk = Desk::new(table((0..50).collect(), true));
    let before = desk.picture();
    assert_eq!(desk.click(Desk::head(180), PLAIN, 0), [Message::Sort(1)]);
    assert!(desk.picture() == before, "only the application sorts");
    assert_eq!(desk.click(Desk::head(250), PLAIN, 5000), [], "this one does not");
    assert_eq!(desk.click(Desk::head(350), PLAIN, 10_000), [], "there is none");
    // Let go on another.
    let told = desk.drag(Desk::head(20), Point::new(20, 60), 15_000);
    assert_eq!(told, []);
    // While it is held it looks so, but only with the pointer on it.
    desk.event(Event::Pressed(Desk::head(20), MouseButton::Left, PLAIN, 20_000));
    let sunk = desk.picture();
    assert_ne!(sunk, before);
    desk.event(Event::PointerMoved(Point::new(20, 60)));
    assert_eq!(desk.picture(), before);
    desk.event(Event::PointerMoved(Desk::head(21)));
    assert_eq!(desk.picture(), sunk);
    desk.event(Event::PointerMoved(Point::new(20, 60)));
    desk.event(Event::Released(Point::new(20, 60), MouseButton::Left));
    let mut arrows = vec![before];
    for sorted in [Some((1, false)), Some((1, true)), Some((0, true))] {
        desk.change(|table| table.sort_by(sorted));
        assert_eq!(desk.view().sorted(), sorted);
        let now = desk.picture();
        assert!(!arrows.contains(&now));
        arrows.push(now);
    }
    // It stays where it is when the rows scroll.
    let head = |picture: &[_]| picture[..usize::try_from(10 * SCREEN.w()).unwrap()].to_vec();
    let still = head(&desk.picture());
    let row = Desk::row(2);
    desk.event(Event::Wheel(row, 1200, PLAIN));
    assert_eq!(head(&desk.picture()), still);
}

#[test]
fn columns_are_dragged_wider_moved_and_made_to_fit() {
    let mut desk = Desk::new(table((0..50).collect(), true));
    assert_eq!(desk.columns(), [(0, 150), (1, 60), (2, 100)]);
    desk.event(Event::PointerMoved(Desk::head(149)));
    assert_eq!(desk.ui.pointer_shape(), Pointer::Sideways);
    desk.event(Event::PointerMoved(Desk::head(100)));
    assert_eq!(desk.ui.pointer_shape(), Pointer::Arrow);
    assert_eq!(desk.drag(Desk::head(149), Desk::head(179), 0), [Message::Arranged]);
    assert_eq!(desk.columns(), [(0, 180), (1, 60), (2, 100)]);
    desk.ui.layout(SCREEN);
    // Taken back, when the keyboard goes meanwhile.
    desk.event(Event::Pressed(Desk::head(180), MouseButton::Left, PLAIN, 5000));
    desk.event(Event::PointerMoved(Desk::head(90)));
    assert_eq!(desk.columns()[0], (0, 90));
    desk.event(Event::Active(false));
    assert_eq!(desk.columns()[0], (0, 180));
    desk.event(Event::Released(Desk::head(90), MouseButton::Left));
    desk.event(Event::Active(true));
    desk.ui.layout(SCREEN);
    // The first behind the second.
    assert_eq!(desk.drag(Desk::head(20), Desk::head(225), 10_000), [Message::Arranged]);
    assert_eq!(desk.columns(), [(1, 60), (0, 180), (2, 100)]);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.drag(Desk::head(20), Desk::head(28), 15_000), [], "nowhere else");
    assert_eq!(desk.click(Desk::head(20), PLAIN, 20_000), [Message::Sort(1)], "wherever it is");
    // A double click on its border.
    desk.click(Desk::head(240), PLAIN, 25_000);
    assert_eq!(desk.click(Desk::head(240), PLAIN, 25_100), [Message::Arranged]);
    desk.ui.layout(SCREEN);
    let (_, width) = desk.columns()[1];
    assert!((60..150).contains(&width), "{width}");
    let kept = desk.view().arrangement();
    let mut other = Desk::new(table(vec![1], true));
    other.change(|table| table.arrange(&kept));
    assert_eq!(other.columns(), desk.columns());
}

#[test]
fn a_menu_turns_columns_off_and_never_the_last() {
    let mut desk = Desk::new(table((0..5).collect(), true));
    let press = |desk: &mut Desk, times: usize| {
        desk.event(Event::Pressed(Desk::head(20), MouseButton::Right, PLAIN, 0));
        desk.event(Event::Released(Desk::head(20), MouseButton::Right));
        assert_eq!(desk.ui.popups().len(), 1);
        for _ in 0..times {
            desk.key(Key::Down, PLAIN);
        }
        desk.key(Key::Enter, PLAIN)
    };
    assert_eq!(press(&mut desk, 2), [Message::Turn(1)]);
    desk.change(|table| table.turn_column(1));
    assert_eq!(desk.columns(), [(0, 150), (2, 100)]);
    desk.change(|table| table.turn_column(0));
    desk.ui.layout(SCREEN);
    desk.change(|table| table.turn_column(2));
    assert_eq!(desk.columns(), [(2, 100)], "one is left");
    desk.ui.layout(SCREEN);
    desk.change(|table| table.turn_column(1));
    assert_eq!(desk.columns(), [(1, 60), (2, 100)]);
}

#[test]
fn wide_tables_scroll_to_the_side_with_their_headings() {
    let columns = (0..3).map(|at| TableColumn::new(format!("Column {at}")).width(300).sorts());
    let wide =
        Table::new(columns.collect(), numbers((0..500).collect(), true)).on_sort(Message::Sort);
    let mut desk = Desk::new(wide);
    let row = Desk::row(1);
    assert_eq!(desk.click(Desk::head(20), PLAIN, 0), [Message::Sort(0)]);
    desk.event(Event::WheelAside(row, 720, PLAIN));
    assert_eq!(desk.click(Desk::head(20), PLAIN, 5000), [Message::Sort(1)]);
    desk.event(Event::Wheel(row, 7200, SHIFT));
    assert_eq!(desk.click(Desk::head(200), PLAIN, 10_000), [Message::Sort(2)]);
    for _ in 0..30 {
        desk.key(Key::Left, PLAIN);
    }
    assert_eq!(desk.click(Desk::head(20), PLAIN, 15_000), [Message::Sort(0)]);
    // The last row is above the lower scrollbar.
    desk.key(Key::End, PLAIN);
    desk.ui.layout(SCREEN);
    let last = desk.view().selected();
    let bottom = Point::new(30, SCREEN.h() - EDGE - i32::from(CLASSIC.scrollbar) - 2);
    desk.click(bottom, PLAIN, 20_000);
    assert_eq!(desk.view().selected(), last);
}

#[test]
fn rows_that_come_in_sight_are_told_once() {
    let table = table((0..500).collect(), true).on_sight(Message::Sight);
    let mut desk = Desk::new(table);
    let sight = |told: &[Message]| match told.last() {
        Some(Message::Sight(rows)) => rows.clone(),
        other => panic!("{other:?}"),
    };
    let first = sight(&desk.ui.take_messages());
    assert_eq!(first.start, 0);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.ui.take_messages(), []);
    let row = Desk::row(1);
    assert_eq!(desk.event(Event::Wheel(row, 0, PLAIN)), []);
    let next = sight(&desk.event(Event::Wheel(row, 1200, PLAIN)));
    assert!(next.start > 10 && next.len().abs_diff(first.len()) <= 1, "{next:?}");
    assert_eq!(sight(&desk.key(Key::End, PLAIN)).end, 500);
    // A row selected by the application, in data that is new, is in sight as soon as that is drawn.
    desk.change(|table| {
        let _changed = table.change(|data| data.rows = (0..10_000).collect());
        table.select(7000)
    });
    desk.ui.layout(SCREEN);
    assert!(sight(&desk.ui.take_messages()).contains(&7000));
}

#[test]
fn columns_without_a_width_get_one_from_what_is_in_sight() {
    let columns = || {
        vec![
            TableColumn::new("N"),
            TableColumn::new("A longer title"),
            TableColumn::new("").grows(),
        ]
    };
    let desk = |rows| Desk::new(Table::new(columns(), numbers(rows, true)));
    let few = desk(vec![1]);
    let many = desk(vec![10_000_000]);
    let width = |desk: &Desk, column: usize| desk.columns()[column].1;
    assert!(width(&many, 0) > width(&few, 0) + 20);
    assert_eq!(width(&many, 1), width(&few, 1), "as its title needs");
    // Once rows are there, and it stays then.
    let mut late = desk(vec![]);
    late.change(|table| table.change(|data| data.rows = vec![1]));
    late.ui.layout(SCREEN);
    assert_eq!(late.columns(), few.columns());
    late.change(|table| table.change(|data| data.rows = vec![10_000_000]));
    late.ui.layout(SCREEN);
    assert_eq!(late.columns(), few.columns());
}

/// The same table, which sorts by itself.
fn own(rows: Vec<u64>, has_keys: bool) -> Numbered {
    let columns = vec![
        TableColumn::new("Name").width(150).sorts(),
        TableColumn::new("Number").width(60).right().sorts(),
        TableColumn::new("Even").width(100),
    ];
    Table::new(columns, numbers(rows, has_keys))
        .on_select(Message::Selected)
        .on_activate(|row, _| Message::Opened(row))
        .on_arrange(|| Message::Arranged)
}

#[test]
fn a_table_sorts_by_itself_and_speaks_of_the_rows_of_the_data() {
    for has_keys in [true, false] {
        let mut desk = Desk::new(own(vec![30, 4, 100, 20], has_keys).several());
        // By the text, in which a number is one: 4, 20, 30, 100.
        assert_eq!(desk.click(Desk::head(20), PLAIN, 0), [Message::Arranged]);
        assert_eq!(desk.view().sorted(), Some((0, false)));
        assert_eq!(desk.view().selected(), Some(0), "the thirty, as before");
        desk.ui.layout(SCREEN);
        assert_eq!(desk.click(Desk::row(0), PLAIN, 5000), [Message::Selected(1)], "the four");
        assert_eq!(desk.click(Desk::row(2), SHIFT, 10_000), [Message::Selected(0)]);
        assert_eq!(desk.view().chosen(), [0..2, 3..4]);
        desk.click(Desk::head(20), PLAIN, 15_000);
        assert_eq!(desk.view().sorted(), Some((0, true)));
        assert_eq!(desk.view().chosen(), [0..2, 3..4], "the same three");
        assert_eq!(desk.key(Key::Down, PLAIN), [Message::Selected(3)], "the twenty is below");
        // One more, and it goes where it belongs.
        desk.change(|table| table.change(|data| data.rows.push(25)));
        assert_eq!(desk.key(Key::Up, PLAIN), [Message::Selected(4)]);
        assert_eq!(desk.view().data().rows, [30, 4, 100, 20, 25], "the data is as it was");
        desk.change(|table| table.select(2));
        assert_eq!(desk.key(Key::Enter, PLAIN), [Message::Opened(2)]);
        desk.change(|table| table.sort_by(None));
        assert_eq!(desk.key(Key::Down, PLAIN), [Message::Selected(3)]);
        // A column that does not sort.
        desk.ui.layout(SCREEN);
        assert_eq!(desk.click(Desk::head(250), PLAIN, 20_000), []);
        assert_eq!(desk.view().sorted(), None);
    }
}

#[test]
fn a_page_has_so_many_rows_and_the_keyboard_turns_it() {
    let table = own((0..23).collect(), true).several().pages_of(10).on_page(Message::Paged);
    let mut desk = Desk::new(table);
    let pages = |desk: &Desk| (desk.view().pages().page(), desk.view().pages().rows());
    assert_eq!((pages(&desk), desk.view().pages().count()), ((0, 0..10), 3));
    desk.key(Key::End, PLAIN);
    assert_eq!(desk.view().selected(), Some(9));
    assert_eq!(desk.key(Key::Down, PLAIN), [], "not over the edge by accident");
    let told = desk.key(Key::PageDown, PLAIN);
    assert_eq!(told, [Message::Selected(10), Message::Paged(1)]);
    assert_eq!(desk.key(Key::PageUp, PLAIN), [Message::Selected(9), Message::Paged(0)]);
    // Only what is there to be seen.
    desk.key(Key::Char('a'), CTRL);
    assert_eq!(desk.chosen(), (0..10).collect::<Vec<_>>());
    desk.change(|table| table.show_page(99));
    desk.ui.layout(SCREEN);
    assert_eq!(pages(&desk), (2, 20..23));
    assert_eq!(desk.chosen().len(), 10, "still selected");
    assert_eq!(desk.key(Key::Enter, PLAIN), [], "but what is not seen is not opened");
    assert_eq!(desk.key(Key::Down, PLAIN), [Message::Selected(20)], "from here on");
    assert_eq!(desk.click(Desk::row(2), PLAIN, 0), [Message::Selected(22)]);
    assert_eq!(desk.click(Desk::row(3), PLAIN, 5000), [], "there is no more");
    desk.key(Key::Char('a'), CTRL);
    assert_eq!(desk.chosen(), [20, 21, 22], "nor what is before it");
    assert_eq!(
        [desk.key(Key::PageDown, PLAIN), desk.key(Key::Home, PLAIN)].concat(),
        [Message::Selected(22), Message::Selected(20)],
        "there is no further page: only the last row is left of the three"
    );
    // The row is on another page then, and fewer rows have fewer pages.
    desk.change(|table| table.select(3));
    desk.ui.layout(SCREEN);
    assert_eq!(pages(&desk), (0, 0..10));
    desk.change(|table| table.show_page(2));
    desk.change(|table| table.change(|data| data.rows.truncate(12)));
    assert_eq!(pages(&desk), (1, 10..12));
    desk.change(|table| table.change(|data| data.rows.clear()));
    assert_eq!((pages(&desk), desk.view().pages().count()), ((0, 0..0), 1));
}

#[test]
fn a_pager_turns_the_pages_of_a_table() {
    let mut ui: Ui<Paging> =
        Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
    let columns = vec![TableColumn::new("Name")];
    let table = Table::new(columns, numbers((0..95).collect(), true)).pages_of(10);
    let table = ui.add_view(ui.root(), table, Size::new(100, 80)).unwrap();
    let root = ui.root();
    let pager = Pager::add(&mut ui, root, |what| what).unwrap();
    pager.follow(&mut ui, table).unwrap();
    let screen = Size::new(500, 300);
    let press = |ui: &mut Ui<Paging>, key: Key| {
        ui.event(Event::Key(key, PLAIN));
        for what in ui.take_messages() {
            pager.turn(ui, table, what).unwrap();
        }
        ui.layout(screen);
        ui.view(table).unwrap().pages().page()
    };
    // The first two buttons lead nowhere yet, so Tab goes from the table to the number.
    for _ in 0..2 {
        press(&mut ui, Key::Tab);
    }
    for key in [Key::End, Key::Backspace, Key::Char('7')] {
        assert_eq!(press(&mut ui, key), 0, "only at Enter");
    }
    assert_eq!(press(&mut ui, Key::Enter), 6);
    press(&mut ui, Key::Tab);
    assert_eq!(press(&mut ui, Key::Char(' ')), 7);
    press(&mut ui, Key::Tab);
    assert_eq!(press(&mut ui, Key::Char(' ')), 9);
    // That button is off now, and the keyboard is at the number.
    press(&mut ui, Key::End);
    press(&mut ui, Key::Backspace);
    press(&mut ui, Key::Backspace);
    press(&mut ui, Key::Char('3'));
    assert_eq!(press(&mut ui, Key::Enter), 2);
}

#[test]
fn a_pager_asks_only_for_pages_there_are() {
    let mut ui: Ui<Paging> =
        Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
    let root = ui.root();
    let pager = Pager::add(&mut ui, root, |what| what).unwrap();
    ui.layout(SCREEN);
    let asked = |ui: &mut Ui<Paging>, pages: Pages| {
        pager.show(ui, &pages).unwrap();
        let all = [Paging::First, Paging::Previous, Paging::Next, Paging::Last, Paging::Typed];
        all.map(|what| pager.asked(ui, what, &pages).unwrap())
    };
    assert_eq!(asked(&mut ui, Pages::new(3, 10, 95)), [0, 2, 4, 9, 3]);
    assert_eq!(asked(&mut ui, Pages::new(9, 10, 95)), [0, 8, 9, 9, 9]);
    assert_eq!(asked(&mut ui, Pages::new(5, 10, 0)), [0; 5]);
    assert_eq!(asked(&mut ui, Pages::new(5, 0, 3)), [0, 1, 2, 2, 2], "one at least on each");
    let type_text = |ui: &mut Ui<Paging>, text: &str| {
        let fourth = Pages::new(3, 10, 95);
        pager.show(ui, &fourth).unwrap();
        ui.event(Event::Key(Key::Char('a'), CTRL));
        for c in text.chars() {
            ui.event(Event::Key(Key::Char(c), PLAIN));
        }
        pager.asked(ui, Paging::Typed, &fourth).unwrap()
    };
    // From the first button that is on to the number.
    pager.show(&mut ui, &Pages::new(3, 10, 95)).unwrap();
    for _ in 0..3 {
        ui.event(Event::Key(Key::Tab, PLAIN));
    }
    let typed = ["1", "0", "10", "11", "99999999999999999999", "x", " 5 ", "-2"];
    assert_eq!(typed.map(|text| type_text(&mut ui, text)), [0, 0, 9, 9, 9, 3, 4, 3]);
}

#[test]
fn the_keyboard_reaches_the_headings() {
    let mut desk = Desk::new(own((0..50).collect(), true).on_turn_column(Message::Turn));
    let plain = desk.picture();
    assert_eq!(desk.key(Key::Up, PLAIN), []);
    assert_ne!(desk.picture(), plain, "it is to be seen there");
    assert_eq!(desk.key(Key::Enter, PLAIN), [Message::Arranged]);
    assert_eq!(desk.view().sorted(), Some((0, false)));
    desk.ui.layout(SCREEN);
    desk.key(Key::Right, PLAIN);
    assert_eq!(desk.key(Key::Char(' '), PLAIN), [Message::Arranged]);
    assert_eq!(desk.view().sorted(), Some((1, false)));
    desk.ui.layout(SCREEN);
    assert_eq!(desk.key(Key::Right, SHIFT), [Message::Arranged]);
    assert_eq!(desk.columns(), [(0, 150), (1, 68), (2, 100)]);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.key(Key::Right, CTRL), [Message::Arranged]);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.key(Key::Right, CTRL), [], "it is the last");
    assert_eq!(desk.key(Key::Left, CTRL), [Message::Arranged]);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.key(Key::Left, CTRL), [Message::Arranged]);
    desk.ui.layout(SCREEN);
    assert_eq!(desk.columns(), [(1, 68), (0, 150), (2, 100)]);
    desk.key(Key::Menu, PLAIN);
    assert_eq!(desk.ui.popups().len(), 1);
    desk.key(Key::Escape, PLAIN);
    // Back to the rows, where Enter opens.
    desk.key(Key::Down, PLAIN);
    assert!(matches!(desk.key(Key::Enter, PLAIN)[..], [Message::Opened(_)]));
    // Held, Up stops at the first row.
    desk.key(Key::Home, PLAIN);
    desk.key(Key::Down, PLAIN);
    desk.event(Event::KeyRepeats);
    desk.key(Key::Up, PLAIN);
    desk.event(Event::KeyRepeats);
    desk.key(Key::Up, PLAIN);
    desk.event(Event::KeyDown(None));
    assert!(matches!(desk.key(Key::Enter, PLAIN)[..], [Message::Opened(_)]));
}

#[test]
fn a_text_that_is_cut_is_told_when_the_pointer_rests_on_it() {
    let mut desk = Desk::new(table((0..50).collect(), true));
    let tip = |desk: &mut Desk, at: Point| {
        desk.event(Event::PointerLeft);
        desk.event(Event::PointerMoved(at));
        desk.ui.advance(std::time::Duration::from_secs(1));
        desk.ui.popups().len()
    };
    let (long, short) = (Point::new(260, Desk::row(1).y), Desk::row(1));
    assert_eq!([tip(&mut desk, long), tip(&mut desk, short)], [1, 0]);
    assert_eq!(tip(&mut desk, Desk::head(20)), 0);
    desk.drag(Desk::head(149), Desk::head(20), 0);
    desk.ui.layout(SCREEN);
    let narrow = Point::new(10, short.y);
    assert_eq!([tip(&mut desk, narrow), tip(&mut desk, Desk::head(8))], [1, 1]);
    let below = Point::new(20, SCREEN.h() - 3);
    desk.change(|table| table.change(|data| data.rows.truncate(2)));
    desk.ui.layout(SCREEN);
    assert_eq!(tip(&mut desk, below), 0, "there is no row");
}

#[test]
fn a_column_held_beyond_the_edge_scrolls_there() {
    let columns = (0..4).map(|at| TableColumn::new(format!("Column {at}")).width(300));
    let mut desk = Desk::new(Table::new(columns.collect(), numbers(vec![1], true)));
    desk.event(Event::Pressed(Desk::head(20), MouseButton::Left, PLAIN, 0));
    desk.event(Event::PointerMoved(Desk::head(200)));
    desk.event(Event::PointerMoved(Point::new(SCREEN.w() + 30, 8)));
    for _ in 0..60 {
        desk.ui.advance(std::time::Duration::from_millis(60));
    }
    desk.event(Event::Released(Point::new(SCREEN.w() + 30, 8), MouseButton::Left));
    let order: Vec<usize> = desk.columns().iter().map(|column| column.0).collect();
    assert_eq!(order, [1, 2, 3, 0]);
    assert_eq!(desk.ui.next_due(), None, "it has stopped");
}

#[derive(Clone, Copy, Debug)]
enum Step {
    Event(Event),
    Reverse,
    Fewer(usize),
    Turn(usize),
    Select(usize),
    Sort(usize, bool),
    Page(usize),
}

fn point() -> impl Strategy<Value = Point> {
    // Often on the headings.
    let y = prop_oneof![0..SCREEN.h(), 0..25_i32];
    (-20..420, y).prop_map(|(x, y)| Point::new(x, y))
}

fn step() -> impl Strategy<Value = Step> {
    let button =
        prop_oneof![Just(MouseButton::Left), Just(MouseButton::Left), Just(MouseButton::Right)];
    let held = prop_oneof![Just(PLAIN), Just(SHIFT), Just(CTRL)];
    let keys = [
        Key::Up,
        Key::Down,
        Key::PageDown,
        Key::End,
        Key::Home,
        Key::Left,
        Key::Right,
        Key::PageUp,
        Key::Enter,
    ];
    prop_oneof![
        4 => (point(), button, held.clone(), prop::sample::select(vec![0_u32, 300, 600]))
            .prop_map(|(at, button, held, time)| Step::Event(Event::Pressed(at, button, held, time))),
        3 => (point()).prop_map(|at| Step::Event(Event::Released(at, MouseButton::Left))),
        1 => (point()).prop_map(|at| Step::Event(Event::Released(at, MouseButton::Right))),
        4 => point().prop_map(|at| Step::Event(Event::PointerMoved(at))),
        1 => (point(), -900..900_i32).prop_map(|(at, by)| Step::Event(Event::Wheel(at, by, PLAIN))),
        1 => (point(), -900..900_i32).prop_map(|(at, by)| Step::Event(Event::WheelAside(at, by, PLAIN))),
        2 => (prop::sample::select(keys.to_vec()), held).prop_map(|(key, held)| Step::Event(Event::Key(key, held))),
        1 => any::<bool>().prop_map(|on| Step::Event(Event::Active(on))),
        1 => Just(Step::Reverse),
        1 => (0..60_usize).prop_map(Step::Fewer),
        1 => (0..4_usize).prop_map(Step::Turn),
        1 => (0..80_usize).prop_map(Step::Select),
        1 => (0..3_usize, any::<bool>()).prop_map(|(column, down)| Step::Sort(column, down)),
        1 => (0..9_usize).prop_map(Step::Page),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, ..ProptestConfig::default() })]

    /// Whatever happens, drawing what is said to have changed gives what drawing everything does.
    #[test]
    fn partial_drawing_of_a_table_equals_drawing_everything(
        steps in prop::collection::vec(step(), 1..25),
        has_keys in any::<bool>(),
        sorts in any::<bool>(),
        page in prop::option::of(1..30_usize),
    ) {
        let one = if sorts { own } else { table }((0..60).collect(), has_keys).several();
        let mut desk = Desk::new(match page {
            Some(rows) => one.pages_of(rows),
            None => one,
        });
        let mut canvas = Canvas::new(SCREEN).unwrap();
        desk.ui.paint(&mut canvas);
        for step in steps {
            match step {
                Step::Event(event) => desk.ui.event(event),
                Step::Reverse => desk.change(|table| table.change(|data| data.rows.reverse())),
                Step::Fewer(rows) => desk.change(|table| table.change(|data| data.rows.truncate(rows))),
                Step::Turn(column) => desk.change(|table| table.turn_column(column)),
                Step::Select(row) => desk.change(|table| table.select(row)),
                Step::Sort(column, down) => {
                    desk.change(|table| table.sort_by(Some((column, down))));
                }
                Step::Page(page) => desk.change(|table| table.show_page(page)),
            }
            desk.ui.layout(SCREEN);
            desk.ui.paint(&mut canvas);
            let rows = desk.view().data().rows.len();
            prop_assert!(desk.view().selected().is_none_or(|row| row < rows));
            prop_assert!(desk.view().chosen().iter().all(|range| range.end <= rows));
            let part = pixels(&canvas);
            prop_assert!(part == desk.picture(), "{:?}", step);
        }
    }
}
