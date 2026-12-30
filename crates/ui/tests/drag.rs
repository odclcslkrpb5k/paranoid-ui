//! Drag and drop, driven without a window system: what `docs/drag.md` promises.

use std::thread;
use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Accept, Action, App, Button, Canvas, Context, Drag, DragEnd, DragOver, DragPlan, Event,
    FontFiles, Fonts, Got, Id, Key, Measure, Menu, MenuItem, Modifiers, MouseButton, Order,
    Painter, Point, Program, Response, Size, TEXT, Taking, TextSize, UiError, Verdict, View,
    ViewEvent, Want, Wanted, Window, WindowId,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const OWN: &str = "application/x-own";
const URIS: &str = "text/uri-list";
const SCREEN: Size = Size::new(300, 200);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Dragging,
    Wanted(Wanted),
    Ended(DragEnd),
    Dropped(&'static str, Got),
    Closed,
    Other,
}

/// The upper half takes drops, the lower does not. The wheel turns that round.
#[derive(Default)]
struct Halves {
    events: Vec<ViewEvent>,
    turned: bool,
    /// Every question about a drag, with where it was.
    asked: Vec<Option<Point>>,
    answer: Option<Verdict>,
}

impl View<Message> for Halves {
    fn layout(&mut self, _cx: &Context<'_>, _text: &mut Measure<'_>) -> Response<Message> {
        Response::none()
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        self.events.push(event);
        match event {
            ViewEvent::Wheel { .. } | ViewEvent::Timer(_) => {
                self.turned = !self.turned;
                Response::none()
            }
            // The press too, though it may not.
            ViewEvent::Moved { .. } | ViewEvent::Pressed { .. } => {
                let drag = Drag::new()
                    .format(OWN, || b"own".to_vec())
                    .later(URIS, Message::Wanted)
                    .text("text")
                    .actions(&[Action::Copy, Action::Ask])
                    .label("3 items")
                    .on_end(Message::Ended);
                Response::none().message(Message::Dragging).drag(drag)
            }
            ViewEvent::Released { .. }
            | ViewEvent::Cancelled
            | ViewEvent::ScrollTo(_)
            | ViewEvent::Key(..)
            | ViewEvent::Focus(_)
            | _ => Response::none(),
        }
    }

    fn paint(&self, _cx: &Context<'_>, _painter: &mut Painter<'_>) {}

    fn drag_over(
        &mut self,
        cx: &Context<'_>,
        over: Option<&DragOver>,
    ) -> (Verdict, Response<Message>) {
        self.asked.push(over.map(|over| over.at));
        let is_upper = over.is_some_and(|over| over.at.y < cx.size.h() / 2);
        let verdict = if is_upper == self.turned { Verdict::No } else { Verdict::Yes(Action::Ask) };
        (self.answer.unwrap_or(verdict), Response::none().redraw())
    }

    fn dropped(&mut self, _cx: &Context<'_>, _over: &DragOver) -> Taking<Message> {
        Taking::read(&[OWN, URIS], |got| Message::Dropped("view", got))
    }
}

#[derive(Default)]
struct Log(Vec<(Option<WindowId>, Message)>);

impl App for Log {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        if matches!(message, Message::Dropped(..))
            && let Some(ui) = from.and_then(|id| program.window(id))
        {
            ui.open_menu(Menu::new().item(MenuItem::new("Copy Here", Message::Other)));
        }
        self.0.push((from, message));
        Ok(())
    }
}

