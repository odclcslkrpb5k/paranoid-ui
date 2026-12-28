//! A sheet, driven without a window.

use std::ops::Range;

use paranoid_ui::{
    Canvas, CellRange, ClipboardAsk, Column, Composed, Entry, Event, FontFiles, Fonts, Got, Id,
    Key, Modifiers, MouseButton, Point, Pointer, Rect, Response, Sheet, SheetData, SheetEdit, Size,
    TEXT, TableCell, TableColumn, TableData, TextSize, Ui, View as _, Written,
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
const BOTH: Modifiers = Modifiers { shift: true, ..CTRL };
const SCREEN: Size = Size::new(400, 220);

#[derive(Clone, Debug, PartialEq)]
enum Message {
    Selected,
    Opened(usize, usize),
    Menu(usize, usize),
    Edited(SheetEdit),
    Arranged,
    Sight(Range<usize>),
}

/// Texts, of which those that begin with "!" cannot be edited.
struct Texts(Vec<Vec<String>>);

impl TableData for Texts {
    fn rows(&self) -> usize {
        self.0.len()
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        let text = self.0.get(row).and_then(|row| row.get(column));
        text.map_or_else(TableCell::default, |text| text.as_str().into())
    }
}

impl SheetData for Texts {
    fn can_edit(&self, row: usize, column: usize) -> bool {
        !self.text(row, column).starts_with('!')
    }
}

type Texted = Sheet<Texts, Message>;

struct Desk {
    ui: Ui<Message>,
    sheet: Id<Texted>,
    other: Id<Entry<Message>>,
}

/// Each says where it is: "r3c1".
fn texts(rows: usize, columns: usize) -> Texts {
    let row = |row: usize| (0..columns).map(|column| format!("r{row}c{column}")).collect();
    Texts((0..rows).map(row).collect())
}

/// Columns of 80 pixels each.
fn sheet(data: Texts) -> Texted {
    let count = data.0.first().map_or(3, Vec::len);
    sheet_of(data, count)
}

fn sheet_of(data: Texts, count: usize) -> Texted {
    let columns = TableColumn::lettered(count).into_iter().map(|column| column.width(80));
    Sheet::new(columns.collect(), data)
        .on_select(|| Message::Selected)
        .on_menu(|row, column, _| Message::Menu(row, column))
        .on_arrange(|| Message::Arranged)
}

fn editable(data: Texts) -> Texted {
    sheet(data).on_edit(Message::Edited)
}

fn put(row: usize, column: usize, rows: &[&[&str]]) -> SheetEdit {
    let texts = rows.iter().map(|row| row.iter().map(|&text| text.to_owned()).collect()).collect();
    SheetEdit::Put { row, column, texts }
}

#[expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(sheet: Texted) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let column = ui.add_expanding(ui.root(), Column::new()).unwrap();
        let sheet = ui.add_view(column, sheet, Size::new(100, 80)).unwrap();
        let other = ui.add(ui.root(), Entry::new()).unwrap();
        ui.focus(sheet).unwrap();
        ui.event(Event::Active(true));
        let mut desk = Self { ui, sheet, other };
        desk.ui.layout(SCREEN);
        drop(desk.ui.take_messages());
        desk
    }

    fn view(&self) -> &Texted {
        self.ui.view(self.sheet).unwrap()
    }

    fn change(&mut self, change: impl FnOnce(&mut Texted) -> Response<Message>) {
        self.ui.update_view(self.sheet, change).unwrap();
        self.ui.layout(SCREEN);
    }

    /// Does what the sheet asks for, as an application would.
    fn event(&mut self, event: Event) -> Vec<Message> {
        self.ui.event(event);
        let messages = self.ui.take_messages();
        for message in &messages {
            if let Message::Edited(edit) = message {
                self.change(|sheet| {
                    sheet.change(|data| {
                        edit.each(|row, column, text| {
                            text.clone_into(data.0.get_mut(row).unwrap().get_mut(column).unwrap());
                        });
                    })
                });
            }
        }
        self.ui.layout(SCREEN);
        messages
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Vec<Message> {
        self.event(Event::Key(key, held))
    }

    fn type_text(&mut self, text: &str) -> Vec<Message> {
        text.chars().flat_map(|c| self.key(Key::Char(c), PLAIN)).collect()
    }

    /// The point in the middle of a cell in sight, by its row and column counted from the first there.
    fn at(&self, row: i32, column: i32) -> Point {
        let (head, side, line) = self.sides();
        let rect = self.ui.rect(self.sheet).unwrap();
        let x = rect.x() + 1 + side + column * 80 + 40;
        Point::new(x, rect.y() + 1 + head + row * line + line / 2)
    }

    /// The height of the headings, the width of the titles of rows, and the height of a row.
    fn sides(&self) -> (i32, i32, i32) {
        let mut fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut measure = paranoid_ui::Measure::new(&mut fonts);
        let bold = paranoid_ui::TextStyle::Bold;
        let line =
            measure.line_height(bold).max(measure.line_height(paranoid_ui::TextStyle::Regular));
        let last = self.view().data().0.len().to_string();
        let side = measure.width(bold, &last).max(measure.width(bold, "000")) + 12;
        (line + 8, side, line + 6)
    }

    fn press(&mut self, at: Point, held: Modifiers) -> Vec<Message> {
        self.press_at(at, held, 0)
    }

    fn press_at(&mut self, at: Point, held: Modifiers, time: u32) -> Vec<Message> {
        let mut all = self.event(Event::Pressed(at, MouseButton::Left, held, time));
        all.extend(self.event(Event::Released(at, MouseButton::Left)));
        all
    }

    fn drag(&mut self, from: Point, to: Point) {
        self.event(Event::Pressed(from, MouseButton::Left, PLAIN, 90_000));
        self.event(Event::PointerMoved(to));
        self.event(Event::Released(to, MouseButton::Left));
    }

    fn cursor(&self) -> (usize, usize) {
        self.view().cursor().unwrap()
    }

    fn text(&self, row: usize, column: usize) -> &str {
        self.view().data().0.get(row).and_then(|row| row.get(column)).unwrap()
    }

    /// What was put on the clipboard, as text and as HTML.
    fn copied(&mut self) -> Option<(String, String)> {
        let asks = self.ui.take_clipboard_asks();
        let [ClipboardAsk::Offer(_, offer)] = &asks[..] else {
            assert!(asks.is_empty());
            return None;
        };
        let text = |format: &str| String::from_utf8(offer.make(format).unwrap()).unwrap();
        Some((text(TEXT), text("text/html")))
    }

    fn paste(&mut self, text: &str) -> Vec<Message> {
        self.key(Key::Char('v'), CTRL);
        let asks = self.ui.take_clipboard_asks();
        let [ClipboardAsk::Read(number, ..)] = &asks[..] else { panic!("nothing is read") };
        let bytes = text.as_bytes().to_vec();
        self.ui.clipboard_answer(*number, Got::Data { format: TEXT.to_owned(), bytes });
        self.event(Event::PointerLeft)
    }

    fn picture(&mut self) -> Canvas {
        self.ui.layout(SCREEN);
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.paint(&mut canvas);
        canvas
    }
}

