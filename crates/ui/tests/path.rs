//! The path bar, driven without a window system.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Action, Button, Canvas, DragOver, Event, FontFiles, Fonts, Got, Icon, Id, Key, Menu, MenuItem,
    Modifiers, MouseButton, PathBar, Point, Rect, Size, TEXT, Taking, TextSize, Ui, Verdict,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const WIDE: Size = Size::new(600, 200);
const NARROW: Size = Size::new(150, 200);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Go(u32),
    Menu(u32, Rect),
    Dropped(u32, Got),
}

/// A path of five, of which one is shown.
struct Desk {
    ui: Ui<Message>,
    path: Id<PathBar<u32, Message>>,
    canvas: Canvas,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(size: Size, current: usize) -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut ui = Ui::new(fonts).unwrap();
        // The third takes nothing.
        let judge = |value: &u32, _: &DragOver| {
            if *value == 2 { Verdict::No } else { Verdict::Yes(Action::Copy) }
        };
        let path = PathBar::new()
            .on_choose(|value: &u32| Message::Go(*value))
            .on_menu(|value, part| Message::Menu(*value, part))
            .takes(judge, |value, _| {
                let value = *value;
                Taking::read(&[TEXT], move |got| Message::Dropped(value, got))
            });
        let path = ui.add_view(ui.root(), path, Size::new(100, 0)).unwrap();
        let names = ["ws: me", "one", "two", "three", "four"].map(str::to_owned);
        ui.update_view(path, |path| path.show(names.into_iter().zip(0..).collect(), current))
            .unwrap();
        ui.layout(size);
        Self { ui, path, canvas: Canvas::new(size).unwrap() }
    }

    fn labels(&self) -> String {
        self.ui.view(self.path).unwrap().labels().join("|")
    }

    /// The middle of a button, in the window.
    fn middle(&self, label: &str) -> Point {
        let edge = i32::from(CLASSIC.bevel);
        let bar = self.ui.rect(self.path).unwrap();
        let part = self.ui.view(self.path).unwrap().place_of(label).unwrap();
        let part = part.moved(bar.x() + edge, bar.y() + edge);
        Point::new(part.center(0), part.middle(0))
    }

    fn click(&mut self, label: &str, button: MouseButton) -> Vec<Message> {
        let at = self.middle(label);
        self.ui.event(Event::Pressed(at, button, PLAIN, 0));
        self.ui.event(Event::Released(at, button));
        self.ui.take_messages()
    }

    fn key(&mut self, key: Key) -> Vec<Message> {
        self.ui.event(Event::Key(key, PLAIN));
        self.ui.take_messages()
    }

    /// Whether a button looks as if a drop would go there.
    fn is_lit(&mut self, label: &str) -> bool {
        let at = self.middle(label);
        self.ui.paint(&mut self.canvas);
        let part = self.ui.view(self.path).unwrap().place_of(label).unwrap();
        self.canvas.pixel(at.x, at.y - part.h() / 2 + 3) == Some(CLASSIC.drop_target)
    }
}

fn over(at: Point) -> DragOver {
    let actions = vec![Action::Copy];
    DragOver { at, formats: vec![TEXT.into()], actions, asked: Action::Copy }
}

#[test]
fn a_click_says_the_value_and_the_right_button_asks_for_a_menu() {
    let mut desk = Desk::new(WIDE, 2);
    assert_eq!(desk.labels(), "ws: me|one|[two]|three|four");
    assert_eq!(desk.click("one", MouseButton::Left), [Message::Go(1)]);
    assert_eq!(desk.click("four", MouseButton::Left), [Message::Go(4)]);
    let part = desk.ui.view(desk.path).unwrap().place_of("three").unwrap();
    assert_eq!(desk.click("three", MouseButton::Right), [Message::Menu(3, part)]);
    let menu = Menu::new().item(MenuItem::new("Open", Message::Go(9)));
    desk.ui.open_menu_by(desk.path, Some(part), menu).unwrap();
    assert_eq!(desk.ui.popups().len(), 1);
}

#[test]
fn the_keyboard_goes_along_it() {
    let mut desk = Desk::new(WIDE, 2);
    desk.ui.focus(desk.path).unwrap();
    assert_eq!(desk.key(Key::Enter), [Message::Go(2)]);
    desk.key(Key::Right);
    assert_eq!(desk.key(Key::Char(' ')), [Message::Go(3)]);
    let part = desk.ui.view(desk.path).unwrap().place_of("three").unwrap();
    assert_eq!(desk.key(Key::Menu), [Message::Menu(3, part)]);
    for _ in 0..9 {
        desk.key(Key::Left);
    }
    assert_eq!(desk.key(Key::Enter), [Message::Go(0)]);
}

