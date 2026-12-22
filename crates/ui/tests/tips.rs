//! Tips and shortened labels, driven without a window.

use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Button, Canvas, Event, FontFiles, Fonts, Id, Key, Label, Menu, MenuItem, Modifiers,
    MouseButton, Point, PopupPlan, Rect, Row, Size, TabBar, TextSize, Toggle, Ui,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SCREEN: Size = Size::new(400, 200);
/// A path of 58 characters.
const PATH: &str = "/home/someone/projects/a-folder-with-a-long-name/and-a-file";

struct Desk {
    ui: Ui<()>,
    canvas: Canvas,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        Self { ui: Ui::new(fonts).unwrap(), canvas: Canvas::new(SCREEN).unwrap() }
    }

    fn show(&mut self) {
        self.ui.layout(SCREEN);
        self.ui.paint(&mut self.canvas);
    }

    fn rect<W>(&mut self, id: Id<W>) -> Rect {
        self.show();
        self.ui.rect(id).unwrap()
    }

    /// Moves the pointer 5 pixels into a widget.
    fn point<W>(&mut self, id: Id<W>) -> Point {
        let rect = self.rect(id);
        let at = Point::new(rect.x().saturating_add(5), rect.y().saturating_add(5));
        self.ui.event(Event::PointerMoved(at));
        at
    }

    fn wait(&mut self, milliseconds: u64) {
        self.ui.advance(Duration::from_millis(milliseconds));
        self.show();
    }

    fn tip(&self) -> Option<PopupPlan> {
        let plan = self.ui.popups().pop();
        plan.inspect(|plan| assert!(plan.is_tip))
    }

    /// The width of the text in the tip.
    fn width(&self) -> Option<i32> {
        self.tip().map(|tip| tip.size.w().saturating_sub(12))
    }

    fn rest_on<W>(&mut self, id: Id<W>) -> Option<i32> {
        self.ui.event(Event::PointerLeft);
        self.point(id);
        self.wait(500);
        self.width()
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn width(text: &str) -> i32 {
    let mut desk = Desk::new();
    desk.ui.add(desk.ui.root(), Label::new(text)).unwrap();
    desk.ui.natural_size().w().saturating_sub(20)
}

#[test]
fn a_tip_comes_when_the_pointer_rests_and_goes_with_it() {
    let mut desk = Desk::new();
    let one = desk.ui.add(desk.ui.root(), Button::new("One", ())).unwrap();
    let two = desk.ui.add(desk.ui.root(), Button::new("Two", ())).unwrap();
    let bare = desk.ui.add(desk.ui.root(), Button::new("Bare", ())).unwrap();
    desk.ui.set_tip(one, "The first").unwrap();
    desk.ui.set_tip(two, "The second one").unwrap();
    let at = desk.point(one);
    desk.wait(400);
    desk.ui.event(Event::PointerMoved(Point::new(at.x + 1, at.y)));
    desk.wait(400);
    assert_eq!(desk.tip(), None, "it had moved");
    assert_eq!(desk.ui.next_due(), Some(Duration::from_millis(100)));
    desk.wait(100);
    let tip = desk.tip().unwrap();
    assert_eq!(desk.width(), Some(width("The first")));
    let rect = desk.rect(one);
    assert_eq!(tip.anchor, Rect::new(at.x + 1, rect.y(), 1, rect.h()), "below all of the button");
    assert_eq!(desk.ui.next_due(), None);
    // Where one was, the next comes at once.
    desk.point(two);
    assert_eq!(desk.tip(), None);
    desk.wait(60);
    assert_eq!(desk.width(), Some(width("The second one")));
    desk.point(bare);
    desk.wait(5000);
    assert_eq!(desk.tip(), None);
    assert!(desk.rest_on(one).is_some());
    desk.ui.event(Event::PointerLeft);
    desk.wait(5000);
    assert_eq!(desk.tip(), None, "the pointer is over another window");
}

#[test]
fn whatever_the_user_does_takes_a_tip_away_until_the_pointer_comes_back() {
    let press = |at| Event::Pressed(at, MouseButton::Left, PLAIN, 0);
    let mut desk = Desk::new();
    let one = desk.ui.add(desk.ui.root(), Button::new("One", ())).unwrap();
    let other = desk.ui.add(desk.ui.root(), Button::new("Other", ())).unwrap();
    desk.ui.set_tip(one, "The first").unwrap();
    let at = desk.point(one);
    for event in [
        press(at),
        Event::Key(Key::Char('x'), PLAIN),
        Event::Wheel(at, 120, PLAIN),
        Event::Active(false),
    ] {
        assert!(desk.rest_on(one).is_some());
        desk.ui.event(event);
        assert_eq!(desk.tip(), None, "{event:?}");
        desk.ui.event(Event::Released(at, MouseButton::Left));
        desk.ui.event(Event::PointerMoved(Point::new(at.x + 2, at.y)));
        desk.wait(5000);
        assert_eq!(desk.tip(), None, "{event:?}, and the pointer is still there");
        desk.point(other);
    }
    // Before it came, too.
    desk.ui.event(Event::PointerLeft);
    desk.point(one);
    desk.ui.event(press(at));
    desk.wait(5000);
    assert_eq!(desk.tip(), None);
    desk.ui.event(Event::Released(at, MouseButton::Left));
    // A menu stands alone.
    assert!(desk.rest_on(one).is_some());
    desk.ui.open_menu(Menu::new().item(MenuItem::new("Item", ())));
    assert_eq!(desk.ui.popups().iter().filter(|plan| plan.is_tip).count(), 0);
}

#[test]
fn a_tip_changes_with_its_text_and_goes_with_its_widget() {
    let mut desk = Desk::new();
    let toggle = desk.ui.add(desk.ui.root(), Toggle::check("")).unwrap();
    desk.ui.set_tip(toggle, "Owner: Read").unwrap();
    let before = desk.rest_on(toggle);
    let id = desk.tip().unwrap().id;
    desk.show();
    assert_eq!(desk.tip().unwrap().id, id, "nothing changed");
    desk.ui.set_tip(toggle, "Owner: Read and more").unwrap();
    desk.show();
    assert!(desk.width() > before);
    assert_ne!(desk.tip().unwrap().id, id);
    // A disabled one can still say what it is.
    desk.ui.set_enabled(toggle, false).unwrap();
    assert!(desk.rest_on(toggle).is_some());
    desk.ui.set_tip(toggle, "").unwrap();
    desk.show();
    assert_eq!(desk.tip(), None);
    desk.ui.set_tip(toggle, "Again").unwrap();
    assert!(desk.rest_on(toggle).is_some());
    desk.ui.remove(toggle).unwrap();
    desk.show();
    assert_eq!(desk.tip(), None);
    assert!(desk.ui.set_tip(toggle, "").is_err());
}

#[test]
fn a_shortened_label_uses_the_room_it_gets_and_its_tip_has_the_rest() {
    let whole = width(PATH);
    assert!(whole > 300);
    let mut desk = Desk::new();
    let label = desk.ui.add(desk.ui.root(), Label::new(PATH).shortened(150)).unwrap();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    let short = desk.ui.add(row, Label::new("short").shortened(150)).unwrap();
    let wide = desk.ui.add_expanding(row, Label::new(PATH).shortened(150)).unwrap();
    // The window asks for the 150, and here there is more.
    let asked = 20 + width("short") + 6;
    let natural = desk.ui.natural_size().w();
    assert!((asked + 140..=asked + 150).contains(&natural), "{natural}");
    assert_eq!(desk.rest_on(label), None, "all of it fits in {whole}");
    assert_eq!(desk.rest_on(short), None);
    assert_eq!(desk.rest_on(wide), Some(whole), "beside the other it does not");
    desk.ui.set_tip(wide, "Its own").unwrap();
    assert_eq!(desk.rest_on(wide), Some(width("Its own")));
    desk.ui.set_text(short, "").unwrap();
    desk.ui.set_tip(wide, "").unwrap();
    assert_eq!(desk.rest_on(wide), None, "now it fits");
}

#[test]
fn a_very_long_tip_is_shortened_and_strange_characters_do_nothing() {
    let mut desk = Desk::new();
    let one = desk.ui.add(desk.ui.root(), Button::new("One", ())).unwrap();
    desk.ui.set_tip(one, "W".repeat(100_000)).unwrap();
    let wide = desk.rest_on(one).unwrap();
    assert!((570..=600).contains(&wide), "{wide}");
    desk.ui.set_tip(one, "a\n\u{1b}\0b").unwrap();
    assert_eq!(desk.rest_on(one), Some(width("ab")));
    let tip = desk.tip().unwrap();
    assert_eq!(tip.size.h(), 15 + 12, "one line");
    let mut canvas = Canvas::new(tip.size).unwrap();
    assert_eq!(desk.ui.paint_popup(tip.id, &mut canvas), Rect::of(tip.size));
    assert_eq!(canvas.pixel(0, 0), Some(CLASSIC.light));
    assert_eq!(canvas.pixel(3, 3), Some(CLASSIC.tip));
    assert!(desk.ui.paint_popup(tip.id, &mut canvas).is_empty(), "nothing changed");
    let part = Rect::new(1, 2, 3, 4);
    desk.ui.popup_event(tip.id, Event::Exposed(part));
    assert_eq!(desk.ui.paint_popup(tip.id, &mut canvas), part);
}

#[test]
fn tabs_say_what_they_are_given_or_the_whole_of_a_cut_title() {
    let mut desk = Desk::new();
    let bar = desk.ui.add(desk.ui.root(), TabBar::new()).unwrap();
    let short = desk.ui.add_tab(bar, "WW").unwrap();
    let long = desk.ui.add_tab(bar, PATH).unwrap();
    // A tab is 24 wide and 12 around it; the second starts there.
    let second = desk.rect(bar).x() + 2 + 36;
    assert_eq!(desk.rest_on(bar), None);
    let over_second = |desk: &mut Desk| {
        let y = desk.rect(bar).y() + 9;
        desk.ui.event(Event::PointerMoved(Point::new(second + 20, y)));
        desk.wait(500);
        desk.tip()
    };
    let tip = over_second(&mut desk).unwrap();
    assert_eq!((tip.anchor.x(), desk.width()), (second + 20, Some(width(PATH))));
    desk.ui.set_tab_tip(bar, short, "/home/someone").unwrap();
    desk.ui.set_tab_tip(bar, long, "elsewhere").unwrap();
    desk.show();
    assert_eq!(desk.width(), Some(width("elsewhere")));
    assert_eq!(desk.rest_on(bar), Some(width("/home/someone")));
    // From tab to tab within the bar is from one thing to the next.
    assert!(over_second(&mut desk).is_some());
    desk.ui.remove_tab(bar, long).unwrap();
    desk.show();
    assert_eq!(desk.tip(), None);
    assert!(desk.ui.set_tab_tip(bar, long, "").is_err());
}