#[test]
fn the_mouse_selects_cells_rows_and_columns() {
    let mut desk = Desk::new(sheet(texts(100, 4)));
    assert_eq!(desk.cursor(), (0, 0));
    assert_eq!(desk.press(desk.at(2, 1), PLAIN), [Message::Selected]);
    assert_eq!(desk.view().selected(), [CellRange::new(2..3, 1..2)]);
    assert_eq!(desk.press(desk.at(2, 1), PLAIN), [], "it is that already");
    desk.press(desk.at(4, 2), SHIFT);
    assert_eq!(desk.view().selected(), [CellRange::new(2..5, 1..3)]);
    assert_eq!(desk.cursor(), (2, 1));
    desk.press(desk.at(0, 0), CTRL);
    assert_eq!(desk.view().selected(), [CellRange::new(2..5, 1..3), CellRange::new(0..1, 0..1)]);
    desk.drag(desk.at(1, 2), desk.at(3, 0));
    assert_eq!(desk.view().selected(), [CellRange::new(1..4, 0..3)]);
    // The headings, those of the rows, and the corner.
    let (head, side) = (desk.at(0, 1).y - 20, desk.at(0, 0).x - 50);
    desk.press(Point::new(desk.at(0, 1).x, head), PLAIN);
    assert_eq!(desk.view().selected(), [CellRange::new(0..100, 1..2)]);
    desk.press(Point::new(side, desk.at(3, 0).y), PLAIN);
    desk.press(Point::new(side, desk.at(5, 0).y), SHIFT);
    assert_eq!(desk.view().selected(), [CellRange::new(3..6, 0..4)]);
    desk.press(Point::new(side, head), PLAIN);
    assert_eq!(desk.view().selected(), [CellRange::new(0..100, 0..4)]);
    // Beside the last column is nothing.
    desk.press(desk.at(1, 0), PLAIN);
    assert_eq!(desk.press(Point::new(396, desk.at(1, 0).y), PLAIN), []);
    assert_eq!(desk.cursor(), (1, 0));
}

