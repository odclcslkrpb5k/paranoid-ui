//! The three faces the look needs, and finding them on the system.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::process::{Command, Stdio};

use paranoid_ui_text::{Font, FontError, MAX_FONT_BYTES};

/// Regular for most text, bold for buttons, italic for what is disabled.
#[derive(Debug)]
pub struct Fonts {
    pub(crate) regular: Font,
    pub(crate) bold: Font,
    pub(crate) italic: Font,
}

#[derive(Debug)]
pub enum FontsError {
    /// Fontconfig's `fc-match` could not be run, or did not name a file.
    NotFound(String),
    Read(std::path::PathBuf, std::io::Error),
    Font(FontError),
}

impl fmt::Display for FontsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound(why) => write!(f, "fontconfig named no font: {why}"),
            Self::Read(path, why) => write!(f, "cannot read {}: {why}", path.display()),
            Self::Font(why) => write!(f, "{why}"),
        }
    }
}

impl std::error::Error for FontsError {}

impl From<FontError> for FontsError {
    fn from(why: FontError) -> Self {
        Self::Font(why)
    }
}

impl Fonts {
    /// The faces from the bytes of three font files, at `pixels` per em.
    ///
    /// # Errors
    /// When one of them is no font, or the size is out of range.
    pub fn from_bytes(
        regular: Vec<u8>,
        bold: Vec<u8>,
        italic: Vec<u8>,
        pixels: u16,
    ) -> Result<Self, FontsError> {
        Ok(Self {
            regular: Font::new(regular, 0, pixels)?,
            bold: Font::new(bold, 0, pixels)?,
            italic: Font::new(italic, 0, pixels)?,
        })
    }

    /// The system's faces for `family`, chosen by fontconfig as for every other program: a family
    /// that is not installed gives its nearest substitute. Fontconfig is C, so it runs in a
    /// process of its own (`fc-match`), three at once.
    ///
    /// # Errors
    /// When fontconfig is not installed, or what it names cannot be read.
    pub fn system(family: &str, pixels: u16) -> Result<Self, FontsError> {
        // These four mean something else in a fontconfig pattern.
        let family: String = family.chars().filter(|c| !r"\:-,".contains(*c)).collect();
        let ask = |style: &str| {
            Command::new("fc-match")
                .args(["-f", "%{index}\n%{file}", "--"])
                .arg(format!("{family}:{style}"))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        };
        let asked =
            ["style=Regular:weight=80:slant=0", "weight=200:slant=0", "weight=80:slant=100"]
                .map(ask);
        let [regular, bold, italic] = asked.map(|child| {
            let output = child.and_then(std::process::Child::wait_with_output);
            let output = output.map_err(|why| FontsError::NotFound(why.to_string()))?;
            load(&output.stdout, pixels)
        });
        Ok(Self { regular: regular?, bold: bold?, italic: italic? })
    }
}

/// Reads the face `fc-match` named: its number, a line end, and the file's path.
fn load(answer: &[u8], pixels: u16) -> Result<Font, FontsError> {
    let unclear = || FontsError::NotFound(String::from_utf8_lossy(answer).into_owned());
    let (index, path) = std::str::from_utf8(answer)
        .ok()
        .and_then(|answer| answer.split_once('\n'))
        .ok_or_else(unclear)?;
    // The upper half names an instance of a variable font; its default instance is used.
    let index = index.parse::<u32>().map_err(|_not_a_number| unclear())? & 0xffff;
    let path = std::path::PathBuf::from(path);
    let limit = u64::try_from(MAX_FONT_BYTES).unwrap_or(u64::MAX).saturating_add(1);
    let mut data = Vec::new();
    File::open(&path)
        .and_then(|file| file.take(limit).read_to_end(&mut data))
        .map_err(|why| FontsError::Read(path, why))?;
    Ok(Font::new(data, index, pixels)?)
}
