//! The styles of text the look needs, and finding fonts for them on the system.

use std::cell::{RefCell, RefMut};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

use paranoid_ui_base::Desktop;
use paranoid_ui_text::{Fallback, Font, FontError, MAX_FONT_BYTES, Source, TextSize};

/// Regular for most text, bold for buttons, italic for what is disabled, and bold italic for an
/// application's own drawing.
#[derive(Debug)]
pub struct Fonts {
    pub(crate) regular: Font,
    pub(crate) bold: Font,
    pub(crate) italic: Font,
    pub(crate) bold_italic: Font,
    /// Another for each `Fonts` made, so that widths kept from one are not used with the next.
    pub(crate) generation: u64,
}

#[derive(Debug)]
pub enum FontsError {
    /// Fontconfig's `fc-match` could not be run, or did not name a file.
    NotFound(String),
    Read(PathBuf, std::io::Error),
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

/// A family and a size: what an application may ask for in place of the desktop's font.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontChoice {
    pub family: String,
    pub size: TextSize,
}

/// The words of a font's name that are its style and not its family, as Pango writes them. The
/// styles are the toolkit's to choose.
const STYLES: [&str; 26] = [
    "Regular",
    "Normal",
    "Roman",
    "Book",
    "Medium",
    "Bold",
    "Semi-Bold",
    "Semibold",
    "SemiBold",
    "Demi-Bold",
    "Demi",
    "Extra-Bold",
    "Ultra-Bold",
    "Light",
    "Semi-Light",
    "Extra-Light",
    "Ultra-Light",
    "Thin",
    "Heavy",
    "Black",
    "Italic",
    "Oblique",
    "Condensed",
    "Semi-Condensed",
    "Expanded",
    "Semi-Expanded",
];

impl FontChoice {
    /// The desktop's font at its resolution. Without either, a sans-serif of 10 points and 96 dots per
    /// inch.
    pub(crate) fn of_desktop(desktop: &Desktop) -> Self {
        let name = desktop.font.as_deref().unwrap_or("sans-serif 10");
        let mut words: Vec<&str> = name.split_whitespace().collect();
        let size = words.last().and_then(|word| size(word));
        if size.is_some() {
            words.pop();
        }
        while words.len() > 1 && words.last().is_some_and(|word| STYLES.contains(word)) {
            words.pop();
        }
        let family = words.join(" ").trim_end_matches(',').to_owned();
        let family = if family.is_empty() { String::from("sans-serif") } else { family };
        // In 1024ths. Outside these it is a mistake: a 40 inch cinema screen, or a stamp.
        let dpi = desktop.dpi.unwrap_or(96 * 1024).clamp(48 * 1024, 960 * 1024);
        let pixels = match size.unwrap_or(Length::Points(10.0)) {
            Length::Points(points) => points * f64::from(dpi) / 1024.0 / 72.0,
            Length::Pixels(pixels) => pixels,
        };
        Self { family, size: TextSize::parts(whole((pixels.clamp(6.0, 96.0) * 64.0).round())) }
    }
}

enum Length {
    Points(f64),
    Pixels(f64),
}

/// The size at the end of a font's name: `10`, `10.5` or `13px`.
fn size(word: &str) -> Option<Length> {
    let (number, is_pixels) =
        word.strip_suffix("px").map_or((word, false), |number| (number, true));
    if !number.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let number: f64 = number.parse().ok()?;
    Some(if is_pixels { Length::Pixels(number) } else { Length::Points(number) })
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 6..=96 pixels first; NaN becomes 0, which is refused as a size"
)]
fn whole(value: f64) -> u16 {
    value as u16
}

/// The bytes of four font files.
#[derive(Clone, Copy, Debug)]
pub struct FontFiles<'a> {
    pub regular: &'a [u8],
    pub bold: &'a [u8],
    pub italic: &'a [u8],
    pub bold_italic: &'a [u8],
}