#[test]
fn the_keyboard_goes_from_cell_to_cell_and_they_come_in_sight() {
    let mut desk = Desk::new(sheet(texts(100, 9)));
    for (key, held, to) in [
        (Key::Down, PLAIN, (1, 0)),
        (Key::Right, PLAIN, (1, 1)),
        (Key::Left, PLAIN, (1, 0)),
        (Key::Left, PLAIN, (1, 0)),
        (Key::End, PLAIN, (1, 8)),
        (Key::Home, PLAIN, (1, 0)),
        (Key::End, CTRL, (99, 8)),
        (Key::Home, CTRL, (0, 0)),
        (Key::Down, CTRL, (99, 0)),
        (Key::Up, CTRL, (0, 0)),
        (Key::Up, PLAIN, (0, 0)),
    ] {
        desk.key(key, held);
        assert_eq!(desk.cursor(), to, "{key:?}");
        let rect = desk.ui.rect(desk.sheet).unwrap();
        let scroll = desk.view().scroll();
        let (head, _, line) = desk.sides();
        let y = i64::try_from(to.0).unwrap() * i64::from(line) - scroll.position;
        assert!(y >= 0 && y + i64::from(line) <= i64::from(rect.h() - head), "{key:?} {y}");
    }
    desk.key(Key::Down, SHIFT);
    desk.key(Key::Right, SHIFT);
    assert_eq!(desk.view().selected(), [CellRange::new(0..2, 0..2)]);
    assert_eq!(desk.cursor(), (0, 0));
    desk.key(Key::PageDown, PLAIN);
    let page = desk.cursor().0;
    assert!((4..12).contains(&page), "{page}");
    desk.key(Key::Char('a'), CTRL);
    assert_eq!(desk.view().selected(), [CellRange::new(0..100, 0..9)]);
    assert_eq!(desk.cursor(), (page, 0));
    desk.key(Key::Char('c'), CTRL);
    assert_eq!(desk.copied().unwrap().0.lines().count(), 100);
    desk.key(Key::Char(' '), SHIFT);
    assert_eq!(desk.view().selected(), [CellRange::new(page..page + 1, 0..9)]);
    desk.key(Key::Char(' '), CTRL);
    assert_eq!(desk.view().selected(), [CellRange::new(0..100, 0..1)]);
    // Tab is not for a sheet that is only read.
    desk.key(Key::Tab, PLAIN);
    desk.type_text("x");
    assert_eq!(desk.ui.get(desk.other).unwrap().text(), "x");
}

#[test]
fn ctrl_and_an_arrow_go_where_the_cells_end() {
    let mut data = texts(30, 3);
    for row in [3, 4, 10, 11, 12, 13] {
        data.0[row][0].clear();
    }
    let mut desk = Desk::new(sheet(data));
    let mut rows = vec![];
    for key in [Key::Down, Key::Down, Key::Down, Key::Down, Key::Up, Key::Up] {
        desk.key(key, CTRL);
        rows.push(desk.cursor().0);
    }
    assert_eq!(rows, [2, 5, 9, 14, 9, 5]);
    // From an empty one to the next that is not.
    desk.change(|sheet| sheet.select(&CellRange::new(11..12, 0..1)));
    desk.key(Key::Down, CTRL);
    assert_eq!(desk.cursor(), (14, 0));
}

