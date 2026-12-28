//! The widgets driven as a person drives them, without a window: events in, messages and pixels
//! out.

use paranoid_ui::theme::{CLASSIC, Theme};
use paranoid_ui::{
    Button, Canvas, Color, Column, Entry, Event, FontFiles, Fonts, Id, Key, Label, Modifiers,
    MouseButton, Panel, Picture, Point, Pointer, Rect, Row, Size, TextSize, Toggle, Ui, UiError,
    from_png,
};
use proptest::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Clicked(&'static str),
    Turned(&'static str, bool),
    Edited(String),
    Submitted,
    Escape,
}
use Message::{Clicked, Edited, Escape, Submitted, Turned};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SHIFT: Modifiers = Modifiers { shift: true, ctrl: false, alt: false, logo: false };

/// A `Ui` with a screen and a hand.
struct Desk {
    ui: Ui<Message>,
    canvas: Canvas,
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new() -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13));
        let canvas = Canvas::new(Size::new(300, 200)).unwrap();
        Self { ui: Ui::new(fonts.unwrap()).unwrap(), canvas }
    }

    /// Lays out and draws, and returns what was drawn.
    fn show(&mut self) -> Rect {
        self.ui.layout(self.canvas.size());
        self.ui.paint(&mut self.canvas)
    }

    fn middle<W>(&self, id: Id<W>) -> Point {
        let rect = self.ui.rect(id).unwrap();
        Point::new(rect.center(0), rect.middle(0))
    }

    fn down(&mut self, at: Point) {
        self.show();
        self.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
    }

    fn up(&mut self, at: Point) -> Vec<Message> {
        self.ui.event(Event::Released(at, MouseButton::Left));
        self.ui.take_messages()
    }

    fn click<W>(&mut self, id: Id<W>) -> Vec<Message> {
        self.show();
        let at = self.middle(id);
        self.down(at);
        self.up(at)
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Vec<Message> {
        self.ui.event(Event::Key(key, held));
        self.ui.take_messages()
    }

    fn type_text(&mut self, text: &str) -> Vec<Message> {
        text.chars().flat_map(|c| self.key(Key::Char(c), PLAIN)).collect()
    }

    /// The colour just inside a widget's top left corner, past its bevel.
    fn fill<W>(&mut self, id: Id<W>) -> Color {
        self.show();
        let rect = self.ui.rect(id).unwrap();
        self.canvas.pixel(rect.x() + 1, rect.y() + 1).unwrap()
    }

    fn corner<W>(&mut self, id: Id<W>) -> Color {
        self.show();
        let rect = self.ui.rect(id).unwrap();
        self.canvas.pixel(rect.x(), rect.y()).unwrap()
    }
}

#[test]
fn a_button_is_amber_and_sunken_while_held_and_clicks_on_release() {
    let mut desk = Desk::new();
    let save = desk.ui.add(desk.ui.root(), Button::new("Save", Clicked("save"))).unwrap();
    assert_eq!((desk.fill(save), desk.corner(save)), (CLASSIC.face, CLASSIC.light));
    let at = desk.middle(save);
    desk.down(at);
    assert_eq!((desk.fill(save), desk.corner(save)), (CLASSIC.active, CLASSIC.shade));
    assert_eq!(desk.ui.take_messages(), []);
    assert_eq!(desk.up(at), [Clicked("save")]);
    assert_eq!((desk.fill(save), desk.corner(save)), (CLASSIC.face, CLASSIC.light));
}

#[test]
fn letting_go_beside_a_button_does_not_click_it() {
    let mut desk = Desk::new();
    let save = desk.ui.add(desk.ui.root(), Button::new("Save", Clicked("save"))).unwrap();
    desk.show();
    let at = desk.middle(save);
    desk.down(at);
    let away = Point::new(at.x, 190);
    desk.ui.event(Event::PointerMoved(away));
    assert_eq!(desk.fill(save), CLASSIC.face, "it is up again while the pointer is away");
    desk.ui.event(Event::PointerMoved(at));
    assert_eq!(desk.fill(save), CLASSIC.active);
    assert_eq!(desk.up(away), []);
    // Going down beside it and up on it does nothing either.
    desk.down(away);
    assert_eq!(desk.up(at), []);
}

