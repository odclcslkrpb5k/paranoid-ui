//! The shuttle, driven without a window system.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Button, Canvas, Color, Event, FontFiles, Fonts, Id, Image, Key, Modifiers, MouseButton, Point,
    Rect, Response, Row, Shuttle, Shuttling, Size, Stills, TextSize, Ui,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SCREEN: Size = Size::new(500, 200);
const RED: Color = Color::rgb(255, 0, 0);
const BLUE: Color = Color::rgb(0, 0, 255);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Move(Shuttling),
    Stills(Stills),
}

struct Desk {
    ui: Ui<Message>,
    shuttle: Id<Shuttle<Message>>,
    below: Id<Button<Message>>,
    canvas: Canvas,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(shuttle: Shuttle<Message>) -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut ui = Ui::new(fonts).unwrap();
        let row = ui.add(ui.root(), Row::new()).unwrap();
        let shuttle = shuttle.on_move(Message::Move).on_stills(Message::Stills);
        let shuttle = ui.add_view(row, shuttle, Size::new(100, 0)).unwrap();
        let stop = Message::Move(Shuttling::Cancelled);
        let below = ui.add(ui.root(), Button::new("Below", stop)).unwrap();
        let mut desk = Self { ui, shuttle, below, canvas: Canvas::new(SCREEN).unwrap() };
        desk.paint();
        desk
    }

    fn paint(&mut self) -> Rect {
        self.ui.layout(SCREEN);
        self.ui.paint(&mut self.canvas)
    }

    fn change(&mut self, change: impl FnOnce(&mut Shuttle<Message>) -> Response<Message>) {
        self.ui.update_view(self.shuttle, change).unwrap();
    }

    /// The inside of the view, in the window.
    fn inside(&self) -> Rect {
        self.ui.rect(self.shuttle).unwrap().inset(CLASSIC.bevel.into())
    }

    fn position(&self) -> i64 {
        self.ui.view(self.shuttle).unwrap().position()
    }

    /// The pointer, at a place from the left of the inside.
    fn at(&self, x: i32) -> Point {
        Point::new(self.inside().x() + x, self.inside().y() + 3)
    }

    fn event(&mut self, event: Event) -> Vec<Message> {
        self.ui.event(event);
        self.ui.take_messages()
    }

    fn press(&mut self, x: i32) -> Vec<Message> {
        self.event(Event::Pressed(self.at(x), MouseButton::Left, PLAIN, 0))
    }

    fn drag(&mut self, x: i32) -> Vec<Message> {
        self.event(Event::PointerMoved(self.at(x)))
    }

    fn release(&mut self, x: i32) -> Vec<Message> {
        self.event(Event::Released(self.at(x), MouseButton::Left))
    }

    /// The stills asked for last.
    fn asked(&mut self) -> Option<Stills> {
        let mut messages = self.ui.take_messages();
        let mut stills = messages.drain(..).filter_map(|message| match message {
            Message::Stills(stills) => Some(stills),
            Message::Move(_) => None,
        });
        stills.next_back()
    }

    /// The colour in the middle of one of `count` equal parts, near the top.
    fn part(&mut self, at: i32, count: i32) -> Color {
        self.paint();
        let x = self.inside().w() * (2 * at + 1) / (2 * count);
        self.canvas.pixel(self.at(x).x, self.at(x).y).unwrap()
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn plain(size: Size, color: [u8; 4]) -> Image {
    let count = usize::try_from(size.w().saturating_mul(size.h())).unwrap();
    Image::new(size, vec![color; count]).unwrap()
}

fn moves(messages: &[Shuttling]) -> Vec<Message> {
    messages.iter().copied().map(Message::Move).collect()
}

#[test]
fn a_press_beside_it_a_drag_and_a_release_each_say_where() {
    let mut desk = Desk::new(Shuttle::new(1_000_000));
    let w = desk.inside().w();
    let middle = desk.press(w / 2);
    let [Message::Move(Shuttling::Pressed(at))] = middle[..] else { panic!("{middle:?}") };
    assert!((495_000..505_000).contains(&at), "{at}");
    assert_eq!(desk.drag(w / 2), [], "not moved");
    // Both ends are reached exactly, and held beyond.
    assert_eq!(desk.drag(w + 400), moves(&[Shuttling::Dragged(1_000_000)]));
    assert_eq!(desk.drag(w + 500), []);
    assert_eq!(desk.drag(-90), moves(&[Shuttling::Dragged(0)]));
    // Let go somewhere else than it was heard of last.
    assert_eq!(desk.release(w + 9), moves(&[Shuttling::Released(1_000_000)]));
    assert_eq!(desk.position(), 1_000_000);
    assert_eq!(desk.drag(40), [], "it is let go");
}

#[test]
fn taken_by_hand_it_does_not_move_until_the_hand_does() {
    let mut desk = Desk::new(Shuttle::new(1_000_003));
    let w = desk.inside().w();
    desk.change(|shuttle| shuttle.set_position(500_001));
    // Off its middle.
    for x in [w / 2 - 5, w / 2 + 5] {
        assert_eq!(desk.press(x), moves(&[Shuttling::Pressed(500_001)]));
        assert_eq!(desk.release(x), moves(&[Shuttling::Released(500_001)]));
    }
}

#[test]
fn the_film_does_not_take_it_out_of_the_hand() {
    let mut desk = Desk::new(Shuttle::new(1000));
    desk.press(5);
    desk.paint();
    desk.change(|shuttle| shuttle.set_position(900));
    assert_eq!(desk.position(), 0);
    assert!(desk.paint().is_empty(), "nothing to draw");
    // The window has lost the pointer: it is where the film is.
    assert_eq!(desk.event(Event::PointerLeft), []);
    desk.ui.set_enabled(desk.shuttle, false).unwrap();
    assert_eq!(desk.ui.take_messages(), moves(&[Shuttling::Cancelled]));
    assert_eq!(desk.position(), 900);
}

#[test]
fn only_what_it_moves_over_is_drawn_again() {
    let mut desk = Desk::new(Shuttle::new(1000));
    desk.change(|shuttle| shuttle.set_position(500));
    desk.paint();
    desk.change(|shuttle| shuttle.set_position(520));
    let damage = desk.paint();
    assert!((1..40).contains(&damage.w()), "{damage:?}");
    desk.change(|shuttle| shuttle.set_position(520));
    assert!(desk.paint().is_empty());
}

#[test]
fn keys_step_if_they_may() {
    let mut desk = Desk::new(Shuttle::new(100));
    desk.ui.focus(desk.shuttle).unwrap();
    assert_eq!(desk.event(Event::Key(Key::Right, PLAIN)), []);
    assert_eq!(desk.position(), 0);
    let mut desk = Desk::new(Shuttle::new(100).steps(1, 30));
    desk.ui.focus(desk.shuttle).unwrap();
    let mut key = |key, to| {
        assert_eq!(desk.event(Event::Key(key, PLAIN)), moves(&[Shuttling::Stepped(to)]));
    };
    key(Key::Right, 1);
    key(Key::PageDown, 31);
    key(Key::Left, 30);
    key(Key::End, 100);
    key(Key::PageUp, 70);
    key(Key::Home, 0);
    assert_eq!(desk.event(Event::Key(Key::Left, PLAIN)), [], "it is there already");
}

#[test]
fn a_wheel_steps_if_it_may_and_up_is_more() {
    let shuttle = |end| Shuttle::new(end).on_move(Message::Move);
    let at = Point::new(100, 10);
    let mut desk = Desk::new(shuttle(100));
    assert_eq!(desk.event(Event::Wheel(at, -120, PLAIN)), []);
    let mut desk = Desk::new(shuttle(100).wheel(5));
    desk.change(|shuttle| shuttle.set_position(90));
    let mut turn = |amount| desk.event(Event::Wheel(at, amount, PLAIN));
    assert_eq!(turn(-120), moves(&[Shuttling::Stepped(95)]));
    // Of a touchpad, in parts.
    assert_eq!([turn(-50), turn(-50)].concat(), []);
    assert_eq!(turn(-50), moves(&[Shuttling::Stepped(100)]));
    assert_eq!(turn(-240), [], "it is at the end");
    assert_eq!(turn(270), moves(&[Shuttling::Stepped(90)]));
    // Not out of the hand.
    desk.press(200);
    let before = desk.position();
    assert_eq!(desk.event(Event::Wheel(at, 1200, PLAIN)), []);
    assert_eq!(desk.position(), before);
}

#[test]
fn in_a_wide_row_it_is_no_longer_than_it_may_be() {
    let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
    let mut ui: Ui<Message> = Ui::new(fonts).unwrap();
    let row = ui.add(ui.root(), paranoid_ui::Row::new()).unwrap();
    let label = ui.add_expanding(row, paranoid_ui::Label::new("Film")).unwrap();
    let volume = ui.add_view(row, Shuttle::new(100), Size::new(50, 0)).unwrap();
    ui.limit_width(volume, 150).unwrap();
    let least = ui.natural_size().w();
    let mut widths = |w| {
        ui.layout(Size::new(w, 40));
        (ui.rect(label).unwrap().w(), ui.rect(volume).unwrap().w())
    };
    let (long, most) = widths(1834);
    assert!(long > 1600 && most == 150, "{long} {most}");
    let (_, narrow) = widths(180);
    assert!((50..150).contains(&narrow), "{narrow}");
    assert_eq!(widths(least).1, 50, "in the smallest window");
}

#[test]
fn nothing_can_be_moved_along_nothing() {
    for end in [0, -5] {
        let mut desk = Desk::new(Shuttle::new(end).steps(1, 10));
        assert_eq!(desk.press(50), []);
        assert_eq!(desk.drag(90), []);
        assert_eq!(desk.release(90), []);
        assert_eq!(desk.position(), 0);
    }
}

#[test]
fn a_film_strip_asks_for_what_it_has_room_for_and_shows_it() {
    let mut desk = Desk::new(Shuttle::new(1000).film_strip(Size::new(80, 45)));
    let w = desk.inside().w();
    assert_eq!(desk.inside().h(), 45);
    let asked = desk.asked().unwrap();
    assert_eq!(asked.size, Size::new(80, 45));
    let count = i32::try_from(asked.times.len()).unwrap();
    assert!((count - 1) * 80 < w && w <= count * 80, "no gap, and none too many");
    assert!(asked.times.is_sorted());
    assert_eq!(asked.times[0], i64::from(500 / count) + i64::from(500 % count * 2 >= count));
    // Larger than asked for, with the shape of it.
    let (first, last) = (asked.times[1], *asked.times.last().unwrap());
    desk.change(|shuttle| shuttle.set_still(first, &plain(Size::new(160, 90), [255, 0, 0, 255])));
    desk.change(|shuttle| shuttle.set_still(last, &plain(asked.size, [0, 0, 255, 255])));
    assert_eq!(desk.part(1, count), RED);
    assert_eq!(desk.part(count - 1, count), BLUE);
    assert_eq!(desk.asked(), None, "nothing new is needed");
    // One that nobody asked for.
    desk.change(|shuttle| shuttle.set_still(first + 1, &plain(asked.size, [0, 0, 255, 255])));
    assert_eq!(desk.part(1, count), RED);
    // Another film.
    desk.change(Shuttle::clear_stills);
    assert_eq!(desk.part(1, count), CLASSIC.trough);
    assert_eq!(desk.asked(), Some(asked));
}

#[test]
fn a_still_stands_in_only_for_its_neighbours() {
    let mut desk = Desk::new(Shuttle::new(10_000).film_strip(Size::new(40, 40)));
    let asked = desk.asked().unwrap();
    let count = i32::try_from(asked.times.len()).unwrap();
    desk.change(|shuttle| shuttle.set_still(asked.times[5], &plain(asked.size, [255, 0, 0, 255])));
    assert_eq!(desk.part(5, count), RED);
    assert_eq!(desk.part(8, count), CLASSIC.trough, "that would show what is not there");
    // A longer film moves everything a little: until the new stills are there, the old ones will do.
    desk.change(|shuttle| shuttle.set_end(10_100));
    assert_eq!(desk.part(5, count), RED);
    let asked = desk.asked().unwrap();
    for &time in &asked.times {
        desk.change(|shuttle| shuttle.set_still(time, &plain(asked.size, [0, 0, 255, 255])));
    }
    assert_eq!(desk.part(5, count), BLUE);
}

#[test]
fn the_strip_can_be_turned_on_and_off_and_what_is_around_makes_room() {
    let mut desk = Desk::new(Shuttle::new(1000));
    let top = |desk: &mut Desk| {
        desk.paint();
        desk.ui.rect(desk.below).unwrap().y()
    };
    let low = desk.inside().h();
    assert_eq!(low, i32::from(CLASSIC.scrollbar));
    let before = top(&mut desk);
    desk.change(|shuttle| shuttle.set_film_strip(Some(Size::new(96, 54))));
    assert_eq!(top(&mut desk), before + 54 - low);
    assert!(desk.asked().is_some());
    desk.change(|shuttle| shuttle.set_film_strip(None));
    assert_eq!(top(&mut desk), before);
    assert_eq!(desk.asked(), None);
}

proptest! {
    /// Whatever the length, the hand finds it where the pointer is, and it is within its ends.
    #[test]
    fn it_is_under_the_pointer(end in prop_oneof![1..2000_i64, any::<i64>()], xs in prop::collection::vec(-50..600_i32, 1..8)) {
        let mut desk = Desk::new(Shuttle::new(end).film_strip(Size::new(30, 20)));
        desk.asked();
        desk.press(xs[0]);
        for &x in &xs {
            desk.drag(x);
            let position = desk.position();
            prop_assert!((0..=end.max(0)).contains(&position));
            let is_beyond = x > desk.inside().w();
            prop_assert!(!is_beyond || !desk.ui.view(desk.shuttle).unwrap().is_held() || position == end.max(0));
        }
        desk.paint();
    }
}
