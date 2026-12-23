use paranoid_ui_base::keysym::character_of;

use super::*;

const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const ACUTE: u32 = 0xfe51;
const GRAVE: u32 = 0xfe50;

const RULES: &str = r#"
# A comment, then rules, and lines that are none.
<dead_acute> <a> : "á" aacute # LATIN SMALL LETTER A WITH ACUTE
<dead_acute> <A>	: "Á"
<dead_acute> <space> : "'" apostrophe
<dead_acute> <dead_acute> : "\302\264"
<Multi_key> <o> <c> : "\xc2\xa9" copyright
<Multi_key> <minus> <greater> : U2192
<Multi_key> <Greek_alpha> <U0301> : "ά"
<Multi_key> <h> <i> : "hi \"you\"\\"
<Multi_key> <x> <nonsense> : "x"
Ctrl <Multi_key> <y> : "y"
<Multi_key> <z>
<Multi_key> <n> : "a\nb"
<Multi_key> <n> <n> : "\12"
<dead_acute> <a> : "á" aacute # once more
"#;

fn table(text: &str) -> Table {
    let names = keysyms()
        .map(|entry| (entry.name, entry.code.map_or(entry.symbol, |code| UNICODE | code)))
        .collect();
    let mut table = Table::new();
    parse(text, &Places::default(), &names, &mut table, 0);
    table
}

fn compose() -> Compose {
    Compose { table: Some(table(RULES)), typed: Vec::new() }
}

/// Types the characters, and says what came of the last.
fn feed(compose: &mut Compose, symbols: &[u32]) -> Fed {
    let mut last = Fed::Key;
    for &symbol in symbols {
        last = compose.feed(symbol, character_of(symbol).map(Key::Char), PLAIN);
    }
    last
}

fn text(text: &str) -> Fed {
    Fed::Text(text.into())
}

fn key(c: char) -> u32 {
    c.into()
}

#[test]
fn a_dead_key_and_a_letter_are_one() {
    let mut it = compose();
    assert_eq!(feed(&mut it, &[ACUTE]), Fed::Nothing);
    assert_eq!(feed(&mut it, &[key('a')]), text("á"));
    assert_eq!(feed(&mut it, &[key('a')]), Fed::Key, "it is over");
    // Shift comes between, and says nothing.
    assert_eq!(feed(&mut it, &[ACUTE]), Fed::Nothing);
    assert_eq!(it.feed(0xffe1, None, PLAIN), Fed::Key);
    assert_eq!(feed(&mut it, &[key('A')]), text("Á"));
    assert_eq!(feed(&mut it, &[ACUTE, ACUTE]), text("´"));
}

#[test]
fn an_accent_that_does_not_go_on_a_letter_is_typed_before_it() {
    let mut it = compose();
    assert_eq!(feed(&mut it, &[ACUTE, key('b')]), Fed::TextAndKey("'".into()));
    assert_eq!(feed(&mut it, &[key('b')]), Fed::Key);
    // This one has no sign of its own in the rules, and two accents are a mistake.
    assert_eq!(feed(&mut it, &[GRAVE, key('b')]), Fed::Key);
    assert_eq!(feed(&mut it, &[ACUTE, GRAVE]), Fed::Nothing);
}

#[test]
fn the_compose_key_takes_any_rule() {
    let mut it = compose();
    assert_eq!(feed(&mut it, &[MULTI_KEY, key('o')]), Fed::Nothing);
    assert_eq!(feed(&mut it, &[key('c')]), text("©"));
    assert_eq!(feed(&mut it, &[MULTI_KEY, key('-'), key('>')]), text("→"));
    assert_eq!(feed(&mut it, &[MULTI_KEY, key('h'), key('i')]), text("hi \"you\"\\"));
    // An old keysym and a Unicode one are the same character.
    for alpha in [0x7e1, 0x0100_03b1] {
        assert_eq!(feed(&mut it, &[MULTI_KEY, alpha, 0x0100_0301]), text("ά"));
    }
    assert_eq!(feed(&mut it, &[MULTI_KEY, key('q')]), Fed::Nothing, "no such rule");
    assert_eq!(feed(&mut it, &[key('q')]), Fed::Key);
}

#[test]
fn a_sequence_can_be_taken_back_and_stops_nothing_else() {
    for (stop, key, held, then) in [
        (0xff1b, Key::Escape, PLAIN, Fed::Nothing),
        (0xff08, Key::Backspace, PLAIN, Fed::Nothing),
        (0xff51, Key::Left, PLAIN, Fed::Key),
        (u32::from('c'), Key::Char('c'), Modifiers { ctrl: true, ..PLAIN }, Fed::Key),
    ] {
        let mut it = compose();
        feed(&mut it, &[MULTI_KEY, u32::from('o')]);
        assert_eq!(it.feed(stop, Some(key), held), then, "{key:?}");
        assert_eq!(feed(&mut it, &[u32::from('c')]), Fed::Key, "{key:?}");
        assert_eq!(it.feed(stop, Some(key), held), Fed::Key, "nothing was begun: {key:?}");
    }
    let mut it = compose();
    feed(&mut it, &[ACUTE]);
    it.reset();
    assert_eq!(feed(&mut it, &[key('a')]), Fed::Key);
}