#[test]
fn losing_the_window_lets_go_of_a_held_button() {
    let mut desk = Desk::new();
    let save = desk.ui.add(desk.ui.root(), Button::new("Save", Clicked("save"))).unwrap();
    desk.show();
    let at = desk.middle(save);
    desk.down(at);
    desk.ui.event(Event::Active(false));
    assert_eq!(desk.fill(save), CLASSIC.face);
    assert_eq!(desk.up(at), []);
}

#[test]
fn what_is_disabled_or_hidden_is_dead_to_mouse_and_keyboard() {
    let mut desk = Desk::new();
    let panel = desk.ui.add(desk.ui.root(), Panel::titled("Group")).unwrap();
    let inner = desk.ui.add(panel, Button::new("Inner", Clicked("inner"))).unwrap();
    let outer = desk.ui.add(desk.ui.root(), Button::new("Outer", Clicked("outer"))).unwrap();
    assert_eq!(desk.click(inner), [Clicked("inner")]);
    desk.ui.set_enabled(panel, false).unwrap();
    assert_eq!(desk.click(inner), []);
    assert_eq!(desk.key(Key::Enter, PLAIN), [], "it lost the keyboard too");
    desk.key(Key::Tab, PLAIN);
    assert_eq!(desk.key(Key::Enter, PLAIN), [Clicked("outer")]);
    desk.ui.set_enabled(panel, true).unwrap();
    let at = desk.middle(inner);
    desk.ui.set_visible(panel, false).unwrap();
    desk.down(at);
    assert_ne!(desk.up(at), [Clicked("inner")]);
    desk.show();
    assert_eq!(desk.ui.rect(outer).unwrap().y(), 10, "what is hidden takes no room");
}

#[test]
fn a_button_disabled_while_held_does_not_click() {
    let mut desk = Desk::new();
    let save = desk.ui.add(desk.ui.root(), Button::new("Save", Clicked("save"))).unwrap();
    desk.show();
    let at = desk.middle(save);
    desk.down(at);
    desk.ui.set_enabled(save, false).unwrap();
    assert_eq!(desk.up(at), []);
}

#[test]
fn a_check_box_turns_and_a_radio_button_turns_the_others_off() {
    let mut desk = Desk::new();
    let check = Toggle::check("Check").on_change(|on| Turned("check", on));
    let check = desk.ui.add(desk.ui.root(), check).unwrap();
    assert_eq!(desk.click(check), [Turned("check", true)]);
    assert_eq!(desk.key(Key::Char(' '), PLAIN), [Turned("check", false)]);

    let radio = |name| Toggle::radio(name).on_change(move |on| Turned(name, on));
    let one = desk.ui.add(desk.ui.root(), radio("one").on(true)).unwrap();
    let two = desk.ui.add(desk.ui.root(), radio("two")).unwrap();
    assert_eq!(desk.click(two), [Turned("two", true)]);
    assert!(!desk.ui.get(one).unwrap().is_on());
    assert_eq!(desk.click(two), [], "a radio button cannot be turned off by hand");
    assert!(desk.ui.get(two).unwrap().is_on());
    desk.ui.set_on(one, true).unwrap();
    assert!(!desk.ui.get(two).unwrap().is_on());
    desk.ui.set_on(check, true).unwrap();
    assert!(desk.ui.get(one).unwrap().is_on(), "a check box is in no group");
    assert_eq!(desk.ui.take_messages(), [], "the program's own changes send nothing");
}