#[test]
fn the_first_rows_and_columns_stay_in_sight() {
    let mut desk = Desk::new(sheet(texts(100, 9)).keep_rows(1).keep_columns(1));
    desk.key(Key::End, CTRL);
    assert!(desk.view().scroll().position > 0 && desk.view().scroll_aside().position > 0);
    // There they are, over the others.
    desk.press(desk.at(0, 0), PLAIN);
    assert_eq!(desk.cursor(), (0, 0));
    desk.press(desk.at(0, 1), PLAIN);
    let (row, column) = desk.cursor();
    assert!(row == 0 && column > 1, "{column}");
    desk.press(desk.at(1, 0), PLAIN);
    let (row, column) = desk.cursor();
    assert!(row > 50 && column == 0, "{row}");
    // Up from there: each comes in sight, and none below the one that stays.
    desk.key(Key::Home, CTRL);
    assert_eq!(desk.cursor(), (0, 0));
    desk.key(Key::Down, PLAIN);
    desk.press(desk.at(1, 0), PLAIN);
    assert_eq!(desk.cursor(), (1, 0));
    let before = desk.picture();
    desk.event(Event::Wheel(desk.at(3, 2), 1200, PLAIN));
    let after = desk.picture();
    let is_same = |rect: Rect| {
        let all =
            (rect.y()..rect.bottom()).flat_map(|y| (rect.x()..rect.right()).map(move |x| (x, y)));
        all.into_iter().all(|(x, y)| before.pixel(x, y) == after.pixel(x, y))
    };
    let (first, second) = (desk.at(0, 1), desk.at(1, 1));
    assert!(is_same(Rect::new(first.x - 30, first.y - 6, 200, 12)), "the first row stays");
    assert!(!is_same(Rect::new(second.x - 30, second.y - 6, 200, 12)));
    // More than has room scrolls with the rest, or nothing could be reached.
    let mut desk = Desk::new(sheet(texts(100, 9)).keep_rows(50).keep_columns(8));
    desk.key(Key::End, CTRL);
    assert!(desk.view().scroll().position > 0 && desk.view().scroll_aside().position > 0);
    desk.press(desk.at(1, 0), PLAIN);
    assert!(desk.cursor().0 > 50);
}

#[test]
fn a_selection_goes_on_beyond_the_edge() {
    let mut desk = Desk::new(sheet(texts(100, 9)));
    let (from, below) = (desk.at(1, 1), Point::new(desk.at(1, 1).x, 219));
    desk.event(Event::Pressed(from, MouseButton::Left, PLAIN, 0));
    desk.event(Event::PointerMoved(below));
    let rows = |desk: &Desk| desk.view().selected()[0].rows.clone();
    let first = rows(&desk);
    for _ in 0..40 {
        desk.ui.advance(std::time::Duration::from_millis(50));
    }
    assert!(rows(&desk).end > first.end + 3 && rows(&desk).start == 1, "{:?}", rows(&desk));
    desk.event(Event::Released(below, MouseButton::Left));
    let end = rows(&desk);
    for _ in 0..10 {
        desk.ui.advance(std::time::Duration::from_millis(50));
    }
    assert_eq!(rows(&desk), end, "it is over");
}

#[test]
fn copying_gives_a_table() {
    let mut data = texts(5, 3);
    "a\tb\n\"c\"".clone_into(&mut data.0[1][1]);
    "<i>".clone_into(&mut data.0[2][1]);
    let mut desk = Desk::new(sheet(data));
    desk.change(|sheet| sheet.select(&CellRange::new(1..3, 0..2)));
    desk.key(Key::Char('c'), CTRL);
    let (text, html) = desk.copied().unwrap();
    assert_eq!(text, "r1c0\t\"a\tb\n\"\"c\"\"\"\nr2c0\t<i>\n");
    assert!(html.contains("<td>r2c0</td><td>&lt;i&gt;</td>"), "{html}");
    desk.press(desk.at(0, 0), PLAIN);
    desk.key(Key::Char('c'), CTRL);
    assert_eq!(desk.copied().unwrap().0, "r0c0");
    // Of several ranges nobody knows how they lie.
    desk.press(desk.at(2, 2), CTRL);
    desk.key(Key::Char('c'), CTRL);
    assert!(desk.copied().is_none() && desk.ui.take_bell());
    // Nothing can be cut or pasted where nothing is edited.
    desk.press(desk.at(0, 0), PLAIN);
    desk.key(Key::Char('x'), CTRL);
    desk.key(Key::Char('v'), CTRL);
    assert!(desk.copied().is_none());
}