#[test]
fn only_what_is_a_rule_is_read_as_one() {
    // Not: an unknown name, a modifier, no result, and text with control characters.
    assert_eq!(table(RULES).len(), 8);
    let huge = format!("{} : \"x\"", "<a> ".repeat(17));
    assert_eq!(table(&huge).len(), 0);
    assert_eq!(table(&format!("<a> : \"{}\"", "x".repeat(65))).len(), 0);
    for broken in
        ["<a> : \"\\", "<a> : \"\\777\"", "<a> : \"\\xff\"", "<a", "<> : \"a\"", ": \"a\"", "<a> :"]
    {
        assert_eq!(table(broken).len(), 0, "{broken}");
    }
}

#[test]
fn a_longer_rule_counts_and_not_the_one_it_begins_with() {
    let (short, long) = ("<Multi_key> <a> : \"x\"", "<Multi_key> <a> <b> : \"y\"");
    for rules in [[short, long], [long, short]] {
        let mut it = Compose { table: Some(table(&rules.join("\n"))), typed: Vec::new() };
        assert_eq!(feed(&mut it, &[MULTI_KEY, key('a')]), Fed::Nothing);
        assert_eq!(feed(&mut it, &[key('b')]), text("y"));
    }
}

/// A folder of the test's own, removed at its end.
struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        drop(std::fs::remove_dir_all(&self.0));
    }
}

#[test]
fn the_users_file_goes_first_and_takes_in_that_of_the_language() {
    let folder =
        Folder(std::env::temp_dir().join(format!("paranoid-ui-compose-{}", std::process::id())));
    let write = |name: &str, text: &str| {
        let path = folder.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write("system/compose.dir", "# comment\npt/Compose:\tpt_BR.UTF-8\nel/Compose\tel_GR.UTF-8\n");
    write("system/en_US.UTF-8/Compose", "<dead_acute> <c> : \"ć\"\n");
    write("system/pt/Compose", "include \"%S/en_US.UTF-8/Compose\"\n<dead_acute> <c> : \"ç\"\n");
    let places = |locale: &str| Places {
        named: None,
        home: Some(folder.0.join("home")),
        system: folder.0.join("system"),
        locale: locale.to_owned(),
    };
    let typed = |places: &Places, c: char| {
        read(places).get(&vec![ACUTE, UNICODE | u32::from(c)]).map(ToString::to_string)
    };
    assert_eq!(typed(&places("pt_BR.ISO8859-1"), 'c').as_deref(), Some("ç"));
    for other in ["de_DE.UTF-8", "C", "", "el_GR", "../../etc"] {
        let expected = (other != "el_GR").then_some("ć");
        assert_eq!(typed(&places(other), 'c').as_deref(), expected, "{other}");
    }
    write("home/.XCompose", "include \"%L\"\ninclude \"%H/.XCompose\"\n<dead_acute> <x> : \"X\"\n");
    assert_eq!(typed(&places("pt_BR.UTF-8"), 'c').as_deref(), Some("ç"));
    assert_eq!(typed(&places("pt_BR.UTF-8"), 'x').as_deref(), Some("X"));
    write("other", "<dead_acute> <x> : \"Y\"\n");
    let named = Places { named: Some(folder.0.join("other")), ..places("pt_BR.UTF-8") };
    assert_eq!(typed(&named, 'x').as_deref(), Some("Y"));
}

/// Made by a person from libxkbcommon's answers: a line for each sequence, with its keysyms in hex, a
/// tab, and what it types. After an empty line, each keysym with its character's number.
#[test]
#[ignore = "for a person: compares with the answers of libxkbcommon in COMPOSE_ANSWERS"]
fn everything_is_as_in_libxkbcommon() {
    let answers = std::fs::read_to_string(std::env::var("COMPOSE_ANSWERS").unwrap()).unwrap();
    let (sequences, characters) = answers.split_once("\n\n").unwrap();
    let mut it = Compose { table: Some(read(&Places::of_system())), typed: Vec::new() };
    // The header has older numbers for two brackets, and none for a Thai sign of two characters. The last
    // two rules mean the same keys.
    let known = ["abc 27e8", "abe 27e9", "dde e3e", "ff20 100223c 2f\t"];
    let mut differ = Vec::new();
    let hex = |text: &str| u32::from_str_radix(text, 16).unwrap();
    for line in sequences.lines() {
        let (keys, expected) = line.split_once('\t').unwrap();
        let keys: Vec<u32> = keys.split(' ').map(hex).collect();
        // One that begins with a letter would have every letter wait.
        if keys[0] == MULTI_KEY || DEAD.contains(&keys[0]) {
            let typed = feed(&mut it, &keys);
            it.reset();
            if typed != text(expected) {
                differ.push(format!("{line} {typed:?}"));
            }
        }
    }
    for line in characters.lines() {
        let (symbol, code) = line.split_once(' ').unwrap();
        let expected = char::from_u32(hex(code));
        if character_of(hex(symbol)) != expected {
            differ.push(format!("{line} {:?}", character_of(hex(symbol))));
        }
    }
    differ.retain(|line| !known.iter().any(|known| line.starts_with(known)));
    assert_eq!(differ.len(), 0, "{differ:#?}");
}