#[test]
fn an_entry_turns_amber_with_the_keyboard_and_reports_edits() {
    let mut desk = Desk::new();
    let entry = Entry::new().on_change(|text| Edited(text.into())).on_submit(Submitted);
    let entry = desk.ui.add(desk.ui.root(), entry).unwrap();
    assert_eq!((desk.fill(entry), desk.corner(entry)), (CLASSIC.field, CLASSIC.shade));
    desk.click(entry);
    assert_eq!((desk.fill(entry), desk.corner(entry)), (CLASSIC.active, CLASSIC.shade));
    assert_eq!(desk.type_text("hé"), [Edited("h".into()), Edited("hé".into())]);
    assert_eq!(desk.key(Key::Enter, PLAIN), [Submitted]);
    assert_eq!(desk.key(Key::Left, PLAIN), []);
    desk.ui.event(Event::Active(false));
    assert_eq!(desk.fill(entry), CLASSIC.field);
    desk.ui.set_text(entry, "set\n").unwrap();
    assert_eq!(desk.ui.get(entry).unwrap().text(), "set");
    assert_eq!(desk.ui.take_messages(), []);
}

#[test]
fn a_click_puts_the_caret_and_a_drag_selects() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value("iiiiWWWW")).unwrap();
    desk.show();
    let rect = desk.ui.rect(entry).unwrap();
    // Six pixels in is where the text starts; an "i" is 3 wide here.
    let boundary = Point::new(rect.x() + 6 + 4 * 3, rect.middle(0));
    desk.down(boundary);
    desk.up(boundary);
    desk.type_text("|");
    assert_eq!(desk.ui.get(entry).unwrap().text(), "iiii|WWWW");
    desk.down(boundary);
    desk.ui.event(Event::PointerMoved(Point::new(-50, 0)));
    desk.up(Point::new(-50, 0));
    desk.type_text("x");
    assert_eq!(desk.ui.get(entry).unwrap().text(), "x|WWWW");
}

#[test]
fn a_part_of_an_entry_can_be_selected_to_type_over() {
    let mut desk = Desk::new();
    let name = "e\u{301}t\u{e9}.tar.gz";
    for (part, typed) in [
        (0..name.find('.').unwrap(), "x.tar.gz"),
        (0..name.len(), "x"),
        // Ends inside a character, and past the text, do no harm.
        (1..4, "x\u{e9}.tar.gz"),
        (3..999, "e\u{301}x"),
    ] {
        let entry = desk.ui.add(desk.ui.root(), Entry::new().value(name)).unwrap();
        desk.ui.focus(entry).unwrap();
        desk.ui.select(entry, part.clone()).unwrap();
        desk.type_text("x");
        assert_eq!(desk.ui.get(entry).unwrap().text(), typed, "{part:?}");
        assert_eq!(desk.ui.take_messages(), []);
        desk.ui.remove(entry).unwrap();
        assert_eq!(desk.ui.select(entry, 0..1), Err(UiError::Gone));
    }
}

#[test]
fn selected_text_is_white_on_black() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value("MMMM")).unwrap();
    desk.click(entry);
    desk.key(Key::Char('a'), Modifiers { ctrl: true, ..PLAIN });
    desk.show();
    let rect = desk.ui.rect(entry).unwrap();
    let row = (6..40).map(|x| desk.canvas.pixel(rect.x() + x, rect.middle(0)).unwrap());
    let colors: Vec<_> = row.collect();
    assert!(colors.contains(&CLASSIC.selection) && !colors.contains(&CLASSIC.active));
}

#[test]
fn the_caret_of_a_long_text_stays_in_sight() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value(&"W".repeat(200))).unwrap();
    desk.show();
    desk.key(Key::Tab, PLAIN);
    let caret_at = |desk: &mut Desk| {
        desk.show();
        let rect = desk.ui.rect(entry).unwrap();
        let y = rect.middle(0) - 7;
        // Above the capitals only the caret is black.
        (0..rect.w()).find(|x| desk.canvas.pixel(rect.x() + x, y) == Some(CLASSIC.text))
    };
    let width = desk.ui.rect(entry).unwrap().w();
    assert_eq!(caret_at(&mut desk), Some(width - 6));
    desk.key(Key::Home, PLAIN);
    assert_eq!(caret_at(&mut desk), Some(6));
}

