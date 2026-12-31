//! An editor, driven without a window.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Button, Canvas, ClipboardAsk, Color, Column, Composed, Edit, Editor, EditorText, Edits, Event,
    Family, Find, FindBar, Finding, FontFiles, Fonts, Got, Id, Indent, Key, LineEnds, LineMark,
    LinePart, LinePoint, Mark, Modifiers, MouseButton, Point, Rect, Response, Row, Selected,
    Selection, Size, TextBlock, TextSize, Ui, View as _, Written,
};
use proptest::prelude::*;
use unicode_segmentation::UnicodeSegmentation;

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
const SCREEN: Size = Size::new(200, 120);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    Changed,
    Moved,
    Key(Key),
    Find(Finding),
    Sight,
    Beside(usize),
    InBlock(usize),
}
use Message::{Changed, Moved, Sight};

type Notes = Editor<Message>;

struct Desk {
    ui: Ui<Message>,
    editor: Id<Notes>,
    canvas: Canvas,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(editor: Notes) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        ui.on_key(|key, _| Some(Message::Key(key)));
        let editor = editor.on_change(|| Changed).on_move(|| Moved);
        let editor = ui.add_view(ui.root(), editor, Size::new(100, 80)).unwrap();
        ui.focus(editor).unwrap();
        ui.event(Event::Active(true));
        let mut desk = Self { ui, editor, canvas: Canvas::new(SCREEN).unwrap() };
        desk.ui.layout(SCREEN);
        desk
    }

    fn with(text: &str) -> Self {
        Self::new(Editor::new().with_text(text))
    }

    fn view(&self) -> &Notes {
        self.ui.view(self.editor).unwrap()
    }

    fn change(&mut self, change: impl FnOnce(&mut Notes) -> Response<Message>) -> Vec<Message> {
        self.ui.update_view(self.editor, change).unwrap();
        self.ui.layout(SCREEN);
        self.ui.take_messages()
    }

    fn event(&mut self, event: Event) -> Vec<Message> {
        self.ui.event(event);
        self.ui.take_messages()
    }

    fn held(&mut self, key: Key, held: Modifiers) -> Vec<Message> {
        self.event(Event::Key(key, held))
    }

    fn key(&mut self, key: Key) -> Vec<Message> {
        self.held(key, PLAIN)
    }

    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(if c == '\n' { Key::Enter } else { Key::Char(c) });
        }
    }

    fn text(&self) -> String {
        self.view().text()
    }

    /// The text with a bar where the caret is, or with what is selected in brackets.
    fn marked(&self) -> String {
        let selection = self.view().selection();
        let text = self.text();
        let (before, rest) = text.split_at(selection.start);
        let (selected, after) = rest.split_at(selection.len());
        if selected.is_empty() {
            format!("{before}|{after}")
        } else {
            format!("{before}[{selected}]{after}")
        }
    }

    /// What was put on a clipboard, and how many reads were asked for.
    fn clipboard(&mut self, wanted: Selection) -> (Vec<String>, Vec<u64>) {
        let (mut offers, mut reads) = (Vec::new(), Vec::new());
        for ask in self.ui.take_clipboard_asks() {
            match ask {
                ClipboardAsk::Offer(selection, offer) if selection == wanted => {
                    let bytes =
                        offer.formats().find(|f| f.starts_with("text/plain")).map(str::to_owned);
                    offers.push(String::from_utf8(offer.make(&bytes.unwrap()).unwrap()).unwrap());
                }
                ClipboardAsk::Read(number, selection, _) if selection == wanted => {
                    reads.push(number);
                }
                ClipboardAsk::Offer(..) | ClipboardAsk::Read(..) => {}
            }
        }
        (offers, reads)
    }

    fn paste(&mut self, text: &str) -> Vec<Message> {
        let mut told = self.held(Key::Char('v'), CTRL);
        for number in self.clipboard(Selection::Clipboard).1 {
            let bytes = text.as_bytes().to_vec();
            let got = Got::Data { format: "text/plain;charset=utf-8".into(), bytes };
            self.ui.clipboard_answer(number, got);
        }
        told.extend(self.ui.take_messages());
        told
    }

    fn line(&self) -> i32 {
        i32::try_from(self.view().scroll().step).unwrap()
    }

    /// The middle of a line, this far to the right of where the text begins.
    fn at(&self, line: i32, x: i32) -> Point {
        Point::new(1 + 4 + x, 1 + 4 + line * self.line() + self.line() / 2)
    }

    fn press(&mut self, at: Point, held: Modifiers, time: u32) {
        self.event(Event::Pressed(at, MouseButton::Left, held, time));
        self.event(Event::Released(at, MouseButton::Left));
    }

    fn edits(&mut self) -> Edits {
        let mut edits = None;
        self.change(|editor| {
            edits = Some(editor.take_edits());
            Response::none()
        });
        edits.unwrap()
    }

    /// Paints what changed over what was there.
    fn paint(&mut self) -> Vec<u8> {
        self.ui.layout(SCREEN);
        self.ui.paint(&mut self.canvas);
        self.canvas.rows(Rect::of(SCREEN)).to_vec()
    }

    /// What is seen of the text, without the scrollbars.
    fn page(&mut self) -> Vec<u8> {
        let all = self.picture();
        let across = usize::try_from(SCREEN.w()).unwrap() * 4;
        let rows = all.chunks(across).take(100);
        rows.flat_map(|row| row.get(..across - 80).unwrap().to_vec()).collect()
    }

    /// Paints all of it anew.
    fn picture(&mut self) -> Vec<u8> {
        self.ui.layout(SCREEN);
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.paint(&mut canvas);
        canvas.rows(Rect::of(SCREEN)).to_vec()
    }
}

#[test]
fn what_is_typed_is_there_and_lines_end_where_enter_was() {
    let mut desk = Desk::new(Editor::new());
    assert_eq!(desk.key(Key::Char('a')), [Changed, Moved]);
    desk.type_text("b\nc");
    desk.key(Key::Tab);
    desk.type_text("d");
    assert_eq!(desk.marked(), "ab\nc\td|");
    assert_eq!((desk.view().lines(), desk.view().line_and_column()), (2, (1, 3)));
    for _ in 0..4 {
        desk.key(Key::Backspace);
    }
    assert_eq!(desk.marked(), "ab|");
    desk.held(Key::Home, PLAIN);
    desk.key(Key::Delete);
    assert_eq!(desk.marked(), "|b");
    assert_eq!(desk.key(Key::Backspace), [], "there is nothing before it");
    assert_eq!(desk.key(Key::Escape), [Message::Key(Key::Escape)]);
}

#[test]
fn the_caret_goes_where_the_keys_say() {
    let mut desk = Desk::with("one two\n\nthree");
    desk.held(Key::Right, CTRL);
    assert_eq!(desk.marked(), "one| two\n\nthree");
    desk.held(Key::End, PLAIN);
    assert_eq!(desk.key(Key::Down), [Moved]);
    assert_eq!(desk.marked(), "one two\n|\nthree");
    desk.key(Key::Down);
    assert_eq!(desk.marked(), "one two\n\nthree|", "as far to the right as before");
    desk.key(Key::Up);
    desk.key(Key::Up);
    assert_eq!(desk.marked(), "one two|\n\nthree");
    desk.key(Key::Up);
    assert_eq!(desk.marked(), "|one two\n\nthree");
    desk.key(Key::Left);
    assert_eq!(desk.marked(), "|one two\n\nthree");
    desk.held(Key::End, BOTH);
    assert_eq!(desk.marked(), "[one two\n\nthree]");
    desk.key(Key::Left);
    assert_eq!(desk.marked(), "|one two\n\nthree");
    desk.held(Key::Down, SHIFT);
    assert_eq!(desk.marked(), "[one two\n]\nthree");
    desk.type_text("x");
    assert_eq!(desk.marked(), "x|\nthree");
}

#[test]
fn a_line_that_is_too_long_is_broken_and_its_end_is_at_its_end() {
    let words = "word ".repeat(20);
    let mut desk = Desk::with(&words);
    desk.key(Key::End);
    let end = desk.view().selection().start;
    assert!(end > 10 && end < 60, "{end}");
    // It is seen on the first line, though the same place is the start of the second.
    let first = desk.picture();
    desk.change(|editor| editor.select(end..end));
    assert_ne!(desk.picture(), first);
    desk.key(Key::Home);
    assert_eq!(desk.view().selection(), end..end);
    desk.key(Key::Up);
    assert_eq!(desk.view().selection(), 0..0);
    desk.key(Key::End);
    desk.key(Key::Down);
    desk.key(Key::Home);
    assert_eq!(desk.view().selection(), end..end);
}

#[test]
fn hebrew_is_gone_through_as_it_is_seen() {
    // Two letters, a space and two letters, which begin on the right.
    let mut desk = Desk::with("\u{5e9}\u{5dc} \u{5d5}\u{5dd}\nab");
    for at in [2, 4, 5, 7, 9] {
        desk.key(Key::Left);
        assert_eq!(desk.view().selection(), at..at);
    }
    desk.key(Key::Left);
    assert_eq!(desk.view().selection(), 10..10, "on to the next line");
    desk.key(Key::Left);
    assert_eq!(desk.view().selection(), 9..9, "which goes the other way");
    desk.key(Key::Right);
    assert_eq!(desk.view().selection(), 7..7);
    // Within a line that goes to the right they are gone through from the left.
    let mut desk = Desk::with("a \u{5e9}\u{5dc} b");
    let mut seen = Vec::new();
    for _ in 0..7 {
        desk.key(Key::Right);
        seen.push(desk.view().selection().start);
    }
    seen.sort_unstable();
    seen.dedup();
    // Before the word and after it is one place, on its right.
    assert_eq!(seen, [1, 2, 4, 7, 8]);
}

#[test]
fn the_mouse_puts_the_caret_and_selects() {
    let mut desk = Desk::with("iiii WWWW\nsecond line");
    // An "i" is 3 wide here.
    let place = desk.at(0, 6);
    desk.press(place, PLAIN, 0);
    assert_eq!(desk.marked(), "ii|ii WWWW\nsecond line");
    let place = desk.at(1, 1);
    desk.press(place, SHIFT, 5000);
    assert_eq!(desk.marked(), "ii[ii WWWW\n]second line");
    assert_eq!(desk.clipboard(Selection::Primary).0, ["ii WWWW\n"]);
    // Twice is a word, and moving on takes whole ones. Three times is a line.
    let place = desk.at(1, 10);
    desk.press(place, PLAIN, 10_000);
    desk.press(place, PLAIN, 10_100);
    assert_eq!(desk.marked(), "iiii WWWW\n[second] line");
    desk.press(place, PLAIN, 10_200);
    assert_eq!(desk.marked(), "iiii WWWW\n[second line]");
    let place = desk.at(0, 6);
    desk.press(place, PLAIN, 20_000);
    desk.event(Event::Pressed(place, MouseButton::Left, PLAIN, 20_100));
    let to = desk.at(1, 5);
    desk.event(Event::PointerMoved(to));
    desk.event(Event::Released(to, MouseButton::Left));
    assert_eq!(desk.marked(), "[iiii WWWW\nsecond] line");
    // Below all is the end, and above all is the beginning.
    desk.press(Point::new(190, 110), PLAIN, 30_000);
    assert_eq!(desk.marked(), "iiii WWWW\nsecond line|");
}

