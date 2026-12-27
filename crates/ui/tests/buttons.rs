//! Pictures in buttons, menus on widgets that are no view, and the desktop's settings, driven
//! without a window.

use std::sync::Arc;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    App, Button, Canvas, Color, Column, Context, Desktop, Entry, Event, FontFiles, Fonts, Icon, Id,
    Image, Key, Label, Measure, Menu, MenuItem, Modifiers, MouseButton, Painter, Point, Pointer,
    Program, Rect, Response, Row, Size, TextSize, Toggle, Ui, UiError, View, ViewEvent, WindowId,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SCREEN: Size = Size::new(300, 200);
const RED: Color = Color::rgb(255, 0, 0);

struct Desk {
    ui: Ui<&'static str>,
    canvas: Canvas,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
fn fonts() -> Fonts {
    Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()
}

/// A red square.
#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
fn red(side: i32) -> Arc<Image> {
    let count = usize::try_from(side.saturating_mul(side)).unwrap();
    Arc::new(Image::new(Size::new(side, side), vec![[255, 0, 0, 255]; count]).unwrap())
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        Self { ui: Ui::new(fonts()).unwrap(), canvas: Canvas::new(SCREEN).unwrap() }
    }

    fn rect<W>(&mut self, id: Id<W>) -> Rect {
        self.ui.layout(SCREEN);
        self.ui.paint(&mut self.canvas);
        self.ui.rect(id).unwrap()
    }

    /// Where red is.
    fn red(&self) -> Rect {
        let mut found = Rect::default();
        for (x, y) in (0..SCREEN.h()).flat_map(|y| (0..SCREEN.w()).map(move |x| (x, y))) {
            if self.canvas.pixel(x, y) == Some(RED) {
                found = found.union(Rect::new(x, y, 1, 1));
            }
        }
        found
    }

    /// Presses the right button in the middle of a widget.
    fn right<W>(&mut self, id: Id<W>) -> Vec<&'static str> {
        let rect = self.rect(id);
        let at = Point::new(rect.center(0), rect.middle(0));
        self.ui.event(Event::Pressed(at, MouseButton::Right, PLAIN, 0));
        self.ui.event(Event::Released(at, MouseButton::Right));
        self.ui.take_messages()
    }
}

#[test]
fn a_button_has_a_picture_before_its_text_or_alone() {
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    let text = desk.ui.add(row, Button::new("Home", "")).unwrap();
    let both = desk.ui.add(row, Button::new("Home", "").icon(red(16))).unwrap();
    let column = desk.ui.add(desk.ui.root(), Column::new()).unwrap();
    let row = desk.ui.add(column, Row::new()).unwrap();
    let alone = desk.ui.add(row, Button::new("", "")).unwrap();
    let (width, rect) = (desk.rect(text).w(), desk.rect(both));
    assert_eq!(rect.w(), width + 16 + 6);
    assert_eq!(rect.h(), 28, "one more than for a line of text");
    assert_eq!(desk.red(), Rect::new(rect.x() + 6, rect.y() + 6, 16, 16));
    desk.ui.set_icon(both, None).unwrap();
    assert_eq!(desk.rect(both).size(), Size::new(width, 27));
    assert_eq!(desk.red(), Rect::default());
    desk.ui.set_icon(alone, Some(red(20))).unwrap();
    let rect = desk.rect(alone);
    assert_eq!(rect.size(), Size::new(32, 32));
    assert_eq!(desk.red(), Rect::new(rect.x() + 6, rect.y() + 6, 20, 20));
    desk.ui.set_enabled(alone, false).unwrap();
    desk.rect(alone);
    assert_eq!(desk.red(), Rect::default(), "faded");
}

