//! The styles of text the look needs, and finding fonts for them on the system.

use std::cell::{RefCell, RefMut};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use paranoid_ui_base::{Canvas, Desktop, Point};
use paranoid_ui_text::{
    Fallback, Family, FindFont, Font, FontError, Layout, MAX_FONT_BYTES, RichText, Source,
    TextFace, TextSize, covers, has_pictures, lay_out,
};

use crate::drawings::DrawingFonts;
use crate::remembered::{self, Lists, Named, Remembered};

/// Regular for most text, bold for buttons, italic for what is disabled, and bold italic for an
/// application's own drawing.
#[derive(Debug)]
pub struct Fonts {
    pub(crate) regular: Font,
    pub(crate) bold: Font,
    pub(crate) italic: Font,
    pub(crate) bold_italic: Font,
    /// For texts of mixed styles.
    pub(crate) typesetter: Typesetter,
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

impl FontsError {
    /// The same once more, for each that asks for a font that could not be had.
    fn again(&self) -> Self {
        match self {
            Self::NotFound(why) => Self::NotFound(why.clone()),
            Self::Read(path, why) => Self::Read(path.clone(), std::io::Error::from(why.kind())),
            Self::Font(why) => Self::Font(*why),
        }
    }
}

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

/// A font file that a program was given, and what it is for.
#[derive(Clone, Debug)]
pub struct GivenFont {
    pub data: Arc<[u8]>,
    /// Which font of the file, if it has several.
    pub index: u32,
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl Fonts {
    /// Fonts from files that somebody else has found and read: nothing is looked for and nothing opened. A family or
    /// style that is not among them is shown in the first. `further` are for characters that those lack; what these lack too is
    /// told by `take_missing`.
    ///
    /// # Errors
    /// When there is none, one of them is no font, or the size is out of range.
    pub fn given(
        faces: &[GivenFont],
        further: Vec<(Arc<[u8]>, u32)>,
        size: TextSize,
    ) -> Result<Self, FontsError> {
        Self::of(Typefaces::given(faces, further, size)?)
    }

    /// Whether a font file has a glyph for this character.
    #[must_use]
    pub fn covers(file: &[u8], index: u32, c: char) -> bool {
        covers(file, index, c)
    }

    pub(crate) fn typefaces(&self) -> Typefaces {
        self.typesetter.typefaces().clone()
    }

    /// The characters that no font has had since this was last asked, for fonts made by `given`. Find one that has
    /// them, and make others with that.
    #[must_use]
    pub fn take_missing(&self) -> Vec<char> {
        let stock = self.typesetter.typefaces.0.stock.as_ref();
        let missing = stock.map(|stock| {
            std::mem::take(&mut *stock.missing.lock().unwrap_or_else(PoisonError::into_inner))
        });
        missing.unwrap_or_default().into_iter().collect()
    }

    /// The styles from font files alone, at one size, for every family. A character they lack shows as
    /// their sign for one. For tests, whose text must look the same on every machine.
    ///
    /// # Errors
    /// When one of them is no font, or the size is out of range.
    pub fn from_files(files: FontFiles<'_>, size: TextSize) -> Result<Self, FontsError> {
        Self::of(Typefaces::from_files(files, size))
    }

    /// The system's fonts for `family`, chosen by fontconfig as for every other program: a family
    /// that is not installed gives its nearest substitute, and characters it lacks come from
    /// fontconfig's next choices. Fontconfig is C, so it runs in a process of its own
    /// (`fc-match`), one for each style, together.
    ///
    /// # Errors
    /// When fontconfig is not installed, or the font it names first cannot be read.
    pub fn system(family: &str, size: TextSize) -> Result<Self, FontsError> {
        Self::of(Typefaces::system(family, size, None))
    }

    /// The same with the fonts that fontconfig named the last time, if that is known: `Typefaces::check`
    /// then has to find out whether it still does.
    pub(crate) fn remembered(family: &str, size: TextSize) -> Result<Self, FontsError> {
        let fonts = remembered::place().map(|place| Remembered::read(&place));
        // A remembered file may be a font no more.
        Self::of(Typefaces::system(family, size, fonts)).or_else(|_| Self::system(family, size))
    }

    fn of(typefaces: Typefaces) -> Result<Self, FontsError> {
        let font = |bold, italic| {
            let family = Family::Interface;
            typefaces.open(TextFace { family, bold, italic, size: typefaces.size() })
        };
        Ok(Self {
            regular: font(false, false)?,
            bold: font(true, false)?,
            italic: font(false, true)?,
            bold_italic: font(true, true)?,
            generation: next_generation(),
            typesetter: Typesetter::new(typefaces),
        })
    }
}

const FAMILIES: [Family; 3] = [Family::Interface, Family::Sans, Family::Mono];

/// Not bold and not italic, bold, italic, and both.
const STYLES_OF_ONE: [(bool, bool); 4] =
    [(false, false), (true, false), (false, true), (true, true)];

/// The font files of a program: the desktop's family, a sans-serif and one with letters of one
/// width, each in four styles. Cheap to copy, and any thread may have one. The files are found and
/// read when they are first needed, which takes some 10 milliseconds each: `load` does it early.
#[derive(Clone, Debug)]
pub struct Typefaces(Arc<Files>);

#[derive(Debug)]
struct Files {
    /// The desktop's.
    family: String,
    size: TextSize,
    /// By `slot`. One that could not be had holds why.
    known: [OnceLock<Result<Typeface, FontsError>>; 12],
    /// The font with emoji in colour, if there is one.
    emoji: OnceLock<Option<Named>>,
    /// The answers of the last time, if they are used.
    remembered: Option<Remembered>,
    /// What was used and not yet compared with what fontconfig says now.
    unchecked: Mutex<Vec<Used>>,
    /// Called when a font in use is not the right one any more. Once this is there, checks are made.
    on_change: OnceLock<OnChange>,
    /// The further fonts, if all were given.
    stock: Option<Arc<Stock>>,
}

/// Fonts for characters that the others lack, of a program that opens no files.
#[derive(Debug)]
struct Stock {
    fonts: Vec<(Arc<[u8]>, u32)>,
    /// What none of them has.
    missing: Mutex<BTreeSet<char>>,
}

impl Stock {
    fn open(&self, is_right: impl Fn(&[u8], u32) -> bool) -> Option<(Box<dyn Source>, u32)> {
        let (data, index) = self.fonts.iter().find(|(data, index)| is_right(data, *index))?;
        Some((Box::new(Held(Arc::clone(data))), *index))
    }
}

/// A font file in memory.
struct Held(Arc<[u8]>);

impl Source for Held {
    fn length(&self) -> u64 {
        u64::try_from(self.0.len()).unwrap_or(u64::MAX)
    }