#[test]
fn typing_goes_into_the_cell_and_on_from_there() {
    let mut desk = Desk::new(editable(texts(10, 3)));
    assert_eq!(desk.type_text("4\u{e9}"), []);
    assert!(desk.view().is_typing());
    assert_eq!(desk.text(0, 0), "r0c0", "not before it is done");
    let done = desk.key(Key::Enter, PLAIN);
    assert_eq!(done, [Message::Edited(put(0, 0, &[&["4\u{e9}"]])), Message::Selected]);
    assert_eq!((desk.text(0, 0), desk.cursor()), ("4\u{e9}", (1, 0)));
    // Tab along a row, and Enter to the start of the next.
    desk.type_text("a");
    desk.key(Key::Tab, PLAIN);
    desk.type_text("b");
    desk.key(Key::Tab, PLAIN);
    desk.type_text("c");
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.cursor(), (2, 0));
    assert_eq!([0, 1, 2].map(|column| desk.text(1, column)), ["a", "b", "c"]);
    // Escape, and what is the same, tell nothing.
    desk.type_text("zz");
    assert_eq!(desk.key(Key::Escape, PLAIN), []);
    assert!(!desk.view().is_typing());
    desk.type_text("r2c0");
    assert_eq!(desk.key(Key::Right, PLAIN), [Message::Selected], "an arrow leaves it");
    assert_eq!(desk.cursor(), (2, 1));
    // F2 goes through the text that is there.
    desk.key(Key::F(2), PLAIN);
    desk.key(Key::Left, PLAIN);
    desk.key(Key::Backspace, PLAIN);
    desk.type_text("-");
    desk.key(Key::Up, PLAIN);
    assert_eq!((desk.text(2, 1), desk.cursor()), ("r2-1", (1, 1)));
    // Backspace begins with nothing, and Delete empties.
    desk.key(Key::Backspace, PLAIN);
    desk.key(Key::Enter, SHIFT);
    assert_eq!((desk.text(1, 1), desk.cursor()), ("", (0, 1)));
    desk.key(Key::Delete, PLAIN);
    assert_eq!(desk.text(0, 1), "");
    // Tab at the last cell leaves the sheet.
    desk.key(Key::End, CTRL);
    desk.key(Key::Tab, PLAIN);
    desk.type_text("x");
    assert_eq!(desk.ui.get(desk.other).unwrap().text(), "x");
}

#[test]
fn whoever_turns_to_something_else_means_what_they_typed() {
    for turn in 0..3 {
        let mut desk = Desk::new(editable(texts(10, 3)));
        desk.type_text("new");
        match turn {
            0 => drop(desk.press(desk.at(3, 1), PLAIN)),
            1 => {
                desk.ui.focus(desk.other).unwrap();
                desk.event(Event::PointerLeft);
            }
            _ => {
                desk.change(Sheet::finish);
                desk.event(Event::PointerLeft);
            }
        }
        assert_eq!(desk.text(0, 0), "new", "{turn}");
        assert!(!desk.view().is_typing());
    }
    // A double click types in a cell, with the caret where it was.
    let mut desk = Desk::new(editable(texts(10, 3)));
    for time in [0, 10] {
        desk.press_at(desk.at(1, 1), PLAIN, time);
    }
    assert!(desk.view().is_typing());
    let left = desk.at(1, 1);
    desk.press_at(Point::new(left.x - 36, left.y), PLAIN, 5000);
    desk.type_text("<");
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.text(1, 1), "<r1c1");
    desk.ui.event(Event::PointerMoved(desk.at(0, 0)));
    assert_eq!(desk.ui.pointer_shape(), Pointer::Arrow);
}

