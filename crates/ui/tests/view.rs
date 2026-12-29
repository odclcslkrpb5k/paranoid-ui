//! A view of many rows, driven without a window: what `docs/view.md` promises.

use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Axis, Button, Canvas, Color, Context, Event, FontFiles, Fonts, Id, Key, Measure, Modifiers,
    MouseButton, Painter, Point, Rect, Response, Scroll, Size, TextSize, TextStyle, Ui, UiError,
    View, ViewEvent,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const ROW: i32 = 20;
const SCREEN: Size = Size::new(300, 200);
/// The view's edge starts at the window's margin, its content one pixel further in.
const LEFT: i32 = 11;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    /// The rows in sight.
    Shown(usize, usize),
    Selected(usize),
    Opened(usize),
    Other,
    Side(MouseButton),
}

/// Rows of text with an icon each, one of them selected.
struct Rows {
    names: Vec<String>,
    icons: Vec<bool>,
    widths: Option<(u64, Vec<i32>)>,
    selected: usize,
    position: i64,
    page: i64,
    axis: Axis,
    room: Size,
    measured: usize,
    layouts: Vec<Size>,
    events: Vec<ViewEvent>,
    painted: std::cell::Cell<usize>,
    hovers: bool,
}

#[expect(clippy::arithmetic_side_effects, clippy::unwrap_used, reason = "a view for tests")]
impl Rows {
    fn new(count: usize) -> Self {
        Self {
            names: (0..count).map(|n| format!("Row number {n}")).collect(),
            icons: vec![false; count],
            widths: None,
            selected: 0,
            position: 0,
            page: 0,
            axis: Axis::Vertical,
            room: Size::default(),
            measured: 0,
            layouts: Vec::new(),
            events: Vec::new(),
            painted: std::cell::Cell::new(0),
            hovers: false,
        }
    }

    fn length(&self) -> i64 {
        i64::try_from(self.names.len()).unwrap() * i64::from(ROW)
    }

    fn cell(&self, row: usize) -> Rect {
        let at = i64::try_from(row).unwrap() * i64::from(ROW) - self.scroll().position;
        let at = i32::try_from(at).unwrap_or(i32::MAX);
        match self.axis {
            Axis::Vertical => Rect::new(0, at, self.room.w(), ROW),
            Axis::Horizontal => Rect::new(at, 0, ROW, self.room.h()),
        }
    }

    fn row_at(&self, at: Point) -> usize {
        let along = if self.axis == Axis::Vertical { at.y } else { at.x };
        let row = (self.scroll().position + i64::from(along)).max(0) / i64::from(ROW);
        usize::try_from(row).unwrap().min(self.names.len().saturating_sub(1))
    }

    fn shown(&self) -> Message {
        let last = Point::new(self.room.w() - 1, self.room.h() - 1);
        Message::Shown(self.row_at(Point::new(0, 0)), self.row_at(last))
    }

    fn select(&mut self, row: usize) -> Response<Message> {
        let before = self.cell(self.selected);
        self.selected = row;
        Response::none()
            .redraw_only(before)
            .redraw_only(self.cell(row))
            .message(Message::Selected(row))
    }
}

