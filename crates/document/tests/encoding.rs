//! What is read and written again is the same to the byte.

use paranoid_ui_document::{Document, Encoding, Over};
use proptest::prelude::*;

/// The most bytes of a file here.
const MOST: usize = 1 << 16;

fn path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("paranoid-encoding-{name}-{}", std::process::id()))
}

#[test]
fn each_encoding_is_known_by_its_mark() {
    let path = path("mark");
    for (bytes, text, encoding) in [
        (&b"a\xc3\xa9"[..], "aé", Encoding::Utf8),
        (b"\xef\xbb\xbfa", "a", Encoding::Utf8Marked),
        (b"\xff\xfea\0=\xd8\0\xde", "a\u{1f600}", Encoding::Utf16Le),
        (b"\xfe\xff\0a", "a", Encoding::Utf16Be),
        (b"\x80 \x93a\x94 \xff", "€ “a” ÿ", Encoding::Windows1252),
        (b"", "", Encoding::Utf8),
    ] {
        std::fs::write(&path, bytes).unwrap();
        let (document, read) = Document::open(&path, MOST).unwrap();
        assert_eq!((read.text.as_str(), read.encoding), (text, encoding));
        assert_eq!(read.is_guess, encoding == Encoding::Windows1252);
        document.save(text, encoding, Over::Version(read.version)).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }
    // Half a character, half a pair.
    for bytes in [&b"\xff\xfea"[..], b"\xff\xfe\0\xd8"] {
        std::fs::write(&path, bytes).unwrap();
        assert!(Document::open(&path, MOST).is_err());
    }
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn what_the_user_says_is_believed() {
    let path = path("said");
    std::fs::write(&path, "é").unwrap();
    let (document, _) = Document::open(&path, MOST).unwrap();
    let read = document.read(Some(Encoding::Windows1252)).unwrap();
    assert_eq!((read.text.as_str(), read.is_guess), ("Ã©", false));
    assert!(document.read(Some(Encoding::Utf16Le)).is_err());
    std::fs::remove_file(&path).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn any_file_that_opens_is_saved_as_it_was(bytes in any::<Vec<u8>>(), start in 0_usize..5) {
        let marks: [&[u8]; 5] = [b"", b"\xef\xbb\xbf", b"\xff\xfe", b"\xfe\xff", b"text "];
        let bytes = [marks[start], &bytes].concat();
        let path = path("any");
        std::fs::write(&path, &bytes).unwrap();
        for said in std::iter::once(None).chain(Encoding::ALL.map(Some)) {
            let document = Document::at(&path, MOST);
            let Ok(read) = document.read(said) else { continue };
            document.save(&read.text, read.encoding, Over::Version(read.version)).unwrap();
            prop_assert_eq!(&std::fs::read(&path).unwrap(), &bytes);
        }
    }

    #[test]
    fn any_text_that_is_saved_is_read_as_it_was(
        text in "(?s).{0,40}",
        encoding in proptest::sample::select(&Encoding::ALL[..]),
    ) {
        let path = path("text");
        let document = Document::at(&path, MOST);
        if document.save(&text, encoding, Over::Whatever).is_ok() {
            prop_assert_eq!(document.read(Some(encoding)).unwrap().text, text);
        } else {
            prop_assert_eq!(encoding, Encoding::Windows1252);
        }
    }
}
