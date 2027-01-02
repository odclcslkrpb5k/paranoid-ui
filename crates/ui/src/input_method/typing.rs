//! Keys on their way through an input method. Its answers come when they come, and the program goes on drawing meanwhile. But nothing that the
//! user does later overtakes a key: it is held until that is answered, or has been given up.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use paranoid_dbus::Address;
use paranoid_ui_base::{Desktop, Event, Rect};
use paranoid_ui_x11::{Display, Error, Incoming, RawKey, WindowId as Shown};

use super::{InputMethod, Order, Said, is_wanted};
use crate::program::{WindowId, Writing};
use crate::writing::{WriteSpot, Written};

/// How long a key waits for its answer. The first one may have dictionaries read for it. After that the input method is taken for one that
/// hangs, and the keys type what they always do until it is found to be well.
const PATIENCE: Duration = Duration::from_secs(2);

/// Where keys come from: the display.
pub(crate) trait Keys {
    fn incoming(&mut self) -> Result<Option<Incoming>, Error>;
    fn meaning_of(&mut self, key: RawKey) -> Vec<Event>;
    fn hand_over(&mut self, does: bool);
}

impl Keys for Display {
    fn incoming(&mut self) -> Result<Option<Incoming>, Error> {
        self.next_incoming()
    }

    fn meaning_of(&mut self, key: RawKey) -> Vec<Event> {
        self.meaning_of(key)
    }

    fn hand_over(&mut self, does: bool) {
        self.hand_over_keys(does);
    }
}

/// What the loop has to see to next.
#[derive(Debug)]
pub(crate) enum Next {
    Incoming(Incoming),
    /// For whatever is written in.
    Written(Written),
    /// What was in the making is nobody's any more.
    Ended,
}

/// Where the user writes: in which window, and where in it.
pub(crate) type Spot = (WindowId, WriteSpot);

/// A key that has no answer yet.
#[derive(Debug)]
struct Waiting {
    number: u64,
    window: Shown,
    key: RawKey,
    until: Instant,
}

/// Looks for the input method. None if it cannot be done.
type Look = Box<dyn FnOnce() -> Option<InputMethod>>;

#[derive(Default)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub(crate) struct Typing {
    /// The user has set one up, and it is not looked for yet: nobody has written anywhere. A program that only asks for a password has no
    /// connection to others at all (Mainsheet, 2026-12-28).
    look: Option<Look>,
    /// None before that, and if the user has set up none.
    method: Option<InputMethod>,
    is_ready: bool,
    spot: Option<Spot>,
    /// The number of the last turn, and that of the last one it has heard of. What it says before that is about something else.
    turn: u64,
    turned: u64,
    last_key: u64,
    waiting: Option<Waiting>,
    /// What came after that key.
    held: VecDeque<Incoming>,
    /// What keys mean that it had no use for, which comes before all else.
    typed: VecDeque<Incoming>,
    /// The window of the last key.
    window: Shown,
    is_lost: bool,
    /// Nobody knows yet whether the next key goes into a password.
    is_unsettled: bool,
    /// Until when the first of what is held waits for that.
    unsettled_until: Option<Instant>,
    /// It has taken too long, and the keys type what they always do until it is known.
    is_tired: bool,
}

impl std::fmt::Debug for Typing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Typing").field("is_ready", &self.is_ready).finish_non_exhaustive()
    }
}

impl Typing {
    /// Looks for an input method once something is written in, if the user has set one up.
    pub(crate) fn new(desktop: &Desktop, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let is_set_up = is_wanted(|name| std::env::var(name).ok(), desktop.input_method.as_deref());
        let address = is_set_up.then(Address::session).flatten();
        // Without a thread for it the keys do what they always do.
        address.map_or_else(Self::default, |address| {
            Self::with(move || InputMethod::start(address, wake).ok())
        })
    }

    fn with(look: impl FnOnce() -> Option<InputMethod> + 'static) -> Self {
        Self { look: Some(Box::new(look)), ..Self::default() }
    }

    /// Whether it matters where the user writes.
    pub(crate) const fn is_wanted(&self) -> bool {
        self.is_ready || self.look.is_some()
    }

    fn order(&self, order: Order) {
        if let Some(method) = &self.method {
            method.order(order);
        }
    }

