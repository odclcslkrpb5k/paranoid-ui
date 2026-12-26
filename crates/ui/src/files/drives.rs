//! Disks, sticks and cards, also those that are not mounted. `gvfs` knows them, on the session's bus: which there are,
//! which of them people want to see, and what they are called, as in GTK's own dialog and in file managers. A desktop
//! without it has only what is mounted.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, Instant};

use paranoid_dbus::{Address, Bus, Call, Message, News, Refused, Rule, Value};

use super::records::path_of;
use super::text_of;

/// The drives of this machine, among the services of `gvfs`.
const SERVICE: &str = "org.gtk.vfs.UDisks2VolumeMonitor";
const INTERFACE: &str = "org.gtk.Private.RemoteVolumeMonitor";
const OBJECT: &str = "/org/gtk/Private/RemoteVolumeMonitor";
/// How long it has to say what is there. The first question starts it.
const PATIENCE: Duration = Duration::from_secs(25);
/// Changes come in bursts: a stick is a drive, a volume and a mount.
const BURST: Duration = Duration::from_millis(50);
/// How long a drive may take from being mounted to being listed so.
const LISTED: Duration = Duration::from_secs(2);
/// No desk has more. Nobody could find one among them.
const MAX_DRIVES: usize = 200;
/// "It failed, and the user has been told", as when they gave no password: GIO's `G_IO_ERROR_FAILED_HANDLED`.
const TOLD: &str = ".Code30";
/// What a password is wanted for, in a question's flags: `G_ASK_PASSWORD_NEED_PASSWORD`, `_NEED_USERNAME`,
/// `_NEED_DOMAIN` and `_SAVING_SUPPORTED`.
const WANTS_PASSWORD: u64 = 1;
const WANTS_MORE: u64 = 2 | 4;
const CAN_KEEP: u64 = 8;

/// A disk with files on it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Drive {
    /// What the service calls it. Empty if it only knows that something is mounted.
    pub(super) volume: String,
    pub(super) name: String,
    /// Its folder, if it is mounted.
    pub(super) root: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum DriveNews {
    /// All of them, after a change.
    List(Vec<Drive>),
    /// It is encrypted. `Drives::reply` has the answer.
    Password { mounting: u64, can_keep: bool },
    /// Nobody wants the password any more.
    Unasked(u64),
    /// It is mounted there, or why it is not. That is empty if the user knows.
    Ended { mounting: u64, end: Result<PathBuf, String> },
}

/// The password of an encrypted drive.
pub(super) struct Password {
    pub(super) text: String,
    /// It goes to the user's keyring.
    pub(super) is_kept: bool,
}

enum Order {
    Look,
    /// The service asks something of whoever mounts.
    Question(Message),
    Mount(u64, String),
    Mounted(u64, String, Result<(), Refused>),
    /// `None` is for "no password".
    Reply(u64, Option<Password>),
    Stop,
}

/// The drives, watched until this is dropped. What is being mounted then is given up.
pub(super) struct Drives(Sender<Order>);

impl Drop for Drives {
    fn drop(&mut self) {
        // It has ended only if its thread has.
        drop(self.0.send(Order::Stop));
    }
}

impl Drives {
    /// Starts to watch, on a thread. `tell` says whether anybody still listens.
    pub(super) fn watch(
        address: Address,
        tell: impl Fn(DriveNews) -> bool + Send + 'static,
    ) -> std::io::Result<Self> {
        let (orders, inbox) = channel();
        let sender = orders.clone();
        let thread = thread::Builder::new().name(String::from("drives"));
        thread.spawn(move || {
            if let Some(watch) = Watch::start(&address, sender, tell) {
                watch.follow(&inbox);
            }
        })?;
        Ok(Self(orders))
    }

    /// Mounts a volume. How it ends comes with this number, in its time: a password may take a while.
    pub(super) fn mount(&self, mounting: u64, volume: String) {
        drop(self.0.send(Order::Mount(mounting, volume)));
    }

    pub(super) fn reply(&self, mounting: u64, password: Option<Password>) {
        drop(self.0.send(Order::Reply(mounting, password)));
    }
}

/// The thread's side.
struct Watch<T> {
    bus: Bus,
    orders: Sender<Order>,
    tell: T,
    known: Vec<Drive>,
}

impl<T: Fn(DriveNews) -> bool> Watch<T> {
    fn start(address: &Address, orders: Sender<Order>, tell: T) -> Option<Self> {
        let heard = orders.clone();
        let hear = move |news| {
            let order = match news {
                News::Signal(signal) if signal.member.starts_with("MountOp") => {
                    Order::Question(signal)
                }
                News::Signal(_) => Order::Look,
                News::Ended => Order::Stop,
                News::Asked(_) | News::NameLost(_) => return,
            };
            // Nobody listens only once this was dropped.
            drop(heard.send(order));
        };
        let bus = Bus::connect(address, hear).ok()?;
        // Only from the service itself: any program could ask for a password otherwise.
        bus.follow(&Rule::new().sender(SERVICE).interface(INTERFACE)).ok()?.for_good();
        Some(Self { bus, orders, tell, known: Vec::new() })
    }