    fn read(&self, at: u64, into: &mut [u8]) -> std::io::Result<()> {
        let start = usize::try_from(at).unwrap_or(usize::MAX);
        let part = self.0.get(start..).and_then(|rest| rest.get(..into.len()));
        into.copy_from_slice(part.ok_or(std::io::ErrorKind::UnexpectedEof)?);
        Ok(())
    }
}

/// Bold, and italic.
type Style = (bool, bool);

/// An answer of fontconfig that was used.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Used {
    /// The font of a style.
    Face(Family, Style),
    /// The font for emoji, if it was remembered.
    Emoji(Option<Named>),
}

/// The question for the font with emoji.
const EMOJI: &str = "emoji";

struct OnChange(Box<dyn Fn() + Send + Sync>);

impl fmt::Debug for OnChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OnChange")
    }
}

/// How long the fonts in use wait to be checked. By then the first window is there, and what it needs
/// first has been done.
const CHECK_AFTER: Duration = Duration::from_secs(1);

/// A font file, and what else fontconfig would use for characters it lacks.
#[derive(Clone, Debug)]
pub(crate) struct Typeface {
    pub(crate) data: Arc<[u8]>,
    pub(crate) index: u32,
    path: PathBuf,
    pub(crate) others: Arc<Further>,
}

/// Fontconfig's answer for a style.
#[derive(Debug, Default)]
struct Answer {
    /// The font it names first. `None` if it could not be asked.
    first: Option<Named>,
    others: Vec<Choice>,
}