    /// Says where the user writes now, and whether they have put an end to a text that was in the making. `on_screen` finds the place of the
    /// caret there.
    pub(crate) fn aim(
        &mut self,
        writing: Writing,
        on_screen: impl FnOnce(&Spot) -> Result<Option<Rect>, Error>,
    ) -> Result<(), Error> {
        let Writing { spot, is_ended, is_unsettled } = writing;
        if !is_unsettled {
            (self.is_tired, self.unsettled_until) = (false, None);
        }
        self.is_unsettled = is_unsettled && !self.is_tired;
        let spot = spot.filter(|_| !self.is_tired);
        if spot.is_some()
            && let Some(look) = self.look.take()
        {
            self.method = look();
        }
        if !self.is_ready {
            return Ok(());
        }
        let is_same = match (&spot, &self.spot) {
            (Some((window, spot)), Some((old, before))) => {
                window == old && spot.is_same_widget(before)
            }
            (None, None) => true,
            (Some(_), None) | (None, Some(_)) => false,
        };
        let is_moved = !is_same || spot != self.spot;
        self.spot = spot;
        if !is_same || is_ended {
            self.turn = self.turn.saturating_add(1);
            self.order(Order::Turn(self.turn, spot.is_some()));
        }
        if let Some(spot) = spot.filter(|_| is_moved)
            && let Some(caret) = on_screen(&spot)?
        {
            self.order(Order::Place(caret));
        }
        Ok(())
    }

    /// When a key is given up that has no answer.
    pub(crate) fn due(&self, now: Instant) -> Option<Duration> {
        let waiting = self.waiting.as_ref().map(|waiting| waiting.until);
        let first = waiting.into_iter().chain(self.unsettled_until).min()?;
        Some(first.saturating_duration_since(now))
    }

    /// The next thing to see to. `is_written_in` says whether a window is that of the spot. None if there is nothing now.
    pub(crate) fn next(
        &mut self,
        keys: &mut impl Keys,
        is_written_in: impl Fn(Shown) -> bool,
    ) -> Result<Option<Next>, Error> {
        loop {
            if let Some(typed) = self.typed.pop_front() {
                return Ok(Some(Next::Incoming(typed)));
            }
            if std::mem::take(&mut self.is_lost) {
                return Ok(Some(Next::Ended));
            }
            while let Some(said) = self.method.as_ref().and_then(InputMethod::said) {
                if let Some(written) = self.hear(said, keys) {
                    return Ok(Some(Next::Written(written)));
                }
                if !self.typed.is_empty() || self.is_lost {
                    break;
                }
            }
            if !self.typed.is_empty() || self.is_lost {
                continue;
            }
            let now = Instant::now();
            if self.waiting.as_ref().is_some_and(|waiting| waiting.until <= now) {
                self.lose(keys);
                self.order(Order::Again);
                continue;
            }
            if self.unsettled_until.is_some_and(|until| until <= now) {
                self.tire();
            }
            let waits = self.waiting.is_some() || self.unsettled_until.is_some();
            let held = if waits { None } else { self.held.pop_front() };
            let Some(incoming) = (match held {
                Some(held) => Some(held),
                None => keys.incoming()?,
            }) else {
                return Ok(None);
            };
            if waits && is_input(&incoming) {
                self.hold(incoming);
                continue;
            }
            let Incoming::Key(window, key) = incoming else {
                return Ok(Some(Next::Incoming(incoming)));
            };
            if self.is_ready && self.is_unsettled && is_written_in(window) {
                // Before the rest of what is held.
                self.held.push_front(Incoming::Key(window, key));
                self.unsettled_until = Some(now.checked_add(PATIENCE).unwrap_or(now));
                continue;
            }
            if self.is_ready && self.spot.is_some() && is_written_in(window) {
                self.send(window, key, now);
            } else {
                self.type_key(window, key, keys);
            }
        }
    }

    /// Whoever should say where the keys go hangs. They might be a password.
    fn tire(&mut self) {
        (self.is_tired, self.is_unsettled, self.unsettled_until) = (true, false, None);
        if self.spot.take().is_some() {
            self.turn = self.turn.saturating_add(1);
            self.order(Order::Turn(self.turn, false));
        }
    }

    fn send(&mut self, window: Shown, key: RawKey, now: Instant) {
        self.last_key = self.last_key.saturating_add(1);
        let number = self.last_key;
        self.window = window;
        self.order(Order::Key(number, key));
        // Nothing comes of a key that goes up.
        if !key.is_up() {
            let until = now.checked_add(PATIENCE).unwrap_or(now);
            self.waiting = Some(Waiting { number, window, key, until });
        }
    }

    fn type_key(&mut self, window: Shown, key: RawKey, keys: &mut impl Keys) {
        let events = keys.meaning_of(key).into_iter();
        self.typed.extend(events.map(|event| Incoming::Window(window, event)));
    }