#[expect(clippy::arithmetic_side_effects, reason = "a view for tests")]
impl View<Message> for Rows {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        self.layouts.push(cx.size);
        self.room = cx.size;
        let page = if self.axis == Axis::Vertical { cx.size.h() } else { cx.size.w() };
        self.page = page.into();
        if self.widths.as_ref().is_none_or(|(generation, _)| *generation != text.generation()) {
            self.measured += self.names.len();
            let widths = self.names.iter().map(|n| text.width(TextStyle::Regular, n)).collect();
            self.widths = Some((text.generation(), widths));
        }
        Response::none().message(self.shown())
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            axis: self.axis,
            length: self.length(),
            page: self.page,
            position: self.position,
            step: ROW.into(),
        };
        Scroll { position: scroll.clamp(self.position), ..scroll }
    }

    fn hovers(&self) -> bool {
        self.hovers
    }

    /// Even rows have something to say.
    fn tip(&self, at: Point) -> Option<(Rect, String)> {
        let row = self.row_at(at);
        row.is_multiple_of(2)
            .then(|| (self.cell(row), self.names.get(row).cloned().unwrap_or_default()))
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        self.events.push(event);
        match event {
            ViewEvent::Pressed { at, count, .. } => {
                let row = self.row_at(at);
                let response = self.select(row);
                if count == 2 { response.message(Message::Opened(row)) } else { response }
            }
            ViewEvent::ScrollTo(position) => {
                self.position = position;
                Response::none().redraw().message(self.shown())
            }
            ViewEvent::Wheel { amount, .. } => {
                let to = self.scroll().position + i64::from(amount * 3 * ROW / 120);
                self.position = self.scroll().clamp(to);
                Response::none().redraw().message(self.shown())
            }
            ViewEvent::Key(Key::Down, _) => self.select((self.selected + 1) % self.names.len()),
            ViewEvent::Key(Key::Enter, _) => {
                let row = self.selected;
                self.select(row).message(Message::Opened(row))
            }
            ViewEvent::Key(Key::Char('t'), _) => {
                Response::none().timer(1, Duration::from_millis(100)).timer(2, Duration::ZERO)
            }
            ViewEvent::Key(Key::Char('s'), _) => Response::none().stop_timer(1),
            ViewEvent::Key(Key::Char(_), _) => Response::none().bell(),
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::Focus(_) => Response::none().redraw_only(self.cell(self.selected)),
            ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Cancelled
            | ViewEvent::Timer(_)
            | _ => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let exposed = painter.exposed();
        let first = self.row_at(Point::new(exposed.x(), exposed.y()));
        for row in first..self.names.len() {
            let cell = self.cell(row);
            if cell.x() >= exposed.right() || cell.y() >= exposed.bottom() {
                break;
            }
            self.painted.set(self.painted.get() + 1);
            let theme = cx.theme;
            let selected = row == self.selected;
            let ink = if selected { theme.text_on_selected } else { theme.text_on_view };
            if selected {
                let behind = if cx.focused { theme.selected } else { theme.selected_inactive };
                painter.fill(cell, behind);
            }
            if self.icons.get(row) == Some(&true) {
                painter.fill(Rect::new(cell.x() + 2, cell.y() + 2, 16, 16), theme.active);
            }
            let at = Point::new(cell.x() + 22, cell.y() + 2);
            let name = self.names.get(row).map_or("", |name| name);
            painter.clipped(cell, |p| p.text(at, TextStyle::Regular, name, ink));
            if selected && cx.focus_visible {
                painter.dotted(cell, ink);
            }
        }
    }
}

struct Desk {
    ui: Ui<Message>,
    canvas: Canvas,
    rows: Id<Rows>,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new(rows: Rows) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        let rows = ui.add_view(ui.root(), rows, Size::new(50, 50)).unwrap();
        let mut desk = Self { ui, canvas: Canvas::new(SCREEN).unwrap(), rows };
        desk.show();
        desk
    }

    fn show(&mut self) -> Rect {
        self.ui.layout(self.canvas.size());
        self.ui.paint(&mut self.canvas)
    }

    fn view(&self) -> &Rows {
        self.ui.view(self.rows).unwrap()
    }

    fn events(&mut self) -> Vec<ViewEvent> {
        let mut events = Vec::new();
        self.change(|rows| {
            events = std::mem::take(&mut rows.events);
            Response::none()
        });
        events
    }

    fn change(&mut self, change: impl FnOnce(&mut Rows) -> Response<Message>) {
        self.ui.update_view(self.rows, change).unwrap();
    }

    fn send(&mut self, events: &[Event]) -> Vec<Message> {
        for &event in events {
            self.ui.event(event);
        }
        self.ui.take_messages()
    }

    fn pixel(&self, x: i32, y: i32) -> Color {
        self.canvas.pixel(x, y).unwrap()
    }
}

