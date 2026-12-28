//! The program that makes Chinese, Japanese and much else of the keys: `IBus`, or Fcitx, which answers to the same names. Both are spoken
//! to through the portal of `IBus` on the session's bus, whose text is UTF-8 and which there is on Wayland as well. `docs/input-methods.md`
//! says why it is this one.
//!
//! Each key goes to that program, so nothing here runs unless the user has set up an input method.

use std::ops::Range;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::Duration;

use paranoid_dbus::{Address, Bus, Call, Following, Message, News, Rule, Value};
use paranoid_ui_base::Rect;
use paranoid_ui_x11::{KeyWay, RawKey};

use crate::writing::{Composed, Written};

#[cfg(test)]
mod fake;
#[cfg(test)]
mod tests;
pub(crate) mod typing;

/// The portal's name on the bus, the object that gives out places to write in, and what those are.
const SERVICE: &str = "org.freedesktop.portal.IBus";
/// See `SERVICE`.
const PORTAL: &str = "org.freedesktop.IBus.Portal";
/// See `SERVICE`.
const PORTAL_PATH: &str = "/org/freedesktop/IBus";
/// See `SERVICE`.
const CONTEXT: &str = "org.freedesktop.IBus.InputContext";
/// The program behind the portal, which may come after it.
const DAEMON: &str = "org.freedesktop.IBus";

/// `IBUS_CAP_PREEDIT_TEXT` and `IBUS_CAP_FOCUS`: we show what is being made, and it shows what there is to choose from. Not that we would
/// tell it the text around the caret, which is the user's own.
const CAPABLE_OF: u32 = 1 | 8;
/// `IBUS_RELEASE_MASK`, in a key's state.
const RELEASED: u32 = 1 << 30;
/// What an attribute of a text is (`IBusAttrType`), and one of its values.
const BACKGROUND: u64 = 3;
/// `IBUS_ENGINE_PREEDIT_COMMIT`.
const KEPT: u64 = 1;
/// The X server counts keys from 8 on, and Linux from 0.
const FIRST_CODE: u8 = 8;

/// How long it has for anything but a key.
const PATIENCE: Duration = Duration::from_secs(5);
/// How often it is asked for again when it is there and not ready, and how many times.
const AGAIN: Duration = Duration::from_secs(1);
const TIMES: u8 = 5;

/// What it says.
#[derive(Debug)]
pub(crate) enum Said {
    /// It is there, and keys can be sent.
    Ready,
    /// It is not there, or no longer.
    Gone,
    /// It has seen all that was sent before a turn with this number.
    Turned(u64),
    /// Whether it took the key with this number.
    Key(u64, bool),
    Written(Written),
    /// A key that it would have us take.
    Forward(RawKey),
}

#[derive(Debug)]
enum Order {
    Key(u64, RawKey),
    /// The user writes elsewhere now, or nowhere.
    Turn(u64, bool),
    /// Where the caret is on the screen.
    Place(Rect),
    /// Another program has one of its names now, or nobody. This is who had it before, by the name that the bus gave them.
    Changed(String),
    /// It did not answer: begin anew with it.
    Again,
    Stop,
}

/// A connection to it, which ends with this.
#[derive(Debug)]
pub(crate) struct InputMethod {
    orders: Sender<Order>,
    said: Receiver<Said>,
}

impl Drop for InputMethod {
    fn drop(&mut self) {
        self.order(Order::Stop);
    }
}

/// Whether the user has set one up that speaks as `IBus` does. The variables are GTK's and X's own, and what the desktop's settings say
/// comes after them.
pub(crate) fn is_wanted(
    variable: impl Fn(&str) -> Option<String>,
    in_settings: Option<&str>,
) -> bool {
    let is_known = |names: &str| {
        names.split(':').any(|name| matches!(name.trim(), "ibus" | "fcitx" | "fcitx5"))
    };
    let gtk = variable("GTK_IM_MODULE").filter(|name| !name.is_empty() && name != "xim");
    let x = || {
        let all = variable("XMODIFIERS")?;
        all.split('@').find_map(|part| part.strip_prefix("im=")).map(str::to_owned)
    };
    match gtk.or_else(x) {
        // Who has named another wants no other.
        Some(names) => is_known(&names),
        None => in_settings.is_some_and(is_known),
    }
}

impl InputMethod {
    /// Looks for it on a thread, as a bus may take its time. `wake` is called when it has said something.
    pub(crate) fn start(
        address: Address,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        let (orders, inbox) = channel();
        let (tell, said) = channel();
        let voice = Voice { tell, wake: Arc::new(wake) };
        let own = orders.clone();
        let thread = thread::Builder::new().name("input-method".to_owned());
        thread.spawn(move || serve(&address, &own, &inbox, &voice))?;
        Ok(Self { orders, said })
    }

