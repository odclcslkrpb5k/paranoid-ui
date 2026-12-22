//! What programs give each other: the same bytes in one or more formats.

use std::fmt;

/// Where something copied is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selection {
    /// What Ctrl+C copies.
    Clipboard,
    /// What was last selected with the mouse, for the middle button to paste.
    Primary,
}

/// Plain text in UTF-8, as a format.
pub const TEXT: &str = "text/plain;charset=utf-8";

type Make = Box<dyn Fn() -> Vec<u8>>;

/// Something to paste, in every format it can be had in. A format is a MIME type, and its bytes are
/// made only when another program asks for them.
#[derive(Default)]
pub struct Offer {
    formats: Vec<(String, Make)>,
}

impl fmt::Debug for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.formats()).finish()
    }
}

impl Offer {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a format, best first. Offering one again changes nothing.
    #[must_use]
    pub fn format(
        mut self,
        format: impl Into<String>,
        make: impl Fn() -> Vec<u8> + 'static,
    ) -> Self {
        let format = format.into();
        if !self.formats.iter().any(|(known, _)| *known == format) {
            self.formats.push((format, Box::new(make)));
        }
        self
    }

    /// Adds plain text.
    #[must_use]
    pub fn text(self, text: impl Into<String>) -> Self {
        let text = text.into();
        self.format(TEXT, move || text.clone().into_bytes())
    }

    pub fn formats(&self) -> impl Iterator<Item = &str> {
        self.formats.iter().map(|(format, _)| format.as_str())
    }

    #[must_use]
    pub fn make(&self, format: &str) -> Option<Vec<u8>> {
        self.formats.iter().find(|(known, _)| known == format).map(|(_, make)| make())
    }
}

/// What to read from a selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// Which formats there are.
    Formats,
    /// The first of these that there is.
    FirstOf(Vec<String>),
}

impl Want {
    /// Plain text, in whichever way it is offered.
    #[must_use]
    pub fn text() -> Self {
        Self::FirstOf([TEXT, "text/plain", LATIN].map(String::from).to_vec())
    }
}

/// Text in Latin-1, the oldest format of X (ICCCM 2.6.2).
const LATIN: &str = "STRING";

/// What came of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Got {
    /// Nothing there, nothing wanted, too large, or its owner did not answer.
    Nothing,
    Formats(Vec<String>),
    /// Bytes from another program: believe nothing about them.
    Data {
        format: String,
        bytes: Vec<u8>,
    },
}

impl Got {
    /// The text, if that is what came. What is not valid is replaced, and any control characters are
    /// still there.
    #[must_use]
    pub fn text(&self) -> Option<String> {
        match self {
            Self::Data { format, bytes } if format == LATIN => {
                Some(bytes.iter().copied().map(char::from).collect())
            }
            Self::Data { format, bytes } if format.starts_with("text/plain") => {
                Some(String::from_utf8_lossy(bytes).into_owned())
            }
            Self::Data { .. } | Self::Formats(_) | Self::Nothing => None,
        }
    }
}