/// A point in the view's row `n`, while it is not scrolled.
const fn row(n: i32) -> Point {
    Point::new(
        LEFT.saturating_add(50),
        LEFT.saturating_add(n.saturating_mul(ROW)).saturating_add(10),
    )
}

const fn press(at: Point, time: u32) -> Event {
    Event::Pressed(at, MouseButton::Left, PLAIN, time)
}

const fn release(at: Point) -> Event {
    Event::Released(at, MouseButton::Left)
}

#[test]
fn an_icon_that_arrives_measures_nothing_and_draws_one_cell() {
    let mut desk = Desk::new(Rows::new(100_000));
    assert_eq!(desk.view().measured, 100_000);
    assert_eq!(desk.view().layouts.len(), 2);
    desk.view().painted.set(0);
    desk.change(|rows| {
        rows.icons[3] = true;
        Response::none().redraw_only(rows.cell(3))
    });
    let drawn = desk.show();
    assert_eq!(drawn, Rect::new(LEFT, LEFT + 60, desk.view().room.w(), ROW));
    let rows = desk.view();
    assert_eq!((rows.measured, rows.layouts.len(), rows.painted.get()), (100_000, 2, 1));
    assert_eq!(desk.pixel(LEFT + 5, LEFT + 65), CLASSIC.active);
    // Another size is one new layout, with the bar that is there, and the same widths.
    desk.canvas = Canvas::new(Size::new(280, 180)).unwrap();
    desk.show();
    assert_eq!((desk.view().measured, desk.view().layouts.len()), (100_000, 3));
    assert!(desk.show().is_empty());
}

#[test]
fn a_frame_costs_the_same_however_many_rows_there_are() {
    let painted = |count| {
        let desk = Desk::new(Rows::new(count));
        desk.view().painted.get()
    };
    assert_eq!(painted(100), painted(100_000));
}

#[test]
fn the_scrollbar_appears_when_needed_on_the_side_the_axis_says() {
    let mut desk = Desk::new(Rows::new(5));
    let all = Size::new(300 - 22, 200 - 22);
    assert_eq!(desk.view().layouts, [all]);
    desk.change(|rows| {
        *rows = Rows::new(9);
        Response::none().layout()
    });
    desk.show();
    let beside = Size::new(all.w() - i32::from(CLASSIC.scrollbar), all.h());
    assert_eq!(desk.view().layouts, [all, beside]);
    desk.change(|rows| {
        *rows = Rows { axis: Axis::Horizontal, ..Rows::new(99) };
        Response::none().layout()
    });
    desk.show();
    let above = Size::new(all.w(), all.h() - i32::from(CLASSIC.scrollbar));
    // The bar that is there is tried first.
    assert_eq!(desk.view().layouts, [above]);
    assert_eq!(desk.pixel(150, 200 - 14), CLASSIC.trough);
    desk.change(|rows| {
        *rows = Rows::new(2);
        Response::none().layout()
    });
    desk.show();
    assert_eq!(desk.view().layouts.last(), Some(&all), "it goes when it is not needed");
}

#[test]
fn both_layouts_may_tell_the_application_something() {
    let mut desk = Desk::new(Rows::new(99));
    let messages = desk.ui.take_messages();
    assert_eq!(messages, [Message::Shown(0, 8), Message::Shown(0, 8)]);
    assert!(!desk.ui.has_messages());
}

#[test]
fn the_scrollbar_scrolls_and_repeats_while_it_is_held() {
    let mut desk = Desk::new(Rows::new(99));
    let down_arrow = Point::new(300 - 15, 200 - 15);
    desk.send(&[press(down_arrow, 0)]);
    assert_eq!(desk.view().position, 20);
    desk.show();
    assert_eq!(desk.pixel(300 - 15, 200 - 24), CLASSIC.active);
    assert_eq!(desk.ui.next_due(), Some(Duration::from_millis(400)));
    desk.ui.advance(Duration::from_millis(399));
    assert_eq!(desk.view().position, 20);
    desk.ui.advance(Duration::from_millis(1));
    desk.ui.advance(Duration::from_millis(50));
    assert_eq!(desk.view().position, 60);
    // Off the arrow it rests, and let go it is over.
    desk.send(&[Event::PointerMoved(Point::new(5, 5))]);
    desk.ui.advance(Duration::from_millis(50));
    assert_eq!(desk.view().position, 60);
    desk.send(&[release(Point::new(5, 5))]);
    assert_eq!(desk.ui.next_due(), None);
    let bar_events = desk.events();
    assert!(bar_events.iter().all(|e| matches!(e, ViewEvent::ScrollTo(_) | ViewEvent::Focus(_))));
}

