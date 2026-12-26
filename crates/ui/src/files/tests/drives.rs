//! Drives in the dialog, with a real bus and a service that says what `gvfs` says.

use std::io::{BufRead as _, BufReader};
use std::process::{Child, Command, Stdio};

use paranoid_dbus::{
    Address, Asked, Bus, Exported, Interface, Method, News, Own, Owned, SignalKind, Type, Value,
};

use super::*;

/// What `gvfs` has for the dialog, by its own signatures.
const MONITOR: &[Interface] = &[Interface {
    name: "org.gtk.Private.RemoteVolumeMonitor",
    methods: &[
        Method {
            name: "List",
            takes: "",
            gives: "a(ssssbbbbbbbbuasa{ss}sa{sv})a(ssssssbbssa{ss}sa{sv})a(ssssssbsassa{sv})",
        },
        Method { name: "VolumeMount", takes: "ssus", gives: "" },
        Method { name: "MountOpReply", takes: "sisssiib", gives: "" },
    ],
    signals: &[
        SignalKind { name: "VolumeAdded", says: "ss" },
        SignalKind { name: "MountOpAskPassword", says: "sssssu" },
        SignalKind { name: "MountOpAborted", says: "ss" },
    ],
    properties: &[],
}];
const NAME: &str = "org.gtk.Private.RemoteVolumeMonitor";
const OBJECT: &str = "/org/gtk/Private/RemoteVolumeMonitor";
const SERVICE: &str = "org.gtk.vfs.UDisks2VolumeMonitor";

struct Daemon {
    child: Child,
    address: Address,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        self.child.kill().unwrap_or_default();
        self.child.wait().map(drop).unwrap_or_default();
    }
}

/// A volume as the service has it: its id, its name, and the address of its folder once it is mounted.
struct Volume(&'static str, &'static str, Option<String>);

/// The other side of the dialog. What it is asked, the test answers.
struct Service {
    object: Exported,
    _name: Owned,
    bus: Bus,
    calls: std::sync::mpsc::Receiver<News>,
    volumes: Vec<Volume>,
    /// What is mounted without a volume.
    loose: Option<String>,
    daemon: Daemon,
}

impl Service {
    fn new() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let address = Address::parse(address.trim().as_ref(), None).unwrap();
        let daemon = Daemon { child, address };
        let (tell, calls) = std::sync::mpsc::channel();
        let hear = move |news| tell.send(news).unwrap_or_default();
        let bus = Bus::connect(&daemon.address, hear).unwrap();
        let object = bus.export(OBJECT, MONITOR, &[]).unwrap();
        let name = bus.own(SERVICE, Own::default()).unwrap();
        Self { object, _name: name, bus, calls, volumes: Vec::new(), loose: None, daemon }
    }

    fn user(&self, home: &Folder) -> Records {
        Records { bus: Some(self.daemon.address.clone()), ..user(home) }
    }

    /// The next call of this method. Questions for the list before it are answered.
    fn asked(&self, method: &str) -> Asked {
        loop {
            let News::Asked(asked) = self.calls.recv_timeout(PATIENCE).unwrap() else {
                panic!("no call");
            };
            if asked.call.member == method {
                return asked;
            }
            assert_eq!(asked.call.member, "List");
            self.list(asked);
        }
    }

    fn list(&self, asked: Asked) {
        let [drives, volumes, mounts] = {
            let kinds = MONITOR.first().unwrap().methods.first().unwrap().gives;
            let kinds = Type::parse_all(kinds).unwrap();
            let of = |kind: &Type| {
                let Type::Array(of) = kind else { panic!("no list") };
                (**of).clone()
            };
            <[_; 3]>::try_from(kinds.iter().map(of).collect::<Vec<_>>()).unwrap()
        };
        let words = |all: &[&str]| all.iter().map(|text| Value::text(text)).collect::<Vec<_>>();
        let names = || {
            let of = Type::Entry(Box::new(Type::Text), Box::new(Type::Text));
            Value::Array(of.into(), vec![])
        };
        let more = || Value::options([]);
        let mount = |id: &str, name: &str, root: &str, volume: &str| {
            let mut parts = words(&[id, name, "", "", "", root]);
            parts.extend([true.into(), volume.into(), Value::texts([]), "".into(), more()]);
            Value::Struct(parts)
        };
        let mut all = Vec::new();
        let mut mounted = Vec::new();
        for (at, Volume(id, name, root)) in self.volumes.iter().enumerate() {
            let its = root.as_ref().map(|_| format!("m{id}")).unwrap_or_default();
            let mut parts = words(&[id, name, "", "", "", ""]);
            parts.extend([true.into(), false.into(), "".into(), (&*its).into(), names()]);
            // The service's order is the other way round.
            parts.extend([(&*format!("{}", 9_usize.saturating_sub(at))).into(), more()]);
            all.push(Value::Struct(parts));
            mounted.extend(root.as_ref().map(|root| mount(&its, name, root, id)));
        }
        mounted.extend(self.loose.as_ref().map(|root| mount("loose", "Data", root, "")));
        let body = vec![
            Value::Array(drives.into(), vec![]),
            Value::Array(volumes.into(), all),
            Value::Array(mounts.into(), mounted),
        ];
        asked.answer(body).unwrap();
    }

    fn changed(&self) {
        self.object.signal(NAME, "VolumeAdded", vec!["".into(), "v".into()]).unwrap();
    }

    fn ask_password(&self, operation: &str, flags: u32) {
        let body = vec!["".into(), operation.into(), "Say it".into(), "".into(), "".into()];
        let body = [body, vec![flags.into()]].concat();
        self.object.signal(NAME, "MountOpAskPassword", body).unwrap();
    }

    /// Answers for the list until the desk shows something.
    fn until(&self, desk: &mut Desk, is_so: impl Fn(&Desk) -> bool) {
        let start = Instant::now();
        while !is_so(desk) {
            assert!(start.elapsed() < PATIENCE, "it never came: {:?} {}", labels(desk), desk.see());
            desk.program.take_inbox(&mut desk.app).unwrap();
            if let Ok(News::Asked(asked)) = self.calls.recv_timeout(Duration::from_millis(1)) {
                assert_eq!(asked.call.member, "List");
                self.list(asked);
            }
        }
    }
}