    fn follow(mut self, inbox: &Receiver<Order>) {
        let mut is_heard = self.look();
        let mut due: Option<Instant> = None;
        while is_heard {
            let order = match due {
                None => inbox.recv().map_err(|_gone| RecvTimeoutError::Disconnected),
                Some(due) => inbox.recv_timeout(due.saturating_duration_since(Instant::now())),
            };
            is_heard = match order {
                Ok(Order::Look) => {
                    due = due.or_else(|| Instant::now().checked_add(BURST));
                    true
                }
                Err(RecvTimeoutError::Timeout) => {
                    due = None;
                    self.look()
                }
                Ok(Order::Question(message)) => self.question(&message),
                Ok(Order::Mount(mounting, volume)) => {
                    self.mount(mounting, volume);
                    true
                }
                Ok(Order::Mounted(mounting, volume, end)) => self.mounted(mounting, &volume, end),
                Ok(Order::Reply(mounting, password)) => {
                    self.reply(mounting, password, ABORTED);
                    true
                }
                Ok(Order::Stop) | Err(RecvTimeoutError::Disconnected) => false,
            };
        }
    }

    fn call(method: &str) -> Call<'_> {
        Call { destination: SERVICE, path: OBJECT, interface: INTERFACE, method }
    }

    /// Lists everything anew, and tells it if it changed.
    fn look(&mut self) -> bool {
        // Without the service there are none.
        let lists = self.bus.call(Self::call("List"), Vec::new(), Some(PATIENCE));
        let now = drives(&lists.unwrap_or_default());
        if now == self.known {
            return true;
        }
        self.known.clone_from(&now);
        (self.tell)(DriveNews::List(now))
    }

    /// What the service calls something that is being mounted. No other program's is called so.
    fn operation(&self, mounting: u64) -> String {
        format!("{}/{mounting}", self.bus.name())
    }

    fn mount(&self, mounting: u64, volume: String) {
        let operation = self.operation(mounting);
        let body = vec![(&*volume).into(), "".into(), Value::U32(0), (&*operation).into()];
        let orders = self.orders.clone();
        // Without a limit: a password may take its time.
        self.bus.ask(Self::call("VolumeMount"), body, None, move |answer| {
            drop(orders.send(Order::Mounted(mounting, volume, answer.map(drop))));
        });
    }

    fn mounted(&mut self, mounting: u64, volume: &str, end: Result<(), Refused>) -> bool {
        let until = Instant::now().checked_add(LISTED);
        let end = match end {
            Err(refused) => Err(why(&refused)),
            // The list says where it is now.
            Ok(()) => loop {
                if !self.look() {
                    return false;
                }
                let drive = self.known.iter().find(|drive| drive.volume == volume);
                if let Some(root) = drive.and_then(|drive| drive.root.clone()) {
                    break Ok(root);
                }
                if until.is_none_or(|until| Instant::now() >= until) {
                    break Err(String::from("It was mounted, but not as a folder."));
                }
                thread::sleep(BURST);
            },
        };
        (self.tell)(DriveNews::Ended { mounting, end })
    }

    fn question(&self, message: &Message) -> bool {
        // Its first part names the service's object.
        let operation = message.body.get(1).and_then(Value::as_text).unwrap_or_default();
        let number =
            operation.strip_prefix(self.bus.name()).and_then(|rest| rest.strip_prefix('/'));
        let Some(mounting) = number.and_then(|number| number.parse().ok()) else {
            return true;
        };
        match &*message.member {
            "MountOpAskPassword" => {
                let flags = message.body.get(5).and_then(Value::as_number).unwrap_or(0);
                if flags & WANTS_PASSWORD != 0 && flags & WANTS_MORE == 0 {
                    let can_keep = flags & CAN_KEEP != 0;
                    return (self.tell)(DriveNews::Password { mounting, can_keep });
                }
                self.reply(mounting, None, UNHANDLED);
            }
            "MountOpAborted" => return (self.tell)(DriveNews::Unasked(mounting)),
            // No drive is known to ask anything else before it is mounted.
            _ => self.reply(mounting, None, UNHANDLED),
        }
        true
    }

    /// `without` says why there is no password.
    fn reply(&self, mounting: u64, password: Option<Password>, without: i32) {
        /// `G_PASSWORD_SAVE_PERMANENTLY` and `_NEVER`.
        const KEEP: [i32; 2] = [0, 2];
        let result = if password.is_some() { HANDLED } else { without };
        let is_kept = password.as_ref().is_some_and(|password| password.is_kept);
        // As the service has it: with a zero at the end, and in base64.
        let mut secret = password.map_or_else(Vec::new, |password| password.text.into_bytes());
        secret.push(0);
        let [never, always] = KEEP;
        let body = vec![
            (&*self.operation(mounting)).into(),
            Value::I32(result),
            "".into(),
            "".into(),
            (&*base64(&secret)).into(),
            Value::I32(if is_kept { always } else { never }),
            Value::I32(0),
            Value::Bool(false),
        ];
        // What comes of it is how the mounting ends.
        self.bus.ask(Self::call("MountOpReply"), body, Some(PATIENCE), |_answer| {});
    }
}

