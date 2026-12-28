//! With a real bus, and an input method that says what those say that people have.

use super::fake::{Fake, text};
use super::*;

const PATIENT: Duration = Duration::from_secs(20);
const NOW: Duration = Duration::from_millis(300);

fn key(c: char, way: KeyWay) -> RawKey {
    RawKey { symbol: c.into(), code: 57, state: 1, way }
}

struct Desk {
    fake: Fake,
    method: InputMethod,
}

impl Desk {
    fn new() -> Self {
        let mut fake = Fake::new();
        fake.start();
        let method = InputMethod::start(fake.address(), || {}).unwrap();
        let mut desk = Self { fake, method };
        assert_eq!(desk.fake.asked("SetCapabilities"), [CAPABLE_OF.into()]);
        desk.hears("Ready");
        desk
    }

    fn next(&self) -> Said {
        self.method.said.recv_timeout(PATIENT).unwrap()
    }

    #[track_caller]
    fn hears(&self, what: &str) {
        assert_eq!(format!("{:?}", self.next()), what);
    }

    fn written(&self) -> Written {
        let Said::Written(written) = self.next() else { panic!("something else") };
        written
    }
}

#[test]
fn only_who_has_set_one_up_has_one() {
    let wants = |gtk: Option<&str>, x: Option<&str>, settings: Option<&str>| {
        let variable = |name: &str| {
            let value = if name == "GTK_IM_MODULE" { gtk } else { x };
            assert!(name == "GTK_IM_MODULE" || name == "XMODIFIERS");
            value.map(str::to_owned)
        };
        is_wanted(variable, settings)
    };
    assert!(!wants(None, None, None));
    for name in ["ibus", "fcitx", "fcitx5", "ibus:xim"] {
        assert!(wants(Some(name), None, None) && wants(None, None, Some(name)));
    }
    for all in ["@im=ibus", "@im=fcitx", "@lv3=x@im=fcitx"] {
        assert!(wants(None, Some(all), None));
        assert!(wants(Some("xim"), Some(all), None) && wants(Some(""), Some(all), None));
    }
    // Whoever has said that they want none, or another.
    assert!(!wants(Some("gtk-im-context-simple"), Some("@im=ibus"), Some("ibus")));
    assert!(!wants(None, Some("@im=none"), Some("ibus")));
    // Mainsheet starts its password window so.
    assert!(!wants(Some("none"), Some("@im=ibus"), Some("ibus")));
    assert!(!wants(None, None, Some("wayland:gtk-im-context-simple")));
}

#[test]
fn keys_and_what_is_made_of_them_come_in_order() {
    let mut desk = Desk::new();
    desk.method.order(Order::Turn(1, true));
    assert_eq!(desk.fake.asked("Reset"), []);
    assert_eq!(desk.fake.asked("FocusIn"), []);
    desk.hears("Turned(1)");
    desk.method.order(Order::Place(Rect::new(3, -4, 1, 20)));
    let place = desk.fake.asked("SetCursorLocation");
    assert_eq!(place, [Value::I32(3), Value::I32(-4), Value::I32(1), Value::I32(20)]);
    desk.method.order(Order::Key(7, key('N', KeyWay::Down)));
    let asked = desk.fake.key();
    // Linux counts keys from 0, and X from 8.
    assert_eq!((asked.symbol, asked.code, asked.state), (0x4e, 49, 1));
    let made = vec![text("n\u{4f60}", Some((1, 2))), 1_u32.into(), true.into()];
    desk.fake.say("UpdatePreeditText", made);
    asked.answer(true);
    assert_eq!(desk.written(), Written::Composing(Composed::new("n\u{4f60}", 1, 1..2, false)));
    desk.hears("Key(7, true)");
    desk.method.order(Order::Key(8, key('N', KeyWay::Up)));
    let asked = desk.fake.key();
    assert_eq!(asked.state, 1 | RELEASED);
    asked.answer(false);
    desk.hears("Key(8, false)");
    let kept = vec![text("ni", None), 2_u32.into(), true.into(), 1_u32.into()];
    desk.fake.say("UpdatePreeditTextWithMode", kept);
    assert_eq!(desk.written(), Written::Composing(Composed::new("ni", 2, 0..0, true)));
    let hidden = vec![text("ni", None), 2_u32.into(), false.into()];
    for (signal, body) in [("HidePreeditText", vec![]), ("UpdatePreeditText", hidden)] {
        desk.fake.say(signal, body);
        assert_eq!(desk.written(), Written::Composing(Composed::default()));
    }
    desk.fake.say("CommitText", vec![text("\u{4f60}", None)]);
    assert_eq!(desk.written(), Written::Text("\u{4f60}".to_owned()));
    desk.fake.say("ForwardKeyEvent", vec![0xff0d_u32.into(), 28_u32.into(), 4_u32.into()]);
    let Said::Forward(forward) = desk.next() else { panic!("something else") };
    assert_eq!((forward.symbol, forward.state, forward.way), (0xff0d, 4, KeyWay::Down));
}

#[test]
fn nobody_else_can_type_for_the_user() {
    let desk = Desk::new();
    let other = Bus::connect(&desk.fake.address(), drop).unwrap();
    let body = vec![text("rm -rf ~", None)];
    for path in ["/org/freedesktop/IBus/InputContext_1", "/org/freedesktop/IBus/InputContext_2"] {
        other.signal(path, CONTEXT, "CommitText", body.clone()).unwrap();
    }
    // Nor does it itself in another program's name, or with something that is no text.
    let its = &desk.fake.bus;
    its.signal("/org/freedesktop/IBus/InputContext_2", CONTEXT, "CommitText", body).unwrap();
    let path = "/org/freedesktop/IBus/InputContext_1";
    its.signal(path, CONTEXT, "CommitText", vec!["text".into()]).unwrap();
    its.signal(path, CONTEXT, "UpdatePreeditText", vec![text("a", None)]).unwrap();
    assert!(desk.method.said.recv_timeout(NOW).is_err());
}

#[test]
fn one_that_comes_later_or_comes_back_is_found() {
    let mut fake = Fake::new();
    let method = InputMethod::start(fake.address(), || {}).unwrap();
    assert!(method.said.recv_timeout(NOW).is_err(), "there is none yet");
    fake.start();
    fake.asked("SetCapabilities");
    let mut desk = Desk { fake, method };
    desk.hears("Ready");
    desk.fake.stop();
    desk.hears("Gone");
    desk.fake.start();
    desk.fake.asked("SetCapabilities");
    desk.hears("Ready");
    // And one that did not answer is asked for a new context.
    desk.method.order(Order::Again);
    desk.fake.asked("SetCapabilities");
    desk.hears("Ready");
}