    fn hold(&mut self, incoming: Incoming) {
        // Only the last of many movements counts.
        if let (
            Incoming::Window(window, Event::PointerMoved(_)),
            Some(Incoming::Window(before, Event::PointerMoved(_))),
        ) = (&incoming, self.held.back())
            && window == before
        {
            self.held.pop_back();
        }
        self.held.push_back(incoming);
    }

    fn hear(&mut self, said: Said, keys: &mut impl Keys) -> Option<Written> {
        match said {
            Said::Ready => {
                // It is told where the user writes with the next `aim`.
                (self.is_ready, self.spot) = (true, None);
                keys.hand_over(true);
            }
            Said::Gone => self.lose(keys),
            Said::Turned(turn) => self.turned = turn,
            Said::Key(number, is_taken) => {
                let answered = self.waiting.take_if(|waiting| waiting.number == number);
                if let Some(Waiting { window, key, .. }) = answered.filter(|_| !is_taken) {
                    self.type_key(window, key, keys);
                }
            }
            Said::Written(written) if self.is_heard() => return Some(written),
            Said::Forward(key) if self.is_heard() => {
                self.type_key(self.window, key, keys);
            }
            Said::Written(_) | Said::Forward(_) => {}
        }
        None
    }

    /// Whether what it says is about where the user writes now.
    fn is_heard(&self) -> bool {
        self.is_ready && self.spot.is_some() && self.turned == self.turn
    }

    /// It is gone, or as good as that: what waits for it does so no longer.
    fn lose(&mut self, keys: &mut impl Keys) {
        self.is_lost = std::mem::take(&mut self.is_ready) && self.spot.is_some();
        self.unsettled_until = None;
        keys.hand_over(false);
        if let Some(Waiting { window, key, .. }) = self.waiting.take() {
            self.type_key(window, key, keys);
        }
    }
}