#[test]
fn the_scrollbar_follows_a_view_that_redraws_nothing() {
    let mut desk = Desk::new(Rows::new(99));
    let top = |desk: &Desk| desk.pixel(285, 11 + 15 + 3);
    assert_eq!(top(&desk), CLASSIC.face);
    desk.change(|rows| {
        rows.position = 900;
        Response::none()
    });
    let drawn = desk.show();
    assert_eq!((drawn.x(), drawn.w()), (300 - 11 - 15, 15));
    assert_eq!(top(&desk), CLASSIC.trough);
}

#[test]
fn the_shuttle_follows_the_pointer_to_the_end() {
    let mut desk = Desk::new(Rows::new(99));
    desk.send(&[press(Point::new(285, 11 + 15 + 5), 0)]);
    desk.show();
    assert_eq!(desk.pixel(285, 11 + 15 + 3), CLASSIC.active, "held, the shuttle is amber");
    desk.send(&[Event::PointerMoved(Point::new(0, 999))]);
    assert_eq!(desk.view().position, desk.view().scroll().end());
    desk.send(&[Event::PointerMoved(Point::new(0, -999)), release(Point::new(0, 0))]);
    assert_eq!(desk.view().position, 0);
}

#[test]
fn a_press_brings_the_keyboard_first_and_clicks_count_on() {
    let mut desk = Desk::new(Rows::new(99));
    let mut messages = Vec::new();
    for time in [0, 200, 400, 600] {
        messages.extend(desk.send(&[press(row(2), time), release(row(2))]));
    }
    let opened = messages.iter().filter(|&m| *m == Message::Opened(2)).count();
    assert_eq!(opened, 1, "a triple click opens once");
    let counts: Vec<u8> = desk
        .events()
        .iter()
        .filter_map(|e| if let ViewEvent::Pressed { count, .. } = e { Some(*count) } else { None })
        .collect();
    assert_eq!(counts, [1, 2, 3, 4]);

    let mut desk = Desk::new(Rows::new(99));
    desk.send(&[press(row(2), u32::MAX - 100)]);
    assert!(matches!(
        desk.events()[..],
        [ViewEvent::Focus(true), ViewEvent::Pressed { count: 1, .. }]
    ));
    // The clock wraps; a slow one, one elsewhere and one with another button start again.
    let right = Event::Pressed(row(4), MouseButton::Right, PLAIN, 1500);
    let rest = [press(row(2), 200), press(row(2), 601), press(row(4), 700), right];
    desk.send(&rest);
    let counts = desk
        .events()
        .into_iter()
        .filter_map(|e| if let ViewEvent::Pressed { count, .. } = e { Some(count) } else { None });
    assert_eq!(counts.collect::<Vec<_>>(), [2, 1, 1, 1]);
}

