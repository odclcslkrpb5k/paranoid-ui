//! Two panes and the bar between them, without a window system.
#![expect(clippy::arithmetic_side_effects, reason = "small numbers of a test's own")]

use paranoid_ui::{
    Button, Canvas, Color, Event, FontFiles, Fonts, Key, Modifiers, MouseButton, Panes, Point,
    Pointer, Rect, Size, Split, TextSize, Ui,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SCREEN: Size = Size::new(400, 300);
/// How thick the bar is in the classic theme.
const BAR: i32 = 6;

struct Desk {
    ui: Ui<i32>,
    panes: Panes<i32>,
    screen: Size,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    /// Buttons in both panes, for the least size of each.
    fn new(split: Split<i32>) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let panes = ui.add_split(ui.root(), split.on_move(|size| size)).unwrap();
        ui.add(panes.first, Button::new("First", -1)).unwrap();
        ui.add(panes.second, Button::new("Second", -2)).unwrap();
        let mut desk = Self { ui, panes, screen: SCREEN };
        desk.ui.layout(SCREEN);
        desk
    }

    fn event(&mut self, event: Event) -> Vec<i32> {
        self.ui.event(event);
        self.ui.layout(self.screen);
        self.ui.take_messages()
    }

    fn rects(&self) -> (Rect, Rect) {
        (self.ui.rect(self.panes.first).unwrap(), self.ui.rect(self.panes.second).unwrap())
    }

    fn widths(&self) -> (i32, i32) {
        let (first, second) = self.rects();
        (first.w(), second.w())
    }

    fn press(&mut self, at: Point, time: u32) -> Vec<i32> {
        self.event(Event::Pressed(at, MouseButton::Left, PLAIN, time))
    }

    fn release(&mut self, at: Point) -> Vec<i32> {
        self.event(Event::Released(at, MouseButton::Left))
    }

    fn drag(&mut self, from: Point, to: Point, time: u32) -> Vec<i32> {
        self.press(from, time);
        self.event(Event::PointerMoved(to));
        self.release(to)
    }

    fn picture(&mut self) -> Vec<Option<Color>> {
        let mut canvas = Canvas::new(self.screen).unwrap();
        self.ui.event(Event::Exposed(Rect::of(self.screen)));
        self.ui.paint(&mut canvas);
        pixels(&canvas, self.screen)
    }
}

fn pixels(canvas: &Canvas, size: Size) -> Vec<Option<Color>> {
    (0..size.h()).flat_map(|y| (0..size.w()).map(move |x| canvas.pixel(x, y))).collect()
}

/// On the bar behind a pane that is so wide.
const fn on(width: i32) -> Point {
    Point::new(width + 2, 100)
}

#[test]
fn one_pane_keeps_its_size_and_the_other_takes_the_rest() {
    let mut desk = Desk::new(Split::side_by_side().first(150));
    assert_eq!(desk.widths(), (150, 400 - 150 - BAR));
    let (first, second) = desk.rects();
    assert_eq!((first.h(), second.h(), second.x()), (300, 300, 150 + BAR));
    desk.ui.layout(Size::new(600, 300));
    assert_eq!(desk.widths(), (150, 600 - 150 - BAR));
    let mut desk = Desk::new(Split::side_by_side().second(150));
    desk.ui.layout(Size::new(600, 300));
    assert_eq!(desk.widths(), (600 - 150 - BAR, 150));
    // Without a size, or with one that is too small, it has what is in it needs.
    let least = Desk::new(Split::side_by_side()).widths();
    assert!(least.0 > 30, "{least:?}");
    assert_eq!(Desk::new(Split::side_by_side().first(5)).widths(), least);
    let desk = Desk::new(Split::stacked().second(80));
    let (first, second) = desk.rects();
    assert_eq!((first.h(), second.h(), second.y()), (300 - 80 - BAR, 80, 300 - 80));
    assert_eq!((first.w(), second.w()), (400, 400));
}

#[test]
fn the_bar_is_dragged_and_tells_where_it_was_left() {
    let mut desk = Desk::new(Split::side_by_side().first(150));
    desk.event(Event::PointerMoved(on(150)));
    assert_eq!(desk.ui.pointer_shape(), Pointer::Sideways);
    assert_eq!(desk.press(on(150), 0), []);
    assert_eq!(desk.event(Event::PointerMoved(on(200))), [], "not yet");
    assert_eq!(desk.widths().0, 200, "it is under the pointer all the way");
    assert_eq!(desk.release(on(210)), [210]);
    // Taken and let go where it was.
    assert_eq!([desk.press(on(210), 5000), desk.release(on(210))].concat(), []);
    // Not over what is in the panes, and not lost there.
    desk.press(on(210), 10_000);
    desk.event(Event::PointerMoved(Point::new(-500, 0)));
    let least = desk.widths().0;
    assert!(least > 30, "{least}");
    desk.event(Event::PointerMoved(Point::new(5000, 0)));
    let most = desk.widths();
    assert!(most.0 > 300 && most.1 > 30, "{most:?}");
    desk.event(Event::PointerMoved(on(100)));
    assert_eq!(desk.widths().0, 100);
    // The window goes to the back: it is as before.
    assert_eq!(desk.event(Event::Active(false)), []);
    assert_eq!(desk.widths().0, 210);
    desk.release(on(100));
    assert_eq!(desk.ui.split_size(desk.panes.split).unwrap(), 210);
    // Two clicks put it where it was at first.
    desk.event(Event::Active(true));
    desk.press(on(210), 20_000);
    desk.release(on(210));
    assert_eq!(desk.press(on(210), 20_100), [150]);
    desk.release(on(210));
    assert_eq!(desk.widths().0, 150);
}