#[test]
fn a_selection_held_beyond_the_edge_goes_on() {
    let text: String = (0..100).map(|n| ["line ", &n.to_string(), "\n"].concat()).collect();
    let mut desk = Desk::with(&text);
    let place = desk.at(1, 0);
    desk.event(Event::Pressed(place, MouseButton::Left, PLAIN, 0));
    desk.event(Event::PointerMoved(Point::new(50, 300)));
    let before = desk.view().selection();
    for step in 1..60_u32 {
        desk.ui.advance(std::time::Duration::from_millis(u64::from(step) * 40));
        desk.ui.layout(SCREEN);
    }
    let after = desk.view().selection();
    assert_eq!(before.start, after.start);
    assert!(after.end > before.end + 200, "{before:?} {after:?}");
    desk.event(Event::Released(Point::new(50, 300), MouseButton::Left));
    let position = desk.view().scroll().position;
    desk.ui.advance(std::time::Duration::from_secs(9));
    assert_eq!(desk.view().scroll().position, position, "it stops with the button");
}

#[test]
fn it_copies_cuts_and_pastes() {
    let mut desk = Desk::with("one two");
    desk.held(Key::Right, BOTH);
    assert_eq!(desk.clipboard(Selection::Primary).0, ["one"]);
    desk.held(Key::Char('c'), CTRL);
    assert_eq!(desk.clipboard(Selection::Clipboard).0, ["one"]);
    assert_eq!(desk.held(Key::Char('X'), CTRL), [Changed, Moved], "with Caps Lock");
    assert_eq!(desk.clipboard(Selection::Clipboard).0, ["one"]);
    assert_eq!(desk.marked(), "| two");
    desk.held(Key::Char('c'), CTRL);
    assert_eq!(desk.clipboard(Selection::Clipboard).0, [""; 0], "with nothing selected");
    // Line ends of other systems are ours, and what is not seen stays out.
    desk.paste("a\r\nb\rc\u{0}\u{1b}\t");
    assert_eq!(desk.marked(), "a\nb\nc\t| two");
    // The middle button brings what is selected elsewhere, to where it was pressed.
    let place = desk.at(0, 0);
    desk.event(Event::Pressed(place, MouseButton::Middle, PLAIN, 0));
    let number = desk.clipboard(Selection::Primary).1[0];
    let got = Got::Data { format: "text/plain;charset=utf-8".into(), bytes: b"z".to_vec() };
    desk.ui.clipboard_answer(number, got);
    assert_eq!(desk.marked(), "z|a\nb\nc\t two");
}

#[test]
fn undo_takes_back_what_people_think_of_as_a_step() {
    let mut desk = Desk::with("start");
    assert!(!desk.view().is_changed());
    desk.key(Key::End);
    desk.type_text(" two words");
    desk.paste("!!");
    desk.key(Key::Home);
    desk.key(Key::Delete);
    desk.key(Key::Delete);
    assert_eq!(desk.marked(), "|art two words!!");
    let mut seen = Vec::new();
    while !desk.held(Key::Char('z'), CTRL).is_empty() {
        seen.push(desk.marked());
    }
    let expected = ["|start two words!!", "start two words|", "start two |", "start |", "start|"];
    // The space before a word is one with it, or with the word before.
    assert_eq!(seen[..3], expected[..3]);
    assert_eq!(desk.text(), "start");
    assert!(!desk.view().is_changed());
    assert_eq!(desk.held(Key::Char('z'), CTRL), []);
    while !desk.held(Key::Char('Z'), BOTH).is_empty() {}
    assert_eq!(desk.text(), "art two words!!");
    desk.change(|editor| {
        editor.saved(editor.version());
        Response::none()
    });
    assert!(!desk.view().is_changed());
    desk.held(Key::Char('z'), CTRL);
    assert!(desk.view().is_changed());
    assert_eq!(desk.held(Key::Char('y'), CTRL), [Changed, Moved]);
    assert!(!desk.view().is_changed());
}

#[test]
fn the_menu_does_what_the_keys_do() {
    let mut desk = Desk::with("one two");
    let place = desk.at(0, 2);
    let press = |desk: &mut Desk, downs: usize| {
        desk.event(Event::Pressed(place, MouseButton::Right, PLAIN, 0));
        desk.event(Event::Released(place, MouseButton::Right));
        assert_eq!(desk.ui.popups().len(), 1);
        for _ in 0..downs {
            desk.key(Key::Down);
        }
        desk.key(Key::Enter)
    };
    // With nothing to undo, to cut or to copy the first is Paste, and then to select all.
    press(&mut desk, 2);
    assert_eq!(desk.marked(), "[one two]");
    // On what is selected it leaves that.
    assert_eq!(press(&mut desk, 1), [Changed, Moved], "Cut");
    assert_eq!(desk.clipboard(Selection::Clipboard).0, ["one two"]);
    assert_eq!(press(&mut desk, 1), [Changed, Moved], "Undo");
    assert_eq!(desk.text(), "one two");
    let mut desk = Desk::new(Editor::new().with_text("one two").read_only());
    desk.held(Key::Char('a'), CTRL);
    press(&mut desk, 1);
    assert_eq!(desk.clipboard(Selection::Clipboard).0, ["one two"], "Copy is the first");
}

#[test]
fn what_is_for_reading_is_not_changed() {
    let mut desk = Desk::new(Editor::new().with_text("one two").read_only());
    assert_eq!(desk.key(Key::Char('x')), [Message::Key(Key::Char('x'))]);
    desk.key(Key::Delete);
    desk.key(Key::Enter);
    desk.held(Key::Char('a'), CTRL);
    desk.held(Key::Char('x'), CTRL);
    desk.paste("no");
    let place = desk.at(0, 2);
    desk.event(Event::Pressed(place, MouseButton::Middle, PLAIN, 0));
    assert_eq!(desk.text(), "one two");
    assert_eq!(desk.clipboard(Selection::Primary).1, [0_u64; 0]);
    // The application still can.
    assert_eq!(desk.change(|editor| editor.replace(0..3, "1")), []);
    assert_eq!(desk.text(), "1 two");
}

#[test]
fn a_text_has_the_line_ends_it_came_with() {
    for (text, lines) in [("a\r\nb\r\n", 3), ("a\nb\n", 3), ("a\r\nb\nc", 3), ("a\rb", 1), ("", 1)]
    {
        let mut desk = Desk::with(text);
        assert_eq!((desk.text().as_str(), desk.view().lines()), (text, lines));
        desk.picture();
    }
    let mut desk = Desk::with("a\r\nb");
    desk.type_text("x\n");
    assert_eq!(desk.text(), "x\r\na\r\nb");
    // What the application puts there gets the same ends, once.
    desk.change(|editor| editor.replace(0..usize::MAX, "1\r\n2\n3"));
    assert_eq!(desk.text(), "1\r\n2\r\n3");
}

#[test]
fn a_line_end_that_only_some_lines_have_is_not_seen() {
    assert_eq!(Desk::with("a\r\nb\nc").picture(), Desk::with("a\nb\nc").picture());
    assert_eq!(Desk::with("a\rb").picture(), Desk::with("ab").picture());
}

#[test]
fn no_more_is_taken_than_there_may_be() {
    let mut desk = Desk::new(Editor::new().with_text("abc").max_bytes(6));
    desk.key(Key::End);
    desk.paste("\u{e9}\u{e9}");
    assert_eq!(desk.text(), "abc\u{e9}", "and no half of a letter");
    assert!(desk.ui.take_bell());
    desk.type_text("de");
    assert_eq!(desk.text(), "abc\u{e9}d");
    // Over what is selected there is room.
    desk.held(Key::Char('a'), CTRL);
    desk.paste("1234567");
    assert_eq!(desk.text(), "123456");
}

#[test]
fn tab_types_or_leaves() {
    let mut desk = Desk::with("");
    let other = desk.ui.add(desk.ui.root(), paranoid_ui::Entry::new()).unwrap();
    desk.ui.layout(SCREEN);
    desk.key(Key::Tab);
    assert_eq!(desk.text(), "\t");
    desk.held(Key::Tab, CTRL);
    desk.type_text("x");
    assert_eq!(desk.ui.get(other).unwrap().text(), "x", "Ctrl and Tab leaves");
    desk.held(Key::Tab, SHIFT);
    desk.type_text("y");
    assert_eq!(desk.text(), "\ty");
    let mut desk = Desk::new(Editor::new().tab_leaves());
    desk.key(Key::Tab);
    assert_eq!(desk.text(), "");
}

#[test]
fn code_keeps_its_indent_and_scrolls_to_the_side() {
    let editor = Editor::new().family(Family::Mono).without_wrapping().keeps_indent();
    let mut desk = Desk::new(editor);
    desk.key(Key::Tab);
    desk.type_text("  if\nx");
    assert_eq!(desk.text(), "\t  if\n\t  x");
    desk.type_text(&"long ".repeat(30));
    desk.ui.layout(SCREEN);
    let aside = desk.view().scroll_aside();
    assert!(aside.position > 100 && aside.position == aside.end(), "{aside:?}");
    desk.key(Key::Home);
    assert_eq!(desk.view().scroll_aside().position, 0);
    desk.event(Event::Wheel(Point::new(50, 50), 120, SHIFT));
    assert!(desk.view().scroll_aside().position > 0);
}

#[test]
fn it_finds_on_and_back_and_around_the_ends() {
    let mut desk = Desk::with("one two\nTwo\ntwofold");
    let find = |text: &str| Some(Find::new(text));
    desk.change(|editor| editor.look_for(find("two")));
    assert_eq!(desk.view().found(), (None, 3));
    let mut seen = Vec::new();
    for is_forward in [true, true, true, true, false, false] {
        assert_eq!(desk.change(|editor| editor.find_next(is_forward)), [Moved; 0]);
        seen.push((desk.view().selection().start, desk.view().found().0));
    }
    let (first, second, third) = ((4, Some(0)), (8, Some(1)), (12, Some(2)));
    assert_eq!(seen, [first, second, third, first, third, second]);
    assert!(!desk.ui.take_bell());
    // From a caret within one it is the next, and back the one before it.
    desk.change(|editor| editor.select(9..9));
    desk.change(|editor| editor.find_next(false));
    assert_eq!(desk.view().selection(), 4..7);
    desk.change(|editor| editor.look_for(find("nowhere")));
    desk.change(|editor| editor.find_next(true));
    assert!(desk.ui.take_bell());
    assert_eq!((desk.view().selection(), desk.view().found()), (4..7, (None, 0)));
}

#[test]
fn what_is_found_is_replaced_one_by_one_or_all_at_once() {
    let mut desk = Desk::with("a b a\nA c");
    desk.change(|editor| editor.look_for(Some(Find::new("a"))));
    // Nothing found is selected yet: that comes first.
    assert_eq!(desk.change(|editor| editor.replace_found("xa")), [Moved; 0]);
    assert_eq!(desk.marked(), "[a] b a\nA c");
    assert_eq!(desk.change(|editor| editor.replace_found("xa")), [Changed]);
    assert_eq!(desk.marked(), "xa b [a]\nA c", "and not what was just put there");
    assert_eq!(desk.change(|editor| editor.replace_all("")), [Changed]);
    assert_eq!(desk.text(), "x b \n c");
    desk.held(Key::Char('z'), CTRL);
    assert_eq!(desk.text(), "xa b a\nA c", "in one step");
    desk.change(|editor| editor.look_for(Some(Find::new("c"))));
    desk.change(|editor| editor.find_next(true));
    desk.change(|editor| editor.replace_found("d"));
    assert!(!desk.ui.take_bell(), "the last one is no failure");
    let mut desk = Desk::new(Editor::new().with_text("aaaa").max_bytes(10));
    desk.change(|editor| editor.look_for(Some(Find::new("a"))));
    assert_eq!(desk.change(|editor| editor.replace_all("123")), [Moved; 0]);
    assert!(desk.ui.take_bell());
    assert_eq!(desk.text(), "aaaa", "half of it would be worse than nothing");
}

