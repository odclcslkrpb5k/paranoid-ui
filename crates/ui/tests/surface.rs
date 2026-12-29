//! The part of a window that a film has, without a window system. What is on the screen is seen to in the tests
//! of `paranoid-ui-x11`.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Buffer, Buffers, Button, Canvas, Color, Event, FilmNews, FontFiles, Fonts, Id, Image, Key,
    Letters, Modifiers, MouseButton, Point, Rect, Room, Showing, Shuttle, Size, Subtitle,
    SubtitlePicture, Surface, SurfaceLabel, TextSize, Turn, Ui, UiError,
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
        self.seen().iter().fold(Rect::default(), |all, &(x, y, _)| all.union(Rect::new(x, y, 1, 1)))
    }

    /// Every pixel that is not clear, and what is in it: blue, green, red and how opaque it is.
    fn seen(&mut self) -> Vec<(i32, i32, [u8; 4])> {
        let mut seen = Vec::new();
        for letters in self.ui.film().unwrap().room.letters {
            let place = letters.place();
            let all = (place.y()..place.bottom())
                .flat_map(|y| (place.x()..place.right()).map(move |x| (x, y)));
            let pixels = all.zip(letters.pixels().unwrap());
            seen.extend(pixels.filter(|(_, p)| p[3] > 0).map(|((x, y), p)| (x, y, p)));
        }
        seen
    }

    fn bar(&self) -> Rect {
        self.ui.rect(self.control).unwrap()
    }
}

#[test]
fn letters_are_light_with_a_dark_outline_and_nothing_around() {
    let mut desk = Desk::new();
    let place = desk.say(&[], &["Hello, there."]);
    let bar = desk.bar();
    assert!(!place.is_empty() && place.bottom() < bar.y() && place.y() > 200, "{place:?}");
    let middle = place.x() + place.w() / 2;
    assert!(middle.abs_diff(SCREEN.w() / 2) <= 2, "{place:?}");
    let seen = desk.seen();
    let count = |is_it: &dyn Fn(&[u8; 4]) -> bool| seen.iter().filter(|(.., p)| is_it(p)).count();
    let light = count(&|p| p[1] > 200 && p[3] == 255);
    let dark = count(&|p| p[1] < 20 && p[3] == 255);
    assert!(light > 50 && dark > light, "{light} {dark}");
    assert!(count(&|p| p[3] < 255) > 20, "the rim is smooth");
    let area = usize::try_from(place.w() * place.h()).unwrap();
    assert!(seen.len() < area * 9 / 10, "the film is seen between them: {} of {area}", seen.len());
    // The window itself is as it was, and a press there is one on the film.
    let mut canvas = Canvas::new(SCREEN).unwrap();
    desk.ui.paint(&mut canvas);
    let at = Point::new(middle, place.y() + place.h() / 2);
    assert_eq!(canvas.pixel(at.x, at.y), Some(Color::rgb(0, 0, 0)));
    assert_eq!(desk.click(at), [Message::Press(MouseButton::Left, 1)]);
    // The same text is the same picture, which the server has already.
    let before = desk.room().letters;
    desk.say(&[], &["Hello, there."]);
    assert_eq!(desk.room().letters, before);
    assert!(desk.say(&[], &[]).is_empty());
    assert_eq!(desk.room().letters, []);
}