/// A window with the view, and a button below it that takes drops.
struct Desk {
    program: Program<Message>,
    log: Log,
    id: WindowId,
    view: Id<Halves>,
    button: Id<Button<Message>>,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, CLASSIC).unwrap();
        let window = Window::new("File").on_closed(Message::Closed);
        let (id, (view, button)) = program
            .open(window, |ui| {
                let view = ui.add_view(ui.root(), Halves::default(), Size::new(0, 100))?;
                let button = ui.add(ui.root(), Button::new("Folder", Message::Other))?;
                let accept = Accept::first_of(&[OWN, URIS]).actions(&[Action::Ask, Action::Move]);
                ui.accept_drops(button, accept, |got| Message::Dropped("button", got))?;
                Ok((view, button))
            })
            .unwrap()
            .unwrap();
        let mut desk = Self { program, log: Log::default(), id, view, button };
        desk.program.window(id).unwrap().layout(SCREEN);
        drop(desk.program.take_orders());
        desk
    }

    fn ui(&mut self) -> &mut paranoid_ui::Ui<Message> {
        self.program.window(self.id).unwrap()
    }

    fn event(&mut self, event: Event) {
        self.program.event(&mut self.log, self.id, event, None).unwrap();
    }

    fn heard(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.log.0).into_iter().map(|(_, message)| message).collect()
    }

    /// Presses in the view and moves, which starts a drag.
    fn drag(&mut self) -> (u64, DragPlan) {
        self.event(Event::Pressed(Point::new(20, 20), MouseButton::Left, PLAIN, 0));
        self.event(Event::PointerMoved(Point::new(40, 20)));
        let mut drags = self.program.take_orders().into_iter().filter_map(|order| {
            if let Order::Drag(id, number, plan) = order { Some((id, number, plan)) } else { None }
        });
        let (id, number, plan) = drags.next().unwrap();
        assert_eq!(id, self.id);
        (number, plan)
    }

    fn over(&mut self, at: Point) -> Option<Action> {
        self.program.drag_over(&mut self.log, self.id, over(at)).unwrap()
    }

    fn drop(&mut self, at: Point) -> Option<(u64, Want)> {
        self.program.dropped(&mut self.log, self.id, &over(at), None).unwrap()
    }

    fn answer(&mut self, number: u64) {
        self.program.clipboard_answer(&mut self.log, self.id, number, own()).unwrap();
    }

    /// What an order to give something says.
    fn given(&mut self) -> Vec<(u64, Option<Vec<u8>>)> {
        let orders = self.program.take_orders().into_iter().filter_map(|order| {
            if let Order::Give(request, bytes) = order { Some((request, bytes)) } else { None }
        });
        orders.collect()
    }

    fn wanted(&mut self, number: u64, request: u64, format: &str) {
        let (app, format) = (&mut self.log, format.to_owned());
        self.program.drag_wanted(app, number, request, format, true).unwrap();
    }
}

fn over(at: Point) -> DragOver {
    let actions = vec![Action::Copy, Action::Ask];
    DragOver { at, formats: vec![URIS.into(), OWN.into()], actions, asked: Action::Copy }
}

fn own() -> Got {
    Got::Data { format: OWN.into(), bytes: b"own".to_vec() }
}

/// In the upper and in the lower half of the view.
const UPPER: Point = Point::new(100, 20);
const LOWER: Point = Point::new(100, 130);

#[test]
fn only_a_movement_starts_a_drag_and_it_ends_the_press() {
    let mut desk = Desk::new();
    desk.event(Event::Pressed(Point::new(20, 20), MouseButton::Right, PLAIN, 0));
    desk.event(Event::PointerMoved(Point::new(40, 20)));
    desk.event(Event::Released(Point::new(40, 20), MouseButton::Right));
    assert!(desk.program.take_orders().is_empty(), "not with another button");
    desk.heard();
    let (_, plan) = desk.drag();
    assert_eq!(plan.formats, [OWN, URIS, TEXT]);
    assert_eq!(plan.actions, [Action::Copy, Action::Ask]);
    // "3 items" is 43 wide and 15 high here, with 6 around it.
    assert_eq!(plan.picture.unwrap().size(), Size::new(55, 27));
    assert_eq!(desk.heard(), [Message::Dragging, Message::Dragging], "the press and the movement");
    let view = desk.view;
    assert_eq!(desk.ui().view(view).unwrap().events.last(), Some(&ViewEvent::Cancelled));
    desk.event(Event::Released(Point::new(40, 20), MouseButton::Left));
    assert_eq!(desk.ui().view(view).unwrap().events.last(), Some(&ViewEvent::Cancelled));
}