impl Fonts {
    /// The styles from font files alone, at one size. A character they lack shows as their
    /// sign for one. For tests, whose text must look the same on every machine.
    ///
    /// # Errors
    /// When one of them is no font, or the size is out of range.
    pub fn from_files(files: FontFiles<'_>, size: TextSize) -> Result<Self, FontsError> {
        Ok(Self {
            regular: Font::new(files.regular, 0, size, ())?,
            bold: Font::new(files.bold, 0, size, ())?,
            italic: Font::new(files.italic, 0, size, ())?,
            bold_italic: Font::new(files.bold_italic, 0, size, ())?,
            generation: next_generation(),
        })
    }

    /// The system's fonts for `family`, chosen by fontconfig as for every other program: a family
    /// that is not installed gives its nearest substitute, and characters it lacks come from
    /// fontconfig's next choices. Fontconfig is C, so it runs in a process of its own
    /// (`fc-match`), one for each style, together.
    ///
    /// # Errors
    /// When fontconfig is not installed, or the font it names first cannot be read.
    pub fn system(family: &str, size: TextSize) -> Result<Self, FontsError> {
        // These four mean something else in a fontconfig pattern.
        let family: String = family.chars().filter(|c| !r"\:-,".contains(*c)).collect();
        let ask = |style: &str| {
            Command::new("fc-match")
                .args(["-s", "-f", "%{index}\t%{file}\t%{charset}\n", "--"])
                .arg(format!("{family}:{style}"))
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
        };
        let asked = [
            "weight=80:slant=0",
            "weight=200:slant=0",
            "weight=80:slant=100",
            "weight=200:slant=100",
        ]
        .map(ask);
        let [regular, bold, italic, bold_italic] = asked.map(|child| {
            let output = child.and_then(std::process::Child::wait_with_output);
            let output = output.map_err(|why| FontsError::NotFound(why.to_string()))?;
            let mut choices = choices(&String::from_utf8_lossy(&output.stdout)).into_iter();
            let first = choices.next().ok_or_else(|| {
                FontsError::NotFound(String::from("fc-match printed nothing that names a file"))
            })?;
            let data = read(&first.path).map_err(|why| FontsError::Read(first.path, why))?;
            let others = Others(choices.collect());
            Ok::<_, FontsError>(Font::new(data, first.index, size, others)?)
        });
        Ok(Self {
            regular: regular?,
            bold: bold?,
            italic: italic?,
            bold_italic: bold_italic?,
            generation: next_generation(),
        })
    }
}

/// The fonts of a program, for all its windows. They are borrowed only by a window at work, and one
/// is at work at a time: nothing that is given them can reach another window.
#[derive(Clone, Debug)]
pub(crate) struct SharedFonts(Rc<RefCell<Fonts>>);

impl SharedFonts {
    pub(crate) fn new(fonts: Fonts) -> Self {
        Self(Rc::new(RefCell::new(fonts)))
    }

    pub(crate) fn replace(&self, fonts: Fonts) {
        *self.0.borrow_mut() = fonts;
    }

    pub(crate) fn get(&self) -> RefMut<'_, Fonts> {
        self.0.borrow_mut()
    }
}

fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// A font fontconfig would use, and the ranges of characters it has.
#[derive(Debug, PartialEq, Eq)]
struct Choice {
    index: u32,
    path: PathBuf,
    characters: Vec<(u32, u32)>,
}

/// Reads what `fc-match` printed, best choice first. A line that cannot be read is no choice.
fn choices(answer: &str) -> Vec<Choice> {
    let range = |word: &str| {
        let (first, last) = word.split_once('-').unwrap_or((word, word));
        Some((u32::from_str_radix(first, 16).ok()?, u32::from_str_radix(last, 16).ok()?))
    };
    let choice = |line: &str| {
        let mut fields = line.splitn(3, '\t');
        // The upper half names an instance of a variable font; its default instance is used.
        let index = fields.next()?.parse::<u32>().ok()? & 0xffff;
        let path = PathBuf::from(fields.next().filter(|path| !path.is_empty())?);
        let characters = fields.next()?.split(' ').filter_map(range).collect();
        Some(Choice { index, path, characters })
    };
    answer.lines().filter_map(choice).collect()
}

/// Reads a whole font file, or as much of it as shows that it is too large.
fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    let limit = u64::try_from(MAX_FONT_BYTES).unwrap_or(u64::MAX).saturating_add(1);
    let mut data = Vec::new();
    File::open(path)?.take(limit).read_to_end(&mut data)?;
    Ok(data)
}