#[test]
fn a_secret_is_neither_drawn_nor_printed() {
    let mut desk = Desk::new();
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value("hunter2").secret()).unwrap();
    desk.show();
    let first = desk.canvas.to_ppm();
    desk.ui.set_text(entry, "WWWWWWW").unwrap();
    desk.show();
    assert!(first == desk.canvas.to_ppm(), "two secrets of one length look the same");
    assert!(!format!("{:?}", desk.ui.get(entry).unwrap()).contains('W'));
    assert_eq!(desk.ui.get(entry).unwrap().text(), "WWWWWWW");
}

#[test]
fn tab_goes_round_in_reading_order_and_shift_tab_back() {
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    for name in ["a", "b", "c"] {
        desk.ui.add(row, Button::new(name, Clicked(name))).unwrap();
    }
    let mut pressed = Vec::new();
    for held in [PLAIN, PLAIN, PLAIN, PLAIN, SHIFT, SHIFT] {
        desk.key(Key::Tab, held);
        pressed.extend(desk.key(Key::Enter, PLAIN));
    }
    assert_eq!(pressed, ["a", "b", "c", "a", "c", "b"].map(Clicked));
}

#[test]
fn a_key_nobody_wants_goes_to_the_application() {
    let mut desk = Desk::new();
    desk.ui.on_key(|key, _| (key == Key::Escape || key == Key::Char('s')).then_some(Escape));
    assert_eq!(desk.key(Key::Escape, PLAIN), [Escape]);
    let entry = desk.ui.add(desk.ui.root(), Entry::new()).unwrap();
    desk.ui.focus(entry).unwrap();
    assert_eq!(desk.key(Key::Char('s'), PLAIN), []);
    assert_eq!(desk.key(Key::Char('s'), Modifiers { ctrl: true, ..PLAIN }), [Escape]);
}

#[test]
fn closing_asks_the_application_if_it_wants_to_be_asked() {
    let mut desk = Desk::new();
    desk.ui.on_close(Clicked("close"));
    desk.ui.event(Event::CloseRequested);
    assert!(!desk.ui.closing());
    assert_eq!(desk.ui.take_messages(), [Clicked("close")]);
    let mut plain = Desk::new();
    plain.ui.event(Event::CloseRequested);
    assert!(plain.ui.closing());
}

#[test]
fn room_goes_to_what_expands_and_the_rest_keeps_its_size() {
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Row::new().spacing(4)).unwrap();
    let ok = desk.ui.add(row, Button::new("OK", Clicked("ok"))).unwrap();
    let a = desk.ui.add_expanding(row, Entry::new().columns(1)).unwrap();
    let b = desk.ui.add_expanding(row, Entry::new().columns(1)).unwrap();
    desk.show();
    let [row, ok, a, b] =
        [desk.ui.rect(row), desk.ui.rect(ok), desk.ui.rect(a), desk.ui.rect(b)].map(Result::unwrap);
    assert_eq!((row.x(), row.right()), (10, 290));
    assert_eq!((ok.x(), a.x(), b.x()), (10, ok.right() + 4, a.right() + 4));
    assert_eq!(b.right(), 290);
    assert!((a.w() - b.w()).abs() <= 1);
    assert_eq!((ok.h(), a.h()), (row.h(), row.h()));
}

#[test]
fn a_handle_outlives_its_widget_harmlessly() {
    let mut desk = Desk::new();
    let panel = desk.ui.add(desk.ui.root(), Panel::sunken()).unwrap();
    let old = desk.ui.add(panel, Button::new("Old", Clicked("old"))).unwrap();
    desk.click(old);
    desk.ui.remove(panel).unwrap();
    // The new button may take the old one's place in memory, but not its handle.
    let new = desk.ui.add(desk.ui.root(), Button::new("New", Clicked("new"))).unwrap();
    assert_eq!(desk.ui.set_text(old, "x"), Err(UiError::Gone));
    assert_eq!(desk.ui.rect(old), Err(UiError::Gone));
    assert_eq!(desk.ui.remove(panel), Err(UiError::Gone));
    assert_eq!(desk.key(Key::Enter, PLAIN), [], "the keyboard was on what is gone");
    assert_eq!(desk.click(new), [Clicked("new")]);
    assert_eq!(desk.ui.remove(desk.ui.root()), Err(UiError::Root));
}