#[test]
fn what_cannot_be_edited_is_not() {
    let mut data = texts(6, 3);
    "!fixed".clone_into(&mut data.0[2][1]);
    let mut desk = Desk::new(editable(data).on_activate(Message::Opened));
    desk.change(|sheet| sheet.select(&CellRange::new(2..3, 1..2)));
    for key in [Key::Char('x'), Key::F(2), Key::Backspace, Key::Delete] {
        assert_eq!(desk.key(key, PLAIN), []);
        assert!(!desk.view().is_typing() && desk.ui.take_bell(), "{key:?}");
    }
    for time in [0, 10] {
        let messages = desk.press_at(desk.at(2, 1), PLAIN, time);
        assert_eq!(messages.contains(&Message::Opened(2, 1)), time == 10);
    }
    // Nor as one of many: all or nothing.
    desk.change(|sheet| sheet.select(&CellRange::new(1..4, 0..3)));
    assert_eq!(desk.key(Key::Delete, PLAIN), []);
    assert_eq!(desk.key(Key::Char('d'), CTRL), []);
    assert_eq!(desk.key(Key::Char('x'), CTRL), []);
    assert!(desk.copied().is_none(), "what stays was not cut");
    assert_eq!(desk.text(1, 0), "r1c0");
    desk.change(|sheet| sheet.select(&CellRange::new(1..2, 0..1)));
    assert_eq!(desk.paste("a\tb\nc\td\n"), []);
    assert_eq!(desk.text(1, 0), "r1c0");
    // Nor where there are no cells.
    desk.change(|sheet| sheet.select(&CellRange::new(5..6, 0..1)));
    assert_eq!(desk.paste("a\nb\n"), []);
    assert!(desk.ui.take_bell());
}

#[test]
fn a_table_is_pasted_and_cells_are_filled() {
    let mut desk = Desk::new(editable(texts(10, 4)));
    desk.press(desk.at(1, 1), PLAIN);
    let pasted = put(1, 1, &[&["a", "b"], &["c", "d"]]);
    assert_eq!(desk.paste("a\tb\r\nc\td\r\n"), [Message::Edited(pasted), Message::Selected]);
    assert_eq!(desk.view().selected(), [CellRange::new(1..3, 1..3)]);
    assert_eq!(desk.text(2, 2), "d");
    // As often as it has room for, if that is even.
    desk.change(|sheet| sheet.select(&CellRange::new(4..8, 0..2)));
    desk.paste("x\ty\n1\t2\n");
    assert_eq!([4, 5, 6, 7].map(|row| desk.text(row, 1)), ["y", "2", "y", "2"]);
    // One text goes into all that is selected.
    desk.press(desk.at(0, 0), PLAIN);
    desk.press(desk.at(1, 3), CTRL);
    desk.paste("one");
    assert_eq!((desk.text(0, 0), desk.text(1, 3)), ("one", "one"));
    // The first row down, and the first column to the right.
    desk.change(|sheet| sheet.select(&CellRange::new(1..4, 1..3)));
    let edits = desk.key(Key::Char('d'), CTRL);
    assert_eq!(edits, [Message::Edited(put(2, 1, &[&["a", "b"], &["a", "b"]]))]);
    desk.change(|sheet| sheet.select(&CellRange::new(4..5, 0..4)));
    desk.key(Key::Char('r'), CTRL);
    assert_eq!([1, 2, 3].map(|column| desk.text(4, column)), ["x", "x", "x"]);
    desk.change(|sheet| sheet.select(&CellRange::new(5..6, 3..4)));
    desk.key(Key::Char('d'), CTRL);
    assert_eq!(desk.text(5, 3), "x", "a single one takes it from above");
    desk.key(Key::Char('x'), CTRL);
    assert_eq!((desk.copied().unwrap().0.as_str(), desk.text(5, 3)), ("x", ""));
}

#[test]
fn a_text_being_typed_has_the_clipboard_to_itself() {
    let mut desk = Desk::new(editable(texts(10, 3)));
    desk.type_text("abc");
    desk.key(Key::Char('a'), CTRL);
    desk.key(Key::Char('x'), CTRL);
    let asks = desk.ui.take_clipboard_asks();
    let [ClipboardAsk::Offer(_, offer)] = &asks[..] else { panic!("nothing was cut") };
    assert_eq!(offer.make(TEXT).unwrap(), b"abc");
    desk.paste("1\t2\n3");
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.text(0, 0), "123", "a line, as in every field");
    assert_eq!(desk.text(1, 0), "r1c0");
}

