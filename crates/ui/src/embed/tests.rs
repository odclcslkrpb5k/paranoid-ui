use paranoid_ui_base::Event;
use paranoid_ui_guest::memory::Drawn;
use paranoid_ui_guest::{Asked, Guest, Rectangle, Side, Spot};
use paranoid_ui_text::TextSize;

use super::*;
use crate::fonts::{FontFiles, Fonts};
use crate::widget::{Button as PushButton, Label};
use std::os::fd::{AsFd as _, OwnedFd};
use std::path::Path;

const FILES: FontFiles<'_> = FontFiles {
    regular: include_bytes!("../../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const HELD: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..HELD };

/// What a guest says, with what it hands over.
type Saying = Vec<(Said, Option<OwnedFd>)>;

/// A window of 100x100 with an embedded application over a button, and the other end of its line.
struct Window {
    ui: Ui<EmbedNews>,
    embed: Id<Embed<EmbedNews>>,
    button: Id<PushButton<EmbedNews>>,
    guest: Guest,
    /// The same end of the line, to say what an honest guest doesn't.
    line: OwnedFd,
}

fn pixels(pixels: u32) -> Side {
    Side::new(pixels).unwrap()
}

impl Window {
    fn new() -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let root = ui.root();
        let embed = ui.add_embed(root, Size::new(20, 20), |news| news).unwrap();
        let button = ui.add(root, PushButton::new("Below", EmbedNews::CloseMe)).unwrap();
        ui.focus(embed).unwrap();
        ui.layout(Size::new(100, 100));
        let (host, line) = Host::new(limits::PICTURES).unwrap();
        ui.update_view(embed, |embed| {
            embed.host = Some(host);
            embed.file = EmbedFile::new(Path::new("/a/file"), "text/plain");
            embed.ask_for_file();
            Response::none()
        })
        .unwrap();
        let again = line.try_clone().unwrap();
        let mut window = Self { ui, embed, button, guest: Guest::new(line), line: again };
        // Hello, the file, the keyboard.
        let first = window.answer_all();
        assert!(matches!(first[0], Question::Hello { .. }), "{first:?}");
        assert!(first.iter().any(|q| matches!(q, Question::Open { spot: Spot::Anywhere, .. })));
        window
    }

    /// Answers with this, and then with nothing until no more is asked. Gives all that was asked.
    fn answer(&mut self, mut said: Saying, used: bool) -> Vec<Question> {
        let mut all = Vec::new();
        // The host asks no more often than the screen changes.
        for _ in 0..30 {
            self.ui.hear_embeds();
            self.ui.advance(Duration::from_millis(20));
            while let Asked::Question(question) = self.guest.hear() {
                for (one, handed) in said.drain(..) {
                    assert!(self.guest.say(&one, handed).is_ok());
                }
                self.guest.done(used);
                all.push(question);
                self.ui.hear_embeds();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        self.ui.layout(Size::new(100, 100));
        all
    }

    fn answer_all(&mut self) -> Vec<Question> {
        self.answer(Vec::new(), true)
    }

    /// Says this of its own accord.
    fn say(&mut self, said: Saying) -> Vec<Question> {
        self.guest.knock();
        self.answer(said, true)
    }

    fn key(&mut self, key: Key, held: Modifiers, used: bool) -> Vec<Question> {
        self.ui.event(Event::KeyDown(None));
        self.ui.event(Event::Key(key, held));
        self.answer(Vec::new(), used)
    }

    fn click(&mut self, button: Button) -> Vec<Question> {
        let at = Point::new(10, 10);
        self.ui.event(Event::PointerMoved(at));
        self.ui.event(Event::Pressed(at, button, HELD, 7));
        self.ui.event(Event::Released(at, button));
        self.answer_all()
    }

    fn colors(&mut self, at: [(i32, i32); 3]) -> [Option<Color>; 3] {
        let mut canvas = Canvas::new(Size::new(100, 100)).unwrap();
        self.ui.expose(Rect::of(canvas.size()));
        self.ui.paint(&mut canvas);
        at.map(|(x, y)| canvas.pixel(x, y))
    }
}

/// A memory with a picture in one colour, as it is handed over.
fn picture(width: u32, height: u32, color: [u8; 4]) -> Saying {
    let count = usize::try_from(width.saturating_mul(height)).unwrap();
    let bytes = color.repeat(count);
    let drawn = Drawn::new(u64::try_from(bytes.len()).unwrap()).unwrap();
    drawn.write(0, &bytes).unwrap();
    let (width, height) = (pixels(width), pixels(height));
    let changed = Rectangle { x: 0, y: 0, width: 1000, height: 1000 };
    vec![
        (Said::Memory { number: 1, bytes: drawn.bytes() }, Some(drawn.to_hand().unwrap())),
        (Said::Picture { on: 0, memory: 1, width, height, changed }, None),
    ]
}

fn popup(number: u32, on: u32, is_tip: bool) -> Saying {
    let at = Rectangle { x: 5, y: 6, width: 7, height: 8 };
    let (width, height) = (pixels(30), pixels(40));
    vec![(Said::Popup { number, on, at, is_beside: false, is_tip, width, height }, None)]
}

const BLUE: [u8; 4] = [200, 10, 20, 0];

#[test]
fn a_picture_of_another_size_is_held_at_the_top_left_or_in_the_middle() {
    let mut window = Window::new();
    let blue = Some(Color::rgb(20, 10, 200));
    let face = Some(window.ui.theme().face);
    window.say(picture(10, 10, BLUE));
    let places = [(0, 0), (9, 9), (10, 10)];
    assert_eq!(window.colors(places), [blue, blue, face]);
    let around = paranoid_ui_guest::Color { red: 1, green: 2, blue: 3, opacity: 255 };
    window.say(vec![(Said::Around { is_centred: true, color: around }, None)]);
    let color = Some(Color::rgb(1, 2, 3));
    let room = window.ui.rect(window.embed).unwrap();
    let middle = (room.w() / 2, room.h() / 2);
    assert_eq!(window.colors([(0, 0), middle, (middle.0 + 6, middle.1)]), [color, blue, color]);
}

#[test]
fn a_menu_needs_a_press_or_a_key_and_each_allows_one() {
    let mut window = Window::new();
    let gone = |asked: &[Question], number| asked.contains(&Question::PopupGone { number });
    let asked = window.say(popup(1, 0, false));
    assert!(gone(&asked, 1) && window.ui.popups().is_empty(), "nobody has done anything");
    window.click(Button::Right);
    let asked = window.say(popup(2, 0, false));
    assert!(!gone(&asked, 2));
    let plan = window.ui.popups()[0];
    assert_eq!((plan.anchor, plan.size), (Rect::new(5, 6, 7, 8), Size::new(30, 40)));
    // One that belongs to it needs nothing. A second menu does.
    assert!(!gone(&window.say(popup(3, 2, false)), 3));
    assert_eq!(window.ui.popups()[1].parent, Some(plan.id));
    assert!(gone(&window.say(popup(4, 0, false)), 4));
    assert!(window.ui.has_popup());
    // A press beside them closes all, and does nothing else.
    window.ui.event(Event::Pressed(Point::new(50, 50), Button::Left, HELD, 9));
    let asked = window.answer_all();
    assert!(gone(&asked, 2) && window.ui.popups().is_empty());
    assert!(!asked.iter().any(|question| matches!(question, Question::Press { .. })));
}

#[test]
fn a_tip_needs_the_pointer_and_goes_with_the_view() {
    let mut window = Window::new();
    let asked = window.say(popup(1, 0, true));
    assert!(asked.contains(&Question::PopupGone { number: 1 }), "the pointer is elsewhere");
    window.ui.event(Event::PointerMoved(Point::new(10, 10)));
    window.answer_all();
    window.say(popup(2, 0, true));
    assert_eq!(window.ui.popups().len(), 1);
    assert!(!window.ui.has_popup(), "it has neither mouse nor keyboard");
    window.ui.set_visible(window.embed, false).unwrap();
    let asked = window.answer_all();
    assert!(asked.contains(&Question::Seen { is_seen: false }), "{asked:?}");
    assert!(asked.contains(&Question::PopupGone { number: 2 }) && window.ui.popups().is_empty());
}

#[test]
fn a_menu_is_used_by_mouse_and_keyboard() {
    let mut window = Window::new();
    window.click(Button::Right);
    window.say(popup(1, 0, false));
    let id = window.ui.popups()[0].id;
    window.ui.popup_resized(id, Size::new(30, 35));
    let asked = window.answer_all();
    let size = Question::Popup { number: 1, width: pixels(30), height: pixels(35) };
    assert!(asked.contains(&size), "{asked:?}");
    window.ui.popup_event(id, Event::Pressed(Point::new(3, 4), Button::Left, HELD, 9));
    window.ui.popup_event(id, Event::Key(Key::Down, HELD));
    let asked = window.answer_all();
    assert!(matches!(asked[..], [Question::Press { on: 1, time: 9, .. }, Question::Key { .. }]));
}

#[test]
fn keys_of_the_host_are_never_heard_and_others_come_back_unused() {
    let mut window = Window::new();
    window.ui.on_key(|_, _| Some(EmbedNews::BringForward));
    for (key, held) in [
        (Key::Char('w'), CTRL),
        (Key::Char('T'), Modifiers { shift: true, ..CTRL }),
        (Key::PageDown, CTRL),
        (Key::Left, Modifiers { logo: true, ..HELD }),
    ] {
        assert_eq!(window.key(key, held, true), [], "{key:?}");
        assert_eq!(window.ui.take_messages(), [EmbedNews::BringForward]);
    }
    let shift = Modifiers { shift: true, ..CTRL };
    for (key, held) in [(Key::Char('o'), CTRL), (Key::Char('L'), shift), (Key::Delete, HELD)] {
        assert!(matches!(window.key(key, held, true)[..], [Question::Key { .. }]), "{key:?}");
        assert_eq!(window.ui.take_messages(), []);
        window.key(key, held, false);
        // Not as a key of the window: it must not do something to a file there.
        assert_eq!(window.ui.take_messages(), [EmbedNews::Unused(key, held)]);
    }
    // Tab that it has no use for leaves it, and what comes back later is nobody's.
    window.key(Key::Tab, HELD, true);
    assert_eq!(window.ui.focus, Some(window.embed.raw));
    window.ui.event(Event::Key(Key::Delete, HELD));
    window.ui.focus(window.button).unwrap();
    window.answer(Vec::new(), false);
    assert_eq!(window.ui.take_messages(), []);
    window.ui.focus(window.embed).unwrap();
    window.answer_all();
    window.key(Key::Tab, HELD, false);
    assert_eq!(window.ui.focus, Some(window.button.raw));
}

#[test]
fn the_buttons_at_the_side_go_to_the_view_first() {
    let mut window = Window::new();
    window.ui.on_button(|_| Some(EmbedNews::BringForward));
    let back = |window: &mut Window, used| {
        window.ui.event(Event::Pressed(Point::new(10, 10), Button::Back, HELD, 7));
        let asked = window.answer(Vec::new(), used);
        assert!(asked.iter().any(|question| matches!(question, Question::Press { .. })));
        window.ui.take_messages()
    };
    assert_eq!(back(&mut window, true), []);
    assert_eq!(back(&mut window, false), [EmbedNews::BringForward]);
}

impl Window {
    fn closing(&self) -> Closing {
        self.ui.embed(self.embed.raw).unwrap().closing
    }

    fn change(&mut self, change: impl FnOnce(&mut Embed<EmbedNews>) -> Response<EmbedNews>) {
        self.ui.update_view(self.embed, change).unwrap();
    }

    /// Asks whether it may be closed, and gives the number.
    fn may_close(&mut self) -> u32 {
        self.change(Embed::may_close);
        let asked = self.answer_all();
        let Some(Question::MayClose { ask }) = asked.last().cloned() else { panic!("{asked:?}") };
        ask
    }
}

/// Once for each press or key, and the place in the file comes along.
#[test]
fn another_file_is_opened_only_for_something_that_the_user_did() {
    let mut window = Window::new();
    let other = |ask| {
        let path = paranoid_ui_guest::Bytes::new("/other").unwrap();
        let spot = Spot::Line { line: 3, column: 4 };
        vec![(Said::OpenOther { ask, path, spot }, None)]
    };
    let no = |ask| Question::Opened { ask, is_open: false };
    assert!(window.say(other(1)).contains(&no(1)));
    window.click(Button::Left);
    assert!(!window.say(other(2)).contains(&no(2)));
    assert!(window.say(other(3)).contains(&no(3)));
    let file = EmbedFile::new(Path::new("/other"), "").unwrap().at_line(3, 4);
    assert_eq!(window.ui.take_messages(), [EmbedNews::OpenOther { ask: 2, file }]);
}

/// The user said something in the dialog of an earlier question, which the host has taken back since.
#[test]
fn an_answer_to_an_earlier_question_closes_nothing() {
    let mut window = Window::new();
    let first = window.may_close();
    window.change(Embed::go_on);
    let second = window.may_close();
    window.say(vec![(Said::Asking { ask: first }, None), (Said::Ready { ask: first }, None)]);
    assert_eq!(window.closing(), Closing::Asked(second));
    window.say(vec![(Said::Asking { ask: second }, None)]);
    window.say(vec![(Said::Ready { ask: second }, None)]);
    assert_eq!(window.closing(), Closing::Ready);
    assert_eq!(window.ui.take_messages(), [EmbedNews::Asking]);
    // What is done to it now might be lost.
    window.ui.event(Event::Key(Key::Char('x'), HELD));
    assert_eq!(window.click(Button::Left), []);
    window.change(Embed::go_on);
    assert_eq!(window.answer_all(), [Question::GoOn {}], "nor does it come later");
    assert!(window.click(Button::Left).iter().any(|q| matches!(q, Question::Press { .. })));
}

/// Keys that were typed before the word came wait: for going on, or for nothing. And a menu that is open closes.
#[test]
fn nothing_that_the_user_does_follows_the_word_that_it_may_be_closed() {
    for goes_on in [false, true] {
        let mut window = Window::new();
        window.click(Button::Right);
        window.say(popup(1, 0, false));
        let menu = window.ui.popups()[0].id;
        window.change(Embed::may_close);
        window.ui.popup_event(menu, Event::Key(Key::Char('x'), HELD));
        // It hears the question, says "ready" to it, and the key waits behind that.
        window.ui.hear_embeds();
        let Asked::Question(Question::MayClose { ask }) = window.guest.hear() else { panic!() };
        assert!(window.guest.say(&Said::Ready { ask }, None).is_ok());
        window.guest.done(true);
        let asked = window.answer_all();
        assert_eq!(asked, [Question::PopupGone { number: 1 }]);
        window.ui.popup_event(menu, Event::Key(Key::Enter, HELD));
        window.ui.popup_event(menu, Event::Pressed(Point::new(3, 4), Button::Left, HELD, 9));
        assert_eq!(window.answer_all(), []);
        window.change(if goes_on { Embed::go_on } else { Embed::say_close });
        let heard = window.answer_all();
        if goes_on {
            assert!(matches!(heard[..], [Question::GoOn {}, Question::Key { .. }]), "{heard:?}");
        } else {
            assert_eq!(heard, [Question::Close {}]);
        }
    }
}

/// The button at the top, pressed twice.
#[test]
fn two_closings_of_one_view_ask_the_user_once() {
    let mut window = Window::new();
    let program = crate::program::WindowId::for_tests(1);
    let views = [(program, window.embed)];
    let message = |closed| match closed {
        crate::EmbedsClosed::All => EmbedNews::CloseMe,
        crate::EmbedsClosed::Stays(..) => EmbedNews::Asking,
    };
    let mut all: Vec<_> = (0..2).map(|_| crate::embeds::Closings::new(&views, message)).collect();
    let (mut asked, mut ended) = (0, Vec::new());
    for _ in 0..100 {
        for closing in std::mem::take(&mut all) {
            match closing.go(&mut |_, act| act(&mut window.ui)) {
                Ok(message) => ended.push(message),
                Err(closing) => all.push(closing),
            }
        }
        window.ui.hear_embeds();
        while let Asked::Question(question) = window.guest.hear() {
            if let Question::MayClose { ask } = question {
                asked += 1;
                assert!(window.guest.say(&Said::Stays { ask }, None).is_ok());
            }
            window.guest.done(true);
            window.ui.hear_embeds();
        }
    }
    assert_eq!((asked, ended), (1, vec![EmbedNews::Asking, EmbedNews::Asking]));
}

/// Only one that is ready hears that it is closed: another one takes that for leave to throw everything away.
#[test]
fn what_is_not_ready_is_left_and_not_closed() {
    for is_ready in [false, true] {
        let mut window = Window::new();
        window.say(vec![(Said::Unsaved { is_unsaved: true }, None)]);
        if is_ready {
            let ask = window.may_close();
            window.say(vec![(Said::Ready { ask }, None)]);
        }
        assert_eq!(window.ui.take_messages(), [EmbedNews::Unsaved(true)]);
        window.change(Embed::say_close);
        let heard = window.answer_all();
        assert_eq!(heard.contains(&Question::Close {}), is_ready, "{heard:?}");
        assert!(!window.ui.embed(window.embed.raw).unwrap().is_open());
        assert_eq!(window.ui.take_messages(), [], "it has not ended by accident");
    }
}

/// It is at something else when it is to be told. The line stays until it has heard it.
#[test]
fn one_that_is_busy_still_hears_that_it_is_closed() {
    let mut window = Window::new();
    let ask = window.may_close();
    window.say(vec![(Said::Ready { ask }, None)]);
    window.change(|embed| {
        embed.queue.push(Question::Speak {}, None);
        embed.pump(Response::none())
    });
    window.change(Embed::say_close);
    assert!(window.ui.embed(window.embed.raw).unwrap().is_open());
    assert_eq!(window.answer_all(), [Question::Speak {}, Question::Close {}]);
    assert!(!window.ui.embed(window.embed.raw).unwrap().is_open());
}

/// Who leaves one of several hears of it, for it stays there empty if another says no.
#[test]
fn a_view_that_is_left_says_so() {
    let mut window = Window::new();
    window.may_close();
    window.change(Embed::abandon);
    window.change(Embed::abandon);
    assert!(matches!(window.ui.take_messages()[..], [EmbedNews::Ended(_)]));
    window.ui.hear_embeds();
    let (_, buttons) = row(&window.ui).unwrap();
    assert_eq!(buttons, [""; 0], "there is nothing that it could open again");
}

/// What a stranger says is shown with a sign for what nobody would see.
#[test]
fn a_title_does_not_look_like_another() {
    let mut window = Window::new();
    let title = Text::cut("a\u{202e}gpj.exe");
    window.say(vec![(Said::Title { title }, None)]);
    let title = String::from("a\u{fffd}gpj.exe");
    assert_eq!(window.ui.take_messages(), [EmbedNews::Title(title)]);
}

/// What an input method makes goes to where the application says that its caret is, and the next key waits until that is known.
#[test]
fn an_input_method_writes_in_the_application() {
    let mut window = Window::new();
    window.ui.event(Event::Active(true));
    assert!(window.ui.is_unsettled(), "it is told of the keyboard");
    window.answer_all();
    let caret = Rectangle { x: 3, y: 4, width: 1, height: 9 };
    let writes = |on, field| vec![(Said::Writes { on, field, caret }, None)];
    assert_eq!((window.ui.write_spot(), window.ui.is_unsettled()), (None, false));
    window.say(writes(0, 1));
    let spot = window.ui.write_spot().unwrap();
    assert_eq!((spot.popup(), spot.caret()), (None, Rect::new(3, 4, 1, 9)));

    // The caret and the lit part are counted in letters there.
    window.ui.write(Written::Composing(Composed::new("\u{4f60}\u{597d}!", 2, 1..2, true)));
    let text = Text::cut("\u{4f60}\u{597d}!");
    let made =
        Question::Composing { field: 1, text, caret: 2, lit_from: 1, lit_to: 2, is_kept: true };
    assert_eq!(window.answer_all(), [made]);
    // A key that is none of the input method's: what was made stays, and comes before it.
    window.ui.event(Event::Key(Key::Left, HELD));
    assert!(window.ui.take_composing_ended() && window.ui.is_unsettled());
    let asked = window.answer_all();
    let kept = Question::Written { field: 1, text: Text::cut("\u{4f60}\u{597d}!") };
    assert!(asked.len() == 2 && asked[0] == kept, "{asked:?}");
    assert!(!window.ui.is_unsettled());

    // Another place: what was being made in the old one is not put there.
    window.ui.write(Written::Composing(Composed::new("a", 1, 0..0, true)));
    window.answer(writes(0, 2), true);
    assert!(!window.ui.write_spot().unwrap().is_same_widget(&spot));
    window.ui.event(Event::Key(Key::Left, HELD));
    let is_written = |question: &Question| matches!(question, Question::Written { .. });
    assert!(!window.answer_all().iter().any(is_written));
    // A long text has parts.
    window.ui.write(Written::Text("\u{4f60}".repeat(10_000)));
    let parts = window.answer_all().into_iter().filter(is_written).count();
    assert_eq!(parts, 2);
    // In a popup that there is, and in none that there is not.
    window.say(writes(1, 3));
    assert_eq!(window.ui.write_spot(), None);
    window.say(popup(1, 0, false));
    assert!(window.ui.write_spot().unwrap().popup().is_some());
    window.say(vec![(Said::WritesNot {}, None)]);
    assert_eq!(window.ui.write_spot(), None);
}

/// An application that is sent to another view may say no, and then nothing that the user did meanwhile is lost. If it goes, this view has nothing left.
#[test]
fn a_view_is_sent_away_and_may_stay() {
    for goes in [false, true] {
        let mut window = Window::new();
        window.answer_all();
        let _said = window.ui.take_messages();
        let (other, line) = Host::for_moving(limits::PICTURES).unwrap();
        let has_line = std::cell::Cell::new(Some(line));
        window.change(|embed| embed.go_to(has_line.take().unwrap()));
        window.ui.event(Event::Key(Key::Left, HELD));
        let said = if goes { Said::Moved {} } else { Said::NotMoved {} };
        window.ui.hear_embeds();
        // A button that is down there is let go first.
        assert_eq!(window.guest.hear(), Asked::Question(Question::Cancel {}));
        window.guest.done(true);
        window.ui.hear_embeds();
        assert_eq!(window.guest.hear(), Asked::Question(Question::MoveTo {}));
        assert!(window.guest.take_other_line().is_some());
        assert!(window.guest.say(&said, None).is_ok());
        window.guest.done(true);
        let after = window.answer_all();
        let is_key = |question: &Question| matches!(question, Question::Key { .. });
        assert_eq!(after.iter().any(is_key), !goes, "{after:?}");
        let messages = window.ui.take_messages();
        let has_moved = matches!(messages[..], [EmbedNews::Moved]);
        assert_eq!((has_moved, window.ui.view(window.embed).unwrap().is_open()), (goes, !goes));
        assert_eq!(row(&window.ui), None);
        drop(other);
    }
}

/// It is asked with the token, and says whether it has gone. Otherwise it goes on here, and the host is told so, but not about the second of two such wishes.
#[test]
fn a_view_is_sent_home_and_may_stay() {
    for goes in [false, true] {
        let mut window = Window::new();
        window.answer_all();
        let _said = window.ui.take_messages();
        window.change(|embed| embed.go_home("a_TIME7"));
        window.change(|embed| embed.go_home("a_TIME8"));
        window.ui.event(Event::Key(Key::Left, HELD));
        window.ui.hear_embeds();
        assert_eq!(window.guest.hear(), Asked::Question(Question::Cancel {}));
        window.guest.done(true);
        window.ui.hear_embeds();
        let token = Text::cut("a_TIME7");
        assert_eq!(window.guest.hear(), Asked::Question(Question::GoHome { token }));
        let said = if goes { Said::Moved {} } else { Said::NotMoved {} };
        assert!(window.guest.say(&said, None).is_ok());
        window.guest.done(true);
        let after = window.answer_all();
        let is_key = |question: &Question| matches!(question, Question::Key { .. });
        assert_eq!(after.iter().any(is_key), !goes, "{after:?}");
        let news = if goes { EmbedNews::Moved } else { EmbedNews::Stays { is_too_old: false } };
        assert_eq!(window.ui.take_messages(), [news]);
        assert_eq!(window.ui.view(window.embed).unwrap().is_open(), !goes);
    }
}

/// One that is being closed stays, and so does one that is too old to know of this. The host hears that before anything is asked.
#[test]
fn a_view_that_cannot_go_home_says_why_at_once() {
    let mut window = Window::new();
    window.may_close();
    let _said = window.ui.take_messages();
    assert!(!window.ui.may_go_home(window.embed).unwrap());
    assert_eq!(window.ui.take_messages(), [EmbedNews::Stays { is_too_old: false }]);

    let mut window = Window::new();
    let _said = window.ui.take_messages();
    assert!(window.ui.may_go_home(window.embed).unwrap());
    assert_eq!(window.ui.take_messages(), []);
    // The first words of a program of before: these letters and version 1.
    let (host, line) = Host::new(limits::PICTURES).unwrap();
    window.change(|embed| {
        embed.host = Some(host);
        Response::none()
    });
    let first = [b"paranoid-guest".as_slice(), &[1, 0]].concat();
    rustix::net::send(&line, &first, rustix::net::SendFlags::empty()).unwrap();
    window.ui.hear_embeds();
    let _said = window.ui.take_messages();
    assert!(!window.ui.may_go_home(window.embed).unwrap());
    assert_eq!(window.ui.take_messages(), [EmbedNews::Stays { is_too_old: true }]);
}

/// Where the application of another view should have come, a sentence says that it has not. It is not offered to be opened again: it is still there.
#[test]
fn a_view_that_does_not_come_says_so() {
    let mut window = Window::new();
    let other = window.ui.add_embed(window.ui.root(), Size::new(20, 20), |news| news).unwrap();
    let shown = window.ui.view(window.embed).unwrap().shown();
    let line = window.ui.expect_embed(other, shown).unwrap().unwrap();
    window.ui.layout(Size::new(100, 200));
    drop(line);
    let _said = window.ui.take_messages();
    window.ui.hear_embeds();
    assert!(matches!(window.ui.take_messages()[..], [EmbedNews::Ended(_)]));
    let help = window.ui.helps.iter().find(|help| help.is_for(other.raw)).unwrap();
    let [_, text, end, open, _] = help.raws();
    let is_there = |raw| window.ui.tree.walk(window.ui.root().raw).contains(&raw);
    assert!(is_there(text) && !is_there(end) && !is_there(open));
}

/// Two views in one window, and what their applications say one after the other.
#[test]
fn views_are_closed_together_or_not_at_all() {
    for stays in [false, true] {
        let mut window = Window::new();
        let root = window.ui.root();
        let other = window.ui.add_embed(root, Size::new(20, 20), |news| news).unwrap();
        let (host, line) = Host::new(limits::PICTURES).unwrap();
        window
            .ui
            .update_view(other, |embed| {
                embed.host = Some(host);
                Response::none()
            })
            .unwrap();
        let mut guests = [
            Guest::new(line),
            std::mem::replace(
                &mut window.guest,
                Guest::new(std::fs::File::open("/dev/null").unwrap().into()),
            ),
        ];
        let program = crate::program::WindowId::for_tests(1);
        let closed = |closed| match closed {
            crate::EmbedsClosed::All => EmbedNews::CloseMe,
            crate::EmbedsClosed::Stays(..) => EmbedNews::Asking,
        };
        let mut closings = Some(crate::embeds::Closings::new(
            &[(program, other), (program, window.embed)],
            closed,
        ));
        let (mut heard, mut end) = ([Vec::new(), Vec::new()], None);
        for _ in 0..200 {
            window.ui.hear_embeds();
            window.ui.advance(Duration::from_millis(5));
            if let Some(closing) = closings.take() {
                match closing.go(&mut |_, act| act(&mut window.ui)) {
                    Ok(message) => end = Some(message),
                    Err(closing) => closings = Some(closing),
                }
            }
            for (at, (guest, heard)) in guests.iter_mut().zip(&mut heard).enumerate() {
                while let Asked::Question(question) = guest.hear() {
                    if let Question::MayClose { ask } = question {
                        let is_last = at == 1;
                        let said = if stays && is_last {
                            Said::Stays { ask }
                        } else {
                            Said::Ready { ask }
                        };
                        assert!(guest.say(&said, None).is_ok());
                    }
                    guest.done(true);
                    if matches!(
                        question,
                        Question::MayClose { .. } | Question::GoOn {} | Question::Close {}
                    ) {
                        heard.push(question);
                    }
                }
            }
        }
        let last = if stays { Question::GoOn {} } else { Question::Close {} };
        for heard in heard {
            assert!(
                matches!(&heard[..], [Question::MayClose { .. }, end] if *end == last),
                "{heard:?}"
            );
        }
        assert_eq!(end, Some(if stays { EmbedNews::Asking } else { EmbedNews::CloseMe }));
    }
}

#[test]
fn a_program_that_says_nothing_hangs_and_then_is_given_up() {
    let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
    let root = ui.root();
    let embed = ui.add_embed(root, Size::new(20, 20), |news| news).unwrap();
    ui.layout(Size::new(100, 100));
    // It knows nothing of lines, and would stay for ever.
    let sleep = Application::new("Sleep", "/usr/bin/sleep").argument("60");
    let file = EmbedFile::new(Path::new("/a/file"), "text/plain").unwrap();
    ui.show_in(embed, &sleep, file).unwrap();
    let process = ui.embed(embed.raw).unwrap().started.as_ref().unwrap().try_clone().unwrap();
    let is_over = || {
        let mut wait = [rustix::event::PollFd::new(&process, rustix::event::PollFlags::IN)];
        let moment = rustix::event::Timespec { tv_sec: 0, tv_nsec: 300_000_000 };
        rustix::event::poll(&mut wait, Some(&moment)) == Ok(1)
    };
    ui.advance(Duration::from_secs(6));
    ui.hear_embeds();
    assert_eq!(ui.take_messages(), [EmbedNews::Hangs(true)]);
    // Keys are the window's now, so that the buttons that help can be reached.
    ui.on_key(|_, _| Some(EmbedNews::BringForward));
    ui.focus(embed).unwrap();
    ui.event(Event::Key(Key::F(5), HELD));
    assert_eq!(ui.take_messages(), [EmbedNews::BringForward]);
    ui.advance(Duration::from_secs(15));
    assert!(matches!(ui.take_messages()[..], [EmbedNews::Ended(_)]));
    // Somebody may have typed into a window of its own: whether it is to end is for them to say.
    assert!(!is_over() && ui.embed(embed.raw).unwrap().can_end_program());
    assert!(ui.embed(embed.raw).unwrap().end_program() && is_over());
}

/// What the row above a view says, if it is there, and which of its buttons are.
fn row(ui: &Ui<EmbedNews>) -> Option<(String, Vec<String>)> {
    let help = &ui.helps[0];
    let text = |raw: Raw| {
        let kind = &ui.tree.get(raw).unwrap().kind;
        let (Kind::Label(Label { text, .. }) | Kind::Button(PushButton { text, .. })) = kind else {
            return String::new();
        };
        text.clone()
    };
    let is_there = |raw: Raw| ui.tree.get(raw).unwrap().visible;
    let [line, said, buttons @ ..] = help.raws();
    let buttons = buttons.into_iter().filter(|&raw| is_there(raw)).map(text).collect();
    is_there(line).then(|| (text(said), buttons))
}

fn press(ui: &mut Ui<EmbedNews>, at: usize) {
    ui.layout(Size::new(600, 300));
    let rect = ui.tree.get(ui.helps[0].raws()[at]).unwrap().rect;
    let middle = Point::new(rect.x().saturating_add(9), rect.y().saturating_add(9));
    ui.event(Event::Pressed(middle, Button::Left, HELD, 100));
    ui.event(Event::Released(middle, Button::Left));
}

/// Of a program that hangs, all that can be done without the host's help.
#[test]
fn a_row_above_the_view_says_what_is_wrong_and_helps() {
    let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
    let root = ui.root();
    let embed = ui.add_embed(root, Size::new(20, 20), |news| news).unwrap();
    ui.layout(Size::new(600, 300));
    let sleep = Application::new("Sleep", "/usr/bin/sleep").argument("60");
    let file = EmbedFile::new(Path::new("/a/file"), "text/plain").unwrap().token("once");
    ui.show_in(embed, &sleep, file).unwrap();
    ui.hear_embeds();
    assert_eq!(row(&ui), None);
    ui.advance(Duration::from_secs(6));
    ui.hear_embeds();
    let hangs = (String::from("Sleep does not answer."), vec![String::from("End Program…")]);
    assert_eq!(row(&ui), Some(hangs.clone()));
    // It asks before it ends anything, and can be told no.
    press(&mut ui, 2);
    let (text, buttons) = row(&ui).unwrap();
    assert!(text.starts_with("End Sleep?") && buttons == ["End It", "Cancel"], "{text}");
    // Whoever goes on typing ends nothing.
    ui.event(Event::Active(true));
    ui.event(Event::Key(Key::Char(' '), HELD));
    assert_eq!(row(&ui), Some(hangs.clone()));
    let process = ui.embed(embed.raw).unwrap().started.as_ref().unwrap();
    let mut wait = [rustix::event::PollFd::new(process, rustix::event::PollFlags::IN)];
    let moment = rustix::event::Timespec { tv_sec: 0, tv_nsec: 200_000_000 };
    assert_eq!(rustix::event::poll(&mut wait, Some(&moment)), Ok(0), "it still runs");
    press(&mut ui, 2);
    press(&mut ui, 4);
    assert_eq!(row(&ui), Some(hangs));
    press(&mut ui, 2);
    press(&mut ui, 2);
    let begun = Instant::now();
    while ui.embed(embed.raw).unwrap().is_open() && begun.elapsed() < Duration::from_secs(5) {
        ui.hear_embeds();
    }
    let (text, buttons) = row(&ui).unwrap();
    assert!(text.contains("no longer shows this file") && buttons == ["Open Again"], "{text}");
    let _said = ui.take_messages();
    press(&mut ui, 3);
    assert_eq!(ui.take_messages(), [EmbedNews::OpenedAgain]);
    ui.hear_embeds();
    assert!(ui.embed(embed.raw).unwrap().is_open() && row(&ui).is_none());
    assert_eq!(ui.focus, Some(embed.raw));
    assert!(ui.embed(embed.raw).unwrap().end_program());
}

#[test]
fn only_a_whole_path_can_be_asked_for() {
    assert_eq!(EmbedFile::new(Path::new("not/absolute"), "text/plain"), None);
    assert_eq!(EmbedFile::new(Path::new(&format!("/{}", "x".repeat(4096))), "text/plain"), None);
}

#[test]
fn a_guest_that_ends_or_lies_leaves_a_sentence() {
    for is_lying in [false, true] {
        let mut window = Window::new();
        if is_lying {
            // A message of a kind that there is not.
            rustix::net::send(window.line.as_fd(), &[99], rustix::net::SendFlags::empty()).unwrap();
            window.answer_all();
        } else {
            window.guest = Guest::new(std::fs::File::open("/dev/null").unwrap().into());
            window.line = std::fs::File::open("/dev/null").unwrap().into();
            window.answer_all();
        }
        let messages = window.ui.take_messages();
        assert!(matches!(messages[..], [EmbedNews::Ended(_)]), "{messages:?}");
        assert!(!window.ui.view(window.embed).unwrap().is_open());
        assert!(window.ui.lines().is_empty());
    }
}