#[test]
fn an_icon_has_the_ink_of_the_button_it_is_on() {
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    let play = desk.ui.add(row, Button::new("", "").icon(Icon::Play)).unwrap();
    let sound = desk.ui.add(row, Toggle::button("").icon(Icon::Sound)).unwrap();
    let rect = desk.rect(play);
    assert_eq!(rect.size(), Size::new(28, 28), "16 of its own");
    // Within the triangle, and between the bars of the other sign.
    let middle = |desk: &mut Desk| {
        desk.rect(play);
        desk.canvas.pixel(rect.x() + 6 + 8, rect.y() + 6 + 8)
    };
    assert_eq!(middle(&mut desk), Some(CLASSIC.text));
    desk.ui.set_enabled(play, false).unwrap();
    assert_eq!(middle(&mut desk), Some(CLASSIC.text_disabled));
    desk.ui.set_enabled(play, true).unwrap();
    desk.ui.set_icon(play, Icon::Pause).unwrap();
    assert_eq!(middle(&mut desk), Some(CLASSIC.face));
    assert_eq!(desk.rect(play), rect, "nothing moves");
    desk.ui.set_on(sound, true).unwrap();
    let rect = desk.rect(sound);
    let ink = desk.canvas.pixel(rect.x() + 6 + 6, rect.y() + 6 + 8);
    assert_eq!(ink, Some(CLASSIC.text_on_field));
    // As large as the text is.
    let fonts = Fonts::from_files(FILES, TextSize::pixels(26)).unwrap();
    desk.ui = Ui::new(fonts).unwrap();
    let large = desk.ui.add(desk.ui.root(), Column::new()).unwrap();
    let row = desk.ui.add(large, Row::new()).unwrap();
    let large = desk.ui.add(row, Button::new("", "").icon(Icon::Play)).unwrap();
    assert!(desk.rect(large).w() >= 24 + 12);
}

#[test]
fn a_toggle_that_looks_like_a_button_has_one_too() {
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    let toggle = desk.ui.add(row, Toggle::button("").icon(red(16))).unwrap();
    assert_eq!(desk.rect(toggle).size(), Size::new(28, 28));
    assert_eq!(desk.red().size(), Size::new(16, 16));
}

/// Notes nothing but right presses.
struct Bare;

impl View<&'static str> for Bare {
    fn layout(&mut self, _: &Context<'_>, _: &mut Measure<'_>) -> Response<&'static str> {
        Response::none()
    }

    fn event(&mut self, _: &Context<'_>, event: ViewEvent) -> Response<&'static str> {
        if matches!(event, ViewEvent::Pressed { .. }) {
            return Response::none().message("view");
        }
        Response::none()
    }

    fn paint(&self, _: &Context<'_>, _: &mut Painter<'_>) {}
}

#[test]
fn a_right_press_asks_for_the_nearest_menu() {
    let mut desk = Desk::new();
    let around = desk.ui.add(desk.ui.root(), Column::new()).unwrap();
    let bar = desk.ui.add(around, Row::new()).unwrap();
    let folder = desk.ui.add(bar, Button::new("folder", "clicked")).unwrap();
    let label = desk.ui.add(bar, Label::new("label")).unwrap();
    let entry = desk.ui.add(bar, Entry::new()).unwrap();
    let value = desk.ui.add(bar, Label::new("value").selectable()).unwrap();
    let view = desk.ui.add_view(around, Bare, Size::new(30, 30)).unwrap();
    assert_eq!(desk.right(folder), Vec::<&str>::new());
    desk.ui.on_menu(around, "around").unwrap();
    desk.ui.on_menu(folder, "folder").unwrap();
    assert_eq!(desk.right(folder), ["folder"]);
    assert_eq!(desk.right(label), ["around"]);
    assert_eq!(desk.right(view), ["view"], "a view has its own way");
    assert_eq!(desk.ui.popups(), Vec::new());
    // These have a menu already.
    assert_eq!(desk.right(entry), Vec::<&str>::new());
    assert_eq!(desk.ui.popups().len(), 1);
    desk.ui.dismiss_menu();
    assert_eq!(desk.right(value), Vec::<&str>::new());
    assert_eq!(desk.ui.popups().len(), 1);
    desk.ui.dismiss_menu();
    desk.ui.on_menu(entry, "entry").unwrap();
    assert_eq!(desk.right(entry), ["entry"], "unless it is given another");
    desk.ui.set_enabled(folder, false).unwrap();
    assert_eq!(desk.right(folder), Vec::<&str>::new());
    desk.ui.remove(folder).unwrap();
    assert!(desk.ui.on_menu(folder, "").is_err());
}

