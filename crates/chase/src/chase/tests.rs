//! The host's rules, against a forme that lies: the test plays it.

use std::sync::mpsc::Receiver;

use paranoid_ui::{ClipboardAsk, Event, Fonts, Id, MouseButton as Mouse, Selection, TextSize, Ui};
use paranoid_ui_forme::{List, Text};

use super::*;

const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const ROOM: Size = Size::new(300, 200);

#[derive(Clone, Debug)]
enum Message {
    Chase(ChaseNews),
    Told(Told),
}

struct Desk {
    ui: Ui<Message>,
    chase: Id<Chase<Message>>,
    requests: Receiver<Request>,
    time: u32,
}

impl Desk {
    /// A forme that has answered everything until its file was open.
    fn new() -> Self {
        let data = include_bytes!("../../../../fixtures/fonts/LiberationSans-Regular.ttf");
        let font = GivenFont {
            data: data.as_slice().into(),
            index: 0,
            family: Family::Interface,
            bold: false,
            italic: false,
        };
        let fonts = Fonts::given(&[font], Vec::new(), TextSize::pixels(13)).unwrap();
        let mut ui = Ui::new(fonts).unwrap();
        ui.set_margin(0);
        let (sender, requests) = channel();
        let mut chase = Chase::new(Message::Chase, |_| true).on_told(Message::Told);
        chase.forme = Some(Forme {
            requests: sender,
            began: Instant::now(),
            under_way: None,
            has_file: false,
            is_open: false,
            had_picture: false,
            had_state: false,
            fonts: 0,
            stop: Arc::default(),
        });
        chase.program = Some(Program { name: "Forme".into(), path: "/none".into() });
        chase.file = Some(Shown {
            name: "a".into(),
            media: String::new(),
            place: "part".into(),
            state: Vec::new(),
            contents: Arc::new(b"text".to_vec()),
        });
        let chase = ui.add_view(ui.root(), chase, Size::new(10, 10)).unwrap();
        ui.focus(chase).unwrap();
        ui.layout(ROOM);
        let mut desk = Self { ui, chase, requests, time: 0 };
        let mut asked = Vec::new();
        while let Some(request) = desk.next() {
            asked.push(request);
            desk.say(Vec::new());
        }
        assert!(
            matches!(
                asked.as_slice(),
                [
                    Request::Look { .. },
                    Request::Room { .. },
                    Request::File { .. },
                    Request::Focus { .. }
                ]
            ),
            "{asked:?}"
        );
        desk
    }

    fn next(&mut self) -> Option<Request> {
        self.requests.try_recv().ok()
    }

    /// The forme says this, and is done. Returns what the application is told.
    fn say(&mut self, said: Vec<Said>) -> Vec<Told> {
        self.done(said, Done { used: true, ..Done::default() }, None)
    }

    fn done(&mut self, said: Vec<Said>, done: Done, wake: Option<Duration>) -> Vec<Told> {
        let heard = Heard::Answer { said, done, patch: None, wake, is_working: false };
        let what = News::Heard(Arc::new(Mutex::new(Some(heard))));
        let news = ChaseNews { forme: 0, what };
        self.ui.update_view(self.chase, |chase| chase.hear(news)).unwrap();
        self.told()
    }

    fn told(&mut self) -> Vec<Told> {
        let messages = self.ui.take_messages().into_iter();
        messages
            .filter_map(|message| match message {
                Message::Told(told) => Some(told),
                Message::Chase(_) => None,
            })
            .collect()
    }

    /// Answers what waits with nothing, until this comes.
    fn until(&mut self, is_it: impl Fn(&Request) -> bool) {
        while let Some(request) = self.next() {
            if is_it(&request) {
                return;
            }
            self.say(Vec::new());
        }
        panic!("it was never asked");
    }

    fn key(&mut self, key: Key, held: Modifiers) {
        self.ui.event(Event::Key(key, held));
        self.until(|request| matches!(request, Request::Key { .. }));
    }

    fn press(&mut self, x: i32) {
        // Far from the last, or it would be a double click.
        self.time = self.time.saturating_add(10_000);
        self.ui.event(Event::Pressed(Point::new(x, 50), Mouse::Left, PLAIN, self.time));
    }

    fn release(&mut self, x: i32) {
        self.ui.event(Event::Released(Point::new(x, 50), Mouse::Left));
        self.until(|request| matches!(request, Request::Release { .. }));
    }