/// `GMountOperationResult`.
const HANDLED: i32 = 0;
const ABORTED: i32 = 1;
const UNHANDLED: i32 = 2;

/// What to tell the user, if they do not know.
fn why(refused: &Refused) -> String {
    if refused.name.ends_with(TOLD) {
        return String::new();
    }
    // GLib puts the error's name before its text.
    let text = refused.text.strip_prefix("GDBus.Error:").and_then(|rest| rest.split_once(": "));
    text_of(text.map_or(&*refused.text, |(_, text)| text).as_ref())
}

/// `(ssssssbbssa{ss}sa{sv})`
mod volume {
    /// Where it is opened if that is not a folder: a disc with music, or an empty one.
    pub(super) const ADDRESS: usize = 5;
    /// The user may mount it.
    pub(super) const CAN_MOUNT: usize = 6;
    /// Its mount, or nothing.
    pub(super) const MOUNT: usize = 9;
    /// Where it goes among the others.
    pub(super) const SORT_KEY: usize = 11;
}

/// `(ssssssbsassa{sv})`
mod mount {
    /// The address of its folder.
    pub(super) const ROOT: usize = 5;
    /// Its volume, or nothing.
    pub(super) const VOLUME: usize = 7;
    /// Where it goes among the others.
    pub(super) const SORT_KEY: usize = 9;
}

/// The service's answer to `List`: drives, their volumes, and what is mounted. Volumes in the service's order, then
/// mounts that belong to none.
fn drives(lists: &[Value]) -> Vec<Drive> {
    let items = |list: usize, sort_key: usize| {
        let list = lists.get(list).map_or(&[][..], Value::parts);
        let mut items: Vec<&[Value]> = list.iter().map(Value::parts).collect();
        items.sort_by_key(|item| text(item, sort_key));
        items
    };
    let (volumes, mounts) = (items(1, volume::SORT_KEY), items(2, mount::SORT_KEY));
    let root = |mount: &[Value]| path_of(text(mount, mount::ROOT));
    let name = |item: &[Value]| {
        // Whoever formatted a stick chose it.
        let name = text_of(text(item, 1).as_ref());
        if name.trim().is_empty() { String::from("Unnamed Drive") } else { name }
    };
    let of_volumes = volumes.iter().filter_map(|item| {
        let mount = text(item, volume::MOUNT);
        let mount = mounts.iter().find(|other| !mount.is_empty() && text(other, 0) == mount);
        let can_mount = item.get(volume::CAN_MOUNT).and_then(Value::as_bool).unwrap_or(false);
        let root = match mount {
            Some(mount) => Some(root(mount)?),
            None if can_mount && text(item, volume::ADDRESS).is_empty() => None,
            None => return None,
        };
        Some(Drive { volume: text(item, 0).to_owned(), name: name(mount.unwrap_or(item)), root })
    });
    let is_loose = |mount: &&&[Value]| {
        !volumes.iter().any(|volume| text(volume, 0) == text(mount, mount::VOLUME))
    };
    let loose = mounts.iter().filter(is_loose).filter_map(|mount| {
        Some(Drive { volume: String::new(), name: name(mount), root: Some(root(mount)?) })
    });
    of_volumes.chain(loose).take(MAX_DRIVES).collect()
}

fn text(item: &[Value], at: usize) -> &str {
    item.get(at).and_then(Value::as_text).unwrap_or_default()
}

fn base64(bytes: &[u8]) -> String {
    /// What six bits each are written as.
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for part in bytes.chunks(3) {
        let byte = |at: usize| u32::from(part.get(at).copied().unwrap_or_default());
        let all = byte(0) << 16 | byte(1) << 8 | byte(2);
        for (at, shift) in [18_u32, 12, 6, 0].into_iter().enumerate() {
            let letter = usize::try_from(all >> shift & 63).ok().and_then(|at| LETTERS.get(at));
            let is_there = at <= part.len();
            out.push(letter.filter(|_| is_there).map_or('=', |&letter| char::from(letter)));
        }
    }
    out
}