#[test]
fn the_menu_opens_at_the_pointer_or_below_what_has_the_keyboard() {
    let mut desk = Desk::new();
    let folder = desk.ui.add(desk.ui.root(), Button::new("folder", "")).unwrap();
    desk.ui.on_menu(desk.ui.root(), "menu").unwrap();
    let rect = desk.rect(folder);
    let menu = || Menu::new().item(MenuItem::new("Item", ""));
    assert_eq!(desk.right(folder), ["menu"]);
    desk.ui.open_menu(menu());
    let anchor = desk.ui.popups()[0].anchor;
    assert_eq!((anchor.x(), anchor.y()), (rect.center(0) + 1, rect.middle(0)));
    desk.ui.dismiss_menu();
    desk.ui.focus(folder).unwrap();
    for (key, held) in [(Key::Menu, PLAIN), (Key::F(10), Modifiers { shift: true, ..PLAIN })] {
        desk.ui.event(Event::Key(key, held));
        assert_eq!(desk.ui.take_messages(), ["menu"]);
        desk.ui.open_menu(menu());
        let anchor = desk.ui.popups()[0].anchor;
        assert_eq!((anchor.x(), anchor.y()), (rect.x() + 1, rect.bottom()));
        desk.ui.dismiss_menu();
    }
}