#[test]
fn an_input_method_writes_into_cells() {
    let making = |text: &str| Written::Composing(Composed::new(text, 9, 0..0, false));
    let mut desk = Desk::new(editable(texts(10, 3)));
    assert!(desk.ui.write_spot().is_some());
    desk.ui.write(making("ni"));
    assert!(desk.view().is_typing());
    // Given up, the cell has what it had.
    desk.ui.write(making(""));
    assert!(!desk.view().is_typing());
    desk.ui.write(making("nihao"));
    desk.ui.write(Written::Text("\u{4f60}\u{597d}".to_owned()));
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.text(0, 0), "\u{4f60}\u{597d}");
    // Nowhere in one that is only read.
    assert!(Desk::new(sheet(texts(10, 3))).ui.write_spot().is_none());
}

#[test]
fn what_is_selected_goes_with_the_data() {
    let mut desk = Desk::new(editable(texts(10, 3)));
    desk.press(desk.at(5, 1), PLAIN);
    desk.type_text("lost");
    desk.change(|sheet| sheet.change(|data| data.0.truncate(3)));
    assert_eq!(desk.cursor(), (2, 1));
    assert!(!desk.view().is_typing(), "it was for a cell that is gone");
    desk.change(|sheet| sheet.change(|data| data.0.clear()));
    assert_eq!((desk.view().cursor(), desk.view().selected()), (None, vec![]));
    for key in [Key::Down, Key::Delete, Key::Char('x'), Key::Enter, Key::F(2), Key::End] {
        desk.key(key, PLAIN);
    }
    desk.picture();
}

#[test]
fn columns_are_dragged_and_rows_in_sight_are_told() {
    let mut desk = Desk::new(sheet(texts(100, 3)).on_sight(Message::Sight));
    let messages = desk.event(Event::Wheel(desk.at(2, 1), 120, PLAIN));
    assert!(matches!(&messages[..], [Message::Sight(rows)] if rows.start > 0), "{messages:?}");
    let border = Point::new(desk.at(0, 0).x + 40, desk.at(0, 0).y - 20);
    desk.event(Event::PointerMoved(border));
    assert_eq!(desk.ui.pointer_shape(), Pointer::Sideways);
    desk.event(Event::Pressed(border, MouseButton::Left, PLAIN, 0));
    desk.event(Event::PointerMoved(Point::new(border.x + 25, border.y)));
    let end = Event::Released(Point::new(border.x + 25, border.y), MouseButton::Left);
    assert_eq!(desk.event(end), [Message::Arranged]);
    let widths =
        |desk: &Desk| desk.view().arrangement().iter().map(|c| c.width).collect::<Vec<_>>();
    assert_eq!(widths(&desk), [Some(105), Some(80), Some(80)]);
    let kept = desk.view().arrangement();
    let mut other = Desk::new(sheet(texts(3, 3)));
    other.change(|sheet| sheet.arrange(&kept));
    assert_eq!(widths(&other), widths(&desk));
    let messages = desk.event(Event::Pressed(desk.at(1, 2), MouseButton::Right, PLAIN, 0));
    let (row, column) = desk.cursor();
    assert_eq!(messages, [Message::Selected, Message::Menu(row, column)]);
}

#[derive(Clone, Debug)]
enum Act {
    Key(Key, Modifiers),
    Press(i32, i32, Modifiers, MouseButton, u32),
    Drag(i32, i32, i32, i32),
    Wheel(i32, bool),
    Paste(String),
    Rows(usize),
    Write(String, bool),
}

fn act() -> impl Strategy<Value = Act> {
    let key = prop::sample::select(vec![
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Tab,
        Key::Enter,
        Key::Escape,
        Key::Delete,
        Key::Backspace,
        Key::F(2),
        Key::Char('a'),
        Key::Char('d'),
        Key::Char('r'),
        Key::Char('x'),
        Key::Char(' '),
    ]);
    let held = prop::sample::select(vec![PLAIN, PLAIN, SHIFT, CTRL, BOTH]);
    let button =
        prop::sample::select(vec![MouseButton::Left, MouseButton::Left, MouseButton::Right]);
    prop_oneof![
        8 => (key, held.clone()).prop_map(|(key, held)| Act::Key(key, held)),
        3 => (0..400, 0..220, held, button, 0..900_u32)
            .prop_map(|(x, y, held, button, time)| Act::Press(x, y, held, button, time)),
        2 => (0..400, 0..220, -50..450, -50..270).prop_map(|(a, b, c, d)| Act::Drag(a, b, c, d)),
        2 => (-900..900, any::<bool>()).prop_map(|(amount, aside)| Act::Wheel(amount, aside)),
        1 => "([a-c\"]|\t|\n){0,9}".prop_map(Act::Paste),
        1 => (0..30_usize).prop_map(Act::Rows),
        1 => ("[a-c\u{4e2d}]{0,3}", any::<bool>()).prop_map(|(text, made)| Act::Write(text, made)),
    ]
}

