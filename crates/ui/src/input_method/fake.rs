//! An input method for tests, on a bus of its own: it says of each key what the test says. The gallery's tests have it too. Its words are
//! those that `IBus` 1.5.29 and Fcitx 5.1.7 were heard to say (2026-12-28).

#![allow(
    dead_code,
    clippy::unwrap_used,
    reason = "test helpers, for two crates: a panic is the failure"
)]

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use paranoid_dbus::{
    Address, Asked, Bus, Exported, Interface, Method, News, Own, Owned, SignalKind, Type, Value,
};

const PATIENCE: Duration = Duration::from_secs(20);
const CONTEXT: &str = "org.freedesktop.IBus.InputContext";
const PORTAL: &[Interface] = &[Interface {
    name: "org.freedesktop.IBus.Portal",
    methods: &[Method { name: "CreateInputContext", takes: "s", gives: "o" }],
    signals: &[],
    properties: &[],
}];
const INPUT: &[Interface] = &[Interface {
    name: CONTEXT,
    methods: &[
        Method { name: "SetCapabilities", takes: "u", gives: "" },
        Method { name: "Reset", takes: "", gives: "" },
        Method { name: "FocusIn", takes: "", gives: "" },
        Method { name: "FocusOut", takes: "", gives: "" },
        Method { name: "SetCursorLocation", takes: "iiii", gives: "" },
        Method { name: "ProcessKeyEvent", takes: "uuu", gives: "b" },
    ],
    signals: &[
        SignalKind { name: "CommitText", says: "v" },
        SignalKind { name: "UpdatePreeditText", says: "vub" },
        SignalKind { name: "UpdatePreeditTextWithMode", says: "vubu" },
        SignalKind { name: "HidePreeditText", says: "" },
        SignalKind { name: "ForwardKeyEvent", says: "uuu" },
    ],
    properties: &[],
}];

struct Daemon {
    child: Child,
    address: String,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.child.kill().unwrap_or_default();
        self.child.wait().map(drop).unwrap_or_default();
    }
}

pub(crate) struct Fake {
    names: Vec<Owned>,
    portal: Option<Exported>,
    context: Option<Exported>,
    contexts: u32,
    tell: Sender<News>,
    calls: Receiver<News>,
    /// Where it was last told that the caret is.
    pub(crate) place: Vec<i64>,
    pub(crate) bus: Bus,
    daemon: Daemon,
}

/// A key that it was asked about.
pub(crate) struct Key {
    asked: Asked,
    pub(crate) symbol: u32,
    pub(crate) code: u32,
    pub(crate) state: u32,
}

impl Key {
    pub(crate) fn answer(self, is_taken: bool) {
        self.asked.answer(vec![is_taken.into()]).unwrap();
    }
}

/// An `IBusText`, with a part that is worked on.
pub(crate) fn text(text: &str, lit: Option<(u32, u32)>) -> Value {
    let named = |name: &str, more: Vec<Value>| {
        Value::Struct([vec![Value::text(name), Value::options([])], more].concat()).variant()
    };
    let attribute = |kind: u32, value: u32, (from, to): (u32, u32)| {
        named("IBusAttribute", vec![kind.into(), value.into(), from.into(), to.into()])
    };
    let length = u32::try_from(text.chars().count()).unwrap();
    let mut all = vec![attribute(1, 1, (0, length))];
    all.extend(lit.map(|lit| attribute(3, 0x00d1_eaff, lit)));
    let attributes = named("IBusAttrList", vec![Value::Array(Type::Variant.into(), all)]);
    named("IBusText", vec![Value::text(text), attributes])
}

impl Fake {
    pub(crate) fn new() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let daemon = Daemon { child, address: address.trim().to_owned() };
        let (tell, calls) = channel();
        let bus = Self::connected(&daemon.address, &tell);
        let (names, portal, context) = (Vec::new(), None, None);
        Self { names, portal, context, contexts: 0, tell, calls, place: Vec::new(), bus, daemon }
    }

    fn connected(address: &str, tell: &Sender<News>) -> Bus {
        let tell = tell.clone();
        let hear = move |news| tell.send(news).unwrap_or_default();
        Bus::connect(&Self::parsed(address), hear).unwrap()
    }

    fn parsed(address: &str) -> Address {
        Address::parse(address.as_ref(), None).unwrap()
    }

    pub(crate) fn address(&self) -> Address {
        Self::parsed(&self.daemon.address)
    }

    pub(crate) fn address_text(&self) -> &str {
        &self.daemon.address
    }

    /// It is there from now on: another program than the one before.
    pub(crate) fn start(&mut self) {
        self.bus = Self::connected(&self.daemon.address, &self.tell);
        // The portal comes last, and what is behind it goes first, as they are dropped in this order.
        self.portal = Some(self.bus.export("/org/freedesktop/IBus", PORTAL, &[]).unwrap());
        self.names = ["org.freedesktop.IBus", "org.freedesktop.portal.IBus"]
            .map(|name| self.bus.own(name, Own::default()).unwrap())
            .into();
    }

    /// Its program ends.
    pub(crate) fn stop(&mut self) {
        (self.context, self.portal) = (None, None);
        self.names.clear();
    }

    fn next(&mut self) -> Asked {
        loop {
            let asked = match self.calls.recv_timeout(PATIENCE).unwrap() {
                News::Asked(asked) => asked,
                // When it ends, its names do.
                News::NameLost(_) | News::Signal(_) | News::Ended => continue,
            };
            if asked.call.member == "SetCursorLocation" {
                self.place = asked.call.body.iter().filter_map(Value::as_signed).collect();
            }
            if asked.call.member != "CreateInputContext" {
                return asked;
            }
            self.contexts = self.contexts.saturating_add(1);
            let path = format!("/org/freedesktop/IBus/InputContext_{}", self.contexts);
            self.context = Some(self.bus.export(&path, INPUT, &[]).unwrap());
            asked.answer(vec![Value::path(&path)]).unwrap();
        }
    }

    /// The next call of this method, and what it was called with. Others before it are answered, but there may be no key among them.
    pub(crate) fn asked(&mut self, method: &str) -> Vec<Value> {
        loop {
            let asked = self.next();
            let (is_it, body) = (asked.call.member == method, asked.call.body.clone());
            assert_ne!(asked.call.member, "ProcessKeyEvent");
            asked.answer(vec![]).unwrap();
            if is_it {
                return body;
            }
        }
    }

    /// Whether anybody asks for anything within so long.
    pub(crate) fn is_asked(&self, within: Duration) -> bool {
        let end = Instant::now().checked_add(within).unwrap();
        loop {
            let left = end.saturating_duration_since(Instant::now());
            match self.calls.recv_timeout(left) {
                Ok(News::Asked(_)) => return true,
                // Of its own names, and of its own connections before this one.
                Ok(News::NameLost(_) | News::Signal(_) | News::Ended) => {}
                Err(_) => return false,
            }
        }
    }

    /// The next key.
    pub(crate) fn key(&mut self) -> Key {
        loop {
            let asked = self.next();
            if asked.call.member == "ProcessKeyEvent" {
                let part = |at: usize| asked.call.body.get(at).and_then(Value::as_number);
                let [symbol, code, state] =
                    [0, 1, 2].map(|at| u32::try_from(part(at).unwrap()).unwrap());
                return Key { asked, symbol, code, state };
            }
            asked.answer(vec![]).unwrap();
        }
    }

    pub(crate) fn say(&self, signal: &str, body: Vec<Value>) {
        self.context.as_ref().unwrap().signal(CONTEXT, signal, body).unwrap();
    }
}