/// The fonts that fontconfig would use after the first.
#[derive(Debug, Default)]
pub(crate) struct Further {
    pattern: String,
    /// The first was remembered, and may be another now: only the answer says.
    is_remembered: bool,
    /// Asked for when it is needed, if there is nothing remembered of it either.
    answer: OnceLock<Answer>,
    /// The others as they were the last time, read when they are first needed.
    recalled: OnceLock<Vec<Choice>>,
}

impl Further {
    pub(crate) fn get(&self) -> &[Choice] {
        if let Some(answer) = self.answer.get() {
            return &answer.others;
        }
        if self.is_remembered {
            let recalled = self.recalled.get_or_init(|| {
                let place = remembered::place().map(|place| Lists::place(&place));
                place.map(|place| Lists::read(&place).get(&self.pattern)).unwrap_or_default()
            });
            if !recalled.is_empty() {
                return recalled;
            }
        }
        &self.answer.get_or_init(|| answer(fc_match(&self.pattern)).unwrap_or_default()).others
    }

    /// Whether the others were used from memory, and are not what fontconfig says now.
    fn is_stale(&self) -> bool {
        let recalled = self.recalled.get().filter(|recalled| !recalled.is_empty());
        recalled.zip(self.answer.get()).is_some_and(|(recalled, answer)| *recalled != answer.others)
    }
}

pub(crate) const fn slot(family: Family, (bold, italic): (bool, bool)) -> usize {
    let family = match family {
        Family::Interface => 0,
        Family::Sans => 4,
        Family::Mono => 8,
    };
    let style = match (bold, italic) {
        (false, false) => 0,
        (true, false) => 1,
        (false, true) => 2,
        (true, true) => 3,
    };
    // Below 12 always: no sum here can overflow.
    usize::saturating_add(family, style)
}

impl Files {
    fn new(family: String, size: TextSize, remembered: Option<Remembered>) -> Self {
        Self {
            family,
            size,
            known: Default::default(),
            emoji: OnceLock::new(),
            remembered,
            unchecked: Mutex::default(),
            on_change: OnceLock::new(),
            stock: None,
        }
    }
}

impl Typefaces {
    pub(crate) fn from_files(files: FontFiles<'_>, size: TextSize) -> Self {
        let FontFiles { regular, bold, italic, bold_italic } = files;
        let faces = [regular, bold, italic, bold_italic].map(|data| Typeface {
            data: data.into(),
            index: 0,
            path: PathBuf::new(),
            others: Arc::new(Further {
                answer: OnceLock::from(Answer::default()),
                ..Further::default()
            }),
        });
        let known: [OnceLock<_>; 12] = Default::default();
        for family in FAMILIES {
            for (style, face) in STYLES_OF_ONE.into_iter().zip(&faces) {
                if let Some(place) = known.get(slot(family, style)) {
                    place.get_or_init(|| Ok(face.clone()));
                }
            }
        }
        let files = Files::new(String::new(), size, None);
        Self(Arc::new(Files { known, emoji: OnceLock::from(None), ..files }))
    }

    fn given(
        faces: &[GivenFont],
        further: Vec<(Arc<[u8]>, u32)>,
        size: TextSize,
    ) -> Result<Self, FontsError> {
        let first = faces.first();
        let first = first.ok_or_else(|| FontsError::NotFound(String::from("no font was given")))?;
        let known: [OnceLock<_>; 12] = Default::default();
        for family in FAMILIES {
            for (bold, italic) in STYLES_OF_ONE {
                let is_it = |face: &&GivenFont| (face.bold, face.italic) == (bold, italic);
                let mut styled = faces.iter().filter(is_it);
                // The style matters more to the eye than the family.
                let face = styled.clone().find(|face| face.family == family);
                let face = face.or_else(|| styled.next()).unwrap_or(first);
                if let Some(place) = known.get(slot(family, (bold, italic))) {
                    let answer = OnceLock::from(Answer::default());
                    place.get_or_init(|| {
                        Ok(Typeface {
                            data: Arc::clone(&face.data),
                            index: face.index,
                            path: PathBuf::new(),
                            others: Arc::new(Further { answer, ..Further::default() }),
                        })
                    });
                }
            }
        }
        let stock = Some(Arc::new(Stock { fonts: further, missing: Mutex::default() }));
        let files = Files::new(String::new(), size, None);
        Ok(Self(Arc::new(Files { known, emoji: OnceLock::from(None), stock, ..files })))
    }

