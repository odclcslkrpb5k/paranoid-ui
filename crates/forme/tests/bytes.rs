//! What is written is read as it was, and what is not written so is refused.

use paranoid_ui_forme::{
    Action, Address, Answers, Board, Button, Bytes, Color, Done, Face, FontFamily, Frame, Free,
    Granted, HEAD, Held, Key, List, Look, Moment, Nonsense, Place, Problem, Rectangle, Request,
    Said, Shape, Side, Slot, Text, Times120, Turn, What, Where, Whose, fonts_from_bytes,
    fonts_to_bytes,
};
use proptest::prelude::*;
use proptest::sample::select;

const MOMENT: Moment =
    Moment { now: 1, slot: Slot::Second, emptied: true, free: Free, refresh: 16_667, took: 9 };

fn read_request(bytes: &[u8]) -> Result<(Moment, Request), Nonsense> {
    let (head, rest) = bytes.split_first_chunk::<HEAD>().ok_or(Nonsense)?;
    let header = Request::header(*head)?;
    if header.length() == rest.len() { Request::read(header, rest) } else { Err(Nonsense) }
}

/// Reads all that a forme said to one request.
fn read_answer(mut bytes: &[u8]) -> Result<Turn, Nonsense> {
    let mut answers = Answers::new();
    loop {
        let (head, rest) = bytes.split_first_chunk::<HEAD>().ok_or(Nonsense)?;
        let header = answers.header(*head)?;
        let (message, rest) = rest.split_at_checked(header.length()).ok_or(Nonsense)?;
        let turn = answers.read(header, message)?;
        if matches!(turn, Turn::Done(..)) {
            return if rest.is_empty() { Ok(turn) } else { Err(Nonsense) };
        }
        bytes = rest;
    }
}

/// The message with a head that says how long it really is.
fn with_length(message: &[u8]) -> Vec<u8> {
    let length = u32::try_from(message.len().saturating_sub(HEAD)).unwrap_or(u32::MAX);
    [&length.to_le_bytes(), message.get(4..).unwrap_or_default()].concat()
}

fn text<const MOST: usize>() -> impl Strategy<Value = Text<MOST>> {
    any::<String>().prop_map(|text| Text::cut(&text))
}

fn address<const MOST: usize>() -> impl Strategy<Value = Address<MOST>> {
    ".{0,40}".prop_map(|address| Address::new(address).unwrap_or_default())
}

fn bytes<const MOST: usize>() -> impl Strategy<Value = Bytes<MOST>> {
    any::<Vec<u8>>().prop_map(|bytes| Bytes::new(bytes).unwrap_or_default())
}

fn side() -> impl Strategy<Value = Side> {
    (1..=16_384_u32).prop_filter_map("a side", Side::new)
}

fn place() -> impl Strategy<Value = Place> {
    any::<(i32, i32)>().prop_map(|(x, y)| Place { x, y })
}

fn rectangle() -> impl Strategy<Value = Rectangle> {
    any::<[i32; 4]>().prop_map(|[x, y, width, height]| Rectangle { x, y, width, height })
}

fn held() -> impl Strategy<Value = Held> {
    any::<[bool; 4]>().prop_map(|[shift, ctrl, alt, logo]| Held { shift, ctrl, alt, logo })
}

fn key() -> impl Strategy<Value = Key> {
    let named = [
        Key::Tab,
        Key::Enter,
        Key::Escape,
        Key::Backspace,
        Key::Delete,
        Key::Left,
        Key::Right,
        Key::Up,
        Key::Down,
        Key::Home,
        Key::End,
        Key::PageUp,
        Key::PageDown,
        Key::Menu,
    ];
    let typed = any::<char>().prop_filter("no sign", |c| !c.is_control()).prop_map(Key::Char);
    prop_oneof![select(named.to_vec()), typed, (1..=35_u8).prop_map(Key::F)]
}

fn button() -> impl Strategy<Value = Button> {
    select(vec![Button::Left, Button::Middle, Button::Right])
}

