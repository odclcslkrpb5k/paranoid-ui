//! Hotkeys are written and read as GTK does, for that is what Xfce does with them.

use std::io::{BufRead as _, BufReader, Write as _};
use std::process::{Command, Stdio};

use paranoid_ui_base::keysym::keysyms;
use paranoid_ui_base::{Hotkey, Modifiers};

#[test]
fn gtk_reads_every_hotkey_as_it_was_meant() {
    let held = Modifiers { ctrl: true, alt: true, ..Modifiers::default() };
    let keys = keysyms().filter_map(|entry| Hotkey::pressed(entry.symbol, held));
    // Tab with Shift is a key of its own in X, and here it is not.
    let keys = keys.filter(|key| key.held() == held);
    let asked: Vec<_> = keys.map(|key| format!("{:x} {key}\n", key.symbol())).collect();
    let python = std::env::var("GTK_PYTHON").unwrap_or_else(|_| String::from("python3"));
    let mut server = Command::new("Xvfb")
        .args(["-displayfd", "1", "-nolisten", "tcp"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut number = String::new();
    BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
    let mut gtk = Command::new(python)
        .env("DISPLAY", format!(":{}", number.trim()))
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/gtk_hotkeys.py"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    gtk.stdin.take().unwrap().write_all(asked.concat().as_bytes()).unwrap();
    let output = gtk.wait_with_output().unwrap();
    server.kill().unwrap();
    server.wait().unwrap();
    let said = String::from_utf8(output.stdout).unwrap();
    // GTK gives a number to a key that it has no name for, or the character's. And two of its names are
    // those of other keys in X.
    let is_nameless = |line: &&str| {
        let theirs = line.split(' ').nth(1).unwrap_or_default();
        let name = theirs.rsplit('>').next().unwrap_or_default();
        name.starts_with("0x")
            || name.starts_with("U+")
            || matches!(name, "WindowClear" | "SelectButton")
    };
    let (read, not_read): (Vec<_>, Vec<_>) = said.lines().partition(|line| line.ends_with("True"));
    let wrong: Vec<_> = not_read.into_iter().filter(|line| !is_nameless(line)).collect();
    assert_eq!(wrong, Vec::<&str>::new());
    assert!(read.len() > 2000, "{}", read.len());
}