#[test]
fn the_other_pane_and_the_other_way() {
    let mut desk = Desk::new(Split::side_by_side().second(150));
    let bar = 400 - 150 - BAR;
    assert_eq!(desk.drag(on(bar), on(bar - 50), 0), [200]);
    assert_eq!(desk.widths(), (bar - 50, 200));
    let mut desk = Desk::new(Split::stacked().first(100));
    let at = |y| Point::new(50, y + 2);
    desk.event(Event::PointerMoved(at(100)));
    assert_eq!(desk.ui.pointer_shape(), Pointer::UpAndDown);
    assert_eq!(desk.drag(at(100), at(130), 0), [130]);
    assert_eq!(desk.rects().0.h(), 130);
}

#[test]
fn the_keyboard_moves_it_too() {
    let mut desk = Desk::new(Split::side_by_side().second(150));
    // From the first button to the bar, and on to the second.
    desk.event(Event::Key(Key::Tab, PLAIN));
    desk.event(Event::Key(Key::Tab, PLAIN));
    let key = |desk: &mut Desk, key| desk.event(Event::Key(key, PLAIN));
    assert_eq!(key(&mut desk, Key::Left), [160], "the bar goes to the left, and the pane grows");
    assert_eq!(key(&mut desk, Key::Right), [150]);
    assert_eq!(key(&mut desk, Key::Up), []);
    let all = key(&mut desk, Key::Home);
    assert_eq!(all, [desk.widths().1]);
    assert_eq!(key(&mut desk, Key::Home), [], "it is there");
    assert_eq!(key(&mut desk, Key::End), [desk.widths().1]);
    assert_eq!(key(&mut desk, Key::Char(' ')), []);
    key(&mut desk, Key::Tab);
    assert_eq!(key(&mut desk, Key::Char(' ')), [-2]);
    // A press on the bar leaves the keyboard where it is.
    let bar = desk.widths().0;
    desk.drag(on(bar), on(bar - 20), 0);
    assert_eq!(key(&mut desk, Key::Char(' ')), [-2]);
}

#[test]
fn a_window_that_was_too_small_gives_the_size_back() {
    let mut desk = Desk::new(Split::side_by_side().first(300));
    let least = desk.ui.natural_size();
    desk.screen = least;
    desk.ui.layout(least);
    let (first, second) = desk.widths();
    assert_eq!(first + BAR + second, least.w(), "both have what they need");
    desk.screen = SCREEN;
    desk.ui.layout(SCREEN);
    assert_eq!(desk.widths().0, 300);
    desk.ui.set_split_size(desk.panes.split, 9999).unwrap();
    desk.ui.layout(SCREEN);
    let (first, second) = desk.widths();
    assert_eq!(first + BAR + second, 400);
    assert_eq!(desk.ui.take_messages(), []);
}

#[test]
fn without_one_pane_the_other_has_all_of_it() {
    let mut desk = Desk::new(Split::side_by_side().first(150));
    let (first, second) = (desk.panes.first, desk.panes.second);
    desk.ui.set_visible(first, false).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(desk.ui.rect(second).unwrap(), Rect::of(SCREEN));
    assert_eq!(desk.drag(on(150), on(200), 0), [], "there is no bar");
    // Nor is there one for Tab: the second button is the only stop.
    desk.event(Event::Key(Key::Tab, PLAIN));
    assert_eq!(desk.event(Event::Key(Key::Char(' '), PLAIN)), [-2]);
    desk.ui.set_visible(first, true).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(desk.widths().0, 150);
    desk.ui.remove(second).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(desk.ui.rect(first).unwrap(), Rect::of(SCREEN));
    desk.ui.remove(desk.panes.split).unwrap();
    assert!(desk.ui.split_size(desk.panes.split).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, ..ProptestConfig::default() })]

    /// Whatever is dragged: what is drawn again is enough, and the panes and the bar fill the room.
    #[test]
    fn partial_drawing_of_a_split_equals_drawing_everything(
        points in prop::collection::vec((-50..450_i32, 0..300_i32, 0..4_u8), 1..20),
        stacked in any::<bool>(),
        second in any::<bool>(),
    ) {
        let split = if stacked { Split::stacked() } else { Split::side_by_side() };
        let mut desk = Desk::new(if second { split.second(120) } else { split.first(120) });
        let mut canvas = Canvas::new(SCREEN).unwrap();
        desk.ui.paint(&mut canvas);
        for (at, (x, y, what)) in points.into_iter().enumerate() {
            let (first, _) = desk.rects();
            let on_bar = Point::new(first.right().min(399) + 1, first.bottom().min(299) - 1);
            let on_bar = if stacked { Point::new(9, first.bottom() + 1) } else { on_bar };
            let to = Point::new(x, y);
            desk.event(match what {
                0 => Event::Pressed(on_bar, MouseButton::Left, PLAIN, u32::try_from(at).unwrap() * 300),
                1 => Event::Released(to, MouseButton::Left),
                _ => Event::PointerMoved(to),
            });
            desk.ui.paint(&mut canvas);
            let part = pixels(&canvas, SCREEN);
            prop_assert!(part == desk.picture());
            let (first, second) = desk.rects();
            let sum = if stacked { first.h() + second.h() } else { first.w() + second.w() };
            prop_assert_eq!(sum + BAR, if stacked { 300 } else { 400 });
        }
    }
}