fn look() -> impl Strategy<Value = Look> {
    let color = any::<[u8; 4]>().prop_map(|[red, green, blue, opacity]| Color {
        red,
        green,
        blue,
        opacity,
    });
    let colors = proptest::collection::vec((text(), color), 0..64);
    let scale = (1..=960_u32).prop_filter_map("a scale", Times120::new);
    (colors, any::<u32>(), scale, text()).prop_map(|(colors, text_size, scale, language)| Look {
        colors: List::new(colors).unwrap_or_default(),
        text_size,
        scale,
        language,
    })
}

fn request() -> impl Strategy<Value = Request> {
    let file = (text(), text(), address(), bytes(), bytes(), any::<bool>()).prop_map(
        |(name, media, place, state, contents, is_anew)| {
            let (place, state) =
                if is_anew { (Address::default(), state) } else { (place, Bytes::default()) };
            Request::File { name, media, place, state, contents }
        },
    );
    prop_oneof![
        look().prop_map(|look| Request::Look { look }),
        (side(), side()).prop_map(|(width, height)| Request::Room { width, height }),
        file,
        (key(), held(), any::<bool>()).prop_map(|(key, held, repeats)| Request::Key {
            key,
            held,
            repeats
        }),
        (place(), button(), held(), any::<u8>())
            .prop_map(|(place, button, held, count)| Request::Press { place, button, held, count }),
        (place(), button()).prop_map(|(place, button)| Request::Release { place, button }),
        place().prop_map(|place| Request::Move { place }),
        Just(Request::Leave {}),
        (place(), any::<(i32, i32, bool)>(), held()).prop_map(
            |(place, (across, down, fingers), held)| {
                Request::Wheel { place, across, down, held, fingers }
            }
        ),
        any::<(bool, bool)>().prop_map(|(has_keyboard, is_window_active)| Request::Focus {
            has_keyboard,
            is_window_active
        }),
        any::<u32>().prop_map(|number| Request::Action { number }),
        bytes().prop_map(|state| Request::Return { state }),
        Just(Request::Wake {}),
        (any::<u32>(), proptest::option::of(bytes())).prop_map(|(ask, bytes)| Request::Answer {
            ask,
            bytes: bytes.map_or(Granted::None, Granted::Here)
        }),
    ]
}

fn action() -> impl Strategy<Value = Action> {
    let check = proptest::option::of(any::<bool>());
    (any::<(u32, bool, bool)>(), text(), text(), check).prop_map(
        |((number, is_usable, copies), label, shortcut, check)| Action {
            number,
            label,
            shortcut,
            is_usable,
            check,
            copies,
        },
    )
}

fn said() -> impl Strategy<Value = Said> {
    let what = prop_oneof![
        address().prop_map(What::File),
        address().prop_map(What::Image),
        text().prop_map(What::Font),
    ];
    let actions = proptest::collection::vec(action(), 0..5);
    prop_oneof![
        text().prop_map(|text| Said::Title { text }),
        text().prop_map(|text| Said::Status { text }),
        text().prop_map(|text| Said::Notice { text }),
        select(vec![Problem::NotMine, Problem::Damaged]).prop_map(|which| Said::Problem { which }),
        actions.prop_map(|all| Said::Actions { actions: List::new(all).unwrap_or_default() }),
        (place(), proptest::collection::vec(any::<u32>(), 0..64)).prop_map(|(place, all)| {
            Said::Menu { place, actions: List::new(all).unwrap_or_default() }
        }),
        (rectangle(), text()).prop_map(|(area, text)| Said::Tip { area, text }),
        select(vec![Shape::Arrow, Shape::Text, Shape::Link])
            .prop_map(|shape| Said::Pointer { shape }),
        (bytes(), any::<bool>()).prop_map(|(state, jumped)| Said::State { state, jumped }),
        (address(), select(vec![Where::Here, Where::NewTab]))
            .prop_map(|(address, place)| Said::Follow { address, place }),
        (any::<u32>(), what).prop_map(|(ask, what)| Said::Want { ask, what }),
        any::<[u8; 4]>().prop_map(|[red, green, blue, opacity]| Said::Background {
            color: Color { red, green, blue, opacity }
        }),
        (select(vec![Whose::Mouse, Whose::Keyboard]), address())
            .prop_map(|(whose, address)| Said::Link { whose, address }),
    ]
}