    fn order(&self, order: Order) {
        // Its thread ends only when the bus has, and has said so.
        self.orders.send(order).unwrap_or_default();
    }

    pub(crate) fn said(&self) -> Option<Said> {
        self.said.try_recv().ok()
    }
}

/// Tells the program's loop.
#[derive(Clone)]
struct Voice {
    tell: Sender<Said>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Voice {
    fn say(&self, what: Said) {
        if self.tell.send(what).is_ok() {
            (self.wake)();
        }
    }
}

/// The thread.
fn serve(address: &Address, own: &Sender<Order>, inbox: &Receiver<Order>, voice: &Voice) {
    let (heard, orders) = (voice.clone(), own.clone());
    let hear = move |news| match news {
        News::Signal(signal) if signal.interface == CONTEXT => {
            if let Some(said) = meaning(&signal) {
                heard.say(said);
            }
        }
        // Which name, who had it and who has it now: nobody is "".
        News::Signal(change) => {
            let had = change.body.get(1).and_then(Value::as_text).unwrap_or_default();
            orders.send(Order::Changed(had.to_owned())).unwrap_or_default();
        }
        News::Ended => orders.send(Order::Stop).unwrap_or_default(),
        News::Asked(_) | News::NameLost(_) => {}
    };
    let Ok(bus) = Bus::connect(address, hear) else {
        return;
    };
    for name in [SERVICE, DAEMON] {
        let rule = Rule::new().sender("org.freedesktop.DBus").member("NameOwnerChanged");
        let Ok(following) = bus.follow(&rule.argument(0, name)) else {
            return;
        };
        following.for_good();
    }
    let mut context = Context::open(&bus, voice);
    let mut tries = TIMES;
    loop {
        // Its name may be there before it is ready.
        let is_missing = context.is_none() && tries > 0;
        let order = if is_missing {
            inbox.recv_timeout(AGAIN)
        } else {
            inbox.recv().map_err(|_gone| RecvTimeoutError::Disconnected)
        };
        match (order, &context) {
            (Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected), _) => break,
            (Ok(Order::Changed(had)), _) => {
                // Not if it has come back since, and we have the new one.
                if context.take_if(|context| context.owners.contains(&had)).is_some() {
                    voice.say(Said::Gone);
                }
                if context.is_none() {
                    tries = TIMES;
                    context = Context::open(&bus, voice);
                }
            }
            (Ok(Order::Again), _) => {
                tries = TIMES;
                // The old one says nothing more once it is dropped.
                drop(context.take());
                context = Context::open(&bus, voice);
            }
            (Err(RecvTimeoutError::Timeout), _) => {
                tries = tries.saturating_sub(1);
                context = Context::open(&bus, voice);
            }
            (Ok(Order::Key(number, key)), Some(context)) => context.key(number, key, voice),
            (Ok(Order::Turn(number, is_on)), Some(context)) => context.turn(number, is_on, voice),
            (Ok(Order::Place(caret)), Some(context)) => context.place(caret),
            // Whoever sends these has yet to hear that it is gone.
            (Ok(Order::Key(..) | Order::Turn(..) | Order::Place(_)), None) => {}
        }
    }
    voice.say(Said::Gone);
}

/// Ours at the input method: it has one for each place that is written in, and we have one for all.
struct Context<'a> {
    bus: &'a Bus,
    path: String,
    /// Who has its names.
    owners: [String; 2],
    /// What it says is heard for as long as this is there.
    _following: Following,
}

impl<'a> Context<'a> {
    fn open(bus: &'a Bus, voice: &Voice) -> Option<Self> {
        // The portal is started by the first who asks for it, and it would start the rest. So first whether that is there: an input method
        // that the user has ended stays so.
        let daemon = owner(bus, DAEMON)?;
        let create = Call {
            destination: SERVICE,
            path: PORTAL_PATH,
            interface: PORTAL,
            method: "CreateInputContext",
        };
        let answer = bus.call(create, vec!["paranoid-ui".into()], Some(PATIENCE)).ok()?;
        let path = answer.first().and_then(Value::as_text)?.to_owned();
        // Only what it says itself: any program could type for the user otherwise.
        let rule = Rule::new().sender(SERVICE).interface(CONTEXT).path(&path);
        let following = bus.follow(&rule).ok()?;
        let owners = [daemon, owner(bus, SERVICE)?];
        let context = Self { bus, path, owners, _following: following };
        context.call("SetCapabilities", vec![CAPABLE_OF.into()]).ok()?;
        // Then it says of each text whether it is to be kept. One that does not know this never says so.
        let keeps = vec![
            CONTEXT.into(),
            "ClientCommitPreedit".into(),
            Value::Struct(vec![true.into()]).variant(),
        ];
        let set = Call { interface: "org.freedesktop.DBus.Properties", ..context.asks("Set") };
        bus.ask(set, keeps, Some(PATIENCE), drop);
        voice.say(Said::Ready);
        Some(context)
    }