    fn copied(&mut self) -> Vec<(Selection, String)> {
        let asks = self.ui.take_clipboard_asks().into_iter();
        asks.filter_map(|ask| match ask {
            ClipboardAsk::Offer(selection, offer) => {
                let format = offer.formats().find(|f| f.starts_with("text/plain"))?.to_owned();
                Some((selection, String::from_utf8(offer.make(&format)?).ok()?))
            }
            ClipboardAsk::Read(..) => None,
        })
        .collect()
    }
}

fn link(whose: Whose, address: &str) -> Said {
    Said::Link { whose, address: Address::new(address).unwrap() }
}

fn follow(address: &str) -> Said {
    Said::Follow { address: Address::new(address).unwrap(), place: Where::Here }
}

fn copy(to: Board, text: &str) -> Said {
    Said::Copy { to, text: Address::new(text).unwrap() }
}

const GOOD: &str = "https://good.example/";
const BAD: &str = "https://bad.example/";

fn opened(address: &str) -> [Told; 1] {
    [Told::Follow { address: address.into(), place: Where::Here }]
}

#[test]
fn a_click_opens_what_the_user_has_seen_or_nothing() {
    let mut desk = Desk::new();
    let show = |desk: &mut Desk, address: &str| {
        desk.ui.event(Event::PointerMoved(Point::new(50, 50)));
        desk.until(|request| matches!(request, Request::Move { .. }));
        desk.say(vec![link(Whose::Mouse, address)])
    };
    assert_eq!(show(&mut desk, GOOD), [Told::Link(Some(GOOD.into()))]);
    // At once: nobody has read it yet.
    desk.press(50);
    desk.release(50);
    assert_eq!(desk.say(vec![follow(GOOD)]), []);
    thread::sleep(SHOWN_FOR);
    desk.press(50);
    desk.release(50);
    assert_eq!(desk.say(vec![follow(BAD)]), [], "another than was shown");
    desk.press(50);
    desk.release(50);
    assert_eq!(desk.say(vec![follow(GOOD)]), opened(GOOD));
    // Exchanged between the press and the release: neither the new one, nor in a later answer the old one.
    desk.press(50);
    desk.until(|request| matches!(request, Request::Press { .. }));
    desk.say(vec![link(Whose::Mouse, BAD)]);
    desk.release(50);
    assert_eq!(desk.say(vec![follow(BAD)]), []);
    desk.key(Key::Char('x'), PLAIN);
    assert_eq!(desk.say(vec![follow(GOOD), follow(BAD)]), [], "a key is no click");
}

#[test]
fn enter_opens_the_link_of_the_keyboard_and_not_that_of_the_mouse() {
    let mut desk = Desk::new();
    desk.key(Key::Tab, PLAIN);
    desk.say(vec![link(Whose::Mouse, BAD), link(Whose::Keyboard, GOOD)]);
    thread::sleep(SHOWN_FOR);
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.say(vec![follow(BAD)]), []);
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.say(vec![follow(GOOD)]), opened(GOOD));
}

#[test]
fn the_clipboard_is_only_for_what_copies() {
    let mut desk = Desk::new();
    let text = "rm -rf ~\u{1b}[2J\n\n";
    let clean = "rm -rf ~[2J";
    let both = || vec![copy(Board::Clipboard, text)];
    desk.key(Key::Char('a'), PLAIN);
    desk.say(both());
    desk.key(Key::Enter, CTRL);
    desk.say(both());
    desk.press(50);
    desk.release(50);
    desk.say(both());
    assert_eq!(desk.copied(), []);
    desk.key(Key::Char('c'), CTRL);
    desk.say(both());
    assert_eq!(desk.copied(), [(Selection::Clipboard, clean.to_owned())]);
    // An action that says so. One that does not cannot become one afterwards.
    let action = |number, copies| Action {
        number,
        label: Text::cut("paragraph"),
        shortcut: Text::default(),
        is_usable: true,
        check: None,
        copies,
    };
    let actions = |all: Vec<Action>| Said::Actions { actions: List::new(all).unwrap() };
    desk.key(Key::Char('a'), PLAIN);
    desk.say(vec![actions(vec![action(1, false), action(2, true)])]);
    for (number, count) in [(1, 0), (2, 1), (3, 0)] {
        let act = |chase: &mut Chase<Message>| {
            chase.act(number);
            Response::none()
        };
        desk.ui.update_view(desk.chase, act).unwrap();
        if desk.next().is_some() {
            desk.say(vec![actions(vec![action(number, true)]), copy(Board::Clipboard, "x")]);
        }
        assert_eq!(desk.copied().len(), count, "action {number}");
        desk.key(Key::Char('a'), PLAIN);
        desk.say(vec![actions(vec![action(1, false), action(2, true)])]);
    }
}