fn done() -> impl Strategy<Value = Done> {
    let frame = (side(), side(), rectangle()).prop_map(|(width, height, changed)| Frame {
        width,
        height,
        changed,
    });
    (proptest::option::of(frame), any::<bool>(), any::<u64>())
        .prop_map(|(frame, used, wake)| Done { frame, used, wake })
}

#[test]
fn fonts_are_read_as_they_were() {
    let face = |data, family, bold| Face { data, index: 7, family, bold, italic: !bold };
    let faces = [
        face(b"one".as_slice(), FontFamily::Interface, true),
        face(b"", FontFamily::Sans, false),
        face(b"three", FontFamily::Mono, true),
    ];
    let bytes = fonts_to_bytes(&faces).unwrap();
    assert_eq!(fonts_from_bytes(&bytes).unwrap(), faces);
    for length in 0..bytes.len() {
        assert_eq!(fonts_from_bytes(&bytes[..length]), Err(Nonsense));
    }
    assert_eq!(fonts_from_bytes(&[bytes, vec![0]].concat()), Err(Nonsense));
    assert_eq!(fonts_to_bytes(&[faces[0]; 65]), None);
    assert_eq!(fonts_from_bytes(&[]), Err(Nonsense));
}

proptest! {
    #[test]
    fn a_request_is_read_as_it_was(
        request in request(),
        (now, emptied, refresh, took) in any::<(u64, bool, u32, u32)>(),
        slot in select(Slot::ALL.to_vec()),
        more in any::<u8>(),
    ) {
        let moment = Moment { now, slot, emptied, free: Free, refresh, took };
        let mut bytes = request.to_bytes(moment);
        prop_assert_eq!(read_request(&bytes), Ok((moment, request)));
        // One byte more or less is nonsense, and nothing is read past the end.
        bytes.push(more);
        prop_assert!(read_request(&with_length(&bytes)).is_err());
        bytes.pop();
        bytes.pop();
        prop_assert!(read_request(&with_length(&bytes)).is_err());
    }

    #[test]
    fn an_answer_is_read_as_it_was(
        said in proptest::collection::vec(said(), 0..6),
        copied in proptest::option::of(address()),
        done in done(),
        more in any::<u8>(),
    ) {
        let copy = copied.map(|text| Said::Copy { to: Board::Primary, text });
        let said: Vec<Said> = said.into_iter().chain(copy).collect();
        let mut bytes: Vec<u8> = said.iter().flat_map(Said::to_bytes).collect();
        bytes.extend(done.to_bytes());
        for one in &said {
            let longer = with_length(&[one.to_bytes(), vec![more]].concat());
            prop_assert!(read_answer(&[longer, done.to_bytes()].concat()).is_err());
        }
        let longer = with_length(&[done.to_bytes(), vec![more]].concat());
        prop_assert!(read_answer(&longer).is_err());
        prop_assert_eq!(read_answer(&bytes), Ok(Turn::Done(said, done)));
    }

    /// Whatever comes means one thing, and that is written in the same bytes; or it is nonsense.
    #[test]
    fn no_two_ways_to_say_the_same(
        request in request(), said in said(), done in done(),
        at in any::<prop::sample::Index>(), other in any::<u8>(),
    ) {
        let mut bytes = request.to_bytes(MOMENT);
        let place = at.index(bytes.len());
        bytes[place] = other;
        if let Ok((moment, request)) = read_request(&bytes) {
            prop_assert_eq!(request.to_bytes(moment), bytes);
        }
        let mut bytes = [said.to_bytes(), done.to_bytes()].concat();
        let place = at.index(bytes.len());
        bytes[place] = other;
        if let Ok(Turn::Done(said, done)) = read_answer(&bytes) {
            // What is not in there was `Working`, which counts at once.
            let again: Vec<u8> = said.iter().flat_map(Said::to_bytes).chain(done.to_bytes()).collect();
            prop_assert!(again == bytes || said.is_empty());
        }
    }

    #[test]
    fn nothing_is_too_strange(bytes in any::<Vec<u8>>(), kind in 0_u8..20) {
        drop(read_request(&bytes));
        drop(read_answer(&bytes));
        let length = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        let framed = [&length[..], &[kind, 0, 0, 0], &bytes].concat();
        drop(read_request(&framed));
        drop(read_answer(&framed));
    }
}