    fn system(family: &str, size: TextSize, remembered: Option<Remembered>) -> Self {
        let family = escaped(family);
        let faces = Self(Arc::new(Files::new(family, size, remembered)));
        faces.load(Family::Interface);
        faces
    }

    /// The size of the interface's text, by the desktop.
    #[must_use]
    pub fn size(&self) -> TextSize {
        self.0.size
    }

    /// Reads the four styles of a family, if that has not been done. A program that will need them for
    /// its first frame has a thread do this, or does it while something else is waited for.
    pub fn load(&self, family: Family) {
        let mut asked = Vec::new();
        for style in STYLES_OF_ONE {
            let Some(place) = self.0.known.get(slot(family, style)) else {
                continue;
            };
            if place.get().is_some() {
                continue;
            }
            if let Some(face) = self.recall(family, style) {
                place.get_or_init(|| Ok(face));
                self.used(Used::Face(family, style));
            } else {
                // Started together, for fontconfig takes the longest.
                let pattern = self.pattern(family, style);
                asked.push((style, place, fc_match(&pattern), pattern));
            }
        }
        for (style, place, child, pattern) in asked {
            // If another thread was faster, that one's counts.
            place.get_or_init(|| read_answer(child, pattern));
            self.used(Used::Face(family, style));
        }
    }

    fn pattern(&self, family: Family, (bold, italic): (bool, bool)) -> String {
        let name = match family {
            Family::Interface => &self.0.family,
            Family::Sans => r"sans\-serif",
            Family::Mono => "monospace",
        };
        let (weight, slant) = (if bold { 200 } else { 80 }, if italic { 100 } else { 0 });
        format!("{name}:weight={weight}:slant={slant}")
    }

    /// The font of the last time, if there was one and it can be read.
    fn recall(&self, family: Family, style: (bool, bool)) -> Option<Typeface> {
        let pattern = self.pattern(family, style);
        let Named { index, path } = self.remembered(&pattern)?.clone();
        if !is_file(&path) {
            return None;
        }
        let data = read(&path).ok()?.into();
        let others = Arc::new(Further { pattern, is_remembered: true, ..Further::default() });
        Some(Typeface { data, index, path, others })
    }

    fn remembered(&self, pattern: &str) -> Option<&Named> {
        self.0.remembered.as_ref()?.get(pattern)
    }

    /// Notes an answer that is to be checked, or remembered for the next time.
    fn used(&self, used: Used) {
        if self.0.remembered.is_none() {
            return;
        }
        let mut unchecked = self.0.unchecked.lock().unwrap_or_else(PoisonError::into_inner);
        if unchecked.contains(&used) {
            return;
        }
        // A thread that has not taken the list yet will find this in it.
        let is_first = unchecked.is_empty();
        unchecked.push(used);
        drop(unchecked);
        if is_first && self.0.on_change.get().is_some() {
            self.check_soon();
        }
    }

    /// Has a thread compare the remembered fonts with what fontconfig says now, those used from here on
    /// too, and remember that. `on_change` is called on that thread if one in use is another now: the
    /// program then needs `Fonts::system`.
    pub(crate) fn check(&self, on_change: impl Fn() + Send + Sync + 'static) {
        if self.0.remembered.is_some()
            && self.0.on_change.set(OnChange(Box::new(on_change))).is_ok()
        {
            self.check_soon();
        }
    }

    fn check_soon(&self) {
        let faces = self.clone();
        let thread = std::thread::Builder::new().name(String::from("fonts"));
        let started = thread.spawn(move || {
            std::thread::sleep(CHECK_AFTER);
            if let Some(place) = remembered::place()
                && faces.compare(&place)
                && let Some(OnChange(on_change)) = faces.0.on_change.get()
            {
                on_change();
            }
        });
        // Without a thread the fonts stay what they are, as they do without a change.
        drop(started);
    }