#[test]
fn data_is_given_at_once_or_later_from_any_thread_or_refused_when_forgotten() {
    let mut desk = Desk::new();
    let (number, _) = desk.drag();
    desk.heard();
    desk.wanted(number, 1, OWN);
    desk.wanted(number, 2, "image/png");
    desk.wanted(99, 3, OWN);
    assert_eq!(desk.given(), [(1, Some(b"own".to_vec())), (2, None), (3, None)]);
    for request in [4, 5] {
        desk.wanted(number, request, URIS);
    }
    assert_eq!(desk.given(), []);
    let mut heard = desk.heard().into_iter();
    let (Some(Message::Wanted(first)), Some(Message::Wanted(second))) =
        (heard.next(), heard.next())
    else {
        panic!("two questions")
    };
    assert!(first.is_dropped() && first.format() == URIS && first != second);
    let copy = first.clone();
    thread::spawn(move || first.give(Some(b"late".to_vec()))).join().unwrap();
    copy.give(None);
    drop(copy);
    assert_eq!(desk.given(), [(4, Some(b"late".to_vec()))], "only the first answer counts");
    drop(second);
    assert_eq!(desk.given(), [(5, None)]);
}

#[test]
fn the_end_is_heard_of_once_without_the_window_and_keeps_the_program() {
    let mut desk = Desk::new();
    let (number, _) = desk.drag();
    desk.program.close(desk.id);
    desk.program.settle(&mut desk.log, None).unwrap();
    assert!(desk.program.is_held(), "another program may still want the data");
    desk.wanted(number, 1, URIS);
    desk.log.0.clear();
    for _ in 0..2 {
        desk.program
            .drag_ended(&mut desk.log, number, DragEnd::Lost { given: true }, None)
            .unwrap();
    }
    let ended = Message::Ended(DragEnd::Lost { given: true });
    assert_eq!(desk.log.0, [(Some(desk.id), ended)]);
    assert!(!desk.program.is_held());
}

