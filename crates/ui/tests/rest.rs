//! A pointer that is hidden while it rests, and a window with all of a monitor, without a window system.

use std::time::Duration;

use paranoid_ui::{
    Button, Event, FontFiles, Fonts, Menu, MenuItem, Modifiers, MouseButton, Point, Pointer, Size,
    TextSize, Ui,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SECOND: Duration = Duration::from_secs(1);
/// When the pointer is to go.
const AFTER: Duration = Duration::from_secs(2);
/// Far longer.
const LONG: Duration = Duration::from_secs(20);
const HERE: Point = Point::new(150, 150);
const THERE: Point = Point::new(151, 150);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    Hidden(bool),
    Fullscreen(bool),
    Other,
}

/// A window whose pointer is to go after two seconds.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn window() -> Ui<Message> {
    let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
    let mut ui = Ui::new(fonts).unwrap();
    ui.add(ui.root(), Button::new("Button", Message::Other)).unwrap();
    ui.hide_pointer(AFTER, |is_hidden| Some(Message::Hidden(is_hidden)));
    ui.layout(Size::new(200, 200));
    ui
}

#[test]
fn it_goes_when_it_has_rested_and_comes_back_with_the_mouse() {
    let mut ui = window();
    ui.event(Event::PointerMoved(HERE));
    ui.advance(SECOND);
    ui.event(Event::PointerMoved(THERE));
    ui.advance(SECOND);
    assert_eq!(ui.pointer_shape(), Pointer::Arrow);
    assert_eq!(ui.next_due(), Some(SECOND), "the program sleeps until then");
    ui.advance(SECOND);
    assert_eq!(ui.pointer_shape(), Pointer::Hidden);
    assert_eq!(ui.take_messages(), [Message::Hidden(true)]);
    assert_eq!(ui.next_due(), None);
    // The server says where it is when a window comes or goes, and it has not moved.
    ui.event(Event::PointerMoved(THERE));
    assert_eq!(ui.pointer_shape(), Pointer::Hidden);
    for event in [
        Event::PointerMoved(HERE),
        Event::Pressed(HERE, MouseButton::Right, PLAIN, 0),
        Event::Wheel(HERE, 120, PLAIN),
    ] {
        ui.event(event);
        assert_eq!(ui.take_messages(), [Message::Hidden(false)], "{event:?}");
        assert_eq!(ui.pointer_shape(), Pointer::Arrow);
        ui.event(Event::Released(HERE, MouseButton::Right));
        ui.event(Event::PointerMoved(THERE));
        ui.advance(AFTER);
        assert_eq!(ui.take_messages(), [Message::Hidden(true)]);
    }
    ui.show_pointer();
    assert_eq!(ui.take_messages(), [Message::Hidden(false)]);
    ui.event(Event::PointerMoved(HERE));
    ui.advance(LONG);
    assert_eq!(ui.pointer_shape(), Pointer::Arrow);
}

#[test]
fn outside_the_window_it_rests_as_well() {
    let mut ui = window();
    ui.advance(AFTER);
    assert_eq!(ui.take_messages(), [Message::Hidden(true)], "it was never here");
    ui.event(Event::PointerMoved(HERE));
    assert_eq!(ui.take_messages(), [Message::Hidden(false)]);
    ui.advance(SECOND);
    ui.event(Event::PointerLeft);
    ui.advance(SECOND);
    assert_eq!(ui.take_messages(), [Message::Hidden(true)], "since it moved");
    ui.event(Event::PointerMoved(HERE));
    ui.advance(AFTER);
    ui.event(Event::PointerLeft);
    ui.advance(LONG);
    assert_eq!(ui.take_messages(), [Message::Hidden(false), Message::Hidden(true)]);
}

#[test]
fn it_stays_while_it_is_needed() {
    let mut ui = window();
    let on_button = Point::new(20, 20);
    ui.event(Event::Pressed(on_button, MouseButton::Left, PLAIN, 0));
    ui.advance(LONG);
    assert_eq!(ui.pointer_shape(), Pointer::Arrow);
    ui.event(Event::Released(on_button, MouseButton::Left));
    ui.open_menu(Menu::new().item(MenuItem::new("Item", Message::Other)));
    ui.advance(LONG);
    assert_eq!(ui.pointer_shape(), Pointer::Arrow);
    ui.dismiss_menu();
    ui.advance(AFTER);
    assert_eq!(ui.pointer_shape(), Pointer::Hidden);
}

#[test]
fn a_window_knows_and_tells_whether_it_has_all_of_a_monitor() {
    let mut ui = window();
    ui.on_fullscreen(|is_full| Some(Message::Fullscreen(is_full)));
    ui.set_fullscreen(true);
    assert!(!ui.is_fullscreen(), "that is not ours to decide");
    ui.event(Event::Fullscreen(true));
    assert!(ui.is_fullscreen());
    ui.event(Event::Fullscreen(false));
    assert!(!ui.is_fullscreen());
    assert_eq!(ui.take_messages(), [Message::Fullscreen(true), Message::Fullscreen(false)]);
}