proptest! {
    /// Whatever the user does: what is selected is there, what is drawn of a change makes the same picture as drawing everything, and nothing
    /// is changed that cannot be edited.
    #[test]
    fn it_keeps_its_word_whatever_is_done(
        (rows, columns) in (0..30_usize, 1..9_usize),
        kept in (0..4_usize, 0..4_usize),
        is_fixed in any::<bool>(),
        acts in prop::collection::vec(act(), 1..40),
    ) {
        let mut data = texts(rows, columns);
        if let Some(cell) = data.0.get_mut(3).and_then(|row| row.get_mut(0)).filter(|_| is_fixed) {
            "!fixed".clone_into(cell);
        }
        let sheet = sheet_of(data, columns).on_edit(Message::Edited);
        let mut desk = Desk::new(sheet.keep_rows(kept.0).keep_columns(kept.1));
        let mut canvas = desk.picture();
        let mut time = 0_u32;
        for act in acts {
            match act {
                Act::Key(key, held) => {
                    desk.key(key, held);
                    desk.ui.focus(desk.sheet).unwrap();
                }
                Act::Press(x, y, held, button, after) => {
                    time = time.saturating_add(after);
                    let at = Point::new(x, y);
                    desk.event(Event::Pressed(at, button, held, time));
                    desk.event(Event::Released(at, button));
                }
                Act::Drag(x, y, to_x, to_y) => {
                    time = time.saturating_add(5000);
                    desk.event(Event::Pressed(Point::new(x, y), MouseButton::Left, PLAIN, time));
                    desk.event(Event::PointerMoved(Point::new(to_x, to_y)));
                    desk.ui.advance(std::time::Duration::from_millis(60));
                    desk.event(Event::Released(Point::new(to_x, to_y), MouseButton::Left));
                }
                Act::Wheel(amount, true) => {
                    desk.event(Event::WheelAside(Point::new(99, 99), amount, PLAIN));
                }
                Act::Wheel(amount, false) => {
                    desk.event(Event::Wheel(Point::new(99, 99), amount, PLAIN));
                }
                Act::Paste(text) => {
                    desk.key(Key::Char('v'), CTRL);
                    for ask in desk.ui.take_clipboard_asks() {
                        if let ClipboardAsk::Read(number, ..) = ask {
                            let bytes = text.as_bytes().to_vec();
                            let got = Got::Data { format: TEXT.to_owned(), bytes };
                            desk.ui.clipboard_answer(number, got);
                        }
                    }
                    desk.event(Event::PointerLeft);
                }
                Act::Rows(rows) => desk.change(|sheet| {
                    sheet.change(|data| data.0.resize(rows, vec!["new".to_owned(); columns]))
                }),
                Act::Write(text, true) => {
                    desk.ui.write(Written::Composing(Composed::new(&text, 1, 0..1, false)));
                }
                Act::Write(text, false) => desk.ui.write(Written::Text(text)),
            }
            drop(desk.ui.take_clipboard_asks());
            let data = &desk.view().data().0;
            if let Some(cell) = data.get(3).and_then(|row| row.first()).filter(|_| is_fixed && rows > 3) {
                prop_assert!(cell == "!fixed" || cell == "new" || data.len() < 30);
            }
            for range in desk.view().selected() {
                prop_assert!(range.rows.end <= data.len() && range.columns.end <= columns);
            }
            prop_assert_eq!(desk.view().cursor().is_some(), !data.is_empty());
            let scroll = desk.view().scroll();
            prop_assert_eq!(scroll.position, scroll.clamp(scroll.position));
            desk.ui.layout(SCREEN);
            desk.ui.paint(&mut canvas);
            let whole = desk.picture();
            let is_same = canvas.rows(Rect::of(SCREEN)) == whole.rows(Rect::of(SCREEN));
            prop_assert!(is_same, "a part of a picture is not that of the whole");
        }
    }
}