fn head(length: u32, kind: u8) -> [u8; HEAD] {
    let [a, b, c, d] = length.to_le_bytes();
    [a, b, c, d, kind, 0, 0, 0]
}

#[test]
fn too_much_is_refused_before_it_is_read() {
    // A key as long as a file, and a file longer than any.
    assert!(Request::header(head(64 << 10, 4)).is_ok());
    assert!(Request::header(head((64 << 10) + 1, 4)).is_err());
    assert!(Request::header(head(64 << 20, 3)).is_ok());
    assert!(Request::header(head(65 << 20, 3)).is_err());
    assert!(Request::header([0, 0, 0, 0, 4, 0, 1, 0]).is_err());
    assert!(Answers::new().header(head((64 << 10) + 1, 1)).is_err());
    assert!(Answers::new().header(head(8 << 20, 10)).is_ok());
}

#[test]
fn a_forme_cannot_talk_for_ever() {
    let status = Said::Status { text: Text::cut("x") }.to_bytes();
    let said = |count: usize| [status.repeat(count), Done::default().to_bytes()].concat();
    assert!(read_answer(&said(255)).is_ok());
    assert_eq!(read_answer(&said(256)), Err(Nonsense));
    // Few messages, but long ones; what is copied does not count.
    let want = Said::State { state: Bytes::new([1; 4096]).unwrap(), jumped: false }.to_bytes();
    assert!(read_answer(&[want.repeat(200), Done::default().to_bytes()].concat()).is_ok());
    let menu: Vec<u32> = vec![7; 64];
    assert!(List::<u32, 64>::new(menu).is_some());
    let mut answers = Answers::new();
    for _ in 0..16 {
        assert!(answers.header(head(64 << 10, 1)).is_ok());
    }
    assert!(answers.header(head(8 << 20, 10)).is_ok());
    assert!(answers.header(head(1, 1)).is_err());
    // Copying twice in one answer.
    let copy = Said::Copy { to: Board::Clipboard, text: Address::default() }.to_bytes();
    assert!(read_answer(&[copy.repeat(2), Done::default().to_bytes()].concat()).is_err());
}

#[test]
fn a_long_step_is_told_at_once_and_the_rest_only_at_the_end() {
    let mut answers = Answers::new();
    let mut read = |bytes: Vec<u8>| {
        let (head, rest) = bytes.split_first_chunk().unwrap();
        let header = answers.header(*head).unwrap();
        answers.read(header, rest).unwrap()
    };
    let title = Said::Title { text: Text::cut("a title") };
    assert_eq!(read(title.to_bytes()), Turn::More);
    let working = Said::Working { done: 1, of: 3 };
    assert_eq!(read(working.to_bytes()), Turn::Working { done: 1, of: 3 });
    assert_eq!(read(Done::default().to_bytes()), Turn::Done(vec![title], Done::default()));
}

#[test]
fn what_is_too_long_cannot_be_made() {
    assert_eq!(Text::<3>::new("äöü").unwrap().as_str(), "äöü");
    assert_eq!(Text::<3>::new("äöüß"), None);
    assert_eq!(Text::<3>::cut("äöü").as_str(), "äöü");
    assert_eq!(Text::<3>::cut("äöüß").as_str(), "äö…");
    assert_eq!(Address::<3>::new("äö"), None);
    assert_eq!(Bytes::<2>::new([1, 2, 3]), None);
    assert_eq!(List::<u8, 1>::new([1, 2]), None);
    assert_eq!((Side::new(0), Side::new(16_385), Times120::new(0)), (None, None, None));
    // What somebody reads is in no log.
    assert_eq!(format!("{:?}", Bytes::<9>::new(*b"secret").unwrap()), "Bytes(6)");
}

#[test]
fn a_state_and_a_heading_do_not_go_together() {
    let file = |place: &str, state: &[u8]| Request::File {
        name: Text::cut("a.md"),
        media: Text::cut("text/markdown"),
        place: Address::new(place).unwrap(),
        state: Bytes::new(state).unwrap(),
        contents: Bytes::default(),
    };
    assert!(read_request(&file("install", b"").to_bytes(MOMENT)).is_ok());
    assert!(read_request(&file("", b"1").to_bytes(MOMENT)).is_ok());
    assert!(read_request(&file("install", b"1").to_bytes(MOMENT)).is_err());
}