#[test]
fn the_bar_finds_as_one_types() {
    let mut desk = Desk::with("one two\nTwo\ntwofold");
    let column = desk.ui.add(desk.ui.root(), Column::new()).unwrap();
    let bar = FindBar::add(&mut desk.ui, column, Message::Find).unwrap();
    let wide = Size::new(600, 300);
    let run = |desk: &mut Desk, key: Key| {
        desk.ui.layout(wide);
        for message in desk.key(key) {
            if let Message::Find(what) = message {
                bar.act(&mut desk.ui, desk.editor, what).unwrap();
            }
        }
        desk.marked()
    };
    desk.change(|editor| editor.select(5..5));
    bar.open(&mut desk.ui, desk.editor).unwrap();
    assert_eq!(run(&mut desk, Key::Char('t')), "one two\n[T]wo\ntwofold", "from the caret on");
    run(&mut desk, Key::Char('w'));
    assert_eq!(run(&mut desk, Key::Char('o')), "one two\n[Two]\ntwofold");
    assert_eq!(run(&mut desk, Key::Enter), "one two\nTwo\n[two]fold");
    assert_eq!(desk.view().found(), (Some(2), 3));
    // The boxes are behind the two buttons.
    for _ in 0..3 {
        run(&mut desk, Key::Tab);
    }
    run(&mut desk, Key::Char(' '));
    assert_eq!(desk.view().found(), (Some(1), 2), "Match case");
    run(&mut desk, Key::Tab);
    assert_eq!(run(&mut desk, Key::Char(' ')), "one [two]\nTwo\ntwofold", "Whole words");
    assert_eq!(desk.view().found(), (Some(0), 1));
    run(&mut desk, Key::Tab);
    run(&mut desk, Key::Tab);
    run(&mut desk, Key::Char('2'));
    assert_eq!(run(&mut desk, Key::Enter), "one 2|\nTwo\ntwofold");
    bar.close(&mut desk.ui, desk.editor).unwrap();
    assert_eq!(desk.view().found(), (None, 0));
    desk.type_text("!");
    assert_eq!(desk.text(), "one 2!\nTwo\ntwofold", "the keyboard is back");
    // What is selected is looked for, unless it is of several lines.
    desk.change(|editor| editor.select(7..10));
    bar.open(&mut desk.ui, desk.editor).unwrap();
    assert_eq!(desk.view().found(), (Some(0), 1), "with the boxes as they were");
}

#[test]
fn what_is_found_is_lit_and_so_is_what_the_application_says() {
    let count = |desk: &mut Desk, color: Color| {
        desk.event(Event::Exposed(Rect::of(SCREEN)));
        desk.paint();
        let places = (0..SCREEN.h()).flat_map(|y| (0..SCREEN.w()).map(move |x| (x, y)));
        places.filter(|&(x, y)| desk.canvas.pixel(x, y) == Some(color)).count()
    };
    let mut desk = Desk::with("one two two");
    let lit = CLASSIC.active;
    assert_eq!(count(&mut desk, lit), 0);
    desk.change(|editor| editor.look_for(Some(Find::new("two"))));
    let both = count(&mut desk, lit);
    assert!(both > 100, "{both}");
    // The one that is selected looks as what is selected does.
    desk.change(|editor| editor.find_next(true));
    assert!((both / 3..both * 2 / 3).contains(&count(&mut desk, lit)));

    let red = Color::rgb(255, 0, 0);
    let style = move |line: LinePart<'_>| {
        let words = line.text.match_indices("two");
        words.map(|(at, word)| (at..at + word.len(), Mark::Behind(red))).collect()
    };
    let mut desk = Desk::new(Editor::new().with_text("one tw").style(style));
    assert_eq!(count(&mut desk, red), 0);
    desk.held(Key::End, CTRL);
    desk.type_text("o");
    assert!(count(&mut desk, red) > 100, "a line that has changed is asked for again");
}

#[test]
fn a_line_can_look_as_its_number_says() {
    let red = Color::rgb(255, 0, 0);
    let asked = Rc::new(RefCell::new(Vec::new()));
    let lit = Rc::new(Cell::new(1));
    let (note, which) = (Rc::clone(&asked), Rc::clone(&lit));
    let style = move |part: LinePart<'_>| {
        note.borrow_mut().push((part.line, part.start));
        if part.line == which.get() {
            vec![(0..part.text.len(), Mark::Behind(red))]
        } else {
            Vec::new()
        }
    };
    let mut desk = Desk::new(Editor::new().with_text("same\nsame\nsame").style(style));
    let rows = |desk: &mut Desk| {
        desk.event(Event::Exposed(Rect::of(SCREEN)));
        desk.paint();
        let is_lit = |line: i32| {
            let y = desk.at(line, 0).y;
            (0..60).any(|x| desk.canvas.pixel(x, y) == Some(red))
        };
        (0..4).map(is_lit).collect::<Vec<bool>>()
    };
    assert_eq!(rows(&mut desk), [false, true, false, false], "though all say the same");
    // With a line before it, it is another that has the number.
    desk.type_text("x\n");
    assert_eq!(rows(&mut desk), [false, true, false, false]);
    lit.set(3);
    assert_eq!(rows(&mut desk), [false, true, false, false], "nobody said that it is another");
    desk.change(Editor::restyle);
    assert_eq!(rows(&mut desk), [false, false, false, true]);
    // Nobody is asked again about what is as it was.
    asked.borrow_mut().clear();
    desk.key(Key::Down);
    desk.paint();
    assert_eq!(*asked.borrow(), []);
    // A part of a long line says where in that it begins.
    desk.change(|editor| editor.set_text(&["\n", &"word ".repeat(4000)].concat()));
    desk.held(Key::End, CTRL);
    let last = asked.borrow().iter().max().copied().unwrap();
    assert!(last.0 == 1 && last.1 > 16_000 && last.1 < 20_000, "{last:?}");
}

#[test]
fn what_is_typed_while_it_is_saved_is_not_saved() {
    let mut desk = Desk::with("");
    desk.type_text("ab");
    let (version, written) = (desk.view().version(), desk.text());
    desk.type_text("c");
    desk.change(|editor| {
        editor.saved(version);
        Response::none()
    });
    assert_eq!((written.as_str(), desk.view().is_changed()), ("ab", true));
}

#[test]
fn lines_have_numbers_beside_them() {
    let text = "a line that is so long that it is broken in this view\nx\n\n";
    let mut plain = Desk::with(text);
    let mut desk = Desk::new(Editor::new().with_text(text).line_numbers());
    let ink = |desk: &mut Desk, x: std::ops::Range<i32>, y: std::ops::Range<i32>| {
        desk.event(Event::Exposed(Rect::of(SCREEN)));
        desk.paint();
        let paper = Some(CLASSIC.view);
        y.flat_map(|y| x.clone().map(move |x| (x, y)))
            .any(|(x, y)| desk.canvas.pixel(x, y) != paper)
    };
    // The text begins behind three digits, and a line of them is a line of the text.
    let line = desk.line();
    let gutter = 3 * 7 + 8;
    let rows = |at: i32| 5 + at * line + 2..5 + (at + 1) * line - 1;
    let numbered: Vec<bool> = (0..6).map(|at| ink(&mut desk, 2..gutter - 2, rows(at))).collect();
    let first = numbered.iter().skip(1).position(|&is_there| is_there).unwrap() + 1;
    assert!(first >= 2 && numbered[0], "the parts of a broken line have none: {numbered:?}");
    assert_eq!(numbered[first..first + 3], [true, true, true], "the last line is empty, and one");
    // A click goes to the letter under it all the same.
    let place = Point::new(1 + gutter + 4 + 20, 10);
    desk.press(place, PLAIN, 0);
    let own = plain.at(0, 20);
    plain.press(own, PLAIN, 0);
    assert_eq!(desk.view().selection(), plain.view().selection());
    // Nor has a later piece of a line that is over 8 KiB long.
    let long = "word ".repeat(2000);
    let mut desk = Desk::new(Editor::new().with_text(&long).line_numbers());
    desk.change(|editor| editor.select(8250..8250));
    assert!(ink(&mut desk, gutter + 2..150, 10..100) && !ink(&mut desk, 2..gutter - 2, 3..110));
}

#[test]
fn a_line_ended_where_it_was_broken_numbers_those_below_anew() {
    let text = ["word ".repeat(9).trim_end(), "\nx\ny"].concat();
    let mut desk = Desk::new(Editor::new().with_text(&text).line_numbers());
    desk.key(Key::End);
    let end = desk.view().selection().start;
    assert!(end < 40, "it is broken: {end}");
    desk.paint();
    // All is as high as before, and in the same place.
    desk.key(Key::Enter);
    let parts = desk.paint();
    let whole = desk.picture();
    assert!(parts.eq(&whole), "a part is not as the whole");
}

#[test]
fn undoing_elsewhere_leaves_no_second_caret() {
    let mut desk = Desk::with("\u{e9}a\n");
    desk.key(Key::Delete);
    desk.key(Key::Down);
    desk.paint();
    desk.held(Key::Char('z'), CTRL);
    assert_eq!(desk.marked(), "|\u{e9}a\n");
    let parts = desk.paint();
    let whole = desk.picture();
    assert!(parts.eq(&whole), "a part is not as the whole");
}

#[test]
fn whoever_follows_it_is_given_each_change() {
    let mut desk = Desk::new(Editor::new().with_text("ab"));
    let first = desk.edits();
    assert_eq!((first.from, first.edits), (0, None), "all is new");
    assert_eq!(desk.edits(), Edits { from: first.to, to: first.to, edits: Some(Vec::new()) });
    desk.type_text("x");
    desk.change(|editor| editor.replace(1..3, "yz"));
    desk.held(Key::Char('z'), CTRL);
    let next = desk.edits();
    assert_eq!((next.from, next.to), (first.to, first.to + 3));
    let next: Vec<_> =
        next.edits.unwrap().into_iter().map(|edit| (edit.bytes, edit.text)).collect();
    assert_eq!(next, [(0..0, "x".into()), (1..3, "yz".into()), (1..3, "ab".into())]);
    desk.change(|editor| editor.set_text("new"));
    assert_eq!(desk.edits().edits, None);
    // Nobody asks for long: then it is less to read the text.
    desk.paste(&"long ".repeat(300_000));
    let last = desk.edits();
    assert_eq!((last.to - last.from, last.edits), (1, None));
    desk.type_text("x");
    assert_eq!(desk.edits().edits.unwrap().len(), 1);
}

#[test]
fn it_says_which_lines_are_in_sight_and_goes_to_one() {
    // Every fifth line is broken into several.
    let lines = (0..200).map(|n| if n % 5 == 0 { "word ".repeat(30) } else { "x".into() });
    let text = lines.collect::<Vec<_>>().join("\n");
    let mut desk = Desk::new(Editor::new().with_text(&text).on_sight(|| Sight));
    let (first, last) = desk.view().in_sight();
    assert_eq!(first, LinePoint::default());
    assert!((2..8).contains(&last.line), "{last:?}");
    for (line, fraction) in [(100, 0.0), (100, 0.5), (103, 0.0), (50, 0.75), (0, 0.5)] {
        let to = LinePoint { line, fraction };
        assert_eq!(desk.change(|editor| editor.scroll_to_line(to)), [], "it was not the user");
        let (first, _) = desk.view().in_sight();
        assert_eq!(first.line, line);
        assert!((first.fraction - fraction).abs() < 0.02, "{first:?} {fraction}");
    }
    // Another width breaks the lines before it elsewhere, and leaves this where it is.
    let to = LinePoint { line: 50, fraction: 0.5 };
    desk.change(|editor| editor.scroll_to_line(to));
    for wide in [120, 400, 200] {
        desk.ui.layout(Size::new(wide, 120));
        let (first, _) = desk.view().in_sight();
        assert_eq!(first.line, 50, "{wide}");
        assert!((first.fraction - 0.5).abs() < 0.05, "{first:?} {wide}");
    }
    // As near as can be: the last line cannot be at the top.
    desk.change(|editor| editor.scroll_to_line(LinePoint { line: 9999, fraction: 0.0 }));
    let scroll = desk.view().scroll();
    assert_eq!(scroll.position, scroll.end());
    assert_eq!(desk.view().in_sight().1, LinePoint { line: 199, fraction: 1.0 });
    // The user does: by the wheel, by the caret, by typing, and by finding.
    desk.change(|editor| editor.scroll_to_line(LinePoint::default()));
    assert_eq!(desk.event(Event::Wheel(Point::new(50, 50), 120, PLAIN)), [Sight]);
    assert_eq!(desk.event(Event::Wheel(Point::new(50, 50), -120, PLAIN)), [Sight]);
    assert_eq!(desk.event(Event::Wheel(Point::new(50, 50), -120, PLAIN)), [], "it is at the top");
    assert_eq!(desk.key(Key::Right), [Moved]);
    assert_eq!(desk.held(Key::End, CTRL), [Moved, Sight]);
    desk.change(|editor| editor.scroll_to_line(LinePoint::default()));
    assert_eq!(desk.key(Key::Char('y')), [Changed, Moved, Sight]);
    desk.change(|editor| editor.look_for(Some(Find::new("x"))));
    assert_eq!(desk.change(|editor| editor.find_next(true)), [Sight]);
    assert_eq!(desk.change(|editor| editor.select(0..0)), [], "but for the application itself");
}