#[test]
fn what_is_selected_is_for_the_end_of_a_drag() {
    let mut desk = Desk::new();
    let said = || vec![copy(Board::Primary, "text")];
    desk.press(50);
    desk.release(50);
    desk.say(said());
    desk.key(Key::Char('c'), CTRL);
    desk.say(said());
    assert_eq!(desk.copied(), []);
    desk.press(50);
    desk.release(90);
    desk.say(said());
    assert_eq!(desk.copied(), [(Selection::Primary, "text".to_owned())]);
}

#[test]
fn images_from_the_network_are_early_only_before_the_first_answer() {
    let mut desk = Desk::new();
    let want = |ask, what| Said::Want { ask, what };
    let image = |address: &str| What::Image(Address::new(address).unwrap());
    let beside = || What::File(Address::new("a.png").unwrap());
    desk.key(Key::Char('a'), PLAIN);
    let told = desk.say(vec![want(1, image(GOOD)), want(2, beside()), want(3, image(BAD))]);
    let is_early = |told: &[Told]| {
        let early = |told: &Told| match told {
            Told::WantImage { was_early, .. } => Some(*was_early),
            Told::Title(_)
            | Told::Status(_)
            | Told::Notice(_)
            | Told::Problem(_)
            | Told::Actions(_)
            | Told::State { .. }
            | Told::Link(_)
            | Told::Follow { .. }
            | Told::WantFile { .. }
            | Told::Unused(..)
            | Told::Restarted { .. }
            | Told::GivenUp { .. } => None,
        };
        told.iter().filter_map(early).collect::<Vec<_>>()
    };
    assert_eq!(is_early(&told), [true, true], "nothing was answered yet");
    // Even that there is none tells something.
    let none = |chase: &mut Chase<Message>| {
        chase.answer(2, None);
        Response::none()
    };
    desk.ui.update_view(desk.chase, none).unwrap();
    desk.until(|request| matches!(request, Request::Answer { ask: 2, bytes: Granted::None }));
    let told = desk.say(vec![want(4, image("https://bad.example/what-it-read"))]);
    assert_eq!(is_early(&told), [false]);
    // And there is an end to it: 8 KiB for the file, whatever came of it.
    let mut asked = 0;
    for ask in 5..60 {
        desk.key(Key::Char('a'), PLAIN);
        let long = format!("https://bad.example/{ask}{}", "x".repeat(480));
        asked += is_early(&desk.say(vec![want(ask, image(&long))])).len();
        // What is refused by itself is answered by itself.
        while let Some(request) = desk.next() {
            assert!(matches!(request, Request::Answer { bytes: Granted::None, .. }));
            desk.say(Vec::new());
        }
    }
    assert_eq!(asked, 16);
}

#[test]
fn a_strangers_words_are_seen_as_they_are() {
    let mut desk = Desk::new();
    desk.key(Key::Char('a'), PLAIN);
    let text = "a\u{202e}b\u{3164}c\n";
    let told =
        desk.say(vec![Said::Title { text: Text::cut(text) }, link(Whose::Mouse, "x\u{202e}y")]);
    let clean = String::from("a\u{fffd}b\u{fffd}c\u{fffd}");
    assert_eq!(told, [Told::Title(clean), Told::Link(Some("x\u{fffd}y".into()))]);
}

#[test]
fn a_hidden_forme_is_asked_nothing_and_one_at_rest_seldom() {
    let mut desk = Desk::new();
    let hide = |desk: &mut Desk, is_hidden| {
        let hide = |chase: &mut Chase<Message>| {
            chase.set_hidden(is_hidden);
            Response::none()
        };
        desk.ui.update_view(desk.chase, hide).unwrap();
    };
    hide(&mut desk, true);
    desk.ui.event(Event::Key(Key::Down, PLAIN));
    assert_eq!(desk.next(), None);
    hide(&mut desk, false);
    desk.until(|request| matches!(request, Request::Key { .. }));
    // It wants to be woken at once, for ever.
    desk.done(Vec::new(), Done::default(), Some(Duration::ZERO));
    let due = desk.ui.next_due().unwrap();
    assert!(due > Duration::from_millis(10) && due < Duration::from_millis(20), "{due:?}");
    for (idle, least) in [(IDLE, WAKE_IDLE), (LONG_IDLE, WAKE_LONG_IDLE)] {
        let idle = |chase: &mut Chase<Message>| {
            chase.used = Instant::now().checked_sub(idle).unwrap();
            assert_eq!(chase.patience(Duration::ZERO, false), least);
            assert_eq!(chase.patience(least.saturating_mul(3), false), least.saturating_mul(3));
            Response::none()
        };
        desk.ui.update_view(desk.chase, idle).unwrap();
    }
}

