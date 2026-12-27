//! The part of a window that a film has, without a window system. What is on the screen is seen to in the tests
//! of `paranoid-ui-x11`.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Buffer, Buffers, Button, Canvas, Color, Event, FilmNews, FontFiles, Fonts, Id, Key, Modifiers,
    MouseButton, Point, Rect, Room, Showing, Shuttle, Size, Subtitle, Surface, TextSize, Turn, Ui,
    UiError,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Message {
    Film(FilmNews),
    Press(MouseButton, u8),
    Control,
    Key(Key),
    Wheel { amount: i32, is_aside: bool, by_fingers: bool },
}

struct Desk {
    ui: Ui<Message>,
    surface: Id<Surface<Message>>,
    control: Id<Button<Message>>,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let surface = Surface::new(&Buffers::new().unwrap()).least(Size::new(160, 90));
        let surface = surface.on_news(Message::Film);
        let surface = surface.on_wheel(|turn| {
            let Turn { amount, is_aside, by_fingers, .. } = turn;
            (!turn.held.ctrl).then_some(Message::Wheel { amount, is_aside, by_fingers })
        });
        let surface = surface.on_press(|button, count| Some(Message::Press(button, count)));
        let surface = ui.add_expanding(ui.root(), surface).unwrap();
        let control = ui.add(surface, Button::new("Stop", Message::Control)).unwrap();
        let mut desk = Self { ui, surface, control };
        desk.ui.layout(SCREEN);
        assert_eq!(desk.ui.take_messages(), [Message::Film(FilmNews::Room(SCREEN))]);
        desk
    }

    fn room(&mut self) -> Room {
        self.ui.layout(SCREEN);
        self.ui.film().unwrap().room
    }

    fn click(&mut self, at: Point) -> Vec<Message> {
        self.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
        self.ui.event(Event::Released(at, MouseButton::Left));
        self.ui.take_messages()
    }
}

#[test]
fn controls_lie_over_its_lower_edge_until_they_are_hidden() {
    let mut desk = Desk::new();
    let bar = desk.ui.rect(desk.control).unwrap();
    assert_eq!((bar.w(), bar.bottom()), (SCREEN.w(), SCREEN.h()));
    assert!(bar.h() < 50);
    assert_eq!(
        desk.room(),
        Room { rect: Rect::of(SCREEN), covers: vec![bar], ..Room::default() },
        "to the edges"
    );
    let mut canvas = Canvas::new(SCREEN).unwrap();
    desk.ui.paint(&mut canvas);
    assert_eq!(canvas.pixel(5, 5), Some(Color::rgb(0, 0, 0)));
    assert_eq!(canvas.pixel(5, bar.y() + 5), Some(CLASSIC.face), "it lets nothing through");
    desk.ui.set_visible(desk.control, false).unwrap();
    assert_eq!(desk.room(), Room { rect: Rect::of(SCREEN), covers: vec![], ..Room::default() });
    // The window need be no larger for them than the film is.
    assert_eq!(desk.ui.natural_size(), Size::new(160, 90));
}

#[test]
fn a_film_that_is_hidden_or_gone_has_no_room() {
    let mut desk = Desk::new();
    desk.ui.set_visible(desk.surface, false).unwrap();
    assert_eq!(desk.room(), Room::default());
    desk.ui.set_visible(desk.surface, true).unwrap();
    assert_eq!(desk.room().rect, Rect::of(SCREEN));
    desk.ui.remove(desk.surface).unwrap();
    assert!(desk.ui.film().is_none());
    let showing = Showing { buffer: Buffer::ALL[0], size: SCREEN, not_before: None };
    assert_eq!(desk.ui.show_film(desk.surface, showing), Err(UiError::Gone));
}

#[test]
fn another_size_of_its_room_is_told_once_and_not_what_lies_over_it() {
    let mut desk = Desk::new();
    let room = |desk: &mut Desk, size: Size| {
        desk.ui.layout(size);
        desk.ui.take_messages()
    };
    assert_eq!(room(&mut desk, SCREEN), []);
    desk.ui.set_visible(desk.control, false).unwrap();
    assert_eq!(room(&mut desk, SCREEN), [], "controls come and go");
    let large = Size::new(640, 480);
    assert_eq!(room(&mut desk, large), [Message::Film(FilmNews::Room(large))]);
    desk.ui.set_visible(desk.surface, false).unwrap();
    assert_eq!(room(&mut desk, large), []);
    desk.ui.set_visible(desk.surface, true).unwrap();
    assert_eq!(room(&mut desk, large), [], "as before");
}