#[test]
fn a_large_text_is_looked_through_in_no_time() {
    let line = "Forty megabytes of this are no reason to wait, are they?\n";
    let mut desk = Desk::with(&line.repeat(100_000));
    let start = std::time::Instant::now();
    desk.change(|editor| editor.look_for(Some(Find::new("nowhere"))));
    for is_forward in [true, false] {
        desk.change(|editor| editor.find_next(is_forward));
    }
    assert_eq!(desk.view().found(), (None, 0));
    // Under a second, built for debugging.
    assert!(start.elapsed().as_secs() < 8, "{:?}", start.elapsed());
}

#[test]
fn a_large_text_is_as_quick_to_type_in_as_a_small_one() {
    let line = "Forty megabytes of this are no reason to wait, are they?\n";
    let mut desk = Desk::with(&line.repeat(200_000));
    desk.held(Key::End, CTRL);
    desk.ui.layout(SCREEN);
    let scroll = desk.view().scroll();
    assert_eq!(scroll.position, scroll.end());
    let middle = desk.view().len() / 2;
    desk.change(|editor| editor.select(middle..middle));
    let start = std::time::Instant::now();
    for _ in 0..100 {
        desk.type_text("ab");
        desk.key(Key::Backspace);
        desk.paint();
    }
    // Some 60 ms, built for debugging. To lay it all out would take minutes.
    assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
    assert_eq!(desk.view().len(), line.len() * 200_000 + 100);
}

#[test]
fn another_width_keeps_the_place() {
    let text: String =
        (0..300).map(|n| [&n.to_string(), " is a line with some words in it\n"].concat()).collect();
    let mut desk = Desk::with(&text);
    let place = text.find("150 is").unwrap();
    desk.change(|editor| editor.select(place..place));
    for wide in [120, 400, 90, 200] {
        let size = Size::new(wide, 120);
        desk.ui.event(Event::Resized(size));
        desk.ui.layout(size);
        desk.ui.event(Event::Exposed(Rect::of(size)));
        let mut canvas = Canvas::new(size).unwrap();
        desk.ui.paint(&mut canvas);
        let ink = Color::rgb(0, 0, 0);
        // The caret is still to be seen: black over the whole height of a line.
        let is_caret =
            |x: i32| (0..108).any(|y| (0..12).all(|d| canvas.pixel(x, y + d) == Some(ink)));
        assert!((0..20).any(is_caret), "{wide}");
    }
}

#[derive(Clone, Debug)]
enum Act {
    Key(Key, Modifiers),
    Type(String),
    Paste(String),
    Press(i32, i32, Modifiers, u32),
    Drag(i32, i32),
    Wheel(i32),
    Compose(String, usize, bool),
    Write(String),
    Paint,
    /// How large, whether broken, whether with numbers.
    Look(u16, bool, bool),
    Marks(Vec<(prop::sample::Index, usize, bool)>),
    Block(prop::sample::Index, usize),
    /// In another window.
    Beside(String, prop::sample::Index),
    /// By another program: two places, with a text in each.
    Outside([prop::sample::Index; 4], [String; 2], LineEnds),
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
        Key::Backspace,
        Key::Delete,
        Key::Enter,
        Key::Tab,
        Key::Char('z'),
        Key::Char('y'),
        Key::Char('a'),
    ]);
    let held = prop::sample::select(vec![PLAIN, PLAIN, SHIFT, CTRL, BOTH]);
    prop_oneof![
        6 => (key, held.clone()).prop_map(|(key, held)| Act::Key(key, held)),
        3 => "[a-c \u{301}\u{5d0}\u{e9}]{1,5}".prop_map(Act::Type),
        1 => "([a-e \u{5d0}\u{627}\u{4e2d}😀]|\n){0,60}".prop_map(Act::Paste),
        1 => "([a-e ]){0,9}".prop_map(|text| Act::Paste(text.repeat(400))),
        2 => (0..200_i32, 0..120_i32, held, 0..900_u32)
            .prop_map(|(x, y, held, time)| Act::Press(x, y, held, time)),
        1 => (-50..250_i32, -50..170_i32).prop_map(|(x, y)| Act::Drag(x, y)),
        1 => (-600..600_i32).prop_map(Act::Wheel),
        2 => ("[a-c \u{4e2d}\u{5d0}\u{301}]{0,40}", 0..42_usize, any::<bool>())
            .prop_map(|(text, caret, is_kept)| Act::Compose(text, caret, is_kept)),
        1 => "[a-c \u{4e2d}\u{301}]{0,4}".prop_map(Act::Write),
        3 => Just(Act::Paint),
        1 => (8..30_u16, any::<bool>(), any::<bool>()).prop_map(|(size, wraps, has)| Act::Look(size, wraps, has)),
        1 => prop::collection::vec((any::<prop::sample::Index>(), 0..4_usize, any::<bool>()), 0..6).prop_map(Act::Marks),
        1 => (any::<prop::sample::Index>(), 0..6_usize).prop_map(|(at, lines)| Act::Block(at, lines)),
        2 => ("([a-c \u{301}]|\n){0,5}", any::<prop::sample::Index>())
            .prop_map(|(text, at)| Act::Beside(text, at)),
        1 => (
            any::<[prop::sample::Index; 4]>(),
            ["([a-c \u{301}]|\n){0,9}", "([a-c]|\n){0,9}"],
            prop::sample::select(vec![LineEnds::Unix, LineEnds::Dos]),
        )
            .prop_map(|(places, texts, ends)| Act::Outside(places, texts, ends)),
    ]
}

proptest! {
    /// Whatever the user does: the caret is between two characters, what is drawn of a change makes the same picture as
    /// drawing everything, and undoing it all gives the first text.
    #[test]
    fn it_keeps_its_word_whatever_is_done(
        start in "([a-e \u{5d0}\u{e9}\u{4e2d}]|\n){0,300}",
        wraps in any::<bool>(),
        (has_numbers, finds, has_marks) in any::<(bool, bool, bool)>(),
        indent in prop::sample::select(vec![None, Some(Indent::Tab), Some(spaces(3))]),
        acts in prop::collection::vec(act(), 1..40),
    ) {
        let editor = Editor::new().with_text(&start);
        let editor = if wraps { editor } else { editor.without_wrapping() };
        let editor = if has_marks { editor.with_marks(Message::Beside) } else { editor };
        let editor = indent.into_iter().fold(editor, Editor::indents_with);
        let mut desk = Desk::new(if has_numbers { editor.line_numbers() } else { editor });
        if finds {
            desk.change(|editor| editor.look_for(Some(Find::new("a"))));
        }
        let mut other = beside(&desk);
        let (mut time, mut follower) = (0_u32, start.clone());
        let mut number = desk.edits().to;
        for act in acts {
            match act {
                Act::Key(key, held) => drop(desk.held(key, held)),
                Act::Type(text) => desk.type_text(&text),
                Act::Paste(text) => drop(desk.paste(&text)),
                Act::Press(x, y, held, after) => {
                    time = time.saturating_add(after);
                    desk.press(Point::new(x, y), held, time);
                }
                Act::Drag(x, y) => {
                    let from = desk.at(1, 20);
                    time = time.saturating_add(5000);
                    desk.event(Event::Pressed(from, MouseButton::Left, PLAIN, time));
                    desk.event(Event::PointerMoved(Point::new(x, y)));
                    desk.event(Event::Released(Point::new(x, y), MouseButton::Left));
                }
                Act::Wheel(amount) => drop(desk.event(Event::Wheel(Point::new(50, 50), amount, PLAIN))),
                Act::Compose(text, caret, is_kept) => {
                    let made = Composed::new(&text, caret, 1..caret, is_kept);
                    desk.ui.write(Written::Composing(made));
                }
                Act::Write(text) => desk.ui.write(Written::Text(text)),
                Act::Paint => {
                    let parts = desk.paint();
                    prop_assert!(parts == desk.picture(), "a part of a picture is not that of the whole");
                    desk.paint();
                }
                Act::Look(size, wraps, has) => {
                    let size = (size > 9).then(|| TextSize::pixels(size));
                    desk.change(|editor| {
                        // Each says that there is a layout to do.
                        drop(editor.set_text_size(size));
                        drop(editor.set_wrapping(wraps));
                        editor.set_line_numbers(has)
                    });
                }
                Act::Marks(marks) => {
                    let copy = desk.view().shared().copy();
                    let marks = marks.into_iter().map(|(at, length, is_hollow)| {
                        let start = at.index(copy.lines().saturating_add(1));
                        let lines = start..start.saturating_add(length);
                        LineMark { lines, color: Color::rgb(200, 30, 30), is_hollow }
                    });
                    let marks = marks.collect();
                    desk.change(|editor| editor.set_marks(&copy, marks));
                }
                Act::Block(at, lines) => {
                    let copy = desk.view().shared().copy();
                    let line = at.index(copy.lines().saturating_add(1));
                    let block = TextBlock::new(line, "was here\n".repeat(lines)).button("Back");
                    desk.change(|editor| editor.set_block(&copy, (lines > 0).then_some(block)));
                }
                Act::Beside(text, at) => {
                    let at = at.index(other.view().len().saturating_add(1));
                    other.change(|editor| editor.select(at..at));
                    other.type_text(&text);
                }
                Act::Outside(places, texts, ends) => {
                    let shared = desk.view().shared().clone();
                    let mut places = places.map(|place| place.index(shared.len().saturating_add(1)));
                    places.sort_unstable();
                    let [a, b, c, d] = places;
                    let edits = [a..b, c..d].into_iter().zip(texts);
                    let edits = edits.map(|(bytes, text)| Edit { bytes, text }).collect();
                    shared.change(edits, Some(ends), None).unwrap();
                }
            }
            desk.ui.layout(SCREEN);
            let parts = other.paint();
            prop_assert!(parts == other.picture(), "the other window has an old picture");
            other.paint();
            prop_assert_eq!(other.text(), desk.text());
            let text = desk.view().shared().copy().part(0..usize::MAX);
            // Whoever makes the same changes has the same text.
            let edits = desk.edits();
            prop_assert_eq!(std::mem::replace(&mut number, edits.to), edits.from);
            for edit in edits.edits.unwrap() {
                follower.replace_range(edit.bytes, &edit.text);
            }
            prop_assert_eq!(&follower, &text);
            let (one, two) = (desk.view().selection(), other.view().selection());
            for end in [one.start, one.end, two.start, two.end] {
                let line = text.get(..end).unwrap_or_default().rsplit('\n').next().unwrap_or_default();
                let start = end.saturating_sub(line.len());
                let mut stops = text.get(start..).unwrap_or_default().grapheme_indices(true);
                let is_stop = end == text.len() || stops.any(|(at, _)| at == line.len());
                prop_assert!(is_stop, "{:?} in {:?}", end, text);
            }
            let lines = desk.view().lines();
            let is_there = |mark: &LineMark| mark.lines.start <= mark.lines.end && mark.lines.end <= lines;
            prop_assert!(desk.view().marks().iter().all(is_there));
            let scroll = desk.view().scroll();
            prop_assert_eq!(scroll.position, scroll.clamp(scroll.position));
        }
        while desk.view().can_undo() {
            desk.held(Key::Char('z'), CTRL);
        }
        prop_assert_eq!(desk.text(), start);
        prop_assert!(!desk.view().is_changed());
    }
}