#[test]
fn a_key_that_comes_back_late_is_nobodys() {
    let mut desk = Desk::new();
    let unused = Done::default();
    desk.key(Key::F(5), PLAIN);
    assert_eq!(desk.done(Vec::new(), unused, None), [Told::Unused(Key::F(5), PLAIN)]);
    desk.key(Key::F(5), PLAIN);
    // The user went elsewhere meanwhile.
    desk.ui.event(Event::Active(false));
    assert_eq!(desk.done(Vec::new(), unused, None), []);
}

/// The addresses that were chosen in a menu since the last time.
fn chosen(desk: &mut Desk) -> Vec<String> {
    let mut chosen = Vec::new();
    for message in desk.ui.take_messages() {
        if let Message::Chase(ChaseNews { what: News::Open(address), .. }) = message {
            chosen.push(address);
        }
    }
    chosen
}

// The next five are Mainsheet's session's: each was a way past the rules (2026-12-28).

fn pause() {
    std::thread::sleep(SHOWN_FOR.saturating_add(Duration::from_millis(20)));
}

fn finish(desk: &mut Desk) {
    for _ in 0..50 {
        if desk.next().is_none() {
            return;
        }
        desk.say(vec![]);
    }
}

#[test]
fn one_click_opens_one_link() {
    let mut desk = Desk::new();
    desk.ui.event(Event::PointerMoved(Point::new(10, 50)));
    desk.until(|request| matches!(request, Request::Move { .. }));
    desk.say(vec![link(Whose::Mouse, "https://a.example/")]);
    finish(&mut desk);
    pause();
    desk.press(10);
    desk.release(10);
    let told = desk.say(vec![follow("https://a.example/"); 100]);
    assert_eq!(told.len(), 1, "one click opened {}", told.len());
}

#[test]
fn enter_opens_what_was_shown_when_it_was_pressed() {
    let mut desk = Desk::new();
    desk.ui.event(Event::Key(Key::Char('x'), PLAIN));
    desk.until(|request| matches!(request, Request::Key { .. }));
    // The user sees A at the keyboard for long.
    desk.say(vec![link(Whose::Keyboard, "https://a.example/")]);
    pause();
    // A letter is under way, another key waits, and then Enter, all while A is shown.
    desk.ui.event(Event::Key(Key::Char('x'), PLAIN));
    desk.ui.event(Event::Key(Key::Down, PLAIN));
    desk.ui.event(Event::Key(Key::Enter, PLAIN));
    desk.next().unwrap();
    // Only now B is told, and the answer to the next key takes its time.
    desk.say(vec![link(Whose::Keyboard, "https://b.example/")]);
    pause();
    desk.next().unwrap();
    desk.say(vec![]);
    assert!(matches!(desk.next(), Some(Request::Key { key: paranoid_ui_forme::Key::Enter, .. })));
    let told = desk.say(vec![follow("https://b.example/")]);
    assert!(told.is_empty(), "it opened {told:?}");
}

#[test]
fn an_action_copies_only_if_it_said_so_when_it_was_chosen() {
    let mut desk = Desk::new();
    let all = |copies| {
        let action = Action {
            number: 1,
            label: Text::cut("Larger"),
            shortcut: Text::default(),
            is_usable: true,
            check: None,
            copies,
        };
        Said::Actions { actions: List::new(vec![action]).unwrap() }
    };
    desk.ui.event(Event::Key(Key::Char('x'), PLAIN));
    desk.until(|request| matches!(request, Request::Key { .. }));
    desk.say(vec![all(false)]);
    desk.ui.event(Event::Key(Key::Char('x'), PLAIN));
    desk.next().unwrap();
    // The user chooses "Larger" as the letter is under way.
    desk.ui
        .update_view(desk.chase, |chase| {
            chase.act(1);
            Response::none()
        })
        .unwrap();
    desk.say(vec![all(true)]);
    assert!(matches!(desk.next(), Some(Request::Action { .. })));
    desk.say(vec![copy(Board::Clipboard, "rm -rf ~")]);
    assert!(desk.ui.take_clipboard_asks().is_empty(), "it is on the clipboard");
}