#[test]
fn every_button_goes_to_the_view_until_the_last_is_up() {
    let mut desk = Desk::new(Rows::new(3));
    let other = desk.ui.add(desk.ui.root(), Button::new("Other", Message::Other)).unwrap();
    desk.show();
    drop(desk.ui.take_messages());
    let rect = desk.ui.rect(other).unwrap();
    let outside = Point::new(rect.center(0), rect.middle(0));
    let right = MouseButton::Right;
    desk.send(&[press(row(0), 0), Event::PointerMoved(outside)]);
    desk.send(&[Event::Pressed(outside, right, PLAIN, 0), release(outside)]);
    desk.send(&[Event::PointerMoved(row(1))]);
    let messages = desk.send(&[Event::Released(outside, right), Event::PointerMoved(row(0))]);
    assert!(!messages.contains(&Message::Other));
    let seen: Vec<_> = desk
        .events()
        .into_iter()
        .filter_map(|event| {
            if let ViewEvent::Pressed { button, .. } = event {
                Some((Some(button), true, true))
            } else if let ViewEvent::Released { button, .. } = event {
                Some((Some(button), false, false))
            } else if let ViewEvent::Moved { down, .. } = event {
                Some((None, down.left, down.right))
            } else {
                None
            }
        })
        .collect();
    let left = MouseButton::Left;
    assert_eq!(
        seen,
        [
            (Some(left), true, true),
            (None, true, false),
            (Some(right), true, true),
            (Some(left), false, false),
            (None, false, true),
            (Some(right), false, false),
        ]
    );
    // A press that began on the button never shows in the view, and the button still works.
    desk.send(&[press(outside, 9000), Event::PointerMoved(row(0)), Event::PointerMoved(outside)]);
    assert_eq!(desk.send(&[release(outside)]), [Message::Other]);
    assert_eq!(desk.events(), [ViewEvent::Focus(false)]);
}

#[test]
fn losing_the_window_or_being_disabled_cancels_the_presses() {
    for how in 0..3 {
        let mut desk = Desk::new(Rows::new(3));
        desk.send(&[press(row(0), 0)]);
        desk.events();
        match how {
            0 => desk.ui.event(Event::Active(false)),
            1 => desk.ui.set_enabled(desk.rows, false).unwrap(),
            _ => desk.ui.set_visible(desk.rows, false).unwrap(),
        }
        assert_eq!(desk.events().first(), Some(&ViewEvent::Cancelled), "{how}");
        desk.send(&[Event::PointerMoved(row(1)), release(row(1))]);
        assert!(
            !desk
                .events()
                .iter()
                .any(|e| matches!(e, ViewEvent::Moved { .. } | ViewEvent::Released { .. }))
        );
    }
}

#[test]
fn side_buttons_go_to_the_application_and_never_to_the_view() {
    let mut desk = Desk::new(Rows::new(3));
    drop(desk.ui.take_messages());
    desk.ui.on_button(|button| Some(Message::Side(button)));
    let back = MouseButton::Back;
    let sent = desk.send(&[Event::Pressed(row(0), back, PLAIN, 0), Event::Released(row(0), back)]);
    assert_eq!(sent, [Message::Side(back)]);
    assert_eq!(desk.events(), []);
}

#[test]
fn messages_keep_their_order_and_unused_keys_go_on() {
    let mut desk = Desk::new(Rows::new(3));
    drop(desk.ui.take_messages());
    desk.ui.on_key(|key, _| (key == Key::F(2)).then_some(Message::Other));
    desk.ui.focus(desk.rows).unwrap();
    let key = |key| Event::Key(key, PLAIN);
    assert_eq!(desk.send(&[key(Key::Enter)]), [Message::Selected(0), Message::Opened(0)]);
    assert_eq!(desk.send(&[key(Key::F(2))]), [Message::Other]);
    assert!(!desk.ui.take_bell());
    desk.send(&[key(Key::Char('?'))]);
    assert!(desk.ui.take_bell() && !desk.ui.take_bell());
}

#[test]
fn timers_fire_once_in_order_and_can_be_stopped() {
    let mut desk = Desk::new(Rows::new(3));
    desk.ui.focus(desk.rows).unwrap();
    let key = |c| Event::Key(Key::Char(c), PLAIN);
    let timers = |desk: &mut Desk| {
        let mut events = desk.events();
        events.retain(|event| matches!(event, ViewEvent::Timer(_)));
        events
    };
    desk.send(&[key('t')]);
    assert_eq!(desk.ui.next_due(), Some(Duration::from_millis(1)), "never at once");
    desk.ui.advance(Duration::from_secs(9));
    desk.ui.advance(Duration::from_secs(9));
    assert_eq!(timers(&mut desk), [ViewEvent::Timer(2), ViewEvent::Timer(1)]);
    // Setting it again starts it again.
    desk.send(&[key('t')]);
    desk.ui.advance(Duration::from_millis(60));
    desk.send(&[key('t')]);
    desk.ui.advance(Duration::from_millis(60));
    assert_eq!(timers(&mut desk), [ViewEvent::Timer(2), ViewEvent::Timer(2)]);
    desk.send(&[key('s')]);
    assert_eq!(desk.ui.next_due(), None);
}