/// An open font file, read where it is needed.
struct Open {
    file: File,
    length: u64,
}

impl Source for Open {
    fn length(&self) -> u64 {
        self.length
    }

    fn read(&self, at: u64, into: &mut [u8]) -> std::io::Result<()> {
        self.file.read_exact_at(into, at)
    }
}

/// Fontconfig's further choices for a style. A file is opened only for a character that needs it.
struct Others(Vec<Choice>);

impl Fallback for Others {
    fn find(&mut self, c: char) -> Option<(Box<dyn Source>, u32)> {
        let c = u32::from(c);
        let has = |choice: &Choice| {
            choice.characters.iter().any(|&(first, last)| (first..=last).contains(&c))
        };
        let at = self.0.iter().position(has)?;
        // Given once: the font keeps it, and a file that cannot be read is not tried again.
        let choice = self.0.remove(at);
        let file = File::open(&choice.path).ok()?;
        let length = file.metadata().ok()?.len();
        Some((Box::new(Open { file, length }), choice.index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_line_by_line_and_nonsense_is_passed_over() {
        let answer = "65536\t/a b.ttf\t20-7e a0 zz\nx\t/no\t20\n1\t\t20\n2\t/c.ttc\t4e00-9fff\n3";
        let choice = |index, path: &str, characters: &[(u32, u32)]| Choice {
            index,
            path: path.into(),
            characters: characters.to_vec(),
        };
        let first = choice(0, "/a b.ttf", &[(0x20, 0x7e), (0xa0, 0xa0)]);
        assert_eq!(choices(answer), [first, choice(2, "/c.ttc", &[(0x4e00, 0x9fff)])]);
        assert_eq!(choices(""), []);
    }

    #[test]
    fn the_desktops_font_is_read_as_pango_writes_it() {
        let choice = |font: Option<&str>, dpi| {
            let font = font.map(str::to_owned);
            let choice = FontChoice::of_desktop(&Desktop { font, dpi, ..Desktop::default() });
            (choice.family, choice.size)
        };
        let expect = |family: &str, parts| (family.to_owned(), TextSize::parts(parts));
        let dpi = |dpi: u32| Some(dpi * 1024);
        assert_eq!(choice(Some("Inclusive Sans 10"), dpi(96)), expect("Inclusive Sans", 853));
        assert_eq!(choice(Some("Noto Sans Bold Italic 9.5"), dpi(120)), expect("Noto Sans", 1013));
        assert_eq!(choice(Some("Cantarell, 15px"), dpi(200)), expect("Cantarell", 960));
        assert_eq!(choice(Some("Sans"), None), expect("Sans", 853));
        assert_eq!(choice(None, None), expect("sans-serif", 853));
        // A family may be named like a style, or end in a number.
        assert_eq!(choice(Some("Black 11"), dpi(96)), expect("Black", 939));
        assert_eq!(choice(Some("Source Sans 3 12"), dpi(96)), expect("Source Sans 3", 1024));
        for odd in ["", " ", "12", "Sans 1e999", "Sans 0", "Sans 0.001"] {
            let (family, size) = choice(Some(odd), Some(u32::MAX));
            assert!(
                !family.is_empty() && (TextSize::pixels(6)..=TextSize::pixels(96)).contains(&size),
                "{odd:?} {family} {size:?}"
            );
        }
    }

    #[test]
    fn a_file_is_opened_only_for_a_character_it_has_and_once() {
        let fixture = concat!(env!("CARGO_MANIFEST_DIR"), "/../../fixtures/fonts/LICENSE");
        let answer = format!("0\t/does/not/exist\t41\n7\t{fixture}\t42-43\n");
        let mut others = Others(choices(&answer));
        assert!(others.find('Z').is_none());
        assert_eq!(others.0.len(), 2, "nobody has it, so nothing was tried");
        assert!(others.find('A').is_none(), "it cannot be read");
        assert_eq!(others.find('C').map(|(_, index)| index), Some(7));
        assert!(others.find('B').is_none(), "the font has been given already");
    }
}