    /// Compares what was used with fontconfig's answers, and writes those down. True if one differs.
    fn compare(&self, place: &Path) -> bool {
        remembered::remove_telltale(place);
        let unchecked = {
            let mut unchecked = self.0.unchecked.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut *unchecked)
        };
        let mut faces: Vec<_> = unchecked.iter().filter_map(|used| self.further(used)).collect();
        faces.sort_by_key(|face| Arc::as_ptr(&face.others));
        faces.dedup_by_key(|face| Arc::as_ptr(&face.others));
        // One may have been asked for already, for a character that the first font lacks.
        let faces = faces.into_iter().filter(|face| face.others.answer.get().is_none());
        // All of them started before the first is waited for.
        let faces: Vec<_> =
            faces.map(|face| (&face.others, fc_match(&face.others.pattern))).collect();
        let (before, place_of_lists) = (Remembered::read(place), Lists::place(place));
        // The font for emoji is found out whether one was shown or not: nobody is to tell from the file.
        let is_recalled = |used: &Used| matches!(used, Used::Emoji(Some(_)));
        let is_unknown = before.get(EMOJI).is_none() && self.0.emoji.get().is_none();
        let is_due = is_unknown || unchecked.iter().any(is_recalled);
        let emoji = is_due.then(|| fc_match(EMOJI));
        for (further, child) in faces {
            if let Ok(answer) = answer(child) {
                further.answer.get_or_init(|| answer);
            }
        }
        let emoji = match emoji {
            Some(child) => emoji_answer(child),
            None => self.0.emoji.get().cloned(),
        };
        let lists_before = Lists::read(&place_of_lists);
        let (mut now, mut lists, mut is_other) = (before.clone(), lists_before.clone(), false);
        for face in unchecked.iter().filter_map(|used| self.further(used)) {
            let further = &face.others;
            // Without an answer nothing is known to be wrong.
            if let Some(Answer { first: Some(first), others }) = further.answer.get() {
                let used = Named { index: face.index, path: face.path.clone() };
                is_other |= further.is_remembered && *first != used;
                is_other |= further.is_stale();
                now.set(&further.pattern, Some(first.clone()));
                lists.set(&further.pattern, others);
            }
        }
        if let Some(named) = emoji {
            is_other |= unchecked.iter().any(|used| match used {
                Used::Emoji(recalled) => recalled.is_some() && *recalled != named,
                Used::Face(..) => false,
            });
            now.set(EMOJI, named);
        }
        if lists != lists_before {
            drop(lists.write(&place_of_lists));
        }
        if now != before {
            // If it cannot be written, the next program asks as this one did.
            drop(now.write(place));
        }
        is_other
    }

    /// The style that a use belongs to, if its font is there.
    fn further(&self, used: &Used) -> Option<&Typeface> {
        match used {
            Used::Face(family, style) => {
                self.0.known.get(slot(*family, *style))?.get()?.as_ref().ok()
            }
            Used::Emoji(_) => None,
        }
    }

    /// The font with emoji that fontconfig would take. Asked with the first emoji shown: most programs
    /// never show one.
    pub(crate) fn emoji(&self) -> Option<&Named> {
        let mut used = None;
        let found = self.0.emoji.get_or_init(|| {
            let recalled = self.remembered(EMOJI).filter(|named| is_file(&named.path)).cloned();
            used = Some(Used::Emoji(recalled.clone()));
            recalled.or_else(|| emoji_answer(fc_match(EMOJI)).flatten())
        });
        if let Some(used) = used {
            self.used(used);
        }
        found.as_ref()
    }

    /// All styles of all families, for a program that is to be given its fonts (`Fonts::given`). It reads those that were not used yet,
    /// so do it on a thread. The first is the plain one of the desktop's family.
    #[must_use]
    pub fn all(&self) -> Vec<GivenFont> {
        let mut all = Vec::new();
        for family in FAMILIES {
            self.load(family);
            for (bold, italic) in STYLES_OF_ONE {
                if let Some(Ok(face)) = self.known(family, (bold, italic)) {
                    let (data, index) = (Arc::clone(&face.data), face.index);
                    all.push(GivenFont { data, index, family, bold, italic });
                }
            }
        }
        all
    }

    /// A font file that has some of these characters, as fontconfig chooses. It asks another program and reads the file, so do
    /// it on a thread. `None` as well if the file has more than `most` bytes.
    #[must_use]
    pub fn with_characters(characters: &str, most: usize) -> Option<Vec<u8>> {
        let codes: Vec<_> = characters.chars().map(|c| format!("{:x}", u32::from(c))).collect();
        let choices = choices(&{
            let child = fc_match(&format!(":charset={}", codes.join(" ")));
            let output = child.and_then(Child::wait_with_output).ok()?;
            String::from_utf8_lossy(&output.stdout).into_owned()
        });
        let is_right = |choice: &&Choice| characters.chars().any(|c| choice.has(c));
        let choice = choices.iter().find(is_right).filter(|choice| is_file(&choice.path))?;
        read_most(&choice.path, most.min(MAX_FONT_BYTES)).ok().filter(|data| data.len() <= most)
    }

    /// The files again, for the text of SVG drawings.
    #[must_use]
    pub fn for_drawings(&self) -> DrawingFonts {
        DrawingFonts::new(self.clone())
    }

    /// The file of a style, or of the regular one if that cannot be had.
    pub(crate) fn face(&self, family: Family, style: (bool, bool)) -> Option<&Typeface> {
        let face = |family, style| self.known(family, style)?.as_ref().ok();
        face(family, style).or_else(|| face(Family::Interface, (false, false)))
    }

    fn known(&self, family: Family, style: (bool, bool)) -> Option<&Result<Typeface, FontsError>> {
        let place = self.0.known.get(slot(family, style))?;
        let mut is_new = false;
        let known = place.get_or_init(|| {
            is_new = true;
            let pattern = self.pattern(family, style);
            let recalled = self.recall(family, style).map(Ok);
            recalled.unwrap_or_else(|| read_answer(fc_match(&pattern), pattern))
        });
        if is_new {
            self.used(Used::Face(family, style));
        }
        Some(known)
    }

    fn open(&self, face: TextFace) -> Result<Font, FontsError> {
        let Some(known) = self.known(face.family, (face.bold, face.italic)) else {
            return Err(FontsError::NotFound(String::from("there is no such style")));
        };
        let Typeface { data, index, others, .. } = known.as_ref().map_err(FontsError::again)?;
        let others = Others {
            further: Arc::clone(others),
            given: BTreeSet::new(),
            faces: Some(self.clone()),
        };
        Ok(Font::new(Arc::clone(data), *index, face.size, others)?)
    }
}