#[test]
fn controls_kept_from_the_keyboard_work_and_leave_every_key_to_the_program() {
    let mut desk = Desk::new();
    let other =
        desk.ui.add(desk.surface, Button::new("Other", Message::Control).letter('o')).unwrap();
    desk.ui.on_key(|key, _| Some(Message::Key(key)));
    desk.room();
    let middle = |desk: &Desk, id| {
        let rect = desk.ui.rect(id).unwrap();
        Point::new(rect.x() + rect.w() / 2, rect.y() + rect.h() / 2)
    };
    let space = Event::Key(Key::Char(' '), PLAIN);
    let (first, second) = (middle(&desk, desk.control), middle(&desk, other));
    assert_eq!(desk.click(first), [Message::Control]);
    desk.ui.event(space);
    assert_eq!(desk.ui.take_messages(), [Message::Control], "as everywhere");

    // One of them has the keyboard at that moment.
    desk.ui.keep_from_keyboard(desk.surface).unwrap();
    for at in [first, second] {
        desk.ui.event(space);
        assert_eq!(desk.ui.take_messages(), [Message::Key(Key::Char(' '))]);
        assert_eq!(desk.click(at), [Message::Control]);
    }
    desk.ui.event(Event::Key(Key::Tab, PLAIN));
    desk.ui.focus(other).unwrap();
    desk.ui.event(space);
    assert_eq!(desk.ui.take_messages(), [Message::Key(Key::Char(' '))]);
    desk.ui.event(Event::Key(Key::Char('o'), Modifiers { alt: true, ..PLAIN }));
    assert_eq!(desk.ui.take_messages(), [Message::Control], "its letter");
}

#[test]
fn a_press_is_for_the_control_or_for_the_film_below_it() {
    let mut desk = Desk::new();
    assert_eq!(desk.click(Point::new(100, 100)), [Message::Press(MouseButton::Left, 1)]);
    assert_eq!(desk.click(Point::new(100, 100)), [Message::Press(MouseButton::Left, 2)]);
    let on_control = Point::new(100, SCREEN.h() - 5);
    assert_eq!(desk.click(on_control), [Message::Control]);
    desk.ui.set_visible(desk.control, false).unwrap();
    desk.ui.layout(SCREEN);
    // The second click in this place, whatever was there at the first.
    assert_eq!(desk.click(on_control), [Message::Press(MouseButton::Left, 2)]);
}

#[test]
fn what_is_asked_goes_out_once_and_what_comes_of_it_is_told() {
    let mut desk = Desk::new();
    let [first, second, ..] = Buffer::ALL;
    let showing = |buffer| Showing { buffer, size: SCREEN, not_before: None };
    for buffer in [first, second] {
        desk.ui.show_film(desk.surface, showing(buffer)).unwrap();
    }
    assert_eq!(desk.ui.take_film(), [showing(first), showing(second)]);
    assert_eq!(desk.ui.take_film(), []);
    desk.ui.film_news(FilmNews::Free(first));
    assert_eq!(desk.ui.take_messages(), [Message::Film(FilmNews::Free(first))]);
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn say(&mut self, top: &[&str], bottom: &[&str]) -> Rect {
        let cues = |texts: &[&str]| texts.iter().map(|text| Subtitle::new(text)).collect();
        self.ui.set_subtitles(self.surface, cues(top), cues(bottom)).unwrap();
        self.letters(SCREEN)
    }

    /// The rectangle that all letters are in.
    fn letters(&mut self, size: Size) -> Rect {
        self.ui.layout(size);
        let letters = self.ui.film().unwrap().room.letters;
        letters.iter().fold(Rect::default(), |all, &part| all.union(part))
    }

    fn picture(&mut self, size: Size) -> Canvas {
        let mut canvas = Canvas::new(size).unwrap();
        self.ui.event(Event::Exposed(Rect::of(size)));
        self.ui.paint(&mut canvas);
        canvas
    }

    fn bar(&self) -> Rect {
        self.ui.rect(self.control).unwrap()
    }
}

fn colours(canvas: &Canvas) -> Vec<Option<Color>> {
    let size = canvas.size();
    let all = (0..size.h()).flat_map(|y| (0..size.w()).map(move |x| (x, y)));
    all.map(|(x, y)| canvas.pixel(x, y)).collect()
}