/// It was cut off below the lowest line, under every "g" (Capstan, 2026-12-28).
#[test]
fn the_outline_goes_all_around_the_lowest_letter() {
    for size in [Size::new(1834, 1032), Size::new(640, 360), SCREEN] {
        let mut desk = Desk::new();
        for (top, bottom) in [(&[][..], &["g"][..]), (&[], &["g", "g"]), (&["g"], &[])] {
            desk.say(top, bottom);
            let all = desk.letters(size);
            let light = desk.seen().into_iter().filter(|(.., p)| p[1] > 100);
            let light =
                light.fold(Rect::default(), |all, (x, y, _)| all.union(Rect::new(x, y, 1, 1)));
            let (left, above) = (light.x() - all.x(), light.y() - all.y());
            let (right, below) = (all.right() - light.right(), all.bottom() - light.bottom());
            assert!(left >= 2, "{all:?} {light:?}");
            for side in [above, right, below] {
                assert!(side.abs_diff(left) <= 1, "{left} {above} {right} {below} at {size:?}");
            }
        }
    }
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
        desk.seen()
    };
    let plain = picture(Subtitle::new("Hello"));
    assert_ne!(plain, picture(Subtitle::new("Hello").italic()));
    let yellow = picture(Subtitle::new("Hello").color(Color::rgb(255, 240, 0)));
    assert!(yellow.iter().any(|(.., pixel)| *pixel == [0, 240, 255, 255]));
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

    /// Whatever they say and whatever the controls do: they stay in the film and off the controls.
    #[test]
    fn any_text_stays_in_its_place(
        steps in prop::collection::vec((text(), text(), text(), any::<bool>()), 1..5),
    ) {
        let mut desk = Desk::new();
        for (first, second, third, has_controls) in steps {
            desk.ui.set_visible(desk.control, has_controls).unwrap();
            let place = desk.say(&[&first], &[&second, &third]);
            let floor = if has_controls { desk.bar().y() } else { SCREEN.h() };
            prop_assert!(place.is_empty() || place.intersect(Rect::new(0, 0, SCREEN.w(), floor)) == place);
            prop_assert!(desk.seen().iter().all(|(.., p)| p[0].max(p[1]).max(p[2]) <= p[3]));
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

#[test]
fn a_turn_stays_with_what_it_began_on() {
    let mut desk = Desk::new();
    let slider = Shuttle::new(100).wheel(5).on_move(|_| Message::Control);
    let slider = desk.ui.add_view(desk.surface, slider, Size::new(50, 0)).unwrap();
    desk.ui.set_visible(slider, false).unwrap();
    desk.ui.layout(SCREEN);
    desk.ui.set_visible(slider, true).unwrap();
    desk.ui.layout(SCREEN);
    let place = desk.ui.rect(slider).unwrap();
    let at = Point::new(place.x() + 100, place.y() + place.h() / 2);
    let step = |desk: &mut Desk, at: Point| {
        desk.ui.event(Event::Wheel(at, -120, PLAIN));
        desk.ui.layout(SCREEN);
        desk.ui.take_messages()
    };
    let film = [Message::Wheel { amount: -120, is_aside: false, by_fingers: false }];
    let own = [Message::Control];
    // The controls are hidden, and come with the first step.
    desk.ui.set_visible(slider, false).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(step(&mut desk, at), film);
    desk.ui.set_visible(slider, true).unwrap();
    desk.ui.layout(SCREEN);
    for _ in 0..3 {
        desk.ui.advance(std::time::Duration::from_millis(1400));
        assert_eq!(step(&mut desk, Point::new(at.x + 2, at.y)), film, "a hand is not still");
    }
    // After a rest it is a new one, and so it is where the pointer has gone on.
    desk.ui.advance(std::time::Duration::from_millis(1600));
    assert_eq!(step(&mut desk, at), own);
    assert_eq!(step(&mut desk, Point::new(at.x, 50)), film);
    assert_eq!(step(&mut desk, at), own);
    // What is gone has no more of it.
    desk.ui.set_visible(slider, false).unwrap();
    desk.ui.layout(SCREEN);
    assert_eq!(step(&mut desk, at), film);
}

#[test]
fn a_surface_may_show_its_pictures_at_once() {
    let mut ui: Ui<Message> = Desk::new().ui;
    let film = ui.film().unwrap().room;
    assert!(!film.is_at_once, "a film's wait");
    let surface = Surface::new(&Buffers::new().unwrap()).at_once();
    ui.add_expanding(ui.root(), surface).unwrap();
    ui.layout(SCREEN);
    assert!(ui.film().unwrap().room.is_at_once);
}

fn label(text: &str, across: f64, down: f64) -> SurfaceLabel {
    SurfaceLabel::new(text, across, down)
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    /// Where the labels are that are shown.
    fn labels(&mut self, labels: Vec<SurfaceLabel>) -> Vec<Rect> {
        self.ui.set_labels(self.surface, labels).unwrap();
        self.places(SCREEN)
    }

    fn places(&mut self, size: Size) -> Vec<Rect> {
        self.ui.layout(size);
        self.room().letters.iter().map(Letters::place).collect()
    }
}

#[test]
fn labels_stay_at_their_places_in_any_window() {
    let mut desk = Desk::new();
    let all = vec![
        label("0 Hz", 0.0, 1.0).pivot(0.0, 1.0),
        label("20 kHz", 0.0, 0.0).pivot(0.0, 0.0),
        label("-60 dB", 1.0, 0.5).pivot(1.0, 0.5),
        label("1:00", 0.5, 0.25),
    ];
    let places = desk.labels(all);
    let film = desk.room().rect;
    assert_eq!(places.len(), 4);
    assert_eq!((places[0].x(), places[0].bottom()), (film.x(), film.bottom()));
    assert_eq!((places[1].x(), places[1].y()), (film.x(), film.y()));
    assert_eq!(places[2].right(), film.right());
    assert!(places[2].middle(0).abs_diff(film.middle(0)) <= 1);
    assert!(places[3].center(0).abs_diff(film.center(0)) <= 1);
    // The pictures are the same in another window, and only the places are others.
    let before = desk.room().letters;
    let larger = desk.places(Size::new(800, 600));
    let film = desk.room().rect;
    assert_eq!((larger[0].bottom(), larger[2].right()), (film.bottom(), film.right()));
    for (old, new) in before.iter().zip(&desk.room().letters) {
        assert_eq!(&old.at(Point::new(new.place().x(), new.place().y())), new);
    }
    // And one that is another text leaves the rest as they are.
    let mut all = vec![label("20 kHz", 0.0, 0.0).pivot(0.0, 0.0), label("1:01", 0.5, 0.25)];
    let one = desk.labels(all.clone());
    let first = desk.room().letters[0].clone();
    all[1] = label("1:02", 0.5, 0.25);
    assert_eq!((desk.labels(all).len(), one.len()), (2, 2));
    assert_eq!(desk.room().letters[0], first);
}

#[test]
fn labels_that_have_no_room_are_left_out_and_the_first_come_have_it() {
    let mut desk = Desk::new();
    let both = [label("first", 0.5, 0.5), label("second", 0.51, 0.5)];
    let first = desk.labels(both[..1].to_vec());
    assert_eq!(desk.labels(both.to_vec()), first);
    let second = desk.labels(vec![both[1].clone(), both[0].clone()]);
    assert!(second.len() == 1 && second != first);
    // Nor what is not all on the surface, or says nothing.
    let none = [
        label("half", 0.0, 0.5),
        label("", 0.5, 0.5),
        label("\n", 0.5, 0.5),
        label("no", f64::NAN, 9.0),
    ];
    assert_eq!(desk.labels(none.to_vec()), []);
    let column =
        |n: u32| label("1", f64::from(n % 20) / 20.0 + 0.02, f64::from(n / 20) / 10.0 + 0.05);
    assert!(desk.labels((0..200).map(column).collect()).len() <= 100);
}

#[test]
fn labels_are_read_on_any_picture_and_lie_below_the_subtitles() {
    let mut desk = Desk::new();
    desk.labels(vec![label("440 Hz", 0.5, 0.5)]);
    let pixels = desk.seen();
    // All of its ground is there, half dark, and light letters on it.
    assert!(pixels.iter().all(|(.., p)| p[3] >= 0xa0));
    let light = pixels.iter().filter(|(.., p)| p[1] > 180 && p[3] > 240).count();
    assert!(light > 15, "{light}");
    let ground = pixels.iter().filter(|(.., p)| p[1] < 20 && p[3] < 0xb0).count();
    assert!(ground > light);
    let label = desk.room().letters;
    desk.ui.set_subtitles(desk.surface, vec![], vec![Subtitle::new("over it")]).unwrap();
    desk.ui.layout(SCREEN);
    let both = desk.room().letters;
    assert_eq!((both.len(), &both[0]), (2, &label[0]), "what comes later is above");
    // A press on it is one on the film.
    let at = Point::new(label[0].place().x() + 3, label[0].place().y() + 3);
    assert_eq!(desk.click(at), [Message::Press(MouseButton::Left, 1)]);
}

#[test]
fn subtitles_that_are_pictures_follow_the_picture_of_the_film() {
    let mut desk = Desk::new();
    desk.ui.set_visible(desk.control, false).unwrap();
    let show = |desk: &mut Desk, w, h| {
        let showing = Showing { buffer: Buffer::ALL[0], size: Size::new(w, h), not_before: None };
        desk.ui.show_film(desk.surface, showing).unwrap();
    };
    let image = |level: u8| {
        std::sync::Arc::new(Image::new(Size::new(2, 1), vec![[level, 0, 0, 255]; 2]).unwrap())
    };
    let (first, second) = (image(200), image(100));
    // A film of 192x80 out of 192x108: the second lies half on the black below it.
    let of = Size::new(192, 80);
    let pictures = vec![
        SubtitlePicture::new(std::sync::Arc::clone(&first), Rect::new(0, 0, 10, 10), of),
        SubtitlePicture::new(second, Rect::new(90, 75, 20, 10), of),
    ];
    let set = |desk: &mut Desk, pictures: &[SubtitlePicture]| {
        desk.ui.set_subtitle_pictures(desk.surface, pictures.to_vec()).unwrap();
    };
    set(&mut desk, &pictures);
    assert_eq!(desk.room().letters, [], "there is no film yet");
    let places = |room: &Room| room.letters.iter().map(Letters::place).collect::<Vec<_>>();
    show(&mut desk, 384, 160);
    let twice = desk.room();
    assert_eq!(places(&twice), [Rect::new(8, 70, 20, 20), Rect::new(188, 220, 40, 20)]);
    assert_eq!(twice.letters[0].pixels().unwrap(), vec![[0, 0, 200, 255]; 400]);
    // Nothing is made again while nothing changes, nor for the controls, nor for one that goes.
    set(&mut desk, &pictures);
    show(&mut desk, 384, 160);
    desk.ui.set_visible(desk.control, true).unwrap();
    assert_eq!(desk.room().letters, twice.letters);
    set(&mut desk, &pictures[1..]);
    assert_eq!(desk.room().letters, twice.letters[1..]);
    set(&mut desk, &pictures);
    // The window becomes higher before a film of the new size is there: they go with the old one.
    desk.ui.layout(Size::new(400, 500));
    let moved = desk.ui.film().unwrap().room;
    assert_eq!(places(&moved), [Rect::new(8, 170, 20, 20), Rect::new(188, 320, 40, 20)]);
    assert!(
        desk.ui.take_film().len() == 2
            && moved.letters[1] == twice.letters[1].at(Point::new(188, 320))
    );
    show(&mut desk, 192, 80);
    assert_eq!(places(&desk.room()), [Rect::new(104, 110, 10, 10), Rect::new(194, 185, 20, 10)]);
    // Text is said over them.
    desk.ui.set_subtitles(desk.surface, vec![], vec![Subtitle::new("Subtitles off")]).unwrap();
    let both = desk.room();
    assert_eq!((both.letters.len(), both.letters[0].place()), (3, Rect::new(104, 110, 10, 10)));
    // What is beyond the surface is cut, and what is too much is left out.
    show(&mut desk, 768, 320);
    assert_eq!(places(&desk.room())[0], Rect::new(176, 290, 80, 10), "the first is beyond it");
    show(&mut desk, 192, 80);
    let large = Image::new(Size::new(9000, 1), vec![[255; 4]; 9000]).unwrap();
    let mut many = vec![SubtitlePicture::new(large, Rect::new(0, 0, 9, 9), of)];
    many.extend(std::iter::repeat_n(pictures[0].clone(), 20));
    set(&mut desk, &many);
    assert_eq!(desk.room().letters.len(), 7 + 1);
    set(&mut desk, &[]);
    assert_eq!(desk.room().letters.len(), 1);
    desk.ui.remove(desk.surface).unwrap();
    assert_eq!(desk.ui.set_subtitle_pictures(desk.surface, vec![]), Err(UiError::Gone));
}