/// The name of a family in a fontconfig pattern, where four signs mean something else.
fn escaped(family: &str) -> String {
    let signs =
        family.chars().flat_map(|c| r"\:-,".contains(c).then_some('\\').into_iter().chain([c]));
    signs.collect()
}

/// Asks for the fonts that fontconfig would use for a pattern, best first.
fn fc_match(pattern: &str) -> std::io::Result<Child> {
    Command::new("fc-match")
        .args(["-s", "-f", "%{index}\t%{file}\t%{color}\t%{charset}\n", "--", pattern])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

/// The font with emoji in colour, if there is one. `None` if fontconfig could not be asked.
#[expect(clippy::option_option, reason = "no answer, and the answer that there is none")]
fn emoji_answer(child: std::io::Result<Child>) -> Option<Option<Named>> {
    let output = child.and_then(Child::wait_with_output).ok()?;
    let choices = choices(&String::from_utf8_lossy(&output.stdout));
    let found = choices.iter().find(|choice| choice.in_color).map(Choice::named);
    (!choices.is_empty()).then_some(found)
}

/// Opening a pipe would wait for its other end.
fn is_file(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

fn answer(child: std::io::Result<Child>) -> Result<Answer, FontsError> {
    let output = child.and_then(Child::wait_with_output);
    let output = output.map_err(|why| FontsError::NotFound(why.to_string()))?;
    let choices = choices(&String::from_utf8_lossy(&output.stdout)).into_iter();
    // What is in colour are pictures, and no letters.
    let mut choices = choices.filter(|choice| !choice.in_color);
    let first = choices.next().ok_or_else(|| {
        FontsError::NotFound(String::from("fc-match printed nothing that names a file"))
    })?;
    let first = Some(Named { index: first.index, path: first.path });
    Ok(Answer { first, others: choices.collect() })
}

fn read_answer(child: std::io::Result<Child>, pattern: String) -> Result<Typeface, FontsError> {
    let answer = answer(child)?;
    let Some(Named { index, path }) = answer.first.clone() else {
        return Err(FontsError::NotFound(pattern));
    };
    let data = match read(&path) {
        Ok(data) => data.into(),
        Err(why) => return Err(FontsError::Read(path, why)),
    };
    let answer = OnceLock::from(answer);
    let others = Arc::new(Further { pattern, answer, ..Further::default() });
    Ok(Typeface { data, index, path, others })
}

/// Fonts at sizes that a typesetter keeps. Text of one document has some ten; zooming asks for ten
/// more at each step.
const MAX_FONTS: usize = 48;

/// Lays out texts of mixed styles. The program has one for its windows; a thread makes its own, over
/// the same files.
pub struct Typesetter {
    typefaces: Typefaces,
    /// `None` for what cannot be had.
    fonts: BTreeMap<TextFace, Option<Font>>,
}

impl fmt::Debug for Typesetter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Typesetter").field("fonts", &self.fonts.keys()).finish_non_exhaustive()
    }
}