    fn asks<'b>(&'b self, method: &'b str) -> Call<'b> {
        Call { destination: SERVICE, path: &self.path, interface: CONTEXT, method }
    }

    fn call(&self, method: &str, body: Vec<Value>) -> Result<Vec<Value>, paranoid_dbus::Refused> {
        self.bus.call(self.asks(method), body, Some(PATIENCE))
    }

    fn key(&self, number: u64, key: RawKey, voice: &Voice) {
        let state = u32::from(key.state) | if key.way == KeyWay::Up { RELEASED } else { 0 };
        let code = u32::from(key.code.saturating_sub(FIRST_CODE));
        let voice = voice.clone();
        let body = vec![key.symbol.into(), code.into(), state.into()];
        self.bus.ask(self.asks("ProcessKeyEvent"), body, Some(PATIENCE), move |answer| {
            let answer = answer.ok().and_then(|answer| answer.first().and_then(Value::as_bool));
            voice.say(Said::Key(number, answer.unwrap_or(false)));
        });
    }

    fn turn(&self, number: u64, is_on: bool, voice: &Voice) {
        self.bus.ask(self.asks("Reset"), Vec::new(), Some(PATIENCE), drop);
        let voice = voice.clone();
        let method = if is_on { "FocusIn" } else { "FocusOut" };
        self.bus.ask(self.asks(method), Vec::new(), Some(PATIENCE), move |_answer| {
            voice.say(Said::Turned(number));
        });
    }

    fn place(&self, caret: Rect) {
        let sides = [caret.x(), caret.y(), caret.w(), caret.h()].map(Value::from).to_vec();
        self.bus.ask(self.asks("SetCursorLocation"), sides, Some(PATIENCE), drop);
    }
}

/// Who has a name, if somebody does.
fn owner(bus: &Bus, name: &str) -> Option<String> {
    let call = Call {
        destination: "org.freedesktop.DBus",
        path: "/org/freedesktop/DBus",
        interface: "org.freedesktop.DBus",
        method: "GetNameOwner",
    };
    let answer = bus.call(call, vec![name.into()], Some(PATIENCE)).ok()?;
    Some(answer.first()?.as_text()?.to_owned())
}

/// What a signal says, if it is one that we have a use for.
fn meaning(signal: &Message) -> Option<Said> {
    let body = &signal.body;
    let number = |at: usize| body.get(at).and_then(Value::as_number);
    let small = |at: usize| usize::try_from(number(at)?).ok();
    match &*signal.member {
        "CommitText" => Some(Said::Written(Written::Text(read_text(body.first()?)?.0.to_owned()))),
        "HidePreeditText" => Some(Said::Written(Written::Composing(Composed::default()))),
        "UpdatePreeditText" | "UpdatePreeditTextWithMode" => {
            let (text, lit) = read_text(body.first()?)?;
            let is_shown = body.get(2).and_then(Value::as_bool)?;
            let made = if is_shown {
                Composed::new(text, small(1)?, lit, number(3) == Some(KEPT))
            } else {
                Composed::default()
            };
            Some(Said::Written(Written::Composing(made)))
        }
        "ForwardKeyEvent" => {
            let state = u32::try_from(number(2)?).ok()?;
            Some(Said::Forward(RawKey {
                symbol: u32::try_from(number(0)?).ok()?,
                // The code is that of the key that was pressed, and not always of this one.
                code: 0,
                state: u16::try_from(state & 0xffff).unwrap_or(0),
                way: if state & RELEASED == 0 { KeyWay::Down } else { KeyWay::Up },
            }))
        }
        _ => None,
    }
}

/// An `IBusText`: a name, what is attached to it, the text, and its attributes. Those say which part is worked on, by a background.
fn read_text(value: &Value) -> Option<(&str, Range<usize>)> {
    let text = value.inner().parts();
    let all = text.get(3).map(Value::inner).and_then(|list| list.parts().get(2));
    let attributes = all.into_iter().flat_map(Value::parts).map(Value::inner);
    let lit = attributes.filter_map(|attribute| {
        let number = |at: usize| attribute.parts().get(at).and_then(Value::as_number);
        let place = |at: usize| usize::try_from(number(at)?).ok();
        (number(2)? == BACKGROUND).then_some(())?;
        Some(place(4)?..place(5)?)
    });
    Some((text.get(2)?.as_text()?, lit.fold(0..0, widened)))
}

/// Around both. One that is empty is nowhere.
fn widened(one: Range<usize>, other: Range<usize>) -> Range<usize> {
    if one.is_empty() { other } else { one.start.min(other.start)..one.end.max(other.end) }
}
