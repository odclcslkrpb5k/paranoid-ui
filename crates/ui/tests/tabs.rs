//! Tabs, progress bars and what follows the desktop, driven without a window.

use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Action, App, Button, Canvas, Color, Column, Desktop, DragEnd, DragOver, DragPlan, Event,
    FontFiles, Fonts, Got, Id, Key, Label, Modifiers, Moment, MouseButton, Order, Panel, Point,
    Program, Progress, Rect, Size, TabBar, TabId, TextSize, Ui, UiError, Window, WindowId,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const LEFT: MouseButton = MouseButton::Left;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Selected(TabId),
    Close(TabId),
    Moved(TabId, usize),
    Other,
}

struct Desk {
    ui: Ui<Message>,
    canvas: Canvas,
    bar: Id<TabBar<Message>>,
    tabs: Vec<TabId>,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(titles: &[&str]) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        let bar = TabBar::new()
            .on_select(Message::Selected)
            .on_close(Message::Close)
            .on_move(Message::Moved);
        let bar = ui.add(ui.root(), bar).unwrap();
        let tabs = titles.iter().map(|&title| ui.add_tab(bar, title).unwrap()).collect();
        let canvas = Canvas::new(Size::new(400, 200)).unwrap();
        let mut desk = Self { ui, canvas, bar, tabs };
        desk.show();
        desk
    }

    fn show(&mut self) -> Rect {
        self.ui.layout(self.canvas.size());
        self.ui.paint(&mut self.canvas)
    }

    fn send(&mut self, events: &[Event]) -> Vec<Message> {
        for &event in events {
            self.ui.event(event);
        }
        self.show();
        self.ui.take_messages()
    }

    /// `x` pixels from the start of the bar, in the middle of its height.
    fn at(&self, x: i32) -> Point {
        let rect = self.ui.rect(self.bar).unwrap();
        Point::new(rect.x() + x, rect.middle(0))
    }

    fn press(&mut self, x: i32) -> Vec<Message> {
        self.send(&[Event::Pressed(self.at(x), LEFT, PLAIN, 0)])
    }

    fn drag(&mut self, x: i32) -> Vec<Message> {
        self.send(&[Event::PointerMoved(self.at(x))])
    }

    fn release(&mut self, x: i32) -> Vec<Message> {
        self.send(&[Event::Released(self.at(x), LEFT)])
    }

    fn selected(&self) -> usize {
        let selected = self.ui.selected_tab(self.bar).unwrap().unwrap();
        self.order().iter().position(|&tab| tab == selected).unwrap()
    }

    fn order(&self) -> Vec<TabId> {
        self.ui.tabs(self.bar).unwrap()
    }

    fn pixel(&self, at: Point) -> Color {
        self.canvas.pixel(at.x, at.y).unwrap()
    }
}

// Every "WWWW" is 48 pixels wide, with 12 around it and 17 for its cross: 77 in all, after 2.
const FOUR: [&str; 4] = ["WWWW"; 4];

#[test]
fn a_press_selects_a_tab_and_shows_its_page_alone() {
    let mut desk = Desk::new(&FOUR);
    let page = |desk: &mut Desk, tab: usize| {
        let page = desk.ui.add(desk.ui.root(), Column::new()).unwrap();
        let label = desk.ui.add(page, Button::new("in it", Message::Other)).unwrap();
        desk.ui.set_tab_page(desk.bar, desk.tabs[tab], page).unwrap();
        label
    };
    let (one, two) = (page(&mut desk, 0), page(&mut desk, 1));
    desk.show();
    let below = desk.ui.rect(one).unwrap();
    assert!(!below.is_empty());
    assert_eq!(desk.press(2 + 77 + 5), [Message::Selected(desk.tabs[1])]);
    assert_eq!(desk.release(2 + 77 + 5), []);
    assert_eq!(desk.selected(), 1);
    assert_eq!(desk.ui.rect(two).unwrap(), below, "the pages take the same place");
    // The page that is hidden takes no keys either.
    desk.ui.focus(one).unwrap();
    assert_eq!(desk.send(&[Event::Key(Key::Enter, PLAIN)]), []);
    assert_eq!(desk.press(2 + 77 + 5), [], "it is selected already");
}