#[test]
fn nesting_ends_at_its_limit() {
    let mut desk = Desk::new();
    let mut at = desk.ui.root();
    for _ in 0..32 {
        at = desk.ui.add(at, Column::new()).unwrap();
    }
    assert_eq!(desk.ui.add(at, Label::new("x")), Err(UiError::TooDeep));
    desk.show();
}

#[test]
fn a_theme_changes_colours_and_measures_and_may_change_while_running() {
    const NIGHT: Theme = {
        let mut theme = CLASSIC;
        theme.face = Color::rgb(1, 2, 3);
        theme.light = Color::rgb(4, 5, 6);
        theme.view = Color::rgb(0x20, 0x20, 0x28);
        theme.bevel = 3;
        theme.padding = 9;
        theme.spacing = 20;
        theme.indicator = 21;
        theme
    };
    assert!(NIGHT.is_dark() && !CLASSIC.is_dark());
    let fill = |ui: &mut Ui<Message>| {
        let root = ui.root();
        let panel = ui.add(root, Panel::titled("Panel")).unwrap();
        ui.add(panel, Entry::new().value("text")).unwrap();
        ui.add(panel, Toggle::check("Check").on(true)).unwrap();
        ui.add(root, Button::new("Save", Clicked("save"))).unwrap()
    };
    let tall = || Canvas::new(Size::new(300, 400)).unwrap();
    let mut desk = Desk { canvas: tall(), ..Desk::new() };
    let save = fill(&mut desk.ui);
    desk.show();
    let before = desk.ui.rect(save).unwrap();
    desk.ui.set_theme(NIGHT);
    assert_eq!(desk.show(), Rect::new(0, 0, 300, 400));
    let after = desk.ui.rect(save).unwrap();
    assert_eq!(after.h() - before.h(), 2 * (3 - 1) + 2 * (9 - 5));
    assert_eq!(desk.canvas.pixel(0, 0), Some(NIGHT.face), "the window itself");
    let at = |step| desk.canvas.pixel(after.x() + step, after.y() + step).unwrap();
    assert_eq!([at(0), at(2), at(3)], [NIGHT.light, NIGHT.light, NIGHT.face]);

    // Switched to, or there from the start: the same picture.
    let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
    let mut fresh = Desk { ui: Ui::with_theme(fonts, NIGHT).unwrap(), canvas: tall() };
    fill(&mut fresh.ui);
    fresh.show();
    let (fresh, switched) = (fresh.canvas.to_ppm(), desk.canvas.to_ppm());
    assert_eq!(fresh.len(), switched.len());
    assert!(fresh.iter().eq(&switched), "the two differ");
}

#[test]
fn a_picture_shows_its_image_fades_when_disabled_and_can_change() {
    let image = |bytes: &[u8]| from_png(bytes).unwrap();
    let mut desk = Desk::new();
    let row = desk.ui.add(desk.ui.root(), Row::new()).unwrap();
    let small = image(include_bytes!("../../../fixtures/images/rgba.png"));
    let picture = desk.ui.add(row, Picture::new(small)).unwrap();
    desk.show();
    let rect = desk.ui.rect(picture).unwrap();
    assert_eq!((rect.w(), rect.h()), (2, 2));
    let ink = Color::rgb(250, 120, 30);
    assert_eq!(desk.canvas.pixel(rect.x() + 1, rect.y() + 1), Some(ink));
    assert_eq!(desk.canvas.pixel(rect.x() + 1, rect.y()), Some(CLASSIC.face), "a clear pixel");
    desk.ui.set_enabled(picture, false).unwrap();
    desk.show();
    let faded = ink.over(CLASSIC.face, CLASSIC.disabled_alpha);
    assert_eq!(desk.canvas.pixel(rect.x() + 1, rect.y() + 1), Some(faded));
    desk.ui.set_image(picture, image(include_bytes!("../../../fixtures/images/rgb.png"))).unwrap();
    desk.show();
    assert_eq!(desk.ui.rect(picture).unwrap().h(), 1);
}

