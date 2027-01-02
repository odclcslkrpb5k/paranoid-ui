use std::fs;
use std::os::unix::fs::{PermissionsExt as _, chown, symlink};

use super::*;

const GOOD: &str =
    "paranoid-embedded 1\nname=Viewer\nprogram=/opt/viewer\nreads=openly\ntype=text/markdown\n";
const HERE: &str = "home/me/.local/share/paranoid/embedded";
const THERE: &str = "usr/share/paranoid/embedded";
/// A group of a number that no system uses for its own.
const GROUP: u32 = 54321;

/// A small system in a folder, with a user and a program.
struct System(PathBuf);

impl System {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("paranoid-{name}-{}", std::process::id()));
        let system = Self(root);
        for folder in [HERE, THERE, "opt", "etc"] {
            fs::create_dir_all(system.0.join(folder)).unwrap();
        }
        // Whatever umask this runs with.
        let mut all = vec![system.0.clone()];
        while let Some(folder) = all.pop() {
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
            all.extend(fs::read_dir(&folder).unwrap().map(|entry| entry.unwrap().path()));
        }
        system.write(
            "etc/passwd",
            &format!("other:x:4:4::/:\nme:x:{}:{GROUP}:Me:/home/me:/bin/sh\n", user()),
        );
        system.write("etc/group", &format!("me:x:{GROUP}:\n"));
        system.write("opt/viewer", "");
        system.allow("opt/viewer", 0o755);
        system
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
        self.allow(name, 0o644);
    }

    fn allow(&self, name: &str, mode: u32) {
        fs::set_permissions(self.0.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }

    fn read(&self) -> AllInstalled {
        AllInstalled::below(&self.0, user())
    }

    /// The ids of what counts, and why the rest does not.
    fn says(&self) -> (Vec<String>, Vec<Refused>) {
        let all = self.read();
        let ids = all.applications.into_iter().map(|one| one.id).collect();
        (ids, all.refused.into_iter().map(|refused| refused.1).collect())
    }
}