fn labels(desk: &Desk) -> Vec<String> {
    let label = |place: &Place| match place {
        Place::Recent => String::from(RECENT),
        Place::Folder { label, .. } => format!("{label}/"),
        Place::Drive { label, .. } => label.clone(),
    };
    desk.app
        .dialog
        .as_ref()
        .map_or_else(Vec::new, |dialog| dialog.places.iter().map(label).collect())
}

fn open_place(desk: &mut Desk, label: &str) {
    let at = labels(desk).iter().position(|other| other == label).unwrap();
    send(desk, Step::Go(at));
    desk.program.take_inbox(&mut desk.app).unwrap();
}

fn status(desk: &mut Desk) -> String {
    let dialog = desk.app.dialog.as_ref().unwrap();
    let ui = desk.program.window(dialog.window).unwrap();
    ui.get(dialog.handles.status).unwrap().text.clone()
}

fn operation(asked: &Asked) -> String {
    asked.call.body.get(3).and_then(Value::as_text).unwrap().to_owned()
}

/// A dialog with a stick, an encrypted disk, and a disk that is mounted. Bookmarks are there as well.
fn desk() -> (Desk, Service, Folder) {
    let home = folder();
    fs::create_dir_all(home.0.join("config/gtk-3.0")).unwrap();
    let bookmark = format!("file://{} Mark\n", home.0.join("Zoo").display());
    fs::write(home.0.join("config/gtk-3.0/bookmarks"), bookmark).unwrap();
    let mut service = Service::new();
    service.volumes = vec![Volume("v1", "VAULT", None), Volume("v2", "STICK\u{202e}", None)];
    service.loose = Some(format!("file://{}", home.0.join("sub").display()));
    let mut desk = Desk::of(FileRequest::open().folder(&*home.0), service.user(&home));
    service.until(&mut desk, |desk| labels(desk).contains(&String::from("VAULT")));
    (desk, service, home)
}

#[test]
fn drives_are_among_the_places_and_one_plugged_in_comes_at_once() {
    let (mut desk, mut service, home) = desk();
    let usual = [RECENT, "Home/", "File System/"];
    let all = |drives: &[&str]| -> Vec<String> {
        let all = usual.iter().chain(drives).chain(&["Mark/"]);
        all.map(|label| (*label).to_owned()).collect()
    };
    assert_eq!(labels(&desk), all(&["STICK\u{fffd}", "VAULT", "Data/"]), "in the service's order");
    service.volumes.push(Volume("v3", " ", None));
    service.changed();
    let new = all(&["Unnamed Drive", "STICK\u{fffd}", "VAULT", "Data/"]);
    service.until(&mut desk, |desk| labels(desk) == new);
    // What is there already is not there twice.
    service.volumes.clear();
    service.loose = Some(format!("file://{}", home.0.join("Zoo").display()));
    service.changed();
    service.until(&mut desk, |desk| labels(desk) == all(&[]));
}

#[test]
fn a_drive_that_is_clicked_is_mounted_and_gone_to() {
    let (mut desk, mut service, home) = desk();
    open_place(&mut desk, "STICK\u{fffd}");
    assert_eq!(status(&mut desk), "Opening STICK\u{fffd} ...");
    let mounting = service.asked("VolumeMount");
    assert_eq!(mounting.call.body.first(), Some(&"v2".into()));
    // Another click while it is on its way does not mount it twice.
    open_place(&mut desk, "STICK\u{fffd}");
    let root = home.0.join("Zoo");
    service.volumes = vec![Volume("v2", "STICK", Some(format!("file://{}", root.display())))];
    mounting.answer(vec![]).unwrap();
    service.until(&mut desk, |desk| desk.app.dialog.as_ref().unwrap().listing.folder == root);

    // Whoever goes elsewhere meanwhile stays there.
    service.volumes = vec![Volume("v1", "VAULT", None)];
    service.changed();
    service.until(&mut desk, |desk| labels(desk).contains(&String::from("VAULT")));
    open_place(&mut desk, "VAULT");
    let mounting = service.asked("VolumeMount");
    open_place(&mut desk, "Home/");
    service.until(&mut desk, |desk| desk.app.dialog.as_ref().unwrap().listing.folder == home.0);
    let inner = format!("file://{}", home.0.join("sub/deep").display());
    service.volumes = vec![Volume("v1", "VAULT", Some(inner))];
    mounting.answer(vec![]).unwrap();
    service.until(&mut desk, |desk| labels(desk).contains(&String::from("VAULT/")));
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(100) {
        desk.program.take_inbox(&mut desk.app).unwrap();
    }
    assert_eq!(desk.app.dialog.as_ref().unwrap().listing.folder, home.0);
}