#[derive(Default)]
struct Log(Vec<(Option<WindowId>, &'static str)>);

impl App for Log {
    type Message = &'static str;

    fn update(
        &mut self,
        _: &mut Program<&'static str>,
        from: Option<WindowId>,
        message: &'static str,
    ) -> Result<(), UiError> {
        self.0.push((from, message));
        Ok(())
    }
}

#[test]
fn the_application_hears_when_the_desktop_changes() {
    let (mut program, mut log) = (Program::new(fonts(), CLASSIC).unwrap(), Log::default());
    let named = |name: &str| Desktop { icon_theme: Some(name.into()), ..Desktop::default() };
    program.set_desktop(&named("one"));
    program.on_desktop("changed");
    program.settle(&mut log, None).unwrap();
    assert_eq!(log.0, [], "it was so from the start");
    for _ in 0..2 {
        program.set_desktop(&named("two"));
    }
    program.settle(&mut log, None).unwrap();
    assert_eq!(log.0, [(None, "changed")]);
    assert_eq!(program.desktop().icon_theme.as_deref(), Some("two"));
}

#[test]
fn the_mouse_shows_where_text_can_be_selected() {
    let mut ui: Ui<&'static str> = Ui::new(fonts()).unwrap();
    let root = ui.root();
    let entry = ui.add(root, Entry::new().value("text")).unwrap();
    let number = ui.add(root, Entry::new().number(&(0..=9)).value("5")).unwrap();
    let label = ui.add(root, Label::new("plain")).unwrap();
    let selectable = ui.add(root, Label::new("to select").selectable()).unwrap();
    let off = ui.add(root, Entry::new()).unwrap();
    ui.set_enabled(off, false).unwrap();
    ui.layout(Size::new(200, 300));
    let shape = |ui: &mut Ui<&'static str>, rect: Rect, from_right: i32| {
        let at = Point::new(rect.right() - from_right, rect.middle(1));
        ui.event(Event::PointerMoved(at));
        ui.pointer_shape()
    };
    let rects = [entry, number, off].map(|id| ui.rect(id).unwrap());
    assert_eq!(shape(&mut ui, rects[0], 9), Pointer::Text);
    assert_eq!(shape(&mut ui, rects[1], 100), Pointer::Text);
    assert_eq!(shape(&mut ui, rects[1], 9), Pointer::Arrow, "on its arrows");
    assert_eq!(shape(&mut ui, rects[2], 9), Pointer::Arrow);
    let rects = [label, selectable].map(|id| ui.rect(id).unwrap());
    assert_eq!(shape(&mut ui, rects[0], 9), Pointer::Arrow);
    assert_eq!(shape(&mut ui, rects[1], 9), Pointer::Text);
    // Held from there it stays, wherever the mouse goes.
    let at = Point::new(rects[1].x() + 1, rects[1].middle(1));
    ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
    ui.event(Event::PointerMoved(Point::new(-50, 2)));
    assert_eq!(ui.pointer_shape(), Pointer::Text);
}

/// A dialog opened by Enter must not be answered by the same Enter, still held.
#[test]
fn what_is_meant_once_is_not_done_again_while_the_key_is_held() {
    let mut desk = Desk::new();
    let root = desk.ui.root();
    let button = desk.ui.add(root, Button::new("Delete", "delete").letter('d')).unwrap();
    let entry = desk.ui.add(root, Entry::new().on_submit("submit")).unwrap();
    desk.ui.on_key(|key, _| (key == Key::Down).then_some("down"));
    let default = desk.ui.add(root, Button::new("OK", "default")).unwrap();
    desk.ui.set_default(default).unwrap();
    let alt = Modifiers { alt: true, ..PLAIN };
    let types = |desk: &mut Desk, news: Event, key: Key, held: Modifiers| {
        desk.ui.event(news);
        desk.ui.event(Event::Key(key, held));
        desk.ui.take_messages()
    };
    let (new, again) = (Event::KeyDown(None), Event::KeyRepeats);
    desk.ui.focus(button).unwrap();
    for (key, held) in [(Key::Enter, PLAIN), (Key::Char(' '), PLAIN), (Key::Char('d'), alt)] {
        assert_eq!(types(&mut desk, new, key, held), ["delete"], "{key:?}");
        assert_eq!(types(&mut desk, again, key, held), [""; 0], "{key:?}");
        assert_eq!(types(&mut desk, new, key, held), ["delete"], "{key:?}, pressed again");
    }
    // What is meant to go on does.
    assert_eq!(types(&mut desk, again, Key::Down, PLAIN), ["down"]);
    desk.ui.focus(entry).unwrap();
    assert_eq!(types(&mut desk, new, Key::Enter, PLAIN), ["submit"]);
    assert_eq!(types(&mut desk, again, Key::Enter, PLAIN), [""; 0]);
    types(&mut desk, new, Key::Char(' '), PLAIN);
    types(&mut desk, again, Key::Char(' '), PLAIN);
    assert_eq!(desk.ui.get(entry).unwrap().text(), "  ");
    // Nor does a menu that a key opened take that key for a choice.
    let menu = Menu::new().item(MenuItem::new("Item", "item"));
    desk.ui.open_menu(menu);
    types(&mut desk, new, Key::Down, PLAIN);
    assert_eq!(types(&mut desk, again, Key::Enter, PLAIN), [""; 0]);
    assert_eq!(types(&mut desk, new, Key::Enter, PLAIN), ["item"]);
}

#[test]
fn a_compact_button_is_lower_and_otherwise_the_same() {
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Column::new()).unwrap();
    let usual = desk.ui.add(row, Button::new("Hidden", "")).unwrap();
    let low = desk.ui.add(row, Button::new("Hidden", "").compact()).unwrap();
    let on = desk.ui.add(row, Toggle::button("Hidden").on(true).compact()).unwrap();
    let icon = desk.ui.add(row, Button::new("", "").icon(Icon::Menu).compact()).unwrap();
    let [usual, low, on, icon] = [desk.rect(usual), desk.rect(low), desk.rect(on), desk.rect(icon)];
    let around = i32::from(CLASSIC.padding) + i32::from(CLASSIC.bevel);
    let line = usual.h() - 2 * around;
    assert_eq!((low.h(), low.w(), on.h()), (line + 4, usual.w(), line + 4));
    assert_eq!(icon.h(), 20);
    // It is still a button, and no flat one.
    let corner = |desk: &Desk, rect: Rect| desk.canvas.pixel(rect.x(), rect.y());
    assert_eq!(corner(&desk, low), Some(CLASSIC.light));
    assert_eq!(corner(&desk, on), Some(CLASSIC.shade));
    let below = desk.canvas.pixel(low.x() + 5, low.bottom() - 1);
    assert_eq!(below, Some(CLASSIC.shade));
}