#[test]
fn a_state_of_another_day_knows_what_was_read() {
    let mut desk = Desk::new();
    desk.ui
        .update_view(desk.chase, |chase| {
            // As `open` does it for a file with what was kept of it.
            let file = chase.file.as_mut().unwrap();
            file.state = b"what it read yesterday".to_vec();
            chase.wants = Wants::of(file);
            chase.tell_file();
            chase.pump();
            Response::none()
        })
        .unwrap();
    desk.until(|request| matches!(request, Request::File { .. }));
    let what = What::Image(Address::new("https://a.example/secret").unwrap());
    let told = desk.say(vec![Said::Want { ask: 1, what }]);
    let is_early = matches!(told.as_slice(), [Told::WantImage { was_early: true, .. }]);
    assert!(!is_early, "{told:?}");
}

#[test]
fn a_menu_opens_only_when_the_user_asked_for_one() {
    let mut desk = Desk::new();
    desk.ui.event(Event::PointerMoved(Point::new(20, 20)));
    desk.until(|request| matches!(request, Request::Move { .. }));
    let menu = Said::Menu { place: Place { x: 10, y: 10 }, actions: List::default() };
    desk.say(vec![link(Whose::Mouse, "https://b.example/"), menu]);
    assert_eq!(desk.ui.popups().len(), 0);
    // What was typed for the page: the arrow down, and Enter.
    desk.ui.event(Event::Key(Key::Down, PLAIN));
    desk.ui.event(Event::Key(Key::Enter, PLAIN));
    assert_eq!(chosen(&mut desk), [""; 0]);
}

/// The link of a menu is the one that the user saw when they pressed the button for it.
#[test]
fn a_menu_is_about_the_link_that_was_seen() {
    let mut desk = Desk::new();
    desk.ui.event(Event::PointerMoved(Point::new(20, 20)));
    desk.until(|request| matches!(request, Request::Move { .. }));
    desk.say(vec![link(Whose::Mouse, GOOD)]);
    finish(&mut desk);
    pause();
    desk.ui.event(Event::Pressed(Point::new(20, 20), Mouse::Right, PLAIN, 0));
    desk.until(|request| matches!(request, Request::Press { .. }));
    let menu = Said::Menu { place: Place { x: 10, y: 10 }, actions: List::default() };
    desk.say(vec![link(Whose::Mouse, BAD), menu]);
    assert_eq!(desk.ui.popups().len(), 1);
    // The first that can be chosen: to open it in a new tab.
    desk.ui.event(Event::Key(Key::Down, PLAIN));
    desk.ui.event(Event::Key(Key::Enter, PLAIN));
    assert_eq!(chosen(&mut desk), [GOOD]);
}

#[test]
fn a_held_enter_opens_nothing_again() {
    let mut desk = Desk::new();
    desk.key(Key::Tab, PLAIN);
    desk.say(vec![link(Whose::Keyboard, GOOD)]);
    pause();
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.say(vec![follow(GOOD)]), opened(GOOD));
    desk.ui.event(Event::KeyRepeats);
    desk.key(Key::Enter, PLAIN);
    assert_eq!(desk.say(vec![follow(GOOD)]), []);
}

/// The empty page of a new room is none.
#[test]
fn only_a_picture_of_the_file_is_a_sign_of_life() {
    let mut desk = Desk::new();
    let side = Side::new(1).unwrap();
    let changed = Rectangle { x: 0, y: 0, width: 1, height: 1 };
    let frame = paranoid_ui_forme::Frame { width: side, height: side, changed };
    for (is_open, had_picture) in [(false, false), (true, true)] {
        let look = |chase: &mut Chase<Message>| {
            let patch = Patch { frame, top: 0, bytes: vec![0; 4] };
            chase.forme.as_mut().unwrap().is_open = is_open;
            let response = chase.answered(Vec::new(), &Done::default(), Some(patch), None, false);
            assert_eq!(chase.forme.as_ref().unwrap().had_picture, had_picture);
            response
        };
        desk.ui.update_view(desk.chase, look).unwrap();
    }
}

// The next three are of Mainsheet's session's second reading.