#[test]
fn an_encrypted_drive_asks_for_its_password() {
    let (mut desk, mut service, _home) = desk();
    open_place(&mut desk, "VAULT");
    let mounting = service.asked("VolumeMount");
    let number = operation(&mounting);
    // Of another program's, and with a name for a server: neither is this dialog's to answer.
    service.ask_password(":1.99/0", 9);
    let windows = desk.program.windows().len();
    service.ask_password(&number, 1 | 8);
    service.until(&mut desk, |desk| desk.program.windows().len() > windows);
    assert_eq!(desk.program.windows().len(), windows + 1);
    let window = desk.top();
    desk.keys("pass w\u{f6}rd");
    desk.key(Key::Char('r'), ALT);
    desk.key(Key::Enter, PLAIN);
    let reply = service.asked("MountOpReply");
    let wanted: Vec<Value> = vec![
        (&*number).into(),
        0.into(),
        "".into(),
        "".into(),
        "cGFzcyB3w7ZyZAA=".into(),
        2.into(),
        0.into(),
        false.into(),
    ];
    assert_eq!(reply.call.body, wanted);
    reply.answer(vec![]).unwrap();
    assert!(desk.program.window(window).is_none());

    // It was wrong, and is asked for again. Closing the window says that there is none.
    service.ask_password(&number, 1);
    service.until(&mut desk, |desk| desk.program.windows().len() > windows);
    let window = desk.top();
    desk.key(Key::Escape, PLAIN);
    assert!(desk.program.window(window).is_none());
    let reply = service.asked("MountOpReply");
    assert_eq!(
        reply.call.body.get(1..6),
        Some(&[1.into(), "".into(), "".into(), "AA==".into(), 0.into()][..])
    );
    reply.answer(vec![]).unwrap();
    mounting.refuse("org.gtk.GDBus.UnmappedGError.Quark._g_2dio_2derror_2dquark.Code30", "no");
    service.until(&mut desk, |desk| desk.app.dialog.as_ref().unwrap().mounts_done());
    assert_eq!(status(&mut desk), "", "the user knows");

    open_place(&mut desk, "VAULT");
    let mounting = service.asked("VolumeMount");
    service.ask_password(&operation(&mounting), 1 | 2);
    let reply = service.asked("MountOpReply");
    assert_eq!(reply.call.body.get(1), Some(&2.into()), "a user's name is wanted");
    reply.answer(vec![]).unwrap();
    service.ask_password(&operation(&mounting), 1);
    service.until(&mut desk, |desk| desk.program.windows().len() > windows);
    // The drive is pulled out.
    service.volumes.clear();
    mounting.refuse("org.x.Failed", "GDBus.Error:org.x.Failed: It is\ngone");
    service.until(&mut desk, |desk| desk.program.windows().len() == windows);
    assert_eq!(status(&mut desk), "VAULT: It is\u{fffd}gone");
}

#[test]
fn a_question_from_another_program_is_not_asked() {
    let (mut desk, service, _home) = desk();
    open_place(&mut desk, "VAULT");
    let mounting = service.asked("VolumeMount");
    let number = operation(&mounting);
    let forger = Bus::connect(&service.daemon.address, |_| {}).unwrap();
    let (theirs, _) = number.split_once('/').unwrap();
    let body =
        || vec!["".into(), (&*number).into(), "Say it".into(), "".into(), "".into(), 1_u32.into()];
    forger.signal_to(theirs, OBJECT, NAME, "MountOpAskPassword", body()).unwrap();
    forger.signal(OBJECT, NAME, "MountOpAskPassword", body()).unwrap();
    let windows = desk.program.windows().len();
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(200) {
        desk.program.take_inbox(&mut desk.app).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(desk.program.windows().len(), windows);
    // Closed, it gives up what it began: the bus tells the service that it is gone.
    desk.app.dialog = None;
    let call = paranoid_dbus::Call {
        destination: "org.freedesktop.DBus",
        path: "/org/freedesktop/DBus",
        interface: "org.freedesktop.DBus",
        method: "NameHasOwner",
    };
    let is_there = || {
        let answer = service.bus.call(call, vec![theirs.into()], Some(PATIENCE)).unwrap();
        answer.first().and_then(Value::as_bool).unwrap()
    };
    let start = Instant::now();
    while is_there() {
        assert!(start.elapsed() < PATIENCE, "it still listens");
        std::thread::sleep(Duration::from_millis(5));
    }
}