impl Typesetter {
    #[must_use]
    pub const fn new(typefaces: Typefaces) -> Self {
        Self { typefaces, fonts: BTreeMap::new() }
    }

    pub(crate) const fn typefaces(&self) -> &Typefaces {
        &self.typefaces
    }

    /// Lays a text out in lines of at most `room` pixels, or as wide as it needs.
    pub fn lay_out(&mut self, text: &RichText, room: Option<i32>) -> Layout {
        lay_out(text, room, self)
    }

    pub(crate) fn draw(&mut self, canvas: &mut Canvas, at: Point, layout: &Layout) {
        layout.draw(canvas, at, self);
    }
}

impl FindFont for Typesetter {
    fn font(&mut self, face: TextFace) -> Option<&mut Font> {
        if self.fonts.len() >= MAX_FONTS && !self.fonts.contains_key(&face) {
            self.fonts.clear();
        }
        let Self { typefaces, fonts } = self;
        let open = || {
            // A style that cannot be had is shown in the one that every program has.
            let plain = TextFace { size: face.size, ..PLAIN };
            typefaces.open(face).or_else(|_missing| typefaces.open(plain)).ok()
        };
        fonts.entry(face).or_insert_with(open).as_mut()
    }
}

/// The style that there always is: without it there are no `Fonts`.
const PLAIN: TextFace =
    TextFace { family: Family::Interface, bold: false, italic: false, size: TextSize::pixels(13) };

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
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Choice {
    pub(crate) index: u32,
    pub(crate) path: PathBuf,
    in_color: bool,
    characters: Vec<(u32, u32)>,
}

impl Choice {
    /// A line of `fc-match`, and of what is remembered of it.
    pub(crate) fn parse(line: &str) -> Option<Self> {
        let range = |word: &str| {
            let (first, last) = word.split_once('-').unwrap_or((word, word));
            Some((u32::from_str_radix(first, 16).ok()?, u32::from_str_radix(last, 16).ok()?))
        };
        let mut fields = line.splitn(4, '\t');
        // The upper half names an instance of a variable font; its default instance is used.
        let index = fields.next()?.parse::<u32>().ok()? & 0xffff;
        let path = PathBuf::from(fields.next().filter(|path| !path.is_empty())?);
        let in_color = fields.next()? == "True";
        let characters = fields.next()?.split(' ').filter_map(range).collect();
        Some(Self { index, path, in_color, characters })
    }

    fn named(&self) -> Named {
        Named { index: self.index, path: self.path.clone() }
    }

    pub(crate) fn has(&self, c: char) -> bool {
        let c = u32::from(c);
        self.characters.iter().any(|&(first, last)| (first..=last).contains(&c))
    }
}

