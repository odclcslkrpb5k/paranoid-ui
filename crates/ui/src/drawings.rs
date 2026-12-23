//! The fonts of a program for the text in SVG drawings. A drawing names any font it likes. It gets the
//! sans-serif or the one with letters of one width: looking for a thousand names would take a process
//! of fontconfig for each.

use std::fmt;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

use paranoid_ui_image::{Family as Asked, Font, Fonts, Query};
use paranoid_ui_text::{Family, is_emoji};

use crate::fonts::{Typeface, Typefaces, read, slot};

/// The most fonts read for characters that the usual ones lack. One for Chinese is 20 MB.
const MAX_MORE: u8 = 8;

/// A font file's bytes, once it was read, or that it could not be.
type Bytes = OnceLock<Option<Vec<u8>>>;

/// Fonts for `ImageFile::read`: `Typefaces::for_drawings`. Keep one for many drawings, on any thread. It
/// holds the fonts that were read for rare characters until it is dropped.
#[derive(Default)]
pub struct DrawingFonts {
    faces: Option<Typefaces>,
    /// The further choices of each style, by `slot`.
    more: [OnceLock<Vec<Bytes>>; 12],
    emoji: Bytes,
    read: AtomicU8,
}

impl fmt::Debug for DrawingFonts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DrawingFonts").field("faces", &self.faces).finish_non_exhaustive()
    }
}

/// Which of our fonts is meant: the family, bold, italic.
fn style(query: &Query<'_>) -> (Family, (bool, bool)) {
    let has_one_width = |family: &Asked<'_>| match family {
        Asked::Monospace => Some(true),
        Asked::Name(name) => {
            let name = name.to_lowercase();
            ["mono", "courier", "consol", "menlo"]
                .iter()
                .any(|part| name.contains(part))
                .then_some(true)
        }
        Asked::Serif | Asked::SansSerif | Asked::Cursive | Asked::Fantasy => Some(false),
    };
    let is_mono = query.families.iter().find_map(has_one_width).unwrap_or(false);
    let family = if is_mono { Family::Mono } else { Family::Sans };
    (family, (query.weight >= 600, query.italic))
}

impl DrawingFonts {
    pub(crate) fn new(faces: Typefaces) -> Self {
        Self { faces: Some(faces), ..Self::default() }
    }

    fn face(&self, query: &Query<'_>) -> Option<&Typeface> {
        let (family, style) = style(query);
        self.faces.as_ref()?.face(family, style)
    }
}

impl Fonts for DrawingFonts {
    fn find(&self, query: &Query<'_>) -> Option<Font<'_>> {
        let Typeface { data, index, .. } = self.face(query)?;
        Some(Font { data, index: *index })
    }

    fn with(&self, c: char, query: &Query<'_>) -> Option<Font<'_>> {
        let load = |path: &std::path::Path| {
            let may = self.read.try_update(Ordering::Relaxed, Ordering::Relaxed, |count| {
                (count < MAX_MORE).then(|| count.saturating_add(1))
            });
            may.ok().and_then(|_| read(path).ok())
        };
        let emoji = || {
            let choice = self.faces.as_ref()?.emoji()?;
            let data = self.emoji.get_or_init(|| load(&choice.path)).as_ref()?;
            Some(Font { data, index: choice.index })
        };
        if is_emoji(c) {
            return emoji();
        }
        let (family, style) = style(query);
        let others = self.face(query)?.others.get();
        let known = self.more.get(slot(family, style))?;
        let known = known.get_or_init(|| others.iter().map(|_| Bytes::new()).collect());
        let Some((bytes, choice)) = known.iter().zip(others).find(|(_, choice)| choice.has(c))
        else {
            return emoji();
        };
        let data = bytes.get_or_init(|| load(&choice.path)).as_ref()?;
        Some(Font { data, index: choice.index })
    }
}

#[cfg(test)]
mod tests {
    use paranoid_ui_base::Size;
    use paranoid_ui_image::{ImageFile, NoFonts};
    use paranoid_ui_text::TextSize;

    use super::*;
    use crate::fonts::FontFiles;

    const REGULAR: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf");
    const BOLD: &[u8] = include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf");
    const BADGE: &[u8] = include_bytes!("../../../fixtures/images/badge.svg");

    fn fonts() -> DrawingFonts {
        let files = FontFiles { regular: REGULAR, bold: BOLD, italic: REGULAR, bold_italic: BOLD };
        Typefaces::from_files(files, TextSize::pixels(13)).for_drawings()
    }

    #[test]
    fn a_name_is_taken_for_the_kind_of_font_it_is() {
        let family = |families: &[Asked<'_>], weight| {
            style(&Query { families, weight, width: 5, italic: false })
        };
        let named = |name| family(&[Asked::Name(name), Asked::Serif], 400).0;
        assert_eq!(named("Verdana"), Family::Sans);
        assert_eq!(["DejaVu Sans Mono", "Courier New", "Consolas"].map(named), [Family::Mono; 3]);
        assert_eq!(
            family(&[Asked::SansSerif, Asked::Monospace], 700),
            (Family::Sans, (true, false))
        );
        assert_eq!(family(&[], 500), (Family::Sans, (false, false)));
    }

    #[test]
    fn the_words_of_a_badge_are_there() {
        let file = ImageFile::new(BADGE).unwrap();
        let white = |fonts: &dyn Fonts| {
            let read = file.read(Size::new(180, 40), fonts).unwrap();
            read.image.pixels().iter().filter(|pixel| **pixel == [255; 4]).count()
        };
        assert_eq!(white(&NoFonts), 0);
        assert!(white(&fonts()) > 100, "{}", white(&fonts()));
    }

    #[test]
    fn a_character_no_font_has_is_none() {
        let query = Query { families: &[], weight: 400, width: 5, italic: false };
        let fonts = fonts();
        assert!(fonts.find(&query).is_some_and(|font| font.data == REGULAR));
        assert!(fonts.with('\u{4e2d}', &query).is_none());
        assert!(fonts.with('\u{1f600}', &query).is_none());
    }
}
