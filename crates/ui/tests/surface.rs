//! The part of a window that a film has, without a window system. What is on the screen is seen to in the tests
//! of `paranoid-ui-x11`.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Buffer, Buffers, Button, Canvas, Color, Event, FilmNews, FontFiles, Fonts, Id, Key, Modifiers,
    MouseButton, Point, Rect, Room, Showing, Size, Surface, TextSize, Ui, UiError,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SCREEN: Size = Size::new(400, 300);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    Film(FilmNews),
    Press(MouseButton, u8),
    Control,
    Key(Key),
}

struct Desk {
    ui: Ui<Message>,
    surface: Id<Surface<Message>>,
    control: Id<Button<Message>>,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let surface = Surface::new(&Buffers::new().unwrap()).least(Size::new(160, 90));
        let surface = surface.on_news(Message::Film);
        let surface = surface.on_press(|button, count| Some(Message::Press(button, count)));
        let surface = ui.add_expanding(ui.root(), surface).unwrap();
        let control = ui.add(surface, Button::new("Stop", Message::Control)).unwrap();
        let mut desk = Self { ui, surface, control };
        desk.ui.layout(SCREEN);
        assert_eq!(desk.ui.take_messages(), [Message::Film(FilmNews::Room(SCREEN))]);
        desk
    }

    fn room(&mut self) -> Room {
        self.ui.layout(SCREEN);
        self.ui.film().unwrap().room
    }

    fn click(&mut self, at: Point) -> Vec<Message> {
        self.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
        self.ui.event(Event::Released(at, MouseButton::Left));
        self.ui.take_messages()
    }
}

#[test]
fn controls_lie_over_its_lower_edge_until_they_are_hidden() {
    let mut desk = Desk::new();
    let bar = desk.ui.rect(desk.control).unwrap();
    assert_eq!((bar.w(), bar.bottom()), (SCREEN.w(), SCREEN.h()));
    assert!(bar.h() < 50);
    assert_eq!(desk.room(), Room { rect: Rect::of(SCREEN), covers: vec![bar] }, "to the edges");
    let mut canvas = Canvas::new(SCREEN).unwrap();
    desk.ui.paint(&mut canvas);
    assert_eq!(canvas.pixel(5, 5), Some(Color::rgb(0, 0, 0)));
    assert_eq!(canvas.pixel(5, bar.y() + 5), Some(CLASSIC.face), "it lets nothing through");
    desk.ui.set_visible(desk.control, false).unwrap();
    assert_eq!(desk.room(), Room { rect: Rect::of(SCREEN), covers: vec![] });
    // The window need be no larger for them than the film is.
    assert_eq!(desk.ui.natural_size(), Size::new(160, 90));
}

#[test]
fn a_film_that_is_hidden_or_gone_has_no_room() {
    let mut desk = Desk::new();
    desk.ui.set_visible(desk.surface, false).unwrap();
    assert_eq!(desk.room(), Room::default());
    desk.ui.set_visible(desk.surface, true).unwrap();
    assert_eq!(desk.room().rect, Rect::of(SCREEN));
    desk.ui.remove(desk.surface).unwrap();
    assert!(desk.ui.film().is_none());
    let showing = Showing { buffer: Buffer::ALL[0], size: SCREEN, not_before: None };
    assert_eq!(desk.ui.show_film(desk.surface, showing), Err(UiError::Gone));
}

#[test]
fn another_size_of_its_room_is_told_once_and_not_what_lies_over_it() {
    let mut desk = Desk::new();
    let room = |desk: &mut Desk, size: Size| {
        desk.ui.layout(size);
        desk.ui.take_messages()
    };
    assert_eq!(room(&mut desk, SCREEN), []);
    desk.ui.set_visible(desk.control, false).unwrap();
    assert_eq!(room(&mut desk, SCREEN), [], "controls come and go");
    let large = Size::new(640, 480);
    assert_eq!(room(&mut desk, large), [Message::Film(FilmNews::Room(large))]);
    desk.ui.set_visible(desk.surface, false).unwrap();
    assert_eq!(room(&mut desk, large), []);
    desk.ui.set_visible(desk.surface, true).unwrap();
    assert_eq!(room(&mut desk, large), [], "as before");
}

#[test]
fn controls_kept_from_the_keyboard_work_and_leave_every_key_to_the_program() {
    let mut desk = Desk::new();
    let other =
        desk.ui.add(desk.surface, Button::new("Other", Message::Control).letter('o')).unwrap();
    desk.ui.on_key(|key, _| Some(Message::Key(key)));
    desk.room();
    let middle = |desk: &Desk, id| {
        let rect = desk.ui.rect(id).unwrap();
        Point::new(rect.x() + rect.w() / 2, rect.y() + rect.h() / 2)
    };
    let space = Event::Key(Key::Char(' '), PLAIN);
    let (first, second) = (middle(&desk, desk.control), middle(&desk, other));
    assert_eq!(desk.click(first), [Message::Control]);
    desk.ui.event(space);
    assert_eq!(desk.ui.take_messages(), [Message::Control], "as everywhere");

    // One of them has the keyboard at that moment.
    desk.ui.keep_from_keyboard(desk.surface).unwrap();
    for at in [first, second] {
        desk.ui.event(space);
        assert_eq!(desk.ui.take_messages(), [Message::Key(Key::Char(' '))]);
        assert_eq!(desk.click(at), [Message::Control]);
    }
    desk.ui.event(Event::Key(Key::Tab, PLAIN));
    desk.ui.focus(other).unwrap();
    desk.ui.event(space);
    assert_eq!(desk.ui.take_messages(), [Message::Key(Key::Char(' '))]);
    desk.ui.event(Event::Key(Key::Char('o'), Modifiers { alt: true, ..PLAIN }));
    assert_eq!(desk.ui.take_messages(), [Message::Control], "its letter");
}

#[test]
fn a_press_is_for_the_control_or_for_the_film_below_it() {
    let mut desk = Desk::new();
    assert_eq!(desk.click(Point::new(100, 100)), [Message::Press(MouseButton::Left, 1)]);
    assert_eq!(desk.click(Point::new(100, 100)), [Message::Press(MouseButton::Left, 2)]);
    let on_control = Point::new(100, SCREEN.h() - 5);
    assert_eq!(desk.click(on_control), [Message::Control]);
    desk.ui.set_visible(desk.control, false).unwrap();
    desk.ui.layout(SCREEN);
    // The second click in this place, whatever was there at the first.
    assert_eq!(desk.click(on_control), [Message::Press(MouseButton::Left, 2)]);
}

#[test]
fn what_is_asked_goes_out_once_and_what_comes_of_it_is_told() {
    let mut desk = Desk::new();
    let [first, second, ..] = Buffer::ALL;
    let showing = |buffer| Showing { buffer, size: SCREEN, not_before: None };
    for buffer in [first, second] {
        desk.ui.show_film(desk.surface, showing(buffer)).unwrap();
    }
    assert_eq!(desk.ui.take_film(), [showing(first), showing(second)]);
    assert_eq!(desk.ui.take_film(), []);
    desk.ui.film_news(FilmNews::Free(first));
    assert_eq!(desk.ui.take_messages(), [Message::Film(FilmNews::Free(first))]);
}