#[test]
fn the_cross_and_the_middle_button_ask_to_close() {
    let mut desk = Desk::new(&FOUR);
    // The cross ends 6 before the tab does, and is 13 wide.
    let cross = 2 + 2 * 77 - 12;
    assert_eq!(desk.press(cross), []);
    let lit = desk.at(cross);
    assert_eq!(desk.pixel(Point::new(lit.x - 4, lit.y - 1)), CLASSIC.active);
    assert_eq!(desk.release(cross), [Message::Close(desk.tabs[1])]);
    assert_eq!(desk.selected(), 0, "closing is the application's to do, and selects nothing");
    desk.press(cross);
    assert_eq!(desk.release(5), [], "let go elsewhere");
    let middle = Event::Pressed(desk.at(5), MouseButton::Middle, PLAIN, 0);
    assert_eq!(desk.send(&[middle]), [Message::Close(desk.tabs[0])]);
}

#[test]
fn removing_a_tab_selects_the_next_or_the_last() {
    let mut desk = Desk::new(&FOUR);
    let [a, b, c, d] = desk.tabs[..] else { panic!("four tabs") };
    desk.ui.select_tab(desk.bar, b).unwrap();
    let selected = |desk: &Desk| desk.ui.selected_tab(desk.bar).unwrap();
    for (tab, then) in [(b, Some(c)), (a, Some(c)), (c, Some(d)), (d, None)] {
        desk.ui.remove_tab(desk.bar, tab).unwrap();
        assert_eq!(selected(&desk), then);
    }
    assert_eq!(desk.ui.remove_tab(desk.bar, a), Err(UiError::Gone));
    assert_eq!(desk.ui.take_messages(), []);
    let new = desk.ui.add_tab(desk.bar, "new").unwrap();
    assert!(!desk.tabs.contains(&new) && selected(&desk) == Some(new));
}

#[test]
fn a_tab_is_dragged_past_the_middle_of_its_neighbours() {
    let mut desk = Desk::new(&FOUR);
    let [a, b, c, d] = desk.tabs[..] else { panic!("four tabs") };
    desk.press(20);
    desk.drag(27);
    desk.drag(20 + 77);
    assert_eq!(desk.order(), [a, b, c, d], "not yet past the middle");
    desk.drag(2 + 77 + 40);
    assert_eq!(desk.order(), [b, a, c, d]);
    desk.drag(999);
    assert_eq!(desk.order(), [b, c, d, a]);
    desk.drag(2 + 77 + 30);
    assert_eq!(desk.order(), [b, a, c, d]);
    desk.drag(2 + 77 - 10);
    assert_eq!(desk.order(), [b, a, c, d], "over the neighbour, not past its middle");
    assert_eq!(desk.release(2 + 77 + 30), [Message::Moved(a, 1)]);
    // A press that hardly moves is no drag, and one that is cancelled says nothing.
    desk.press(20);
    desk.drag(28);
    assert_eq!(desk.release(28), []);
    desk.press(20);
    desk.drag(120);
    desk.send(&[Event::Active(false)]);
    assert_eq!(desk.release(120), []);
}

#[test]
fn tabs_that_do_not_fit_scroll_and_the_selected_one_is_in_sight() {
    let titles = ["WWWW"; 12];
    let mut desk = Desk::new(&titles);
    let width = desk.ui.rect(desk.bar).unwrap().w();
    assert_eq!(width, 380);
    // Two arrows of 15 at the end. The last tab is far off to the right.
    assert_eq!(desk.press(5), []);
    desk.release(5);
    desk.press(width - 5);
    desk.release(width - 5);
    // One step is 180: the third tab starts at 154, and so 26 before the start now.
    assert_eq!(desk.press(10), [Message::Selected(desk.tabs[2])]);
    desk.release(10);
    assert_eq!(desk.press(20), [], "it has come wholly in sight");
    desk.release(20);
    desk.send(&[Event::Key(Key::End, PLAIN)]);
    assert_eq!(desk.selected(), 11);
    assert_eq!(desk.press(width - 30 - 40), [], "the last one is there");
    desk.release(width - 30 - 40);
    let wheel = Event::Wheel(desk.at(5), -120, PLAIN);
    desk.send(&[wheel; 9]);
    assert_eq!(desk.press(5), [Message::Selected(desk.tabs[0])]);
}