/// As `parse` reads it.
impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let in_color = if self.in_color { "True" } else { "False" };
        write!(f, "{}\t{}\t{in_color}\t", self.index, self.path.display())?;
        for (at, (first, last)) in self.characters.iter().enumerate() {
            write!(f, "{}{first:x}-{last:x}", if at > 0 { " " } else { "" })?;
        }
        Ok(())
    }
}

/// Reads what `fc-match` printed, best choice first. A line that cannot be read is no choice.
fn choices(answer: &str) -> Vec<Choice> {
    answer.lines().filter_map(Choice::parse).collect()
}

/// Reads a whole font file, or as much of it as shows that it is too large.
pub(crate) fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    read_most(path, MAX_FONT_BYTES)
}

/// At most one byte more than this.
fn read_most(path: &Path, most: usize) -> std::io::Result<Vec<u8>> {
    let limit = u64::try_from(most).unwrap_or(u64::MAX).saturating_add(1);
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
struct Others {
    further: Arc<Further>,
    /// Those that were given out, or could not be read.
    given: BTreeSet<Named>,
    /// Knows the font for emoji.
    faces: Option<Typefaces>,
}

fn open(named: &Named) -> Option<(Box<dyn Source>, u32)> {
    if !is_file(&named.path) {
        return None;
    }
    let file = File::open(&named.path).ok()?;
    let length = file.metadata().ok()?.len();
    Some((Box::new(Open { file, length }), named.index))
}

impl Fallback for Others {
    fn find(&mut self, c: char) -> Option<(Box<dyn Source>, u32)> {
        if let Some(stock) = self.faces.as_ref().and_then(|faces| faces.0.stock.as_ref()) {
            let found =
                stock.open(|data, index| covers(data, index, c) && !has_pictures(data, index));
            // An emoji is found, but not by this way.
            if found.is_none() && !stock.fonts.iter().any(|(data, index)| covers(data, *index, c)) {
                stock.missing.lock().unwrap_or_else(PoisonError::into_inner).insert(c);
            }
            return found;
        }
        let choices = self.further.get().iter().filter(|choice| choice.has(c));
        let named = choices.map(Choice::named).find(|named| !self.given.contains(named))?;
        // Given once: the font keeps it, and a file that cannot be read is not tried again.
        let source = open(&named);
        self.given.insert(named);
        source
    }

    fn emoji(&mut self) -> Option<(Box<dyn Source>, u32)> {
        let faces = self.faces.as_ref()?;
        match &faces.0.stock {
            Some(stock) => stock.open(has_pictures),
            None => open(faces.emoji()?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_line_by_line_and_nonsense_is_passed_over() {
        let answer = "65536\t/a b.ttf\tFalse\t20-7e a0 zz\nx\t/no\tFalse\t20\n1\t\t\t20\n\
                      2\t/c.ttc\tTrue\t4e00-9fff\n3";
        let choice = |index, path: &str, in_color, characters: &[(u32, u32)]| Choice {
            index,
            path: path.into(),
            in_color,
            characters: characters.to_vec(),
        };
        let first = choice(0, "/a b.ttf", false, &[(0x20, 0x7e), (0xa0, 0xa0)]);
        assert_eq!(choices(answer), [first, choice(2, "/c.ttc", true, &[(0x4e00, 0x9fff)])]);
        assert_eq!(choices(""), []);
    }

    #[test]
    fn a_name_is_asked_for_as_it_is() {
        assert_eq!(escaped("sans-serif"), r"sans\-serif");
        assert_eq!(escaped(r"A,B:C\D"), r"A\,B\:C\\D");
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
        let answer = format!("0\t/does/not/exist\tFalse\t41\n7\t{fixture}\tFalse\t42-43\n");
        let answer = OnceLock::from(Answer { first: None, others: choices(&answer) });
        let further = Arc::new(Further { answer, ..Further::default() });
        let mut others = Others { further, given: BTreeSet::new(), faces: None };
        assert!(others.find('Z').is_none());
        assert_eq!(others.given.len(), 0, "nobody has it, so nothing was tried");
        assert!(others.find('A').is_none(), "it cannot be read");
        assert_eq!(others.find('C').map(|(_, index)| index), Some(7));
        assert!(others.find('B').is_none(), "the font has been given already");
    }
}