/// Lines that say which they are.
fn numbered(count: usize, end: &str) -> String {
    (0..count).map(|n| ["line ", &n.to_string(), end].concat()).collect()
}

/// A second editor of the same text, in a window of its own.
fn beside(desk: &Desk) -> Desk {
    Desk::new(Editor::showing(desk.view().shared()))
}

#[test]
fn two_editors_of_a_text_have_places_of_their_own() {
    let lines = numbered(200, "\n");
    let mut one = Desk::with(&lines);
    let mut two = beside(&one);
    let place = |line: usize| lines.lines().take(line).map(|line| line.len() + 1).sum::<usize>();
    // The second looks at line 100, with "100" selected.
    two.change(|editor| editor.scroll_to_line(LinePoint { line: 98, fraction: 0.5 }));
    let hundred = place(100) + 5..place(100) + 8;
    two.change(|editor| editor.select(hundred.clone()));
    two.change(|editor| editor.scroll_to_line(LinePoint { line: 98, fraction: 0.5 }));
    let (seen, picture) = (two.view().in_sight().0, two.page());
    // What is typed above does not move what is seen below, and is not told there.
    one.type_text("one\ntwo\nthree");
    assert_eq!(two.view().selected_text(), "100");
    two.ui.layout(SCREEN);
    assert_eq!(two.ui.take_messages(), []);
    assert_eq!(two.view().selection(), hundred.start + 13..hundred.end + 13);
    let now = two.view().in_sight().0;
    assert_eq!((now.line, now.fraction.to_bits()), (100, seen.fraction.to_bits()));
    assert!(two.page() == picture, "the same lines are at the same place");
    // Typed below, it is seen above, and only one of them has the caret there.
    two.type_text("x");
    one.ui.layout(SCREEN);
    assert_eq!(one.view().selection(), 13..13);
    assert!(one.text().contains("line x\n") && one.text() == two.text());
    // Whoever undoes: it is one text with one history.
    assert_eq!(one.held(Key::Char('z'), CTRL), [Changed, Moved]);
    assert!(two.text().contains("line 100\n"));
    two.ui.layout(SCREEN);
    let end = hundred.end + 13;
    assert_eq!(two.view().selection(), end..end, "after what came back, as it was after the x");
    // One goes, and the text stays.
    let kept = one.view().shared().clone();
    drop((one, two));
    assert_eq!(kept.copy().lines(), 203);
}

#[test]
fn an_accent_typed_elsewhere_moves_the_caret_before_its_letter() {
    let mut one = Desk::with("ab");
    let mut two = beside(&one);
    one.change(|editor| editor.select(1..1));
    two.change(|editor| editor.select(1..1));
    two.type_text("\u{301}");
    one.ui.layout(SCREEN);
    assert_eq!((one.marked(), two.marked()), ("|a\u{301}b".into(), "a\u{301}|b".into()));
}

#[test]
fn an_editor_goes_on_where_another_was() {
    let lines: String = (0..200).map(|n| ["word ".repeat(n % 40), "\n".into()].concat()).collect();
    for wraps in [true, false] {
        let make = |text: &EditorText| {
            let editor: Notes = Editor::showing(text);
            if wraps { editor } else { editor.without_wrapping() }
        };
        let mut old = Desk::new(make(&EditorText::new(&lines)));
        old.event(Event::Wheel(Point::new(50, 50), 5000, PLAIN));
        old.press(Point::new(150, 40), PLAIN, 0);
        old.held(Key::Right, BOTH);
        old.event(Event::Wheel(Point::new(50, 50), 50, SHIFT));
        let (text, place) = (old.view().shared().clone(), old.view().place());
        let page = old.page();
        let mut new = Desk::new(make(&text).at(place));
        // It is there before the other is gone.
        assert!(new.page() == page, "wraps: {wraps}");
        drop(old);
        assert_eq!(new.held(Key::Char('z'), CTRL), []);
        new.type_text("x");
        assert!(new.text().contains('x') && text.can_undo());
    }
}

#[test]
fn what_another_program_wrote_moves_nothing() {
    let old = numbered(100, "\r\n");
    let mut desk = Desk::with(&old);
    desk.change(|editor| editor.scroll_to_line(LinePoint { line: 50, fraction: 0.0 }));
    let caret = desk.text().replace("\r\n", "\n").find("line 52").unwrap() + 4;
    desk.change(|editor| editor.select(caret..caret));
    let before = desk.page();
    // It added two lines at the top, took one away at the end, and all lines end otherwise.
    let new = ["first\nsecond\n", &old.replace("\r\n", "\n").replace("line 99\n", "")].concat();
    let shared = desk.view().shared().clone();
    let length = shared.len();
    let edits = vec![
        Edit { bytes: 0..0, text: "first\nsecond\n".into() },
        Edit { bytes: length - 8..length, text: String::new() },
    ];
    shared.change(edits, Some(LineEnds::Unix), Some(7)).unwrap();
    shared.saved(shared.version());
    assert_eq!(desk.text(), new);
    assert!(desk.page().iter().eq(&before));
    assert_eq!(
        (desk.view().selection(), desk.view().is_changed()),
        (caret + 13..caret + 13, false)
    );
    assert_eq!(desk.ui.take_messages(), []);
    // One step takes it back, and the application can say so.
    assert_eq!(desk.held(Key::Char('z'), CTRL), [Changed, Moved]);
    assert_eq!((desk.text(), shared.undone()), (old, Some(7)));
    assert!(desk.view().is_changed() && desk.page() == before);
    desk.type_text("x");
    assert_eq!(shared.undone(), None);
}

/// The rows, from the top of the text, in which a strip has a colour.
#[expect(clippy::arithmetic_side_effects, reason = "within a small picture")]
fn rows_of(desk: &mut Desk, x: std::ops::Range<i32>, color: Color) -> Vec<i32> {
    desk.event(Event::Exposed(Rect::of(SCREEN)));
    desk.paint();
    let has = |y: &i32| x.clone().any(|x| desk.canvas.pixel(x, *y + 1) == Some(color));
    (0..SCREEN.h() - 2).filter(has).collect()
}

const RED: Color = Color::rgb(200, 30, 30);
const BLUE: Color = Color::rgb(30, 30, 200);

#[test]
fn marks_stand_beside_their_lines() {
    let long = "a line that is so long that it is broken in this view";
    let text = ["one\n", long, "\nthree\nfour"].concat();
    let mut plain = Desk::with(&text);
    let mut desk = Desk::new(Editor::new().with_text(&text).with_marks(Message::Beside));
    let line = desk.line();
    let copy = desk.view().shared().copy();
    let mark = |lines, color, is_hollow| LineMark { lines, color, is_hollow };
    let marks = vec![mark(1..2, RED, false), mark(3..3, BLUE, false)];
    desk.change(|editor| editor.set_marks(&copy, marks));
    let left = 1..11;
    // The bar is as high as all parts of the broken line.
    let bar = rows_of(&mut desk, left.clone(), RED);
    let parts = i32::try_from(bar.len()).unwrap() / line;
    assert!(parts >= 2 && bar.len() == usize::try_from(parts * line).unwrap());
    assert_eq!(bar[0], 4 + line);
    // The wedge has its middle where the third line ends.
    let wedge = rows_of(&mut desk, left.clone(), BLUE);
    assert_eq!((wedge.len(), wedge[4]), (9, 4 + (parts + 2) * line));
    // Of four lines the second is the second quarter of the strip at the right.
    let right = SCREEN.w() - 12..SCREEN.w() - 1;
    let height = SCREEN.h() - 2;
    let quarter = rows_of(&mut desk, right.clone(), RED);
    assert_eq!(
        (quarter[0], quarter.len()),
        (height / 4, usize::try_from(height / 2 - height / 4).unwrap())
    );
    // A press says which. One beside them all is one on the text, and one at the right nothing.
    let y = |rows: &[i32]| rows[rows.len() / 2] + 1;
    let press = |desk: &mut Desk, x: i32, y: i32| {
        let told = desk.event(Event::Pressed(Point::new(x, y), MouseButton::Left, PLAIN, 0));
        desk.event(Event::Released(Point::new(x, y), MouseButton::Left));
        told
    };
    assert_eq!(press(&mut desk, 5, y(&bar)), [Message::Beside(0)]);
    assert_eq!(press(&mut desk, 5, y(&wedge)), [Message::Beside(1)]);
    assert_eq!(press(&mut desk, SCREEN.w() - 5, y(&quarter)), [Message::Beside(0)]);
    assert_eq!(press(&mut desk, SCREEN.w() - 5, 3), []);
    assert_eq!(desk.view().selection(), 0..0);
    assert_eq!(press(&mut desk, 5, y(&wedge) + line - 3), [Moved]);
    // A letter under the pointer is the same one as without marks.
    desk.press(Point::new(12 + 4 + 15, 10), PLAIN, 5000);
    let own = plain.at(0, 15);
    plain.press(own, PLAIN, 5000);
    assert_eq!(desk.view().selection(), plain.view().selection());
    // Only the edge of a hollow one is drawn.
    let hollow = vec![mark(1..2, RED, true)];
    desk.change(|editor| editor.set_marks(&copy, hollow));
    assert_eq!(rows_of(&mut desk, 5..7, RED).len(), 4);
    // One beside a line of several pieces goes on over all of them.
    let long = Editor::new().with_text(&"word ".repeat(2000)).with_marks(Message::Beside);
    let mut desk = Desk::new(long);
    let copy = desk.view().shared().copy();
    desk.change(|editor| editor.set_marks(&copy, vec![mark(0..1, RED, false)]));
    desk.change(|editor| editor.select(8250..8250));
    let rows = rows_of(&mut desk, left, RED);
    assert_eq!(rows.len(), usize::try_from(height).unwrap());
}

#[test]
fn marks_that_come_late_go_where_their_lines_are_now() {
    let mut desk = Desk::new(Editor::new().with_text("a\nb\nc").with_marks(Message::Beside));
    let copy = desk.view().shared().copy();
    let mark = |lines| vec![LineMark { lines, color: RED, is_hollow: false }];
    // Two changes while somebody worked it out on a thread.
    desk.type_text("x\ny\n");
    let lines = |desk: &Desk| {
        desk.view().marks().iter().map(|m| (m.lines.start, m.lines.end)).collect::<Vec<_>>()
    };
    desk.change(|editor| editor.set_marks(&copy, mark(1..2)));
    assert_eq!(lines(&desk), [(3, 4)]);
    // They go on with the text, whoever changes it and before it is laid out again.
    let shared = desk.view().shared().clone();
    shared.change(vec![Edit { bytes: 0..2, text: String::new() }], None, None).unwrap();
    desk.change(|editor| editor.set_marks(&copy, mark(1..2)));
    assert_eq!(lines(&desk), [(2, 3)]);
    desk.held(Key::Char('z'), CTRL);
    assert_eq!(lines(&desk), [(3, 4)]);
    // More lines than there are, and a text that is no more.
    desk.change(|editor| editor.set_marks(&shared.copy(), mark(4..9)));
    assert_eq!(lines(&desk), [(4, 5)]);
    desk.change(|editor| editor.set_text("another"));
    assert_eq!(lines(&desk), []);
    desk.change(|editor| editor.set_marks(&copy, mark(1..2)));
    assert_eq!(lines(&desk), []);
}