impl Drop for System {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

fn user() -> u32 {
    rustix::process::geteuid().as_raw()
}

fn one(id: &str) -> (Vec<String>, Vec<Refused>) {
    (vec![id.to_owned()], vec![])
}

fn writable(path: &str) -> (Vec<String>, Vec<Refused>) {
    refused(Refused::Writable(Path::new("/").join(path)))
}

fn refused(why: Refused) -> (Vec<String>, Vec<Refused>) {
    (vec![], vec![why])
}

#[test]
fn the_users_own_come_first_and_replace_those_of_packages() {
    let system = System::new("both");
    assert_eq!(system.read(), AllInstalled::default());
    let other = GOOD.replace("Viewer", "Packaged").replace("text/markdown", "image/png");
    system.write(&format!("{THERE}/org.a.embedded"), &other);
    system.write(&format!("{THERE}/org.b.embedded"), &format!("{other}type=text/markdown\n"));
    system.write(&format!("{HERE}/org.b.embedded"), GOOD);
    system.write(&format!("{HERE}/org.c.embedded"), GOOD);
    // One of the user's that does not count hides nothing.
    system.write(&format!("{HERE}/org.a.embedded"), "nonsense");
    // These are no entries.
    system.write(&format!("{HERE}/.org.d.embedded"), GOOD);
    system.write(&format!("{HERE}/org.e.embedded~"), GOOD);
    let all = system.read();
    let ids = |media: &str| all.for_media(media).map(|one| one.id.clone()).collect::<Vec<_>>();
    assert_eq!(
        (ids("text/markdown"), ids("image/png")),
        (vec!["org.b".into(), "org.c".into()], vec!["org.a".into()])
    );
    let nonsense = Path::new("/").join(HERE).join("org.a.embedded");
    assert_eq!(all.refused, [(nonsense, Refused::Line(1))]);
    let program = &all.applications[0].application;
    assert_eq!((program.name(), program.program.as_path()), ("Viewer", Path::new("/opt/viewer")));
    // It will be checked before each start.
    assert_eq!(program.installed.as_ref(), Some(&system.0));
}

#[test]
fn what_somebody_else_may_write_to_does_not_count() {
    let system = System::new("writable");
    let entry = format!("{HERE}/org.a.embedded");
    system.write(&entry, GOOD);
    assert_eq!(system.says(), one("org.a"));
    // The entry, its program, and every folder above them.
    for (name, mode) in [
        (entry.as_str(), 0o644),
        ("opt/viewer", 0o755),
        ("opt", 0o755),
        (HERE, 0o755),
        ("home/me/.local", 0o755),
        ("home/me", 0o755),
        ("home", 0o755),
    ] {
        for more in [0o002, 0o020] {
            system.allow(name, mode | more);
            assert_eq!(system.says(), writable(name), "{name} {more:o}");
        }
        system.allow(name, mode);
    }
    // Of the system's own root as well. Then not even the users are believed.
    system.allow("", 0o777);
    assert_eq!(system.says(), writable(""));
    system.allow("", 0o755);
    assert_eq!(system.says(), one("org.a"));
}

#[test]
fn what_belongs_to_somebody_else_does_not_count() {
    let system = System::new("stranger");
    let entry = format!("{THERE}/org.a.embedded");
    system.write(&entry, GOOD);
    if user() == 0 {
        for name in [entry.as_str(), "opt/viewer", "opt", "usr"] {
            chown(system.0.join(name), Some(4), None).unwrap();
            assert_eq!(
                system.says(),
                refused(Refused::Stranger(Path::new("/").join(name))),
                "{name}"
            );
            chown(system.0.join(name), Some(0), None).unwrap();
        }
        assert_eq!(system.says(), one("org.a"));
    } else {
        // All of it is somebody else's for another user.
        let all = AllInstalled::below(&system.0, user() + 1);
        assert_eq!(all.refused, [(Path::new("/").join(THERE), Refused::Stranger("/".into()))]);
        assert_eq!(all.applications, []);
    }
}

/// Some systems give each user a group, which may write to all that the user makes.
#[test]
fn the_group_may_write_only_if_the_user_is_alone_in_it() {
    let system = System::new("group");
    let entry = format!("{HERE}/org.a.embedded");
    system.write(&entry, GOOD);
    system.allow(&entry, 0o664);
    let group = fs::metadata(system.0.join(&entry)).unwrap();
    let group = std::os::unix::fs::MetadataExt::gid(&group);
    let me = |group: u32| format!("me:x:{}:{group}:Me:/home/me:/bin/sh\n", user());
    let users = [
        me(group),
        format!("{}other:x:4:{group}::/:\n", me(group)),
        me(group + 1),
        me(group) + &me(group + 1).replace("me:", "you:"),
        format!("{}me:x:4:4::/:\n", me(group)),
        me(group).replace(":/bin/sh", ""),
        format!("{}+::::::\n", me(group)),
    ];
    let groups = |name: &str, all: &str| format!("{name}:x:{group}:{all}\n");
    for (users, groups, is_alone) in [
        (&users[0], groups("me", ""), true),
        (&users[0], groups("me", "me"), true),
        (&users[0], groups("me", "me,other"), false),
        (&users[0], groups("me", "other"), false),
        (&users[0], groups("staff", ""), false),
        (&users[0], String::new(), false),
        (&users[1], groups("me", ""), false),
        (&users[2], groups("me", ""), false),
        // Something twice, or cut.
        (&users[3], groups("me", ""), false),
        (&users[4], groups("me", ""), false),
        (&users[5], groups("me", ""), false),
        (&users[0], groups("me", "") + &groups("me", "other"), false),
        (&users[0], groups("me", "") + &groups("other", ""), false),
        (&users[0], format!("{}me:x:{}:\n", groups("me", ""), group + 1), false),
        (&users[0], format!("me:x:{group}"), false),
        // More come from a network.
        (&users[0], groups("me", "") + "+\n", false),
        (&users[6], groups("me", ""), false),
    ] {
        system.write("etc/passwd", users);
        system.write("etc/group", &groups);
        let wanted = if is_alone { one("org.a") } else { writable(&entry) };
        assert_eq!(system.says(), wanted, "{users}{groups}");
    }
}

#[test]
fn links_are_followed_and_checked() {
    let system = System::new("links");
    system
        .write(&format!("{HERE}/org.a.embedded"), &GOOD.replace("/opt/viewer", "/usr/lib/viewer"));
    fs::create_dir(system.0.join("usr/lib")).unwrap();
    system.allow("usr/lib", 0o755);
    // From this system's root on, and never out of it.
    symlink("/usr/lib/again", system.0.join("usr/lib/viewer")).unwrap();
    symlink("../../opt/./viewer", system.0.join("usr/lib/again")).unwrap();
    symlink("/home", system.0.join("houses")).unwrap();
    system.write("etc/passwd", &format!("me:x:{}:{GROUP}:Me:/houses/me:/bin/sh\n", user()));
    assert_eq!(system.says(), one("org.a"));
    // Somebody could exchange the link.
    system.allow("usr/lib", 0o777);
    assert_eq!(system.says(), writable("usr/lib"));
    system.allow("usr/lib", 0o755);
    // Or what it leads to.
    system.allow("opt", 0o777);
    assert_eq!(system.says(), writable("opt"));
    system.allow("opt", 0o755);
    fs::remove_file(system.0.join("usr/lib/viewer")).unwrap();
    symlink("viewer", system.0.join("usr/lib/viewer")).unwrap();
    assert_eq!(system.says(), refused(Refused::Unreadable));
}

#[test]
fn a_program_that_is_gone_is_passed_over_and_one_that_is_none_is_refused() {
    let system = System::new("program");
    system.write(&format!("{HERE}/org.a.embedded"), GOOD);
    system.allow("opt/viewer", 0o644);
    assert_eq!(system.says(), refused(Refused::NoProgram));
    fs::remove_file(system.0.join("opt/viewer")).unwrap();
    assert_eq!(system.says(), (vec![], vec![]));
    fs::create_dir(system.0.join("opt/viewer")).unwrap();
    system.allow("opt/viewer", 0o755);
    assert_eq!(system.says(), refused(Refused::NoProgram));
    // An entry that is a folder, or too long, or has no id for a name.
    fs::remove_file(system.0.join(HERE).join("org.a.embedded")).unwrap();
    fs::create_dir(system.0.join(HERE).join("a.embedded")).unwrap();
    system.allow(&format!("{HERE}/a.embedded"), 0o755);
    system.write(&format!("{HERE}/b.embedded"), &format!("{GOOD}#{}", " ".repeat(MOST)));
    system.write(&format!("{HERE}/c d.embedded"), GOOD);
    assert_eq!(system.says(), (vec![], vec![Refused::NoProgram, Refused::TooMuch, Refused::Name]));
}

#[test]
fn an_entry_has_nothing_that_is_not_known() {
    let read = |text: &str| parse(text.as_bytes(), "a".to_owned());
    let all = "paranoid-embedded 1\n# Made by hand\n\ntype=image/svg+xml\nname=A = b\nargument=--in a=host\nprogram=/a b\nreads=locked-in\ntype=text/x-c\nargument=x";
    let good = read(all).unwrap();
    assert_eq!(good.media, ["image/svg+xml", "text/x-c"]);
    let application = Application::new("A = b", "/a b").argument("--in a=host").argument("x");
    assert_eq!((good.application, good.reads_locked_in), (application, true));
    let whole = "name=A\nprogram=/a\nreads=openly\ntype=a/b\n";
    assert!(!read(&format!("paranoid-embedded 1\n{whole}")).unwrap().reads_locked_in);
    let arguments = |count| format!("{whole}{}", "argument=x\n".repeat(count));
    assert!(read(&format!("paranoid-embedded 1\n{}", arguments(16))).is_ok());
    for (text, wrong) in [
        ("name=A\nprogram=/a\nreads=openly\n", 5),
        ("name=A\nreads=openly\ntype=a/b\n", 5),
        ("program=/a\nreads=openly\ntype=a/b\n", 5),
        // Whoever installs it has to say how it reads.
        ("name=A\nprogram=/a\ntype=a/b\n", 5),
        ("reads=well\n", 2),
        ("reads=openly\nreads=openly\n", 3),
        ("name=A\nname=B\n", 3),
        ("name=\n", 2),
        ("name=gpj.\u{202e}A\n", 2),
        ("program=viewer\n", 2),
        ("program=/a\nprogram=/b\n", 3),
        ("type=image/*\n", 2),
        ("type=Text/plain\n", 2),
        ("type=text\n", 2),
        ("argument=\n", 2),
        (&arguments(17), 22),
        ("icon=a\n", 2),
        ("name\n", 2),
        ("", 2),
    ] {
        assert_eq!(read(&format!("paranoid-embedded 1\n{text}")), Err(wrong), "{text}");
    }
    assert_eq!((read(""), read("paranoid-embedded 2\n")), (Err(1), Err(1)));
    assert_eq!(parse(b"paranoid-embedded 1\nname=\xff\n", "a".to_owned()), Err(1));
}

/// It is checked anew, and what runs is what was checked, whatever lies at its path by then.
#[test]
fn what_is_started_was_checked_just_before() {
    let system = System::new("start");
    system.write(&format!("{HERE}/org.a.embedded"), GOOD);
    // This very program, which can list its tests.
    fs::copy(std::env::current_exe().unwrap(), system.0.join("opt/viewer")).unwrap();
    system.allow("opt/viewer", 0o755);
    let program = system.read().applications.remove(0).application;
    let (mut ready, checked) = command(&program).unwrap();
    assert!(checked.unwrap().as_raw_fd() >= 10);
    // That one is closed again, so nothing starts.
    assert!(ready.arg("--list").output().is_err());
    let (mut ready, _checked) = command(&program).unwrap();
    fs::remove_file(system.0.join("opt/viewer")).unwrap();
    system.write("opt/viewer", "another");
    let said = ready.arg("--list").output().unwrap();
    assert!(String::from_utf8_lossy(&said.stdout).contains("what_is_started_was_checked"));
    system.allow("opt/viewer", 0o755);
    system.allow("opt", 0o777);
    let why = command(&program).unwrap_err();
    assert_eq!(
        (why.kind(), why.to_string()),
        (
            io::ErrorKind::PermissionDenied,
            "other users may write to /opt: \"chmod go-w\" takes that away".into()
        )
    );
    // One that somebody names is started as it is.
    assert_eq!(command(&Application::new("", "/a")).unwrap().0.get_program(), "/a");
}

/// With a list of further people the group's bits are the most that these may do. (Mainsheet's session)
#[test]
fn a_list_of_further_people_takes_the_exception_away() {
    let system = System::new("list");
    let entry = format!("{HERE}/org.a.embedded");
    system.write(&entry, GOOD);
    system.allow(&entry, 0o664);
    let group = fs::metadata(system.0.join(&entry)).unwrap();
    let group = std::os::unix::fs::MetadataExt::gid(&group);
    system.write("etc/passwd", &format!("me:x:{}:{group}:Me:/home/me:/bin/sh\n", user()));
    system.write("etc/group", &format!("me:x:{group}:\n"));
    assert_eq!(system.says(), one("org.a"));
    // Version 2 of the kernel's form; then what each is, what it may, and who: the owner, user 4, the group, the most, others.
    let list = |most: u16| {
        let mut list = 2_u32.to_le_bytes().to_vec();
        let nobody = u32::MAX;
        for (kind, may, who) in [
            (1_u16, 6_u16, nobody),
            (2, 6, 4),
            (4, 4, nobody),
            (0x10, most, nobody),
            (0x20, 4, nobody),
        ] {
            list.extend(kind.to_le_bytes());
            list.extend(may.to_le_bytes());
            list.extend(who.to_le_bytes());
        }
        list
    };
    let set = |most: u16| {
        let flags = rustix::fs::XattrFlags::empty();
        let path = system.0.join(&entry);
        rustix::fs::setxattr(path, "system.posix_acl_access", &list(most), flags).unwrap();
    };
    set(6);
    assert_eq!(system.says(), writable(&entry));
    // The list is still there, but nobody on it may write.
    set(4);
    assert_eq!(system.says(), one("org.a"));
}