#[test]
fn only_what_changed_is_drawn_again() {
    let mut desk = Desk::new();
    let one = desk.ui.add(desk.ui.root(), Button::new("One", Clicked("one"))).unwrap();
    desk.ui.add(desk.ui.root(), Button::new("Two", Clicked("two"))).unwrap();
    assert_eq!(desk.show(), Rect::new(0, 0, 300, 200));
    assert!(desk.show().is_empty());
    desk.ui.event(Event::PointerMoved(desk.middle(one)));
    assert!(desk.show().is_empty(), "a pointer passing over changes nothing");
    let at = desk.middle(one);
    desk.down(at);
    assert_eq!(desk.show(), desk.ui.rect(one).unwrap());
}

/// One thing a user or a program does.
#[derive(Clone, Debug)]
enum Step {
    Event(Event),
    Enable(usize, bool),
    Show(usize, bool),
    Text(usize, String),
    Remove(usize),
}

fn any_step() -> impl Strategy<Value = Step> {
    let point = || (-20..320_i32, -20..220_i32).prop_map(|(x, y)| Point::new(x, y));
    let keys =
        vec![Key::Tab, Key::Enter, Key::Char(' '), Key::Char('w'), Key::Left, Key::Backspace];
    let held = any::<bool>().prop_map(|shift| Modifiers { shift, ..PLAIN });
    prop_oneof![
        4 => (point(), held.clone())
            .prop_map(|(at, held)| Step::Event(Event::Pressed(at, MouseButton::Left, held, 0))),
        4 => point().prop_map(|at| Step::Event(Event::Released(at, MouseButton::Left))),
        3 => point().prop_map(|at| Step::Event(Event::PointerMoved(at))),
        5 => (prop::sample::select(keys), held).prop_map(|(k, h)| Step::Event(Event::Key(k, h))),
        1 => any::<bool>().prop_map(|on| Step::Event(Event::Active(on))),
        1 => (0..6_usize, any::<bool>()).prop_map(|(at, on)| Step::Enable(at, on)),
        1 => (0..6_usize, any::<bool>()).prop_map(|(at, on)| Step::Show(at, on)),
        1 => (0..6_usize, "[a-zW]{0,30}").prop_map(|(at, text)| Step::Text(at, text)),
        1 => (0..6_usize).prop_map(Step::Remove),
    ]
}

#[test]
fn a_press_whose_release_was_lost_leaves_nothing_drawn_as_held() {
    let mut desk = Desk::new();
    let save = desk.ui.add(desk.ui.root(), Button::new("Save", Clicked("save"))).unwrap();
    desk.show();
    let at = desk.middle(save);
    desk.down(at);
    assert_eq!(desk.fill(save), CLASSIC.active);
    desk.down(Point::new(at.x, 190));
    assert_eq!(desk.fill(save), CLASSIC.face);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// The heart of drawing only what changed: whatever happens, the screen ends up exactly as if
    /// everything had been drawn afresh.
    #[test]
    fn partial_drawing_equals_drawing_everything(steps in prop::collection::vec(any_step(), 1..25)) {
        let mut desk = Desk::new();
        let root = desk.ui.root();
        let panel = desk.ui.add(root, Panel::titled("Panel")).unwrap();
        let entry = desk.ui.add(panel, Entry::new().value("some text")).unwrap();
        let check = desk.ui.add(panel, Toggle::check("Check")).unwrap();
        let one = desk.ui.add(panel, Toggle::radio("One")).unwrap();
        let two = desk.ui.add(panel, Toggle::radio("Two")).unwrap();
        let label = desk.ui.add(root, Label::new("Label")).unwrap();
        for step in steps {
            // A step on a widget that an earlier one removed is refused, and that is all.
            macro_rules! with {
                ($at:expr, $method:ident $(, $arg:expr)?) => {
                    match $at {
                        0 => desk.ui.$method(entry $(, $arg)?),
                        1 => desk.ui.$method(check $(, $arg)?),
                        2 => desk.ui.$method(one $(, $arg)?),
                        3 => desk.ui.$method(two $(, $arg)?),
                        _ => desk.ui.$method(label $(, $arg)?),
                    }
                };
            }
            let done = match step {
                Step::Event(event) => {
                    desk.ui.event(event);
                    Ok(())
                }
                Step::Enable(5, on) => desk.ui.set_enabled(panel, on),
                Step::Enable(at, on) => with!(at, set_enabled, on),
                Step::Show(5, on) => desk.ui.set_visible(panel, on),
                Step::Show(at, on) => with!(at, set_visible, on),
                Step::Text(at, text) => with!(at, set_text, &text),
                Step::Remove(5) => desk.ui.remove(panel),
                Step::Remove(at) => with!(at, remove),
            };
            prop_assert!(matches!(done, Ok(()) | Err(UiError::Gone)));
            desk.show();
            let all = Rect::new(0, 0, 300, 200);
            let partial = desk.canvas.rows(all).to_vec();
            desk.ui.event(Event::Exposed(all));
            desk.show();
            prop_assert!(partial == desk.canvas.rows(all), "stale pixels are left on the screen");
        }
    }
}