#[test]
fn what_has_no_room_is_in_a_menu_at_either_end() {
    let mut desk = Desk::new(NARROW, 2);
    assert_eq!(desk.labels(), "\u{2026}|one|[two]|\u{2026}");
    assert_eq!(desk.click("\u{2026}", MouseButton::Right), [], "it is no part of the path");
    assert_eq!(desk.click("\u{2026}", MouseButton::Left), []);
    let popups = desk.ui.popups();
    let bar = desk.ui.rect(desk.path).unwrap();
    assert_eq!(popups.len(), 1);
    assert!(popups[0].anchor.x() <= bar.x() + 3 && popups[0].anchor.w() < 40, "{popups:?}");
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), [Message::Go(0)]);
    let mut desk = Desk::new(NARROW, 0);
    assert!(desk.labels().starts_with("[ws: me]|") && desk.labels().ends_with("|\u{2026}"));
    desk.click("\u{2026}", MouseButton::Left);
    desk.key(Key::Up);
    assert_eq!(desk.key(Key::Enter), [Message::Go(4)]);
}

#[test]
fn only_a_part_that_takes_it_is_lit_under_a_drag() {
    let mut desk = Desk::new(WIDE, 0);
    let (one, two) = (desk.middle("one"), desk.middle("two"));
    assert_eq!(desk.ui.drag_over(over(one)), Some(Action::Copy));
    assert!(desk.is_lit("one") && !desk.is_lit("two"));
    assert_eq!(desk.ui.drag_over(over(two)), None);
    assert!(!desk.is_lit("one") && !desk.is_lit("two"));
    assert!(desk.ui.dropped(&over(two)).is_none());
    // Beside the last there is nothing.
    assert_eq!(desk.ui.drag_over(over(Point::new(590, two.y))), None);
    let (number, _) = desk.ui.dropped(&over(one)).unwrap();
    assert!(!desk.is_lit("one"), "it is over");
    let got = Got::Data { format: TEXT.into(), bytes: b"x".to_vec() };
    desk.ui.clipboard_answer(number, got.clone());
    assert_eq!(desk.ui.take_messages(), [Message::Dropped(1, got)]);
    // What has no room is not dropped on by mistake.
    let mut desk = Desk::new(NARROW, 2);
    let more = desk.middle("\u{2026}");
    assert_eq!(desk.ui.drag_over(over(more)), None);
}

#[test]
fn it_is_as_high_as_its_text_needs() {
    let mut desk = Desk::new(WIDE, 0);
    let alone = desk.ui.natural_size().h();
    desk.ui.set_visible(desk.path, false).unwrap();
    desk.ui.add(desk.ui.root(), Button::new("one", Message::Go(1))).unwrap();
    assert_eq!(alone, desk.ui.natural_size().h(), "as a button");
}

#[test]
fn nothing_to_show_is_no_trouble() {
    let mut desk = Desk::new(WIDE, 0);
    desk.ui.update_view(desk.path, |path| path.show(Vec::new(), 7)).unwrap();
    desk.ui.layout(WIDE);
    desk.ui.focus(desk.path).unwrap();
    assert_eq!(desk.labels(), "");
    assert_eq!(desk.key(Key::Enter), []);
    assert_eq!(desk.key(Key::Menu), []);
}

#[test]
fn a_part_may_have_an_icon_beside_its_label_or_alone() {
    let mut desk = Desk::new(WIDE, 1);
    let plain = desk.ui.view(desk.path).unwrap().place_of("ws: me").unwrap().w();
    let mut width = |is_alone: bool| {
        let path = PathBar::new()
            .on_choose(|value: &u32| Message::Go(*value))
            .icons(|value| (*value == 0).then_some(Icon::Home));
        desk.ui.remove(desk.path).unwrap();
        let path = if is_alone { path.icons_alone() } else { path };
        desk.path = desk.ui.add_view(desk.ui.root(), path, Size::new(100, 0)).unwrap();
        let crumbs = ["ws: me", "one", "two"].map(str::to_owned).into_iter().zip(0..).collect();
        desk.ui.update_view(desk.path, |path| path.show(crumbs, 1)).unwrap();
        desk.ui.layout(WIDE);
        assert_eq!(desk.labels(), "ws: me|[one]|two", "it is called what it stands for");
        assert_eq!(desk.click("ws: me", MouseButton::Left), [Message::Go(0)]);
        desk.ui.view(desk.path).unwrap().place_of("ws: me").unwrap().w()
    };
    assert_eq!(width(false) - plain, 16 + i32::from(CLASSIC.spacing));
    let around = 2 * i32::from(CLASSIC.padding + CLASSIC.bevel);
    assert_eq!(width(true), 16 + around);
    // Whoever rests on the icon is told its name.
    let at = desk.middle("ws: me");
    desk.ui.event(Event::PointerMoved(at));
    desk.ui.advance(std::time::Duration::from_secs(1));
    assert_eq!(desk.ui.popups().len(), 1);
    // Without room it is in the menu, where it has its label.
    desk.ui.layout(Size::new(75, 200));
    assert!(desk.labels().starts_with('\u{2026}'), "{}", desk.labels());
    desk.click("\u{2026}", MouseButton::Left);
    assert!(desk.ui.popups().iter().any(|popup| popup.size.w() > 40));
}
