//! A view that is larger than its room in both directions.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Axis, Canvas, Context, Event, FontFiles, Fonts, Id, Measure, Modifiers, MouseButton, Painter,
    Point, Rect, Response, Scroll, Size, TextSize, Ui, View, ViewEvent,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SHIFT: Modifiers = Modifiers { shift: true, ..PLAIN };
const SCREEN: Size = Size::new(300, 200);
/// The edge of the view.
const EDGE: i32 = 1;

/// Something of a size.
struct Large {
    size: (i64, i64),
    axis: Axis,
    room: Size,
    rooms: Vec<Size>,
    at: (i64, i64),
    events: Vec<ViewEvent>,
}

impl View<()> for Large {
    fn layout(&mut self, cx: &Context<'_>, _text: &mut Measure<'_>) -> Response<()> {
        self.room = cx.size;
        self.rooms.push(cx.size);
        Response::none()
    }

    fn scroll(&self) -> Scroll {
        self.one(self.axis)
    }

    fn scroll_aside(&self) -> Scroll {
        // The axis that nobody set is the wrong one for some, and does not count.
        Scroll { axis: Axis::default(), ..self.one(self.axis.other()) }
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<()> {
        self.events.push(event);
        let (main, aside) = match self.axis {
            Axis::Vertical => (&mut self.at.1, &mut self.at.0),
            Axis::Horizontal => (&mut self.at.0, &mut self.at.1),
        };
        if let ViewEvent::ScrollTo(to) = event {
            *main = to;
        } else if let ViewEvent::ScrollAsideTo(to) = event {
            *aside = to;
        }
        Response::none().redraw()
    }

    fn paint(&self, _cx: &Context<'_>, _painter: &mut Painter<'_>) {}
}

impl Large {
    fn one(&self, axis: Axis) -> Scroll {
        let (length, page, at) = match axis {
            Axis::Horizontal => (self.size.0, self.room.w(), self.at.0),
            Axis::Vertical => (self.size.1, self.room.h(), self.at.1),
        };
        let scroll = Scroll { axis, length, page: page.into(), position: at, step: 10 };
        Scroll { position: scroll.clamp(at), ..scroll }
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn window(size: (i64, i64), axis: Axis) -> (Ui<()>, Id<Large>) {
    let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
    ui.set_margin(0);
    let room = Size::default();
    let view = Large { size, axis, room, rooms: vec![], at: (0, 0), events: vec![] };
    let view = ui.add_view(ui.root(), view, Size::new(50, 50)).unwrap();
    ui.layout(SCREEN);
    (ui, view)
}

fn click(ui: &mut Ui<()>, at: Point, held: Modifiers) {
    ui.event(Event::Pressed(at, MouseButton::Left, held, 0));
    ui.event(Event::Released(at, MouseButton::Left));
}

#[test]
fn each_scrollbar_is_there_if_it_is_needed_and_takes_room_from_the_other() {
    let bar = i32::from(CLASSIC.scrollbar);
    let (w, h) = (SCREEN.w() - 2 * EDGE, SCREEN.h() - 2 * EDGE);
    for axis in [Axis::Vertical, Axis::Horizontal] {
        for (size, room) in [
            ((w, h), (w, h)),
            ((w + 1, 9), (w, h - bar)),
            ((9, h + 1), (w - bar, h)),
            ((999, 999), (w - bar, h - bar)),
            // Only the bar for the one makes the other needed.
            ((w, h + 1), (w - bar, h - bar)),
            ((w + 1, h), (w - bar, h - bar)),
            ((w - bar, h + 1), (w - bar, h)),
        ] {
            let (ui, view) = window((size.0.into(), size.1.into()), axis);
            let view = ui.view(view).unwrap();
            assert_eq!((view.room.w(), view.room.h()), room, "{axis:?} {size:?}");
            assert!(view.rooms.len() <= 3, "{:?}", view.rooms);
        }
    }
}

#[test]
fn both_are_moved_and_what_is_told_says_which() {
    for axis in [Axis::Vertical, Axis::Horizontal] {
        let (mut ui, view) = window((1000, 2000), axis);
        let scroll = |ui: &Ui<()>| ui.view(view).unwrap().at;
        // The arrow at the end of each.
        let right = Point::new(SCREEN.w() - 8, SCREEN.h() - 24);
        let below = Point::new(SCREEN.w() - 24, SCREEN.h() - 8);
        click(&mut ui, right, PLAIN);
        assert_eq!(scroll(&ui), (0, 10), "{axis:?}");
        click(&mut ui, below, PLAIN);
        assert_eq!(scroll(&ui), (10, 10));
        // Where they meet there is nothing.
        let events = ui.view(view).unwrap().events.len();
        click(&mut ui, Point::new(SCREEN.w() - 5, SCREEN.h() - 5), PLAIN);
        assert_eq!(ui.view(view).unwrap().events.len(), events);
        let mut canvas = Canvas::new(SCREEN).unwrap();
        ui.event(Event::Exposed(Rect::of(SCREEN)));
        ui.paint(&mut canvas);
        assert_eq!(canvas.pixel(SCREEN.w() - 5, SCREEN.h() - 5), Some(CLASSIC.face));
        // The shuttle of the lower one, to the end and beyond.
        let grip = Point::new(24, SCREEN.h() - 8);
        ui.event(Event::Pressed(grip, MouseButton::Left, PLAIN, 0));
        ui.event(Event::PointerMoved(Point::new(5000, 0)));
        ui.event(Event::Released(Point::new(5000, 0), MouseButton::Left));
        let room = ui.view(view).unwrap().room;
        assert_eq!(scroll(&ui), (1000 - i64::from(room.w()), 10));
    }
}

#[test]
fn a_wheel_to_the_side_is_told_apart_only_where_there_is_a_side() {
    let at = Point::new(50, 50);
    let events = [
        Event::Wheel(at, 120, PLAIN),
        Event::WheelAside(at, 60, PLAIN),
        Event::Wheel(at, -120, SHIFT),
    ];
    let told = |size| {
        let (mut ui, view) = window(size, Axis::Vertical);
        for event in events {
            ui.event(event);
        }
        std::mem::take(&mut ui.view(view).unwrap().events.clone())
    };
    let wheel = |amount, held| ViewEvent::Wheel { amount, held };
    let aside = |amount, held| ViewEvent::WheelAside { amount, held };
    assert_eq!(told((999, 999)), [wheel(120, PLAIN), aside(60, PLAIN), aside(-120, SHIFT)]);
    assert_eq!(told((9, 999)), [wheel(120, PLAIN), wheel(60, PLAIN), wheel(-120, SHIFT)]);
}