/// A way to take the keyboard from a secret, which comes first, or to change it.
type Leave = fn(&mut Desk, Id<Entry<Message>>, Id<Entry<Message>>);

/// A window with a secret and another field, the middle of the secret's eye.
#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn secret() -> (Desk, Id<Entry<Message>>, Id<Entry<Message>>, Point) {
    let mut desk = Desk::new();
    let secret = desk.ui.add(desk.ui.root(), Entry::new().value("iiiiWWWW").secret()).unwrap();
    let other = desk.ui.add(desk.ui.root(), Entry::new()).unwrap();
    desk.show();
    let rect = desk.ui.rect(secret).unwrap();
    (desk, secret, other, Point::new(rect.right().saturating_sub(12), rect.middle(0)))
}

#[test]
fn an_eye_shows_a_secret_until_the_keyboard_is_elsewhere() {
    let (mut desk, secret, other, eye) = secret();
    // It looks as in a field that hides nothing.
    let is_legible = |desk: &mut Desk| {
        desk.show();
        let mut plain = Desk::new();
        let field = plain.ui.add(plain.ui.root(), Entry::new().value("iiiiWWWW")).unwrap();
        plain.ui.add(plain.ui.root(), Entry::<Message>::new()).unwrap();
        plain.ui.focus(field).unwrap();
        plain.show();
        let rect = plain.ui.rect(field).unwrap();
        let row = |canvas: &Canvas| -> Vec<_> {
            let y = rect.middle(0);
            (rect.x() + 6..rect.x() + 40).map(|x| canvas.pixel(x, y)).collect()
        };
        row(&desk.canvas) == row(&plain.canvas)
    };
    let click = |desk: &mut Desk, at| {
        for event in [
            Event::Pressed(at, MouseButton::Left, PLAIN, 0),
            Event::Released(at, MouseButton::Left),
        ] {
            desk.ui.event(event);
        }
    };
    assert!(!is_legible(&mut desk));
    click(&mut desk, eye);
    assert!(is_legible(&mut desk));
    assert!(!format!("{:?}", desk.ui.get(secret).unwrap()).contains('W'));
    click(&mut desk, eye);
    assert!(!is_legible(&mut desk));
    // Whatever takes the keyboard away hides it, and it does not come back with it.
    let ways: [Leave; 4] = [
        |desk, _, _| drop(desk.key(Key::Tab, PLAIN)),
        |desk, _, _| desk.ui.event(Event::Active(false)),
        |desk, secret, _| {
            desk.ui.set_enabled(secret, false).unwrap();
            desk.ui.set_enabled(secret, true).unwrap();
        },
        |desk, secret, _| desk.ui.set_text(secret, "iiiiWWWW").unwrap(),
    ];
    for (number, leave) in ways.into_iter().enumerate() {
        click(&mut desk, eye);
        assert!(is_legible(&mut desk), "before {number}");
        leave(&mut desk, secret, other);
        desk.ui.event(Event::Active(true));
        desk.ui.focus(secret).unwrap();
        assert!(!is_legible(&mut desk), "after {number}");
    }
}