#[test]
fn a_bar_for_one_tab_can_hide() {
    let mut desk = Desk::new(&[]);
    let bar = desk.ui.add(desk.ui.root(), TabBar::new().hides_single()).unwrap();
    let label = desk.ui.add(desk.ui.root(), Label::new("below")).unwrap();
    let top = |desk: &mut Desk| {
        desk.show();
        desk.ui.rect(label).unwrap().y()
    };
    let first = desk.ui.add_tab(bar, "one").unwrap();
    let hidden = top(&mut desk);
    desk.ui.add_tab(bar, "two").unwrap();
    assert!(top(&mut desk) > hidden + 20);
    desk.ui.remove_tab(bar, first).unwrap();
    assert_eq!(top(&mut desk), hidden);
}

#[test]
fn the_keyboard_goes_from_tab_to_tab() {
    let mut desk = Desk::new(&FOUR);
    desk.ui.focus(desk.bar).unwrap();
    let tabs = desk.tabs.clone();
    let mut key = |key| desk.send(&[Event::Key(key, PLAIN)]);
    assert_eq!(key(Key::Right), [Message::Selected(tabs[1])]);
    assert_eq!(key(Key::End), [Message::Selected(tabs[3])]);
    assert_eq!(key(Key::Right), []);
    assert_eq!(key(Key::Left), [Message::Selected(tabs[2])]);
    assert_eq!(key(Key::Home), [Message::Selected(tabs[0])]);
}

#[test]
fn progress_is_a_block_as_long_as_its_share() {
    let mut desk = Desk::new(&[]);
    let progress = desk.ui.add(desk.ui.root(), Progress::new()).unwrap();
    let filled = |desk: &mut Desk| {
        desk.show();
        let rect = desk.ui.rect(progress).unwrap();
        let row = (0..rect.w()).map(|x| desk.pixel(Point::new(rect.x() + x, rect.middle(0))));
        row.filter(|&color| color == CLASSIC.selected).count()
    };
    assert_eq!(filled(&mut desk), 0);
    // 378 inside its edge, and an edge of its own on each side.
    for (done, all, block) in
        [(1, 2, 189), (1, 1, 378), (9, 3, 378), (0, 0, 378), (u64::MAX, u64::MAX, 378)]
    {
        desk.ui.set_progress(progress, done, all).unwrap();
        assert_eq!(filled(&mut desk), block - 2, "{done} of {all}");
    }
    assert_eq!(desk.ui.next_due(), None);
    desk.ui.set_busy(progress).unwrap();
    let still = desk.canvas.to_ppm();
    assert_eq!(filled(&mut desk), 94 - 2);
    assert_eq!(desk.ui.next_due(), Some(Duration::from_millis(40)));
    desk.ui.advance(Duration::from_millis(500));
    assert_eq!(filled(&mut desk), 94 - 2);
    assert_ne!(still, desk.canvas.to_ppm(), "it moves");
    desk.ui.set_visible(progress, false).unwrap();
    assert_eq!(desk.ui.next_due(), None, "what nobody sees costs nothing");
}

#[test]
fn a_notice_stands_close_around_its_line() {
    let mut desk = Desk::new(&[]);
    let heights = [Panel::raised(), Panel::notice()].map(|panel| {
        let panel = desk.ui.add(desk.ui.root(), panel).unwrap();
        desk.ui.add(panel, Label::new("text")).unwrap();
        desk.show();
        desk.ui.rect(panel).unwrap().h()
    });
    assert_eq!(heights, [15 + 2 * 12, 15 + 2 * 7]);
}

struct Nothing;

impl App for Nothing {
    type Message = Message;

    fn update(
        &mut self,
        _program: &mut Program<Message>,
        _from: Option<WindowId>,
        _message: Message,
    ) -> Result<(), UiError> {
        Ok(())
    }
}