const BLACK: Color = Color::rgb(0, 0, 0);

#[test]
fn letters_are_cut_out_of_the_film_and_nothing_else_is() {
    let mut desk = Desk::new();
    let place = desk.say(&[], &["Hello, there."]);
    let bar = desk.bar();
    assert!(!place.is_empty() && place.bottom() < bar.y() && place.y() > 200, "{place:?}");
    let middle = place.x() + place.w() / 2;
    assert!(middle.abs_diff(SCREEN.w() / 2) <= 2, "{place:?}");
    // What is drawn is all of what is cut out, and no more.
    let letters = desk.room().letters;
    let canvas = desk.picture(SCREEN);
    for (x, y) in (0..bar.y()).flat_map(|y| (0..SCREEN.w()).map(move |x| (x, y))) {
        let is_cut = letters.iter().any(|part| part.contains(Point::new(x, y)));
        assert_eq!(canvas.pixel(x, y) != Some(BLACK), is_cut, "at {x}, {y}");
    }
    assert!(colours(&canvas).iter().flatten().any(|color| color.luma() > 200));
    // A press there is one on the film.
    let at = Point::new(middle, place.y() + place.h() / 2);
    assert_eq!(desk.click(at), [Message::Press(MouseButton::Left, 1)]);
    assert!(desk.say(&[], &[]).is_empty());
    assert_eq!(desk.picture(SCREEN).pixel(middle, at.y), Some(BLACK));
    assert_eq!(desk.room().letters.len(), 0);
}

#[test]
fn subtitles_make_room_for_the_controls() {
    let mut desk = Desk::new();
    let above = desk.say(&["At the top"], &["At the bottom"]);
    let bar = desk.bar();
    desk.ui.set_visible(desk.control, false).unwrap();
    let below = desk.letters(SCREEN);
    assert_eq!(below.y(), above.y(), "the top stays");
    assert_eq!(below.bottom().saturating_sub(above.bottom()), bar.h());
    // And with them they come back.
    desk.ui.set_visible(desk.control, true).unwrap();
    assert_eq!(desk.letters(SCREEN), above);
}

#[test]
fn lines_stay_broken_and_too_wide_ones_are_broken_as_well() {
    let mut desk = Desk::new();
    let one = desk.say(&[], &["One line"]);
    let two = desk.say(&[], &["One line\nand another"]);
    assert!(two.h() > one.h() + 10 && two.bottom().abs_diff(one.bottom()) < 6, "{one:?} {two:?}");
    let long = desk.say(&[], &[&"many words ".repeat(12)]);
    assert!(long.h() > one.h() + 10 && long.w() <= SCREEN.w() * 9 / 10 + 8, "{long:?}");
    // Two whose times overlap are one above the other, and the last keeps its place.
    let both = desk.say(&[], &["The first", "One line"]);
    assert!(both.y() < one.y() && both.bottom() == one.bottom(), "{both:?} {one:?}");
    // More than there is room for: what is lowest is there, and nothing goes over the edge.
    let all = desk.say(&["top"; 20], &[&"line\n".repeat(90), "One line"]);
    assert!(all.y() >= 0 && all.bottom() == one.bottom(), "{all:?}");
}

#[test]
fn letters_are_as_large_as_the_film_is_high() {
    let mut desk = Desk::new();
    desk.ui.set_visible(desk.control, false).unwrap();
    desk.say(&[], &["Hello"]);
    let mut height = |w, h| desk.letters(Size::new(w, h)).h();
    let (small, full, large) = (height(320, 180), height(1920, 1080), height(3840, 2160));
    assert!(small >= 10, "it can still be read: {small}");
    assert!((38..60).contains(&full), "{full}");
    assert!((full * 2 - 6..=full * 2 + 6).contains(&large), "{full} {large}");
    // One that is high and narrow does not get letters that leave room for one word.
    assert!(height(400, 1080) < full / 2);
}

#[test]
fn a_subtitle_has_the_colour_and_the_slant_it_is_given() {
    let mut desk = Desk::new();
    let mut picture = |cue: Subtitle| {
        desk.ui.set_subtitles(desk.surface, vec![], vec![cue]).unwrap();
        desk.ui.layout(SCREEN);
        colours(&desk.picture(SCREEN))
    };
    let plain = picture(Subtitle::new("Hello"));
    assert_ne!(plain, picture(Subtitle::new("Hello").italic()));
    let yellow = Color::rgb(255, 240, 0);
    assert!(picture(Subtitle::new("Hello").color(yellow)).contains(&Some(yellow)));
    desk.ui.remove(desk.surface).unwrap();
    assert_eq!(desk.ui.set_subtitles(desk.surface, vec![], vec![]), Err(UiError::Gone));
}