#[test]
fn what_is_changed_while_it_is_shown_is_as_if_it_was_made_so() {
    let text =
        ["a line that is so long that it is broken in this view\n", &numbered(50, "\n")].concat();
    let large = TextSize::pixels(20);
    let made = |change: &dyn Fn(Notes) -> Notes| Desk::new(change(Editor::new().with_text(&text)));
    let mut desk = made(&|editor| editor);
    let first = desk.page();
    desk.change(|editor| editor.set_text_size(Some(large)));
    assert!(desk.page() == made(&|editor| editor.text_size(large)).page() && desk.page() != first);
    desk.change(|editor| editor.set_line_numbers(true));
    assert!(
        desk.page() == made(&|editor| editor.text_size(large).line_numbers()).page(),
        "numbers"
    );
    desk.change(|editor| editor.set_wrapping(false));
    let other = made(&|editor| editor.text_size(large).line_numbers().without_wrapping()).page();
    assert!(desk.page() == other, "to the side");
    desk.change(|editor| editor.set_text_size(None));
    desk.change(|editor| editor.set_line_numbers(false));
    desk.change(|editor| editor.set_wrapping(true));
    assert!(desk.page() == first, "as at the start");
    // The first line in sight stays the first, if no caret has to be seen.
    desk.change(|editor| editor.scroll_to_line(LinePoint { line: 30, fraction: 0.0 }));
    desk.change(|editor| editor.set_text_size(Some(large)));
    assert_eq!(desk.view().in_sight().0.line, 30);
    // And the caret stays to be seen if it was.
    let at = text.find("line 33").unwrap();
    desk.change(|editor| editor.set_text_size(None));
    desk.change(|editor| editor.select(at..at));
    desk.change(|editor| editor.set_text_size(Some(TextSize::pixels(40))));
    let (from, to) = desk.view().in_sight();
    assert!((from.line..=to.line).contains(&34), "{from:?} to {to:?}");
}

#[test]
fn a_place_is_known_by_line_and_column() {
    let text = EditorText::new("one\ncafe\u{301} ol\u{e9}\r\nend");
    let at = |byte: usize| (text.line_and_column(byte), text.copy().line_and_column(byte));
    let both = |place| (place, place);
    assert_eq!((at(0), at(3), at(4)), (both((0, 0)), both((0, 3)), both((1, 0))));
    assert_eq!(at(4 + 6), both((1, 4)), "an accent is no letter of its own");
    assert_eq!(at(usize::MAX), both((2, 3)));
}

fn spaces(count: u8) -> Indent {
    Indent::Spaces(std::num::NonZeroU8::new(count).unwrap_or(std::num::NonZeroU8::MIN))
}

#[test]
fn tab_goes_to_the_next_stop_and_backspace_to_the_one_before() {
    let mut desk = Desk::new(Editor::new().indents_with(spaces(4)));
    desk.type_text("abc");
    desk.key(Key::Tab);
    desk.key(Key::Tab);
    assert_eq!(desk.marked(), "abc     |");
    // Not among spaces behind something else.
    desk.key(Key::Backspace);
    assert_eq!(desk.marked(), "abc    |");
    desk.change(|editor| editor.set_text("\t"));
    desk.key(Key::End);
    desk.type_text("x");
    desk.key(Key::Tab);
    assert_eq!(desk.marked(), "\tx   |", "a tab goes to column 8");
    desk.change(|editor| editor.set_text(""));
    desk.type_text(" ");
    desk.key(Key::Tab);
    desk.key(Key::Tab);
    desk.type_text(" ");
    assert_eq!(desk.marked(), "         |");
    for left in [8, 4, 0, 0] {
        desk.key(Key::Backspace);
        assert_eq!(desk.text().len(), left);
    }
    // Within a line it takes the place of what is selected, as any letter.
    desk.change(|editor| editor.set_text("abcdef"));
    desk.change(|editor| editor.select(1..3));
    desk.key(Key::Tab);
    assert_eq!(desk.marked(), "a   |def");
    desk.change(|editor| editor.set_indent(Indent::Tab));
    desk.key(Key::Tab);
    assert_eq!(desk.marked(), "a   \t|def");
}

#[test]
fn whole_lines_go_in_and_out() {
    let text = "one\n  two\n\n\tthree\nfour";
    let mut desk = Desk::new(Editor::new().with_text(text).indents_with(spaces(4)));
    // From within the first to the start of the last, which is not selected then.
    desk.change(|editor| editor.select(1..18));
    assert_eq!(desk.key(Key::Tab), [Changed, Moved]);
    assert_eq!(desk.marked(), "    o[ne\n      two\n\n    \tthree\n]four");
    // One step takes it back, and does it again, with what was selected.
    desk.held(Key::Char('z'), CTRL);
    assert_eq!(desk.marked(), "o[ne\n  two\n\n\tthree\n]four");
    desk.held(Key::Char('z'), BOTH);
    assert_eq!(desk.marked(), "    o[ne\n      two\n\n    \tthree\n]four");
    desk.held(Key::Tab, SHIFT);
    assert_eq!(desk.marked(), "o[ne\n  two\n\n\tthree\n]four");
    // What is less than a step goes as well, and then nothing more does.
    desk.held(Key::Tab, SHIFT);
    assert_eq!(desk.marked(), "o[ne\ntwo\n\nthree\n]four");
    assert_eq!(desk.held(Key::Tab, SHIFT), []);
    // The line of the caret, wherever it is there.
    desk.change(|editor| editor.set_text("a\n      b"));
    desk.change(|editor| editor.select(4..4));
    desk.held(Key::Tab, SHIFT);
    assert_eq!(desk.marked(), "a\n|  b");
    // With tabs. A line selected from its start has the new tab in the selection.
    desk.change(|editor| editor.set_indent(Indent::Tab));
    desk.change(|editor| editor.set_text("a\nb\n"));
    desk.held(Key::Char('a'), CTRL);
    desk.key(Key::Tab);
    assert_eq!(desk.marked(), "[\ta\n\tb\n]");
    // No more than there may be, and nothing in what is for reading.
    let mut desk =
        Desk::new(Editor::new().with_text("a\nb").indents_with(Indent::Tab).max_bytes(4));
    desk.held(Key::Char('a'), CTRL);
    desk.key(Key::Tab);
    assert_eq!(desk.text(), "a\nb");
    let mut desk = Desk::new(Editor::new().with_text("a\nb").indents_with(Indent::Tab).read_only());
    desk.held(Key::Char('a'), CTRL);
    desk.key(Key::Tab);
    assert_eq!(desk.text(), "a\nb");
}

#[test]
fn very_many_lines_go_in_as_one_change() {
    let text = numbered(12_000, "\n");
    let mut desk = Desk::new(Editor::new().with_text(&text).indents_with(Indent::Tab));
    let number = desk.view().shared().number();
    desk.change(|editor| editor.select(0..text.len()));
    desk.key(Key::Tab);
    let now = desk.text();
    assert_eq!(now, text.replace("line", "\tline"));
    assert_eq!(desk.view().selection(), 0..now.len());
    assert_eq!(desk.view().shared().number(), number + 1);
    desk.held(Key::Char('z'), CTRL);
    assert_eq!((desk.text(), desk.view().selection()), (text.clone(), 0..text.len()));
}

#[test]
fn a_tab_is_as_wide_as_it_is_said_to_be() {
    let page =
        |text: &str, width: u8| Desk::new(Editor::new().with_text(text).tab_width(width)).page();
    assert!(page("\tx", 4) == page("    x", 4) && page("\tx", 4) != page("\tx", 8));
    let mut desk = Desk::with("\tx");
    desk.change(|editor| editor.set_tab_width(4));
    assert!(desk.page() == page("\tx", 4), "changed while it is shown");
}

/// Several carets in a plain string, as it should be. The last is the one that was made last.
#[derive(Clone, Debug, PartialEq)]
struct Model {
    text: String,
    carets: Vec<(usize, usize)>,
}

#[expect(
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    clippy::string_slice,
    reason = "a model of a small text of ASCII"
)]
impl Model {
    fn unite(&mut self) {
        let mut all: Vec<((usize, usize), bool)> =
            self.carets.iter().rev().enumerate().map(|(n, &caret)| (caret, n == 0)).collect();
        let bytes = |(a, b): (usize, usize)| (a.min(b), a.max(b));
        loop {
            all.sort_by_key(|(caret, _)| bytes(*caret));
            let over = all.windows(2).position(|two| {
                let (one, two) = (bytes(two[0].0), bytes(two[1].0));
                two.0 < one.1 || two.0 == one.1 && (one.0 == one.1 || two.0 == two.1)
            });
            let Some(at) = over else { break };
            let (one, two) = (all[at], all.remove(at + 1));
            let goes_back = |(anchor, caret): (usize, usize)| caret < anchor;
            let is_back = match (one.1, two.1) {
                (true, _) => goes_back(one.0),
                (_, true) => goes_back(two.0),
                _ => goes_back(one.0) && goes_back(two.0),
            };
            let (start, end) = (bytes(one.0).0, bytes(one.0).1.max(bytes(two.0).1));
            all[at] = (if is_back { (end, start) } else { (start, end) }, one.1 || two.1);
        }
        all.sort_by_key(|(_, is_own)| *is_own);
        self.carets = all.into_iter().map(|(caret, _)| caret).collect();
    }

    /// Puts texts in the place of what this says for each caret, in the order of the text.
    fn change(&mut self, what: impl Fn(&str, (usize, usize), usize) -> (usize, usize, String)) {
        let mut order: Vec<usize> = (0..self.carets.len()).collect();
        order.sort_by_key(|&n| self.carets[n].0.min(self.carets[n].1));
        let mut done: Vec<(usize, usize, String, Vec<usize>)> = Vec::new();
        for (number, n) in order.into_iter().enumerate() {
            let (start, end, new) = what(&self.text, self.carets[n], number);
            match done.last_mut() {
                Some(last) if start < last.1 => {
                    last.1 = last.1.max(end);
                    last.2.push_str(&new);
                    last.3.push(n);
                }
                _ => done.push((start, end, new, vec![n])),
            }
        }
        let (mut text, mut from) = (String::new(), 0);
        for (start, end, new, who) in done {
            text.push_str(&self.text[from..start]);
            text.push_str(&new);
            for n in who {
                self.carets[n] = (text.len(), text.len());
            }
            from = end;
        }
        text.push_str(&self.text[from..]);
        self.text = text;
        self.unite();
    }
}

#[derive(Clone, Debug)]
enum Many {
    Select(Vec<(prop::sample::Index, prop::sample::Index)>),
    Type(String),
    Key(Key, bool),
    Paste(String),
    Undo,
    Redo,
}

fn many() -> impl Strategy<Value = Many> {
    let key =
        prop::sample::select(vec![Key::Left, Key::Right, Key::Backspace, Key::Delete, Key::Enter]);
    let index = || any::<prop::sample::Index>();
    prop_oneof![
        3 => prop::collection::vec((index(), index()), 1..7).prop_map(Many::Select),
        3 => "[a-c ]{1,4}".prop_map(Many::Type),
        6 => (key, any::<bool>()).prop_map(|(key, held)| Many::Key(key, held)),
        2 => "[xy]{1,2}(\n[xy]{1,2}){0,4}\n?".prop_map(Many::Paste),
        3 => Just(Many::Undo),
        1 => Just(Many::Redo),
    ]
}