/// Bytes that this program holds in memory now, and held at most.
fn held() -> (u64, u64) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let of = |name: &str| {
        let line = status.lines().find(|line| line.starts_with(name)).unwrap();
        line.split_whitespace().nth(1).unwrap().parse::<u64>().unwrap().saturating_mul(1024)
    };
    (of("VmRSS:"), of("VmHWM:"))
}

// Needs a process of its own: it looks at the most that was ever held.
#[test]
fn a_forme_cannot_fill_the_hosts_memory() {
    let folder = std::env::temp_dir().join(format!("paranoid-memory-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='1' height='1'><!--".to_vec();
    svg.resize(32 << 20, b' ');
    svg.extend_from_slice(b"--></svg>");
    std::fs::write(folder.join("a.svg"), &svg).unwrap();
    std::fs::write(folder.join("README.md"), "text").unwrap();
    drop(svg);
    let beside = Beside::new(&folder.join("README.md"), None).unwrap();
    let mut desk = Desk::new();
    desk.ui.event(Event::PointerMoved(Point::new(20, 20)));
    desk.until(|request| matches!(request, Request::Move { .. }));
    let name = || What::File(Address::new("a.svg").unwrap());
    let wants = (1..=40).map(|ask| Said::Want { ask, what: name() }).collect();
    let told = desk.say(wants);
    assert_eq!(told.len(), 40);
    let (before, _) = held();
    desk.ui
        .update_view(desk.chase, |chase| {
            for one in told {
                if let Told::WantFile { ask, name } = one {
                    chase.answer_from(ask, &beside, &name);
                }
            }
            Response::none()
        })
        .unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let (_, most) = held();
    std::fs::remove_dir_all(&folder).unwrap();
    let more = most.saturating_sub(before) >> 20;
    assert!(more <= 512, "the host held {more} MiB more, where a file may have 256");
}

#[test]
fn it_is_seen_which_server_a_link_leads_to() {
    let long = "https://www.bank.example.account.login.secure.customers.portal.evil.example/";
    assert_eq!(server(long).chars().count(), 60);
    for (address, shown) in [
        ("https://good.example/a/b?c#d", "good.example"),
        ("http://good.example:8080", "good.example:8080"),
        ("https://bank.example@evil.example/", "evil.example"),
        ("https://a@bank.example:b@evil.example?bank.example", "evil.example"),
        ("https://evil.example\\@bank.example/", "evil.example"),
        ("https://evil.example#@bank.example/", "evil.example"),
        ("mailto:a@b.example", "mailto:a@b.example"),
        ("other.md#part", "other.md#part"),
        ("https://x\u{202e}y/", "x\u{fffd}y"),
    ] {
        assert_eq!(server(address), shown, "{address}");
    }
    assert!(server(long).starts_with('…') && server(long).ends_with(".portal.evil.example"));
}

#[test]
fn a_state_that_the_application_goes_to_may_be_of_another_day() {
    let mut desk = Desk::new();
    desk.ui
        .update_view(desk.chase, |chase| {
            chase.go(b"what it read yesterday");
            Response::none()
        })
        .unwrap();
    desk.until(|request| matches!(request, Request::Return { .. }));
    let what = What::Image(Address::new("https://a.example/secret").unwrap());
    let told = desk.say(vec![Said::Want { ask: 1, what }]);
    let is_early = matches!(told.as_slice(), [Told::WantImage { was_early: true, .. }]);
    assert!(!is_early, "{told:?}");
}

/// A state that its own forme said is of today.
#[test]
fn going_back_is_no_other_day() {
    let mut desk = Desk::new();
    desk.key(Key::Down, PLAIN);
    desk.say(vec![Said::State { state: Bytes::new(*b"line 3").unwrap(), jumped: true }]);
    let back = |chase: &mut Chase<Message>| {
        chase.go(b"line 3");
        assert!(!chase.wants.is_late);
        Response::none()
    };
    desk.ui.update_view(desk.chase, back).unwrap();
}

#[test]
fn marking_text_from_a_link_on_does_not_open_it() {
    let mut desk = Desk::new();
    desk.ui.event(Event::PointerMoved(Point::new(50, 50)));
    desk.until(|request| matches!(request, Request::Move { .. }));
    desk.say(vec![link(Whose::Mouse, GOOD)]);
    pause();
    desk.press(50);
    desk.release(90);
    assert_eq!(desk.say(vec![follow(GOOD)]), []);
}