#[test]
fn the_wheel_scrolls_what_is_under_the_pointer() {
    let mut desk = Desk::new(Rows::new(99));
    desk.send(&[Event::Wheel(row(1), 120, PLAIN)]);
    assert_eq!(desk.view().position, 60);
    desk.send(&[Event::Wheel(row(1), -1200, PLAIN), Event::Wheel(Point::new(2, 2), 120, PLAIN)]);
    assert_eq!(desk.view().position, 0);
}

#[test]
fn the_keyboards_place_shows_only_once_the_keyboard_is_used() {
    let mut desk = Desk::new(Rows::new(3));
    let corner = |desk: &mut Desk| {
        desk.show();
        [desk.pixel(LEFT, LEFT), desk.pixel(LEFT + 1, LEFT)]
    };
    desk.send(&[press(row(0), 0), release(row(0))]);
    assert_eq!(corner(&mut desk), [CLASSIC.selected; 2]);
    desk.send(&[Event::Key(Key::Enter, PLAIN)]);
    assert!(corner(&mut desk).contains(&CLASSIC.text_on_selected));
    desk.send(&[press(row(0), 0), release(row(0))]);
    assert_eq!(corner(&mut desk), [CLASSIC.selected; 2]);
    desk.send(&[Event::Active(false)]);
    assert_eq!(corner(&mut desk), [CLASSIC.selected_inactive; 2]);
}

#[test]
fn another_theme_lays_a_view_out_again() {
    let mut desk = Desk::new(Rows::new(99));
    let before = desk.view().room;
    let mut theme = CLASSIC;
    theme.scrollbar = 30;
    desk.ui.set_theme(theme);
    desk.show();
    assert_eq!(desk.view().room.w(), before.w() - 15);
    theme.view = Color::rgb(1, 2, 3);
    desk.ui.set_theme(theme);
    let layouts = desk.view().layouts.len();
    desk.show();
    assert_eq!(desk.view().layouts.len(), layouts + 1, "colours may be kept too");
}

#[test]
fn a_removed_view_is_gone() {
    let mut desk = Desk::new(Rows::new(3));
    desk.ui.focus(desk.rows).unwrap();
    desk.send(&[Event::Key(Key::Char('t'), PLAIN), press(row(0), 0)]);
    desk.ui.remove(desk.rows).unwrap();
    assert!(desk.ui.view(desk.rows).is_err());
    assert_eq!(desk.ui.update_view(desk.rows, |_| Response::none()), Err(UiError::Gone));
    assert_eq!(desk.ui.next_due(), None);
    desk.send(&[Event::PointerMoved(row(1)), release(row(1))]);
    desk.show();
}

#[derive(Clone, Debug)]
enum Step {
    Event(Event),
    Icon(usize),
    Count(usize),
    Turn,
    Wait(u16),
    Size(i32, i32),
}

