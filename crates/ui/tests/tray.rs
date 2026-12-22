//! An icon in the tray, driven without a panel.

use std::sync::Arc;
use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    App, Event, FontFiles, Fonts, Image, Key, Menu, MenuItem, Modifiers, Moment, MouseButton,
    Order, Point, PopupPlan, Program, Size, TextSize, Tray, UiError, Window, WindowId,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SIZE: Size = Size::new(24, 24);
const INSIDE: Point = Point::new(12, 12);
const LEFT: MouseButton = MouseButton::Left;
const RIGHT: MouseButton = MouseButton::Right;

/// What was heard, from where, and what the user had done.
#[derive(Default)]
struct Log(Vec<(Option<WindowId>, &'static str, Option<Moment>)>);

impl App for Log {
    type Message = &'static str;

    fn update(
        &mut self,
        program: &mut Program<&'static str>,
        from: Option<WindowId>,
        message: &'static str,
    ) -> Result<(), UiError> {
        self.0.push((from, message, program.moment()));
        Ok(())
    }
}

struct Desk {
    program: Program<&'static str>,
    log: Log,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new(change: impl FnOnce(Tray<&'static str>) -> Tray<&'static str>) -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut program = Program::new(fonts, CLASSIC).unwrap();
        program.set_tray(Some(change(tray("Item")))).unwrap();
        Self { program, log: Log::default() }
    }

    fn event(&mut self, event: Event) -> Vec<&'static str> {
        let moment = Some(Moment::for_tests(7));
        self.program.tray_event(&mut self.log, event, SIZE, moment).unwrap();
        self.heard()
    }

    fn heard(&mut self) -> Vec<&'static str> {
        let heard = std::mem::take(&mut self.log.0);
        assert!(heard.iter().all(|(from, ..)| from.is_none()), "no window said it");
        heard.into_iter().map(|(_, message, _)| message).collect()
    }

    fn press(&mut self, button: MouseButton) -> Vec<&'static str> {
        self.event(Event::Pressed(INSIDE, button, PLAIN, 0))
    }

    fn popups(&mut self) -> Vec<PopupPlan> {
        self.program.tray().unwrap().popups()
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn tray(item: &'static str) -> Tray<&'static str> {
    let icon = Arc::new(Image::new(Size::new(1, 1), vec![[0; 4]]).unwrap());
    Tray::new("Name", icon).menu(Menu::new().item(MenuItem::new(item, item)))
}

#[test]
fn a_click_says_so_and_the_right_button_opens_the_menu() {
    let mut desk = Desk::new(|tray| tray.on_click("click"));
    assert_eq!(desk.press(LEFT), Vec::<&str>::new());
    assert_eq!(desk.event(Event::Released(INSIDE, LEFT)), ["click"]);
    desk.press(LEFT);
    let away = Event::Released(Point::new(30, 5), LEFT);
    assert_eq!(desk.event(away), Vec::<&str>::new(), "let go elsewhere");
    assert_eq!(desk.event(Event::Released(INSIDE, LEFT)), Vec::<&str>::new());
    assert_eq!(desk.popups(), Vec::new());
    desk.press(RIGHT);
    let menu = desk.popups()[0];
    assert_eq!(menu.anchor.size(), SIZE, "by all of the icon");
    for event in [
        Event::Pressed(Point::new(20, 10), LEFT, PLAIN, 0),
        Event::Released(Point::new(20, 10), LEFT),
    ] {
        let (app, moment) = (&mut desk.log, Some(Moment::for_tests(7)));
        desk.program.tray_popup_event(app, menu.id, event, moment).unwrap();
    }
    assert_eq!(desk.log.0, [(None, "Item", Some(Moment::for_tests(7)))]);
    desk.log.0.clear();
    assert_eq!(desk.popups(), Vec::new());
    // A press on the icon with its menu open closes that, and is no click.
    desk.press(RIGHT);
    desk.press(LEFT);
    assert_eq!(desk.popups(), Vec::new());
    assert_eq!(desk.event(Event::Released(INSIDE, LEFT)), Vec::<&str>::new());
}

#[test]
fn without_a_message_for_clicks_they_open_the_menu() {
    let mut desk = Desk::new(|tray| tray);
    desk.press(MouseButton::Middle);
    assert_eq!(desk.popups(), Vec::new());
    desk.press(LEFT);
    assert_eq!(desk.popups().len(), 1);
}

#[test]
fn it_has_a_tip_that_can_change() {
    let mut desk = Desk::new(|tray| tray.tip("Longer than its name"));
    let rest = |desk: &mut Desk| {
        desk.event(Event::PointerLeft);
        // Up to its very edge.
        desk.event(Event::PointerMoved(Point::new(0, 0)));
        desk.program.advance(&mut desk.log, Duration::from_millis(500)).unwrap();
        desk.popups()[0]
    };
    assert_eq!(desk.program.next_due(), None);
    let first = rest(&mut desk);
    assert!(first.is_tip);
    desk.program.set_theme(CLASSIC);
    desk.program.set_tray(Some(tray("Item"))).unwrap();
    assert!(rest(&mut desk).size.w() < first.size.w(), "its name");
}

#[test]
fn it_opens_nothing_over_a_popup_window_but_closes_that() {
    let mut desk = Desk::new(|tray| tray.on_click("click"));
    let window = Window::new("Popup").popup().on_closed("closed");
    let popup = desk.program.open(window, |_| Ok(())).unwrap().unwrap().0;
    desk.program
        .tray_event(&mut desk.log, Event::Pressed(INSIDE, LEFT, PLAIN, 0), SIZE, None)
        .unwrap();
    assert_eq!(desk.log.0.pop(), Some((Some(popup), "closed", None)));
    assert_eq!(
        desk.event(Event::Released(INSIDE, LEFT)),
        Vec::<&str>::new(),
        "one press, one thing"
    );
    desk.press(LEFT);
    assert_eq!(desk.event(Event::Released(INSIDE, LEFT)), ["click"]);
}

#[test]
fn it_comes_and_goes_by_order_and_keeps_nothing_running() {
    let mut desk = Desk::new(|tray| tray);
    assert!(!desk.program.is_held());
    desk.program.set_tray(Some(tray("Other"))).unwrap();
    desk.press(LEFT);
    desk.program.set_tray(None).unwrap();
    assert!(desk.program.tray().is_none());
    assert_eq!(desk.press(LEFT), Vec::<&str>::new());
    let orders = desk.program.take_orders().into_iter().filter_map(|order| {
        let Order::Tray(plan) = order else {
            return None;
        };
        Some(plan.map(|plan| (plan.title, plan.icons.len())))
    });
    let shown = Some((String::from("Name"), 1));
    assert_eq!(orders.collect::<Vec<_>>(), [shown.clone(), shown, None]);
}

/// The mouse and keyboard of an open menu are told to whichever window of ours they fall on.
#[test]
fn an_open_menu_hears_of_presses_and_keys_in_other_windows_of_the_program() {
    let mut desk = Desk::new(|tray| tray.on_click("click"));
    let build = |ui: &mut paranoid_ui::Ui<&'static str>| {
        let button = ui.add(ui.root(), paranoid_ui::Button::new("Button", "button"))?;
        ui.focus(button)
    };
    let open = |desk: &mut Desk| {
        let id = desk.program.open(Window::new("Window"), build).unwrap().unwrap().0;
        desk.program.window(id).unwrap().layout(Size::new(100, 60));
        id
    };
    let (one, two) = (open(&mut desk), open(&mut desk));
    let in_window = |desk: &mut Desk, id, event| {
        desk.program.event(&mut desk.log, id, event, None).unwrap();
        std::mem::take(&mut desk.log.0).into_iter().map(|heard| heard.1).collect::<Vec<_>>()
    };
    let nothing = Vec::<&str>::new();
    let click = [Event::Pressed(INSIDE, LEFT, PLAIN, 0), Event::Released(INSIDE, LEFT)];
    desk.press(RIGHT);
    assert_eq!(in_window(&mut desk, one, Event::Key(Key::Down, PLAIN)), nothing);
    assert_eq!(in_window(&mut desk, one, Event::Key(Key::Enter, PLAIN)), ["Item"]);
    desk.press(RIGHT);
    for event in click {
        assert_eq!(in_window(&mut desk, one, event), nothing, "it closes the menu and no more");
    }
    assert_eq!(desk.popups(), Vec::new());
    for event in click {
        in_window(&mut desk, one, event);
    }
    let menu = |desk: &mut Desk| {
        let ui = desk.program.window(two).unwrap();
        ui.open_menu(Menu::new().item(MenuItem::new("Item", "Item")));
    };
    let is_open = |desk: &mut Desk| !desk.program.window(two).unwrap().popups().is_empty();
    menu(&mut desk);
    assert_eq!(in_window(&mut desk, one, click[0]), nothing);
    assert!(!is_open(&mut desk), "between two windows too");
    menu(&mut desk);
    assert_eq!(desk.press(LEFT), nothing);
    assert_eq!(desk.event(Event::Released(INSIDE, LEFT)), nothing);
    assert!(!is_open(&mut desk));
}