proptest! {
    /// Many carets do what one would do at each place, worked out on the text before the key. One step takes back what was done, with the carets.
    #[test]
    fn many_carets_are_one_at_each_place(
        start in "([a-c ]|\n){0,60}",
        acts in prop::collection::vec(many(), 1..25),
    ) {
        let mut desk = Desk::new(Editor::new().with_text(&start).without_wrapping().many_carets());
        let mut model = Model { text: start, carets: vec![(0, 0)] };
        let (mut done, mut undone): (Vec<Model>, Vec<Model>) = (Vec::new(), Vec::new());
        for act in acts {
            let range = |(a, b): (usize, usize)| (a.min(b), a.max(b));
            match act {
                Many::Select(all) => {
                    let place = |at: prop::sample::Index| at.index(model.text.len().saturating_add(1));
                    model.carets = all.into_iter().map(|(a, b)| (place(a), place(b))).collect();
                    let all: Vec<_> = model.carets.iter().map(|&(anchor, caret)| Selected { anchor, caret }).collect();
                    desk.change(|editor| editor.select_many(&all));
                    model.unite();
                }
                Many::Type(text) => {
                    desk.type_text(&text);
                    for letter in text.chars() {
                        done.push(model.clone());
                        model.change(|_, caret, _| (range(caret).0, range(caret).1, letter.into()));
                    }
                }
                Many::Key(Key::Enter, _) => {
                    desk.key(Key::Enter);
                    done.push(model.clone());
                    model.change(|_, caret, _| (range(caret).0, range(caret).1, "\n".into()));
                }
                Many::Key(key @ (Key::Backspace | Key::Delete), _) => {
                    desk.key(key);
                    done.push(model.clone());
                    model.change(|text, caret, _| {
                        let (start, end) = range(caret);
                        let is_back = key == Key::Backspace;
                        if start < end {
                            (start, end, String::new())
                        } else if is_back {
                            (start.saturating_sub(1), end, String::new())
                        } else {
                            (start, end.saturating_add(1).min(text.len()), String::new())
                        }
                    });
                }
                Many::Key(key, held) => {
                    desk.held(key, if held { SHIFT } else { PLAIN });
                    let length = model.text.len();
                    for caret in &mut model.carets {
                        let (start, end) = range(*caret);
                        let to = match (key == Key::Right, start < end && !held) {
                            (true, true) => end,
                            (false, true) => start,
                            (true, false) => caret.1.saturating_add(1).min(length),
                            (false, false) => caret.1.saturating_sub(1),
                        };
                        *caret = (if held { caret.0 } else { to }, to);
                    }
                    model.unite();
                }
                Many::Paste(text) => {
                    desk.paste(&text);
                    done.push(model.clone());
                    let lines: Vec<&str> = text.lines().collect();
                    let is_each = lines.len() == model.carets.len() && lines.len() > 1;
                    model.change(|_, caret, number| {
                        let new = if is_each { lines[number] } else { &text };
                        (range(caret).0, range(caret).1, new.to_owned())
                    });
                }
                Many::Undo => {
                    desk.held(Key::Char('z'), CTRL);
                    let text = desk.text();
                    if text != model.text {
                        // To one of the texts that there were, with the carets that it had.
                        undone.push(model.clone());
                        model = loop {
                            let Some(was) = done.pop() else { panic!("never was: {text:?}") };
                            if was.text == text { break was }
                        };
                    } else if !desk.view().can_undo() {
                        done.clear();
                    }
                    model.carets = desk.view().selections().iter().map(|one| (one.anchor, one.caret)).collect();
                    let own = desk.view().selection();
                    model.carets.sort_by_key(|&caret| range(caret) == (own.start, own.end));
                }
                Many::Redo => {
                    desk.held(Key::Char('z'), BOTH);
                    let text = desk.text();
                    if text != model.text {
                        prop_assert_eq!(&undone.pop().unwrap().text, &text);
                        done.push(model.clone());
                    }
                    model.text = text;
                    model.carets = desk.view().selections().iter().map(|one| (one.anchor, one.caret)).collect();
                    let own = desk.view().selection();
                    model.carets.sort_by_key(|&caret| range(caret) == (own.start, own.end));
                }
            }
            prop_assert_eq!(&desk.text(), &model.text);
            let mut all = model.carets.clone();
            all.sort_by_key(|&caret| range(caret));
            let own: Vec<_> = desk.view().selections().iter().map(|one| (one.anchor, one.caret)).collect();
            prop_assert_eq!(own, all);
            let last = range(model.carets[model.carets.len().saturating_sub(1)]);
            prop_assert_eq!(desk.view().selection(), last.0..last.1);
            let parts = desk.paint();
            prop_assert!(parts == desk.picture(), "a part of a picture is not that of the whole");
            desk.paint();
        }
    }
}

/// The text with a bar at each caret, and what is selected in brackets.
fn marked_all(desk: &Desk) -> String {
    let mut text = desk.text();
    for one in desk.view().selections().into_iter().rev() {
        let bytes = one.bytes();
        if bytes.is_empty() {
            text.insert(bytes.start, '|');
        } else {
            text.insert(bytes.end, ']');
            text.insert(bytes.start, '[');
        }
    }
    text
}

fn many_of(text: &str) -> Desk {
    Desk::new(Editor::new().with_text(text).without_wrapping().many_carets())
}

fn drag(desk: &mut Desk, button: MouseButton, held: Modifiers, from: Point, to: Point) {
    desk.event(Event::Pressed(from, button, held, 0));
    desk.event(Event::PointerMoved(to));
    desk.event(Event::Released(to, button));
}

#[test]
fn the_mouse_makes_carets_and_columns() {
    let text = "abcdef\nab\nabcdef\nabcdef";
    let mut desk = many_of(text);
    // In a font of one width all letters are as wide.
    let (a, d) = (desk.at(0, 0), desk.at(2, 22));
    desk.press(a, PLAIN, 0);
    desk.press(d, CTRL, 5000);
    let two = desk.view().selections();
    assert_eq!(two.len(), 2);
    desk.type_text("x");
    assert_eq!(desk.text().matches('x').count(), 2);
    desk.held(Key::Char('z'), CTRL);
    assert_eq!((desk.text().as_str(), desk.view().selections()), (text, two));
    // A press without Ctrl, or Escape, leaves one. Without a second one Escape is the window's.
    assert_eq!(desk.key(Key::Escape), [Moved]);
    assert_eq!(desk.view().selections().len(), 1);
    assert_eq!(desk.key(Key::Escape), [Message::Key(Key::Escape)]);
    desk.press(a, CTRL, 10_000);
    desk.press(a, PLAIN, 15_000);
    assert_eq!(marked_all(&desk), "|abcdef\nab\nabcdef\nabcdef");
    // With Ctrl held a drag selects one more.
    let (from, to) = (desk.at(2, 0), desk.at(2, 500));
    drag(&mut desk, MouseButton::Left, CTRL, from, to);
    assert_eq!(marked_all(&desk), "|abcdef\nab\n[abcdef]\nabcdef");
    // A column. The line that does not go so far is left out, unless none does.
    let (from, to) = (desk.at(0, 22), desk.at(3, 500));
    for (button, held) in [(MouseButton::Middle, PLAIN), (MouseButton::Right, SHIFT)] {
        desk.press(a, PLAIN, 20_000);
        drag(&mut desk, button, held, from, to);
        assert_eq!(marked_all(&desk), "abc[def]\nab\nabc[def]\nabc[def]");
        assert!(desk.clipboard(Selection::Clipboard).1.is_empty(), "the middle one pastes nothing");
    }
    let to = desk.at(3, 22);
    drag(&mut desk, MouseButton::Middle, PLAIN, from, to);
    assert_eq!(marked_all(&desk), "abc|def\nab|\nabc|def\nabc|def");
    // From below and from the right it is the same, with the last caret above.
    drag(&mut desk, MouseButton::Middle, PLAIN, to, a);
    assert_eq!(marked_all(&desk), "[abc]def\n[ab]\n[abc]def\n[abc]def");
    assert_eq!(desk.view().selection(), 0..3);
    // Let go where it was, the middle one pastes there.
    desk.clipboard(Selection::Primary);
    desk.event(Event::Pressed(a, MouseButton::Middle, PLAIN, 0));
    assert!(desk.clipboard(Selection::Primary).1.is_empty(), "not before it is let go");
    desk.event(Event::Released(a, MouseButton::Middle));
    assert_eq!(desk.clipboard(Selection::Primary).1.len(), 1);
    assert_eq!(desk.view().selections().len(), 1);
    // An editor that has not been told so has one caret.
    let mut desk = Desk::with(text);
    desk.press(a, PLAIN, 0);
    desk.press(d, CTRL, 5000);
    desk.held(Key::Down, Modifiers { alt: true, ..SHIFT });
    assert_eq!(desk.view().selections().len(), 1);
}

#[test]
fn carets_go_above_and_below_and_up_and_down_with_a_column_each() {
    let mut desk = many_of("abcd\na\nabcd\nabcd");
    let alt = Modifiers { alt: true, ..SHIFT };
    desk.change(|editor| editor.select(3..3));
    desk.held(Key::Down, alt);
    desk.held(Key::Down, alt);
    assert_eq!(marked_all(&desk), "abc|d\na|\nabc|d\nabcd", "the third is below the first");
    assert_eq!(desk.view().selection(), 10..10, "the last one made");
    desk.type_text("x");
    assert_eq!(desk.text(), "abcxd\nax\nabcxd\nabcd");
    let two = [Selected { anchor: 4, caret: 4 }, Selected { anchor: 10, caret: 10 }];
    desk.change(|editor| editor.select_many(&two));
    desk.key(Key::Down);
    desk.key(Key::Down);
    assert_eq!(
        marked_all(&desk),
        "abcxd\nax\nabcx|d\nabcd|",
        "over the short line to its own column"
    );
}

#[test]
fn each_caret_copies_and_pastes_its_own() {
    let mut desk = many_of("one two\nthree\nfour");
    let select = |desk: &mut Desk, all: &[(usize, usize)]| {
        let all: Vec<_> = all.iter().map(|&(anchor, caret)| Selected { anchor, caret }).collect();
        desk.change(|editor| editor.select_many(&all));
    };
    // One that has nothing selected copies its line.
    select(&mut desk, &[(0, 3), (9, 9)]);
    desk.held(Key::Char('c'), CTRL);
    let (copied, _) = desk.clipboard(Selection::Clipboard);
    assert_eq!(copied, ["one\nthree"]);
    select(&mut desk, &[(7, 7), (18, 18)]);
    desk.paste(&copied[0]);
    assert_eq!(desk.text(), "one twoone\nthree\nfourthree");
    // A text that is no line for each goes to each.
    desk.paste("a\nb\nc");
    assert_eq!(desk.text(), "one twoonea\nb\nc\nthree\nfourthreea\nb\nc");
    // Cut, a line goes with its end.
    desk.change(|editor| editor.set_text("one\ntwo\nthree"));
    select(&mut desk, &[(1, 1), (9, 9)]);
    desk.held(Key::Char('x'), CTRL);
    assert_eq!(marked_all(&desk), "|two|");
    // What several have selected goes to the middle button as lines.
    desk.change(|editor| editor.set_text("ab ab"));
    select(&mut desk, &[(1, 1), (4, 4)]);
    desk.clipboard(Selection::Primary);
    desk.held(Key::Right, SHIFT);
    assert_eq!(desk.clipboard(Selection::Primary).0, ["b\nb"]);
}