/// What the user does, or what tells where it goes. The rest is about pictures, and does not wait.
const fn is_input(incoming: &Incoming) -> bool {
    match incoming {
        Incoming::Window(_, event) => !matches!(event, Event::Exposed(_) | Event::Resized(_)),
        Incoming::Key(..) => true,
        Incoming::Read(..) | Incoming::Desktop(_) | Incoming::Drag(_) | Incoming::Film(..) => false,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, Sender, channel};

    use paranoid_ui_base::{Button, Key, Modifiers, Point, Size};
    use paranoid_ui_x11::KeyWay;

    use super::*;
    use crate::{Entry, FontFiles, Fonts, TextSize, Ui};

    const FILES: FontFiles<'static> = FontFiles {
        regular: include_bytes!("../../../../fixtures/fonts/LiberationSans-Regular.ttf"),
        bold: include_bytes!("../../../../fixtures/fonts/LiberationSans-Bold.ttf"),
        italic: include_bytes!("../../../../fixtures/fonts/LiberationSans-Italic.ttf"),
        bold_italic: include_bytes!("../../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    };
    const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };

    /// What the user does, and the display that tells of it.
    #[derive(Default)]
    struct Board {
        coming: VecDeque<Incoming>,
        is_handed_over: bool,
    }

    impl Keys for Board {
        fn incoming(&mut self) -> Result<Option<Incoming>, Error> {
            Ok(self.coming.pop_front())
        }

        fn meaning_of(&mut self, key: RawKey) -> Vec<Event> {
            let c = char::from_u32(key.symbol).unwrap();
            if key.is_up() { vec![] } else { vec![Event::Key(Key::Char(c), PLAIN)] }
        }

        fn hand_over(&mut self, does: bool) {
            self.is_handed_over = does;
        }
    }

    struct Desk {
        typing: Typing,
        board: Board,
        said: Sender<Said>,
        orders: Receiver<Order>,
        window: WindowId,
        spots: [WriteSpot; 2],
    }

    impl Desk {
        fn new() -> Self {
            let (orders, inbox) = channel();
            let (tell, said) = channel();
            let typing = Typing::with(move || Some(InputMethod { orders, said }));
            let mut ui: Ui<()> =
                Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
            ui.event(Event::Active(true));
            let spots = [0, 1].map(|_| {
                let entry = ui.add(ui.root(), Entry::new()).unwrap();
                ui.focus(entry).unwrap();
                ui.layout(Size::new(100, 100));
                ui.write_spot().unwrap()
            });
            let window = WindowId::for_tests(1);
            let board = Board::default();
            let mut desk = Self { typing, board, said: tell, orders: inbox, window, spots };
            // Nobody writes anywhere: nothing is looked for.
            desk.aim(None, false);
            assert!(desk.typing.is_wanted() && desk.typing.method.is_none());
            desk.aim(Some(0), false);
            assert!(desk.typing.method.is_some() && !desk.typing.is_wanted());
            desk.said.send(Said::Ready).unwrap();
            assert_eq!(desk.all(), "");
            desk.aim(Some(0), false);
            desk
        }

        fn aim(&mut self, spot: Option<usize>, is_ended: bool) {
            self.aim_at(spot, is_ended, false);
        }

        fn aim_at(&mut self, spot: Option<usize>, is_ended: bool, is_unsettled: bool) {
            let spot = spot.map(|at| (self.window, self.spots[at]));
            let on_screen = |spot: &Spot| Ok(Some(spot.1.caret().moved(1000, 0)));
            self.typing.aim(Writing { spot, is_ended, is_unsettled }, on_screen).unwrap();
        }

        fn does(&mut self, event: Event) {
            self.board.coming.push_back(Incoming::Window(Shown::default(), event));
        }

        fn press(&mut self, keys: &str) {
            for c in keys.chars() {
                let raw = |way| RawKey { symbol: c.into(), code: 10, state: 0, way };
                for way in [KeyWay::Down, KeyWay::Up] {
                    self.board.coming.push_back(Incoming::Key(Shown::default(), raw(way)));
                }
            }
        }

        /// All that comes out now: a letter for each key that types, and signs for the rest.
        fn all(&mut self) -> String {
            let mut all = String::new();
            while let Some(next) = self.typing.next(&mut self.board, |_| true).unwrap() {
                match next {
                    Next::Incoming(Incoming::Window(_, Event::Key(Key::Char(c), _))) => all.push(c),
                    Next::Incoming(Incoming::Window(_, Event::Pressed(..))) => all.push('!'),
                    Next::Incoming(Incoming::Window(_, Event::PointerMoved(_))) => all.push('.'),
                    Next::Incoming(Incoming::Window(_, Event::Exposed(_))) => all.push('?'),
                    Next::Incoming(_) => all.push('*'),
                    Next::Written(Written::Text(text)) => all.push_str(&text),
                    Next::Written(Written::Composing(_)) => all.push('_'),
                    Next::Ended => all.push('|'),
                }
            }
            all
        }

        /// What was sent, with what goes up in capitals.
        fn sent(&self) -> String {
            let word = |order: Order| match order {
                Order::Key(_, key) => {
                    let c = char::from_u32(key.symbol).unwrap();
                    if key.is_up() { c.to_ascii_uppercase() } else { c }.to_string()
                }
                Order::Turn(number, is_on) => {
                    format!("[{number}{}]", if is_on { '+' } else { '-' })
                }
                Order::Place(caret) => {
                    assert!(caret.x() >= 1000, "on the screen");
                    "@".to_owned()
                }
                Order::Again => "again".to_owned(),
                Order::Changed(_) | Order::Stop => "?".to_owned(),
            };
            self.orders.try_iter().map(word).collect()
        }

        fn say(&self, said: Said) {
            self.said.send(said).unwrap();
        }
    }

    #[test]
    fn nothing_overtakes_a_key() {
        let mut desk = Desk::new();
        assert!(desk.board.is_handed_over);
        assert_eq!(desk.sent(), "[1+]@");
        desk.say(Said::Turned(1));
        desk.press("ab");
        for x in 0..3 {
            desk.does(Event::PointerMoved(Point::new(x, 0)));
        }
        desk.does(Event::Pressed(Point::new(0, 0), Button::Left, PLAIN, 0));
        desk.does(Event::Exposed(Rect::default()));
        // What was lost is drawn meanwhile.
        assert_eq!((desk.all(), desk.sent()), ("?".into(), "a".into()));
        assert!(desk.typing.due(Instant::now()).is_some());
        desk.say(Said::Key(1, false));
        assert_eq!((desk.all(), desk.sent()), ("a".into(), "Ab".into()));
        // Made of the key, and told before its answer.
        desk.say(Said::Written(Written::Text("\u{4f60}".into())));
        desk.say(Said::Key(3, true));
        assert_eq!((desk.all(), desk.sent()), ("\u{4f60}.!".into(), "B".into()));
        assert_eq!(desk.typing.due(Instant::now()), None);
        // An answer to nothing.
        desk.say(Said::Key(3, false));
        assert_eq!(desk.all(), "");
    }

    #[test]
    fn what_was_said_of_another_place_is_dropped() {
        let mut desk = Desk::new();
        desk.say(Said::Turned(1));
        desk.aim(Some(0), false);
        assert_eq!(desk.sent(), "[1+]@", "once");
        desk.aim(Some(1), false);
        desk.say(Said::Written(Written::Text("old".into())));
        desk.say(Said::Forward(RawKey { symbol: 120, code: 0, state: 0, way: KeyWay::Down }));
        assert_eq!((desk.all(), desk.sent()), (String::new(), "[2+]@".into()));
        desk.say(Said::Turned(2));
        desk.say(Said::Written(Written::Text("new".into())));
        assert_eq!(desk.all(), "new");
        // The user has ended what was in the making, in the same place.
        desk.aim(Some(1), true);
        desk.say(Said::Written(Written::Text("old".into())));
        assert_eq!((desk.all(), desk.sent()), (String::new(), "[3+]".into()));
        // Nowhere: keys are nobody else's business.
        desk.aim(None, false);
        desk.press("a");
        assert_eq!((desk.all(), desk.sent()), ("a".into(), "[4-]".into()));
    }

    #[test]
    fn one_that_does_not_answer_is_given_up() {
        let mut desk = Desk::new();
        desk.say(Said::Turned(1));
        desk.press("ab");
        assert_eq!((desk.all(), desk.sent()), (String::new(), "[1+]@a".into()));
        let waiting = desk.typing.waiting.as_mut().unwrap();
        assert!(waiting.until > Instant::now().checked_add(PATIENCE / 2).unwrap());
        waiting.until = Instant::now();
        assert_eq!((desk.all(), desk.sent()), ("a|b".into(), "again".into()));
        assert!(!desk.board.is_handed_over);
        desk.aim(Some(0), false);
        desk.press("c");
        assert_eq!((desk.all(), desk.sent()), ("c".into(), String::new()));
        // It is well again.
        desk.say(Said::Ready);
        assert_eq!(desk.all(), "");
        desk.aim(Some(0), false);
        desk.press("d");
        assert_eq!((desk.all(), desk.sent()), (String::new(), "[2+]@d".into()));
        // And its program ends.
        desk.say(Said::Gone);
        assert_eq!(desk.all(), "d|");
    }

    /// An embedded application has not said yet where the keyboard is, after the last key.
    #[test]
    fn no_key_is_sent_while_it_may_be_one_of_a_password() {
        let mut desk = Desk::new();
        desk.say(Said::Turned(1));
        assert_eq!(desk.all() + &desk.sent(), "[1+]@");
        desk.aim_at(Some(0), false, true);
        desk.press("a");
        desk.does(Event::Exposed(Rect::default()));
        desk.does(Event::Pressed(Point::new(0, 0), Button::Left, PLAIN, 0));
        assert_eq!((desk.all(), desk.sent()), ("?".into(), String::new()));
        assert!(desk.typing.due(Instant::now()).is_some());
        // It is one.
        desk.aim_at(None, false, false);
        assert_eq!((desk.all(), desk.sent()), ("a!".into(), "[2-]".into()));
        desk.aim_at(Some(1), false, true);
        desk.press("b");
        assert_eq!((desk.all(), desk.sent()), (String::new(), "[3+]@".into()));
        // It is none.
        desk.aim_at(Some(1), false, false);
        assert_eq!((desk.all(), desk.sent()), (String::new(), "b".into()));
        desk.say(Said::Key(1, false));
        assert_eq!((desk.all(), desk.sent()), ("b".into(), "B".into()));
        // It never says so.
        desk.aim_at(Some(1), false, true);
        desk.press("c");
        assert_eq!(desk.all(), "");
        desk.typing.unsettled_until = Some(Instant::now());
        assert_eq!((desk.all(), desk.sent()), ("c".into(), "[4-]".into()));
        desk.aim_at(Some(1), false, true);
        desk.press("d");
        assert_eq!((desk.all(), desk.sent()), ("d".into(), String::new()));
        desk.aim_at(Some(1), false, false);
        desk.say(Said::Turned(5));
        desk.press("e");
        assert_eq!((desk.all(), desk.sent()), (String::new(), "[5+]@e".into()));
    }

    #[test]
    fn a_key_that_it_passes_on_comes_before_the_next() {
        let mut desk = Desk::new();
        desk.say(Said::Turned(1));
        desk.press("ab");
        assert_eq!(desk.all(), "");
        desk.say(Said::Key(1, true));
        assert_eq!(desk.all(), "");
        desk.say(Said::Forward(RawKey { symbol: 120, code: 0, state: 0, way: KeyWay::Down }));
        desk.say(Said::Key(3, false));
        assert_eq!(desk.all(), "xb");
    }
}