#[test]
fn every_window_follows_the_fonts_and_habits_of_the_desktop() {
    let fonts = |pixels| Fonts::from_files(FILES, TextSize::pixels(pixels)).unwrap();
    let mut program: Program<Message> = Program::new(fonts(13), CLASSIC).unwrap();
    let open = |program: &mut Program<Message>| {
        let build = |ui: &mut Ui<Message>| ui.add(ui.root(), Label::new("Some text"));
        program.open(Window::new("x"), build).unwrap().unwrap().0
    };
    let first = open(&mut program);
    let size = |program: &mut Program<Message>, id| program.window(id).unwrap().natural_size();
    let before = size(&mut program, first);
    program.set_fonts(fonts(26));
    let second = open(&mut program);
    let after = size(&mut program, first);
    assert!(after.h() > before.h() && after.w() > before.w());
    assert_eq!(size(&mut program, second), after);
    program.set_desktop(&Desktop { double_click_time: Some(100), ..Desktop::default() });
    program.settle(&mut Nothing, None).unwrap();
}

#[derive(Clone, Debug)]
enum Step {
    Event(Event),
    Add(String),
    Remove(usize),
    Select(usize),
    Wait(u16),
    Size(i32),
}

fn any_step() -> impl Strategy<Value = Step> {
    let point = || (-20..420_i32, 0..60_i32).prop_map(|(x, y)| Point::new(x, y));
    let button = prop::sample::select(vec![LEFT, MouseButton::Middle]);
    let keys = vec![Key::Left, Key::Right, Key::End, Key::Tab];
    prop_oneof![
        5 => (point(), button).prop_map(|(at, b)| Step::Event(Event::Pressed(at, b, PLAIN, 0))),
        4 => point().prop_map(|at| Step::Event(Event::Released(at, LEFT))),
        6 => point().prop_map(|at| Step::Event(Event::PointerMoved(at))),
        1 => (point(), -200..200_i32).prop_map(|(at, n)| Step::Event(Event::Wheel(at, n, PLAIN))),
        2 => prop::sample::select(keys).prop_map(|key| Step::Event(Event::Key(key, PLAIN))),
        3 => "[a-zW ]{0,40}".prop_map(Step::Add),
        1 => (0..9_usize).prop_map(Step::Remove),
        1 => (0..9_usize).prop_map(Step::Select),
        1 => (0..900_u16).prop_map(Step::Wait),
        1 => (0..500_i32).prop_map(Step::Size),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(96))]

    #[test]
    fn partial_drawing_of_tabs_equals_drawing_everything(
        steps in prop::collection::vec(any_step(), 1..30),
    ) {
        let mut desk = Desk::new(&["one", "two"]);
        desk.ui.add(desk.ui.root(), Progress::busy()).unwrap();
        for step in steps {
            match step {
                Step::Event(event) => desk.ui.event(event),
                Step::Add(title) => drop(desk.ui.add_tab(desk.bar, title).unwrap()),
                Step::Remove(at) => {
                    if let Some(&tab) = desk.order().get(at) {
                        desk.ui.remove_tab(desk.bar, tab).unwrap();
                    }
                }
                Step::Select(at) => {
                    if let Some(&tab) = desk.order().get(at) {
                        desk.ui.select_tab(desk.bar, tab).unwrap();
                    }
                }
                Step::Wait(time) => desk.ui.advance(Duration::from_millis(time.into())),
                // A window gets an empty canvas only with a new size.
                Step::Size(w) if w != desk.canvas.size().w() => {
                    desk.canvas = Canvas::new(Size::new(w, 120)).unwrap();
                }
                Step::Size(_) => {}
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

#[test]
fn a_tab_goes_where_it_is_put_and_the_selected_one_stays() {
    let mut desk = Desk::new(&["WWWW", "WWWW"]);
    let [first, last] = desk.tabs[..] else { panic!("two tabs") };
    desk.ui.select_tab(desk.bar, last).unwrap();
    let middle = desk.ui.insert_tab(desk.bar, 1, "WWWW").unwrap();
    let front = desk.ui.insert_tab(desk.bar, 0, "WWWW").unwrap();
    let end = desk.ui.insert_tab(desk.bar, 99, "WWWW").unwrap();
    assert_eq!(desk.order(), [front, first, middle, last, end]);
    assert_eq!(desk.ui.selected_tab(desk.bar), Ok(Some(last)));
    // It is where it is shown, too.
    desk.show();
    assert_eq!(desk.press(2 + 2 * 77 + 5), [Message::Selected(middle)]);
}

/// Windows of one program with a bar each, whose application moves tabs between them.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Told {
    Moved(TabId, usize),
    Left(TabId),
    Came(TabId, usize),
}

#[derive(Default)]
struct Log(Vec<(Option<WindowId>, Told)>, Option<Moment>);

impl App for Log {
    type Message = Told;

    fn update(
        &mut self,
        program: &mut Program<Told>,
        from: Option<WindowId>,
        message: Told,
    ) -> Result<(), UiError> {
        self.0.push((from, message));
        self.1 = program.moment();
        Ok(())
    }
}

struct Windows {
    program: Program<Told>,
    log: Log,
    bars: Vec<(WindowId, Id<TabBar<Told>>, Vec<TabId>)>,
}

#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test: a panic is the failure")]
impl Windows {
    fn new(titles: &[&[&str]]) -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, CLASSIC).unwrap();
        let bars = titles.iter().map(|titles| {
            let build = |ui: &mut Ui<Told>| {
                ui.set_margin(0);
                let bar = TabBar::new().on_move(Told::Moved);
                let bar = bar.on_leave(Told::Left).on_arrive(Told::Came);
                let bar = ui.add(ui.root(), bar)?;
                let tabs =
                    titles.iter().map(|&title| ui.add_tab(bar, title)).collect::<Result<_, _>>()?;
                Ok((bar, tabs))
            };
            let (id, (bar, tabs)) = program.open(Window::new("Tabs"), build).unwrap().unwrap();
            program.window(id).unwrap().layout(Size::new(400, 200));
            (id, bar, tabs)
        });
        let bars = bars.collect();
        drop(program.take_orders());
        Self { program, log: Log::default(), bars }
    }

    fn event(&mut self, window: usize, event: Event) {
        self.program.event(&mut self.log, self.bars[window].0, event, None).unwrap();
        self.program.window(self.bars[window].0).unwrap().layout(Size::new(400, 200));
    }

    fn drags(&mut self) -> Vec<(u64, DragPlan)> {
        let orders = self.program.take_orders().into_iter().filter_map(|order| {
            if let Order::Drag(_, number, plan) = order { Some((number, plan)) } else { None }
        });
        orders.collect()
    }

    /// Pulls the first tab of a window down out of its bar.
    fn pull(&mut self, window: usize) -> (u64, DragOver) {
        self.event(window, Event::Pressed(Point::new(10, 12), LEFT, PLAIN, 0));
        for y in [20, 30, 100] {
            self.event(window, Event::PointerMoved(Point::new(14, y)));
        }
        let drags = self.drags();
        assert_eq!(drags.len(), 1);
        let (number, plan) = &drags[0];
        assert!(plan.picture.is_some());
        let over = DragOver {
            at: Point::new(1000, 0),
            formats: plan.formats.clone(),
            actions: plan.actions.clone(),
            asked: plan.actions[0],
        };
        (*number, over)
    }

    fn over(&mut self, window: usize, over: &DragOver, x: i32) -> bool {
        let over = DragOver { at: Point::new(x, 12), ..over.clone() };
        self.program.drag_over(&mut self.log, self.bars[window].0, over).unwrap().is_some()
    }

    /// Lets go there, and hands the data over, which is none.
    fn drop(&mut self, window: usize, over: &DragOver, x: i32) -> bool {
        let over = DragOver { at: Point::new(x, 12), ..over.clone() };
        let id = self.bars[window].0;
        let Some((number, _)) = self.program.dropped(&mut self.log, id, &over, None).unwrap()
        else {
            return false;
        };
        let got = Got::Data { format: over.formats[0].clone(), bytes: Vec::new() };
        self.program.clipboard_answer(&mut self.log, id, number, got).unwrap();
        true
    }

    fn told(&mut self) -> Vec<(Option<WindowId>, Told)> {
        std::mem::take(&mut self.log.0)
    }

    fn order(&mut self, window: usize) -> Vec<TabId> {
        let (id, bar, _) = self.bars[window];
        self.program.window(id).unwrap().tabs(bar).unwrap()
    }

    fn picture(&mut self, window: usize) -> Vec<u8> {
        let size = Size::new(400, 200);
        let ui = self.program.window(self.bars[window].0).unwrap();
        ui.layout(size);
        ui.event(Event::Exposed(Rect::of(size)));
        let mut canvas = Canvas::new(size).unwrap();
        ui.paint(&mut canvas);
        canvas.rows(Rect::of(size)).to_vec()
    }
}