/// What a film may have in it: words, breaks, and signs that are trouble elsewhere.
fn text() -> impl Strategy<Value = String> {
    let part = prop_oneof![
        4 => "[a-z]{1,9} ",
        1 => Just("\n".to_owned()),
        1 => Just("a\u{301}\u{323}".repeat(40)),
        1 => Just("\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{202e}\u{645}\u{631}\u{62d}".to_owned()),
        1 => Just("\u{1f469}\u{200d}\u{1f680}\u{fe0f}\u{0}\u{7f}\t".to_owned()),
        1 => any::<char>().prop_map(String::from),
    ];
    prop::collection::vec(part, 0..14).prop_map(|parts| parts.concat())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 40, ..ProptestConfig::default() })]

    /// Whatever they say and whatever the controls do: they stay in the film and off the controls, and what is drawn
    /// again is enough.
    #[test]
    fn any_text_stays_in_its_place(
        steps in prop::collection::vec((text(), text(), text(), any::<bool>()), 1..5),
    ) {
        let mut desk = Desk::new();
        let mut canvas = Canvas::new(SCREEN).unwrap();
        desk.ui.paint(&mut canvas);
        for (first, second, third, has_controls) in steps {
            desk.ui.set_visible(desk.control, has_controls).unwrap();
            let place = desk.say(&[&first], &[&second, &third]);
            let floor = if has_controls { desk.bar().y() } else { SCREEN.h() };
            prop_assert!(place.is_empty() || place.intersect(Rect::new(0, 0, SCREEN.w(), floor)) == place);
            desk.ui.paint(&mut canvas);
            prop_assert!(colours(&canvas) == colours(&desk.picture(SCREEN)));
        }
    }
}

#[test]
fn a_text_made_to_be_slow_is_cut() {
    let mut desk = Desk::new();
    let marks = format!("a{}", "\u{301}".repeat(500_000));
    let words = "\u{645}\u{631} ".repeat(300_000);
    let begun = std::time::Instant::now();
    desk.say(&[&*marks; 50], &[&*words; 50]);
    desk.letters(Size::new(3840, 2160));
    let spent = begun.elapsed();
    assert!(spent < std::time::Duration::from_secs(5), "{spent:?}");
}

#[test]
fn a_wheel_over_the_film_is_told_and_one_over_a_slider_is_not() {
    let mut desk = Desk::new();
    let slider = desk.ui.add_view(desk.surface, Shuttle::new(100), Size::new(50, 0)).unwrap();
    desk.ui.layout(SCREEN);
    let wheel = |amount, is_aside, by_fingers| Message::Wheel { amount, is_aside, by_fingers };
    let mut turn = |event: Event| {
        desk.ui.event(event);
        desk.ui.take_messages()
    };
    let film = Point::new(50, 50);
    assert_eq!(turn(Event::Wheel(film, -120, PLAIN)), [wheel(-120, false, false)]);
    let shift = Modifiers { shift: true, ..PLAIN };
    assert_eq!(turn(Event::Wheel(film, 120, shift)), [wheel(120, true, false)]);
    // Fingers: every little amount as it comes.
    assert_eq!(turn(Event::Fingers(true)), []);
    for by in [1, 3, -2] {
        assert_eq!(turn(Event::WheelAside(film, by, PLAIN)), [wheel(by, true, true)]);
    }
    assert_eq!(turn(Event::Fingers(false)), []);
    assert_eq!(turn(Event::Wheel(film, 15, PLAIN)), [wheel(15, false, false)], "a fine wheel");
    let ctrl = Modifiers { ctrl: true, ..PLAIN };
    assert_eq!(turn(Event::Wheel(film, 120, ctrl)), [], "the application wants none");
    let middle = |rect: Rect| Point::new(rect.x() + rect.w() / 2, rect.y() + rect.h() / 2);
    let (button, bar) = (desk.bar(), desk.ui.rect(slider).unwrap());
    let mut turn = |at| {
        desk.ui.event(Event::Wheel(at, 120, PLAIN));
        desk.ui.take_messages()
    };
    assert_eq!(turn(middle(button)), [wheel(120, false, false)], "a button has no use for it");
    assert_eq!(turn(middle(bar)), []);
}