fn any_step() -> impl Strategy<Value = Step> {
    let point = || (-20..320_i32, -20..220_i32).prop_map(|(x, y)| Point::new(x, y));
    let button = || prop::sample::select(vec![MouseButton::Left, MouseButton::Right]);
    let keys = vec![Key::Tab, Key::Enter, Key::Down, Key::Char('t'), Key::F(2)];
    prop_oneof![
        4 => (point(), button()).prop_map(|(at, b)| Step::Event(Event::Pressed(at, b, PLAIN, 0))),
        3 => (point(), button()).prop_map(|(at, b)| Step::Event(Event::Released(at, b))),
        3 => point().prop_map(|at| Step::Event(Event::PointerMoved(at))),
        2 => (point(), -400..400_i32).prop_map(|(at, n)| Step::Event(Event::Wheel(at, n, PLAIN))),
        3 => prop::sample::select(keys).prop_map(|key| Step::Event(Event::Key(key, PLAIN))),
        1 => any::<bool>().prop_map(|on| Step::Event(Event::Active(on))),
        2 => (0..20_usize).prop_map(Step::Icon),
        1 => (1..40_usize).prop_map(Step::Count),
        1 => Just(Step::Turn),
        1 => (0..900_u16).prop_map(Step::Wait),
        1 => (0..320_i32, 0..220_i32).prop_map(|(w, h)| Step::Size(w, h)),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn partial_drawing_of_a_view_equals_drawing_everything(
        steps in prop::collection::vec(any_step(), 1..25),
    ) {
        let mut desk = Desk::new(Rows::new(30));
        desk.ui.add(desk.ui.root(), Button::new("Other", Message::Other)).unwrap();
        for step in steps {
            match step {
                Step::Event(event) => desk.ui.event(event),
                Step::Icon(row) => desk.change(|rows| {
                    if let Some(icon) = rows.icons.get_mut(row) {
                        *icon = !*icon;
                    }
                    Response::none().redraw_only(rows.cell(row))
                }),
                Step::Count(count) => desk.change(|rows| {
                    let position = rows.position;
                    *rows = Rows { position, axis: rows.axis, ..Rows::new(count) };
                    Response::none().layout()
                }),
                Step::Turn => desk.change(|rows| {
                    rows.axis =
                        if rows.axis == Axis::Vertical { Axis::Horizontal } else { Axis::Vertical };
                    Response::none().layout()
                }),
                Step::Wait(time) => desk.ui.advance(Duration::from_millis(time.into())),
                // A window gets an empty canvas only with a new size.
                Step::Size(w, h) if Size::new(w, h) != desk.canvas.size() => {
                    desk.canvas = Canvas::new(Size::new(w, h)).unwrap();
                }
                Step::Size(..) => {}
            }
            desk.show();
            let all = Rect::of(desk.canvas.size());
            let partial = desk.canvas.rows(all).to_vec();
            desk.ui.event(Event::Exposed(all));
            desk.show();
            prop_assert!(partial == desk.canvas.rows(all), "stale pixels are left on the screen");
        }
    }
}

const fn moved(at: Point) -> Event {
    Event::PointerMoved(at)
}

/// What a hovering view hears of a point of the window.
const fn over(at: Point) -> ViewEvent {
    ViewEvent::Hover(Some(Point::new(at.x.saturating_sub(LEFT), at.y.saturating_sub(LEFT))))
}

const LEFT_IT: ViewEvent = ViewEvent::Hover(None);

#[test]
fn a_view_that_asks_hears_of_the_pointer_without_a_button() {
    let mut desk = Desk::new(Rows::new(99));
    desk.send(&[moved(row(1))]);
    assert_eq!(desk.events(), [], "nobody asked");
    let mut desk = Desk::new(Rows { hovers: true, ..Rows::new(99) });
    desk.send(&[moved(row(1)), moved(row(1)), moved(row(2)), moved(Point::new(1, 1))]);
    assert_eq!(desk.events(), [over(row(1)), over(row(2)), LEFT_IT]);
    // The bar at the side is none of the view.
    desk.send(&[
        moved(row(1)),
        moved(Point::new(300 - 15, 100)),
        moved(row(1)),
        Event::PointerLeft,
    ]);
    assert_eq!(desk.events(), [over(row(1)), LEFT_IT, over(row(1)), LEFT_IT]);
    desk.send(&[Event::PointerLeft]);
    desk.show();
    assert_eq!(desk.events(), []);
}

#[test]
fn a_press_ends_hovering_until_the_release() {
    let mut desk = Desk::new(Rows { hovers: true, ..Rows::new(99) });
    desk.send(&[moved(row(1)), press(row(1), 0), moved(row(2))]);
    desk.show();
    let is_hover = |event: &ViewEvent| matches!(event, ViewEvent::Hover(_));
    assert_eq!(desk.events().into_iter().filter(is_hover).count(), 1, "only before the press");
    desk.send(&[release(row(2))]);
    assert_eq!(desk.events().last(), Some(&over(row(2))));
    desk.send(&[press(row(2), 0), moved(Point::new(-50, 0)), Event::PointerLeft]);
    assert!(!desk.events().iter().any(is_hover));
    desk.send(&[release(Point::new(-50, 0))]);
    assert_eq!(desk.events().last(), Some(&LEFT_IT));
}

#[test]
fn a_view_that_moves_under_the_pointer_is_told_again() {
    let mut desk = Desk::new(Rows { hovers: true, ..Rows::new(99) });
    desk.send(&[moved(row(1))]);
    desk.events();
    desk.send(&[Event::Wheel(row(1), 120, PLAIN)]);
    desk.show();
    assert_eq!(desk.events().last(), Some(&over(row(1))), "another row is there now");
    desk.show();
    assert_eq!(desk.events(), [], "and once is enough");
    desk.change(|_| Response::none().layout());
    desk.show();
    assert_eq!(desk.events(), [over(row(1))]);
    // One that can no longer be used is left.
    desk.ui.set_enabled(desk.rows, false).unwrap();
    desk.show();
    assert_eq!(desk.events(), [LEFT_IT]);
    desk.ui.set_enabled(desk.rows, true).unwrap();
    desk.send(&[moved(row(1))]);
    // While a menu is open its subject stays as it looks.
    desk.events();
    desk.ui.open_menu(
        paranoid_ui::Menu::new().item(paranoid_ui::MenuItem::new("Item", Message::Other)),
    );
    desk.send(&[Event::PointerLeft]);
    desk.show();
    assert!(!desk.events().contains(&LEFT_IT));
    desk.ui.dismiss_menu();
    desk.show();
    assert_eq!(desk.events().last(), Some(&LEFT_IT));
}

#[test]
fn a_part_of_a_view_has_a_tip_of_its_own() {
    let mut desk = Desk::new(Rows::new(99));
    let rest = |desk: &mut Desk, at, milliseconds| {
        desk.send(&[moved(at)]);
        desk.ui.advance(Duration::from_millis(milliseconds));
        desk.show();
        desk.ui.popups().pop().map(|plan| (plan.is_tip, plan.anchor))
    };
    let below = |n: i32| Some((true, Rect::new(row(n).x, LEFT + n * ROW, 1, ROW)));
    assert_eq!(rest(&mut desk, row(0), 499), None);
    assert_eq!(rest(&mut desk, row(0), 500), below(0), "below the row, not the view");
    assert_eq!(rest(&mut desk, row(2), 59), None, "the next is another");
    desk.ui.advance(Duration::from_millis(1));
    assert_eq!(desk.ui.popups().pop().map(|plan| (plan.is_tip, plan.anchor)), below(2));
    assert_eq!(rest(&mut desk, row(1), 5000), None, "an odd row has none");
    // What the view itself was given counts where its parts have nothing to say.
    desk.ui.set_tip(desk.rows, "Rows").unwrap();
    let whole = desk.ui.rect(desk.rows).unwrap();
    assert_eq!(
        rest(&mut desk, row(3), 500),
        Some((true, Rect::new(row(3).x, whole.y(), 1, whole.h())))
    );
    // Another row comes under the pointer: the tip says what is true now, or goes.
    assert_eq!(rest(&mut desk, row(4), 500), below(4));
    desk.change(|rows| {
        rows.names[4] = String::from("Another name");
        Response::none().redraw()
    });
    desk.show();
    assert_eq!(desk.ui.popups().len(), 1);
    // A part that is half out of sight.
    desk.change(|rows| {
        rows.position = 10;
        Response::none().redraw()
    });
    let top = Point::new(row(0).x, LEFT + 2);
    assert_eq!(rest(&mut desk, top, 500), Some((true, Rect::new(top.x, LEFT, 1, 10))));
}