#[test]
fn a_view_is_asked_where_it_is_and_again_when_it_changes() {
    let mut desk = Desk::new();
    assert_eq!(desk.over(UPPER), Some(Action::Ask));
    assert_eq!(desk.over(LOWER), None);
    assert_eq!(desk.ui().drag_again(), None, "nothing changed");
    // From the view's own corner, 11 in from the window's.
    let view = desk.view;
    assert_eq!(desk.asked_of(view), [Some(Point::new(89, 9)), Some(Point::new(89, 119))]);
    // The wheel goes on working under a drag.
    desk.event(Event::Wheel(LOWER, 120, PLAIN));
    assert_eq!(desk.ui().drag_again(), Some(Some(Action::Ask)));
    assert_eq!(desk.ui().drag_again(), None);
    desk.ui().update_view(view, |_| Response::none()).unwrap();
    assert!(desk.ui().drag_again().is_some());
    desk.ui().layout(Size::new(280, 200));
    assert!(desk.ui().drag_again().is_some());
    desk.asked_of(view);
    desk.program.drag_left(&mut desk.log, desk.id).unwrap();
    desk.program.drag_left(&mut desk.log, desk.id).unwrap();
    assert_eq!(desk.asked_of(view), [None], "told once that it left");
    assert_eq!(desk.ui().drag_again(), None);
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
impl Desk {
    /// What the view was asked since the last time.
    fn asked_of(&mut self, view: Id<Halves>) -> Vec<Option<Point>> {
        let mut asked = Vec::new();
        let ui = self.ui();
        asked.clone_from(&ui.view(view).unwrap().asked);
        ui.update_view(view, |view| {
            view.asked.clear();
            Response::none()
        })
        .unwrap();
        asked
    }

    fn set_answer(&mut self, answer: Verdict) {
        let view = self.view;
        let set = |view: &mut Halves| {
            view.answer = Some(answer);
            Response::none()
        };
        self.ui().update_view(view, set).unwrap();
    }
}

#[test]
fn a_yes_to_what_was_not_offered_is_a_no() {
    let mut desk = Desk::new();
    desk.set_answer(Verdict::Yes(Action::Move));
    assert_eq!(desk.over(UPPER), None);
    assert_eq!(desk.drop(UPPER), None);
}

#[test]
fn a_drop_is_asked_about_once_more_and_its_menu_opens_where_it_was() {
    let mut desk = Desk::new();
    assert!(desk.over(UPPER).is_some());
    desk.set_answer(Verdict::No);
    assert_eq!(desk.drop(UPPER), None, "it changed its mind");
    desk.set_answer(Verdict::Yes(Action::Ask));
    let (number, want) = desk.drop(UPPER).unwrap();
    assert_eq!(want, Want::FirstOf(vec![OWN.into(), URIS.into()]));
    let view = desk.view;
    assert_eq!(desk.asked_of(view).last(), Some(&None), "it takes its highlight away");
    assert_eq!(desk.heard(), []);
    // The data takes its time, and the pointer goes elsewhere.
    desk.event(Event::PointerMoved(Point::new(250, 180)));
    desk.answer(number);
    assert_eq!(desk.heard(), [Message::Dropped("view", own())]);
    let anchor = desk.ui().popups()[0].anchor;
    assert_eq!((anchor.x(), anchor.y()), (UPPER.x + 1, UPPER.y));
}

#[test]
fn data_that_comes_to_a_blocked_or_closed_window_is_dropped() {
    let mut desk = Desk::new();
    let (number, _) = desk.drop(UPPER).unwrap();
    let question = Window::new("Question").follows(desk.id).modal();
    let question = desk.program.open(question, |_| Ok(())).unwrap().unwrap().0;
    desk.answer(number);
    assert_eq!((desk.over(UPPER), desk.drop(UPPER)), (None, None));
    desk.program.close(question);
    desk.answer(number);
    assert_eq!(desk.heard(), [], "not afterwards either");
    let (number, _) = desk.drop(UPPER).unwrap();
    desk.program.close(desk.id);
    desk.answer(number);
    assert_eq!(desk.heard(), [Message::Closed]);
}

#[test]
fn a_button_takes_drops_by_its_rule_and_shows_it() {
    let mut desk = Desk::new();
    let button = desk.button;
    let rect = desk.ui().rect(button).unwrap();
    let at = Point::new(rect.x() + 5, rect.y() + 5);
    let mut canvas = Canvas::new(SCREEN).unwrap();
    let mut lit = |desk: &mut Desk| {
        desk.ui().paint(&mut canvas);
        canvas.pixel(rect.x(), rect.y()) == Some(CLASSIC.drop_target)
    };
    assert!(!lit(&mut desk));
    assert_eq!(desk.over(at), Some(Action::Ask));
    assert!(lit(&mut desk));
    assert_eq!(desk.over(UPPER), Some(Action::Ask));
    assert!(!lit(&mut desk), "it went on to the view");
    let (number, _) = desk.drop(at).unwrap();
    assert!(!lit(&mut desk));
    desk.answer(number);
    assert_eq!(desk.heard(), [Message::Dropped("button", own())]);
    desk.ui().dismiss_menu();
    desk.ui().set_enabled(button, false).unwrap();
    assert_eq!(desk.over(at), None, "disabled");
    desk.ui().set_enabled(button, true).unwrap();
    desk.ui().accept_drops(button, Accept::first_of(&[TEXT]), |_| Message::Other).unwrap();
    assert_eq!(desk.over(at), None, "another format");
    desk.ui().accept_drops(button, Accept::first_of(&[OWN]), |_| Message::Other).unwrap();
    assert_eq!(desk.over(at), Some(Action::Copy));
    desk.ui().refuse_drops(button).unwrap();
    assert_eq!(desk.over(at), None);
}

#[test]
fn a_timer_scrolls_under_a_pointer_that_does_not_move() {
    let mut desk = Desk::new();
    assert_eq!(desk.over(LOWER), None);
    let view = desk.view;
    let start = |_: &mut Halves| Response::none().timer(1, Duration::from_millis(40));
    desk.ui().update_view(view, start).unwrap();
    desk.ui().drag_again();
    desk.program.advance(&mut desk.log, Duration::from_millis(40)).unwrap();
    assert_eq!(desk.ui().drag_again(), Some(Some(Action::Ask)));
}

/// What a view says in words of its own.
enum Own {
    Begun,
    Wanted(Wanted),
    Ended(DragEnd),
    Chosen,
}

impl From<Own> for Message {
    fn from(own: Own) -> Self {
        match own {
            Own::Begun => Self::Dragging,
            Own::Wanted(wanted) => Self::Wanted(wanted),
            Own::Ended(end) => Self::Ended(end),
            Own::Chosen => Self::Other,
        }
    }
}

/// For any program that has a message for each of these.
struct Page;

impl Page {
    fn own_event(event: ViewEvent) -> Response<Own> {
        match event {
            ViewEvent::Pressed { button: MouseButton::Right, .. } => {
                let more = Menu::new().item(MenuItem::new("Copy", Own::Chosen));
                let menu = Menu::new().item(MenuItem::submenu("More", more)).on_dismiss(Own::Begun);
                Response::none().menu(paranoid_ui::Rect::new(0, 0, 10, 10), menu)
            }
            ViewEvent::Moved { .. } => {
                let drag = Drag::new().later(URIS, Own::Wanted).on_end(Own::Ended).text("text");
                Response::none().message(Own::Begun).message(Own::Chosen).drag(drag)
            }
            ViewEvent::Released { .. }
            | ViewEvent::Cancelled
            | ViewEvent::Key(..)
            | ViewEvent::Focus(_)
            | _ => Response::none(),
        }
    }
}

impl<M: From<Own> + 'static> View<M> for Page {
    fn layout(&mut self, _cx: &Context<'_>, _text: &mut Measure<'_>) -> Response<M> {
        Response::none()
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        Self::own_event(event).map(M::from)
    }

    fn paint(&self, _cx: &Context<'_>, _painter: &mut Painter<'_>) {}
}