#[test]
fn a_secret_too_long_for_its_field_is_in_sight_after_it_is_hidden() {
    let (mut desk, secret, other, eye) = secret();
    desk.ui.set_text(secret, &"W".repeat(60)).unwrap();
    desk.ui.focus(other).unwrap();
    desk.show();
    let hidden = desk.canvas.to_ppm();
    desk.ui.event(Event::Pressed(eye, MouseButton::Left, PLAIN, 0));
    desk.ui.event(Event::Released(eye, MouseButton::Left));
    desk.key(Key::End, PLAIN);
    desk.show();
    desk.ui.focus(other).unwrap();
    desk.show();
    let is_same = desk.canvas.to_ppm() == hidden;
    assert!(is_same);
}

#[test]
fn the_eye_is_no_part_of_the_text_and_says_what_it_does() {
    let (mut desk, secret, _, eye) = secret();
    let shape = |desk: &mut Desk, at| {
        desk.ui.event(Event::PointerMoved(at));
        desk.ui.pointer_shape()
    };
    let rect = desk.ui.rect(secret).unwrap();
    assert_eq!(shape(&mut desk, Point::new(rect.x() + 20, eye.y)), Pointer::Text);
    assert_eq!(shape(&mut desk, eye), Pointer::Arrow);
    desk.ui.advance(std::time::Duration::from_millis(500));
    let tips = desk.ui.popups();
    assert!(tips.len() == 1 && tips[0].is_tip, "{tips:?}");
    // A disabled one stays hidden.
    desk.ui.set_enabled(secret, false).unwrap();
    desk.show();
    desk.ui.event(Event::Pressed(eye, MouseButton::Left, PLAIN, 0));
    assert!(desk.show().is_empty(), "nothing changed");
}

/// "Shalom" goes from right to left, and so does what is done to it with the mouse.
#[test]
fn a_caret_in_hebrew_stands_where_its_letter_is() {
    let mut desk = Desk::new();
    let word = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value(word)).unwrap();
    desk.show();
    let rect = desk.ui.rect(entry).unwrap();
    // It takes the left of the field, and its first letter is on the right of it.
    let (left, right) = (rect.x() + 1, rect.right() - 3);
    let click = |desk: &mut Desk, x: i32| {
        desk.down(Point::new(x, rect.middle(0)));
        desk.up(Point::new(x, rect.middle(0)));
    };
    click(&mut desk, right);
    desk.type_text("1");
    assert_eq!(desk.ui.get(entry).unwrap().text(), format!("1{word}"));
    desk.ui.set_text(entry, word).unwrap();
    click(&mut desk, left);
    desk.type_text("2");
    assert_eq!(desk.ui.get(entry).unwrap().text(), format!("{word}2"));
}

#[test]
fn the_arrows_go_through_hebrew_as_it_is_seen() {
    let mut desk = Desk::new();
    // Two letters, and a Latin one after them, which is seen on their left.
    let entry = desk.ui.add(desk.ui.root(), Entry::new().value("\u{5e9}\u{5dc}a")).unwrap();
    desk.ui.focus(entry).unwrap();
    desk.show();
    let mut step = |key: Key, held: Modifiers| {
        desk.key(key, held);
        desk.type_text("|");
        let text = desk.ui.get(entry).unwrap().text().to_owned();
        desk.key(Key::Backspace, PLAIN);
        text
    };
    step(Key::Home, PLAIN);
    assert_eq!(step(Key::Right, PLAIN), "|\u{5e9}\u{5dc}a", "the first letter is on the right");
    assert_eq!(step(Key::Left, PLAIN), "\u{5e9}|\u{5dc}a");
    assert_eq!(step(Key::Right, PLAIN), "|\u{5e9}\u{5dc}a");
    let shift = Modifiers { shift: true, ..PLAIN };
    assert_eq!(step(Key::Left, shift), "|\u{5dc}a", "it selects as well");
}