#[test]
fn tab_and_an_input_method_type_at_each_caret() {
    let editor = Editor::new().with_text("a\nabc\nd").indents_with(spaces(4)).many_carets();
    let mut desk = Desk::new(editor);
    let at = |place: usize| Selected { anchor: place, caret: place };
    // Two on one line: the second goes to the stop from where the first has moved it.
    desk.change(|editor| editor.select_many(&[at(1), at(3), at(4)]));
    desk.key(Key::Tab);
    assert_eq!(marked_all(&desk), "a   |\na   |b   |c\nd");
    desk.held(Key::Char('z'), CTRL);
    // As soon as one goes over several lines, all lines go in, each once.
    desk.change(|editor| editor.select_many(&[Selected { anchor: 0, caret: 3 }, at(4), at(7)]));
    desk.key(Key::Tab);
    assert_eq!(marked_all(&desk), "[    a\n    a]b|c\n    d|");
    desk.held(Key::Tab, SHIFT);
    assert_eq!(marked_all(&desk), "[a\na]b|c\nd|");
    // What is being written is seen at the last one, and is typed at each.
    desk.change(|editor| editor.select_many(&[at(1), at(7)]));
    desk.ui.write(Written::Composing(Composed::new("\u{4e2d}", 3, 0..3, false)));
    assert_eq!(desk.text(), "a\nabc\nd");
    desk.ui.write(Written::Text("\u{4e2d}".into()));
    assert_eq!(desk.text(), "a\u{4e2d}\nabc\nd\u{4e2d}");
    // Too much for one is too much for all.
    let mut desk = Desk::new(Editor::new().with_text("ab").max_bytes(3).many_carets());
    desk.change(|editor| editor.select_many(&[at(0), at(2)]));
    desk.type_text("x");
    assert_eq!(desk.text(), "ab");
}

#[test]
fn carets_go_to_another_window_with_the_text() {
    let mut old = many_of("one\ntwo");
    let at = |place: usize| Selected { anchor: place, caret: place };
    old.change(|editor| editor.select_many(&[at(1), at(5)]));
    let (text, place) = (old.view().shared().clone(), old.view().place());
    let mut new = Desk::new(Editor::showing(&text).many_carets().at(place));
    // The other window types before it goes.
    old.type_text("x");
    new.ui.layout(SCREEN);
    assert_eq!(marked_all(&new), "o|xne\nt|xwo", "what comes at a place of another is after it");
}

#[test]
fn a_block_stands_between_two_lines_and_is_no_part_of_the_text() {
    let make = |text: &str| {
        Desk::new(Editor::new().with_text(text).line_numbers().with_block(Message::InBlock))
    };
    let mut desk = make("one\ntwo\nthree\nfour");
    let line = desk.line();
    let first = desk.page();
    let length = desk.view().scroll().length;
    let copy = desk.view().shared().copy();
    let block = TextBlock::new(2, "it was\nother").button("Back").button("Copy");
    desk.change(|editor| editor.set_block(&copy, Some(block)));
    let height = i32::try_from(desk.view().scroll().length - length).unwrap();
    assert!(height > 3 * line && height < 5 * line, "{height}");
    assert_eq!((desk.text(), desk.view().lines()), (copy.to_string(), 4));
    // The caret goes past it, and the lines below it are where they are seen.
    desk.change(|editor| editor.select(5..5));
    desk.key(Key::Down);
    assert_eq!(desk.marked(), "one\ntwo\nt|hree\nfour");
    let gutter = 3 * 7 + 8;
    desk.press(Point::new(1 + gutter + 5, 1 + 4 + 2 * line + height + line / 2), PLAIN, 0);
    assert_eq!(desk.marked(), "one\ntwo\n|three\nfour");
    // Its buttons: only if the pointer is still there when it is let go.
    let top = 1 + 4 + 2 * line - i32::try_from(desk.view().scroll().position).unwrap();
    let (button, text) = (Point::new(gutter + 15, top + 12), |x, n| {
        Point::new(gutter + x, top + height - 8 - line * n + line / 2)
    });
    desk.ui.take_messages().clear();
    desk.event(Event::Pressed(button, MouseButton::Left, PLAIN, 5000));
    assert_eq!(desk.event(Event::Released(button, MouseButton::Left)), [Message::InBlock(0)]);
    desk.event(Event::Pressed(button, MouseButton::Left, PLAIN, 10_000));
    desk.event(Event::PointerMoved(text(5, 1)));
    assert_eq!(desk.event(Event::Released(text(5, 1), MouseButton::Left)), []);
    // Its text is selected and copied, and the caret stays where it was.
    desk.press(Point::new(10, text(0, 1).y), PLAIN, 15_000);
    drag(&mut desk, MouseButton::Left, PLAIN, text(2, 2), text(150, 1));
    desk.held(Key::Char('c'), CTRL);
    assert_eq!(desk.clipboard(Selection::Clipboard).0, ["it was\nother"]);
    assert_eq!(desk.marked(), "one\ntwo\n|three\nfour");
    let parts = desk.paint();
    assert!(parts == desk.picture(), "what is selected in it");
    desk.press(Point::new(gutter + 15, 10), PLAIN, 20_000);
    let parts = desk.paint();
    assert!(parts == desk.picture(), "what was selected in it is no more");
    // It goes with its line, and with the text that it was made for.
    desk.change(|editor| editor.select(0..0));
    desk.type_text("new\n");
    assert_eq!(desk.view().block().map(|(_, line)| line), Some(3));
    let late = TextBlock::new(4, "after all");
    desk.change(|editor| editor.set_block(&copy, Some(late)));
    assert_eq!(desk.view().block().map(|(_, line)| line), Some(5));
    // Gone, all is as it was.
    desk.held(Key::Char('z'), CTRL);
    desk.held(Key::Char('z'), CTRL);
    desk.change(|editor| editor.set_block(&copy, None));
    desk.change(|editor| editor.select(0..0));
    assert_eq!((desk.view().block(), desk.view().scroll().length), (None, length));
    assert!(desk.page() == first, "gone");
    // One that is out of sight is brought there.
    let mut desk = make(&numbered(100, "\n"));
    let copy = desk.view().shared().copy();
    desk.change(|editor| editor.set_block(&copy, Some(TextBlock::new(50, "x\ny"))));
    let (from, to) = desk.view().in_sight();
    assert!(from.line < 50 && to.line >= 49, "{from:?} to {to:?}");
    let place = desk.view().scroll().position;
    desk.change(|editor| editor.set_block(&copy, Some(TextBlock::new(50, "x\nz"))));
    assert_eq!(desk.view().scroll().position, place, "it is there already");
}

/// Each is looked for in what the editor shows, as a widget of its own is drawn.
#[test]
fn a_button_of_a_block_looks_as_all_others_do() {
    let theirs = |is_held: bool, is_enabled: bool| {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        let row = ui.add(ui.root(), Row::new()).unwrap();
        let button = ui.add(row, Button::new("Back", Changed).compact()).unwrap();
        ui.set_enabled(button, is_enabled).unwrap();
        ui.layout(SCREEN);
        let rect = ui.rect(button).unwrap();
        if is_held {
            let at = Point::new(rect.center(0), rect.middle(0));
            ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
        }
        let mut canvas = Canvas::new(SCREEN).unwrap();
        ui.paint(&mut canvas);
        (rect, canvas)
    };
    let mut desk =
        Desk::new(Editor::new().with_text("one\ntwo").line_numbers().with_block(Message::InBlock));
    let line = desk.line();
    let length = desk.view().scroll().length;
    let copy = desk.view().shared().copy();
    // Without a text there is no empty line below the buttons.
    desk.change(|editor| editor.set_block(&copy, Some(TextBlock::new(1, "").button("Back"))));
    let (rect, up) = theirs(false, true);
    let height = i32::try_from(desk.view().scroll().length - length).unwrap();
    assert!(height > rect.h() && height < rect.h() + line, "{height}");
    let pixels = |canvas: &Canvas, from: Point| -> Vec<_> {
        let across = move |y| (0..rect.w()).map(move |x| (from.x + x, from.y + y));
        (0..rect.h()).flat_map(across).map(|(x, y)| canvas.pixel(x, y)).collect()
    };
    let corner = Point::new(rect.x(), rect.y());
    let up = pixels(&up, corner);
    desk.paint();
    let place = (0..SCREEN.h())
        .flat_map(|y| (0..SCREEN.w()).map(move |x| Point::new(x, y)))
        .find(|&at| pixels(&desk.canvas, at) == up)
        .expect("one that is up");
    let on_it = Point::new(place.x + rect.w() / 2, place.y + rect.h() / 2);
    desk.event(Event::Pressed(on_it, MouseButton::Left, PLAIN, 5000));
    desk.paint();
    let held = pixels(&theirs(true, true).1, corner);
    assert!(pixels(&desk.canvas, place) == held, "one that is held");
    desk.event(Event::Released(on_it, MouseButton::Left));
    desk.ui.set_enabled(desk.editor, false).unwrap();
    desk.paint();
    let off = pixels(&theirs(false, false).1, corner);
    assert!(pixels(&desk.canvas, place) == off, "one that cannot be pressed");
}

/// It would take 200 MB each before it was found to be too much.
#[test]
fn what_is_too_much_for_many_is_not_put_together() {
    let long = "x".repeat(100_000);
    let mut desk = Desk::new(Editor::new().with_text(&long).max_bytes(150_000).many_carets());
    let all: Vec<_> = (0..2000).map(|at| Selected { anchor: at, caret: at }).collect();
    desk.change(|editor| editor.select_many(&all));
    desk.held(Key::Char('c'), CTRL);
    assert_eq!((desk.clipboard(Selection::Clipboard).0, desk.ui.take_bell()), (vec![], true));
    desk.paste(&long);
    assert_eq!((desk.text() == long, desk.ui.take_bell()), (true, true));
    assert_eq!(desk.view().selections().len(), 2000);
    // All of the text can be copied, however much there may be.
    desk.change(|editor| editor.select_many(&all[..1]));
    desk.held(Key::Char('a'), CTRL);
    desk.held(Key::Char('c'), CTRL);
    assert_eq!(desk.clipboard(Selection::Clipboard).0, [long]);
}

#[test]
fn what_is_done_elsewhere_than_at_the_caret_is_drawn() {
    // As many lines as before, all of them others, and the caret is moved in between.
    let mut desk = Desk::with("a\n\na");
    desk.change(|editor| editor.select(0..4));
    desk.paste("x\ny\nz");
    desk.held(Key::Char('z'), CTRL);
    desk.key(Key::Right);
    desk.paint();
    desk.held(Key::Char('z'), BOTH);
    let parts = desk.paint();
    assert!(parts == desk.picture(), "all of what was done again");
    // The same length, and another letter.
    let mut desk = Desk::with("a");
    desk.change(|editor| editor.select(0..1));
    desk.paste("x");
    desk.held(Key::Char('z'), CTRL);
    desk.key(Key::Left);
    desk.paint();
    desk.held(Key::Char('z'), BOTH);
    let parts = desk.paint();
    assert!(parts == desk.picture(), "another letter in the place of one");
    // The start of a line of several pieces, seen above the caret.
    let long = ["    ", &"word ".repeat(2000)].concat();
    let editor = Editor::new().with_text(&long).without_wrapping();
    let mut desk = Desk::new(editor.indents_with(spaces(4)));
    desk.change(|editor| editor.select(8210..8210));
    // The first key also shows where the keyboard is, and draws all for that.
    desk.key(Key::Left);
    desk.paint();
    desk.held(Key::Tab, SHIFT);
    let parts = desk.paint();
    assert!(parts == desk.picture(), "a line taken out");
}

#[test]
fn all_that_is_found_can_have_a_caret() {
    let mut desk = many_of("one two\nOne, once");
    assert_eq!(desk.view().found_all(), []);
    desk.change(|editor| editor.look_for(Some(Find::new("one"))));
    let all = desk.view().found_all();
    assert_eq!(all, [0..3, 8..11]);
    let all: Vec<_> =
        all.into_iter().map(|range| Selected { anchor: range.start, caret: range.end }).collect();
    desk.change(|editor| editor.select_many(&all));
    assert_eq!(marked_all(&desk), "[one] two\n[One], once");
    let many = "a ".repeat(Notes::MOST_COUNTED + 5);
    desk.change(|editor| editor.set_text(&many));
    desk.change(|editor| editor.look_for(Some(Find::new("a"))));
    assert_eq!(desk.view().found_all().len(), Notes::MOST_COUNTED);
}