#[test]
fn a_view_with_messages_of_its_own_has_them_translated_everywhere() {
    let mut desk = Desk::new();
    let build = |ui: &mut paranoid_ui::Ui<Message>| {
        let view = ui.add_view(ui.root(), Page, Size::new(0, 100))?;
        ui.focus(view)
    };
    let (id, ()) = desk.program.open(Window::new("Page"), build).unwrap().unwrap();
    desk.program.window(id).unwrap().layout(SCREEN);
    desk.id = id;
    let press = |button| Event::Pressed(Point::new(20, 20), button, PLAIN, 0);
    // By an item of a menu in a menu, and by leaving it.
    desk.event(press(MouseButton::Right));
    for key in [Key::Down, Key::Right, Key::Enter] {
        desk.event(Event::Key(key, PLAIN));
    }
    assert_eq!(desk.heard(), [Message::Other]);
    desk.event(press(MouseButton::Right));
    desk.event(Event::Key(Key::Escape, PLAIN));
    assert_eq!(desk.heard(), [Message::Dragging]);
    let (number, plan) = desk.drag();
    assert_eq!(plan.formats, [URIS, TEXT]);
    assert_eq!(desk.heard(), [Message::Dragging, Message::Other], "in their order");
    desk.wanted(number, 1, TEXT);
    desk.wanted(number, 2, URIS);
    assert!(
        matches!(desk.heard().as_slice(), [Message::Wanted(wanted)] if wanted.format() == URIS)
    );
    assert_eq!(desk.given(), [(1, Some(b"text".to_vec())), (2, None)]);
    desk.program.drag_ended(&mut desk.log, number, DragEnd::Lost { given: true }, None).unwrap();
    assert_eq!(desk.heard(), [Message::Ended(DragEnd::Lost { given: true })]);
}