// All in one test: which tab is dragged is a matter of the program, as there is one pointer.
#[test]
fn a_tab_goes_to_another_window_or_out_of_all_or_nowhere() {
    let mut all = Windows::new(&[&["one", "two", "three"], &["four", "five"]]);
    let ids: Vec<WindowId> = all.bars.iter().map(|bar| bar.0).collect();
    let tabs: Vec<Vec<TabId>> = all.bars.iter().map(|bar| bar.2.clone()).collect();
    let (one, first) = (tabs[0][0], tabs[0].clone());
    // To the other window, between its two. It shows where, and the tab stays until the application removes it.
    let plain = all.picture(1);
    let (number, over) = all.pull(0);
    assert!(all.over(1, &over, 35));
    let marked = all.picture(1);
    assert_ne!(marked, plain);
    all.program.drag_left(&mut all.log, ids[1]).unwrap();
    assert_eq!(all.picture(1), plain);
    assert!(all.over(1, &over, 35) && all.drop(1, &over, 35));
    assert_eq!(all.picture(1), plain);
    assert_eq!(all.told(), [(Some(ids[1]), Told::Came(one, 1))]);
    all.program.drag_ended(&mut all.log, number, DragEnd::Dropped(Action::Copy), None).unwrap();
    assert_eq!((all.told(), all.order(0)), (vec![], first.clone()));
    // Let go over the desktop, or over a program that says it took it: out of all.
    for end in [DragEnd::Nowhere, DragEnd::Refused, DragEnd::Dropped(Action::Copy)] {
        let (number, over) = all.pull(0);
        assert!(all.over(1, &over, 35));
        all.program.drag_left(&mut all.log, ids[1]).unwrap();
        all.program.drag_wanted(&mut all.log, number, 1, over.formats[0].clone(), true).unwrap();
        let moment = Some(Moment::for_tests(number.try_into().unwrap()));
        all.program.drag_ended(&mut all.log, number, end, moment).unwrap();
        assert_eq!(all.log.1, moment, "or a new window would not get the keyboard");
        assert_eq!(all.told(), [(Some(ids[0]), Told::Left(one))], "{end:?}");
    }
    // Escape: as if nothing had been.
    let (number, over) = all.pull(0);
    all.program.drag_ended(&mut all.log, number, DragEnd::Cancelled, None).unwrap();
    assert_eq!((all.told(), all.order(0)), (vec![], first));
    // No tab is on its way now, whoever says so. And what is no tab is not taken while one is.
    assert!(!all.over(1, &over, 35) && !all.drop(1, &over, 35));
    let (number, over) = all.pull(0);
    let file = DragOver { formats: vec!["text/uri-list".into()], ..over.clone() };
    assert!(!all.over(1, &file, 35));
    // Back into its own bar, at the end: that is a move.
    assert!(all.over(0, &over, 390) && all.drop(0, &over, 390));
    all.program.drag_ended(&mut all.log, number, DragEnd::Dropped(Action::Copy), None).unwrap();
    assert_eq!(all.told(), [(Some(ids[0]), Told::Moved(one, 2))]);
    assert_eq!(all.order(0), [tabs[0][1], tabs[0][2], one]);
}
