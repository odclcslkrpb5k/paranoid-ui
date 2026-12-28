//! Small texts at given places over a surface: the numbers of a scale, for a picture whose maker has no fonts.

use std::fmt;
use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_ui_x11::Letters;

use crate::fonts::Fonts;
use crate::subtitles::{Clear, over_outline, uncovered};
use crate::surface::Surface;
use crate::tree::{Id, Node, UiError};
use crate::ui::Ui;
use crate::widget::Kind;

/// The most at once, and the longest in characters. Each is blended onto every picture.
const MOST: usize = 100;
const LONGEST: usize = 100;

/// A little less than white, on a ground that is mostly dark: to be read on any picture, and not to be looked at first. On white this is still
/// 4.5 to 1.
const INK: Color = Color::rgb(0xe0, 0xe0, 0xdc);
const GROUND: u8 = 0xa0;

/// Beside the text.
const PADDING: i32 = 3;

/// A short text that belongs to a place on a surface: "440 Hz".
#[derive(Clone, PartialEq)]
pub struct SurfaceLabel {
    text: Arc<str>,
    at: (f64, f64),
    pivot: (f64, f64),
}

impl fmt::Debug for SurfaceLabel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurfaceLabel").field("at", &self.at).finish_non_exhaustive()
    }
}

impl SurfaceLabel {
    /// The place is a part of the surface's width and of its height, each from 0 to 1: it stays right in any window. The middle of the text goes there,
    /// unless `pivot` says otherwise. One line, of which 100 characters are shown.
    #[must_use]
    pub fn new(text: &str, across: f64, down: f64) -> Self {
        let clean = |c: char| if c.is_control() { ' ' } else { c };
        let text: String = text.chars().take(LONGEST).map(clean).collect();
        Self { text: text.trim().into(), at: (across, down), pivot: (0.5, 0.5) }
    }

    /// Which point of the text goes to its place, as parts of the text's own size: 0 and 0 is its top left corner, 1 and 0.5 the middle of its right side. A
    /// text at the right edge has 1 and 0.5, to be all on the surface.
    #[must_use]
    pub const fn pivot(mut self, across: f64, down: f64) -> Self {
        self.pivot = (across, down);
        self
    }

    /// Where it goes on a surface, if it is of this size.
    fn place(&self, surface: Rect, size: Size) -> Rect {
        let along = |start: i32, room: i32, at: f64, length: i32, pivot: f64| {
            let to = at * f64::from(room) - pivot * f64::from(length);
            start.saturating_add(whole(to))
        };
        let x = along(surface.x(), surface.w(), self.at.0, size.w(), self.pivot.0);
        let y = along(surface.y(), surface.h(), self.at.1, size.h(), self.pivot.1);
        Rect::new(x, y, size.w(), size.h())
    }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "clamped to what has room; NaN becomes 0"
)]
fn whole(n: f64) -> i32 {
    n.round().clamp(-1e9, 1e9) as i32
}

/// The picture of a text, wherever it goes.
struct Made {
    text: Arc<str>,
    letters: Letters,
}

/// Those of one surface.
#[derive(Default)]
pub(crate) struct Labels {
    asked: Vec<SurfaceLabel>,
    made: Vec<Made>,
    /// What the pictures were made for, and where they were placed.
    generation: u64,
    surface: Rect,
    placed: Vec<Letters>,
}

impl Labels {
    /// Those that have room, for the display.
    pub(crate) fn letters(&self) -> impl Iterator<Item = Letters> {
        self.placed.iter().cloned()
    }

    fn set(&mut self, labels: Vec<SurfaceLabel>, fonts: &mut Fonts) {
        if self.asked != labels {
            self.asked = labels;
            self.arrange(fonts);
        }
    }

    /// Places them on a surface that is there now, if that or the fonts are others.
    fn settle(&mut self, surface: Rect, fonts: &mut Fonts) {
        if (self.surface, self.generation) != (surface, fonts.generation) {
            self.surface = surface;
            self.arrange(fonts);
        }
    }

    fn arrange(&mut self, fonts: &mut Fonts) {
        let mut old = std::mem::take(&mut self.made);
        if self.generation != fonts.generation {
            old.clear();
            self.generation = fonts.generation;
        }
        self.placed.clear();
        for label in &self.asked {
            // A text that was there is the same picture, which the server has already.
            let made = match old.iter().position(|made| made.text == label.text) {
                Some(at) => Some(old.swap_remove(at)),
                None => draw(&label.text, fonts)
                    .map(|letters| Made { text: Arc::clone(&label.text), letters }),
            };
            let Some(made) = made else {
                continue;
            };
            let place = label.place(self.surface, made.letters.place().size());
            // The first come have the room, and none is cut.
            let is_whole = place.intersect(self.surface) == place;
            let has_room =
                self.placed.iter().all(|other| other.place().intersect(place).is_empty());
            if is_whole && has_room {
                self.placed.push(made.letters.at(Point::new(place.x(), place.y())));
            }
            self.made.push(made);
        }
    }
}

/// A text on its ground. None if there is nothing to be seen, or no memory for it.
fn draw(text: &str, fonts: &mut Fonts) -> Option<Letters> {
    if text.is_empty() {
        return None;
    }
    let font = &mut fonts.regular;
    let size =
        Size::new(font.width(text).saturating_add(PADDING.saturating_mul(2)), font.line_height());
    // On black there is only the letters' light, and on white what they cover is missing.
    let mut on = |ground: Color| {
        let mut canvas = Canvas::new(size).ok()?;
        canvas.fill(Rect::of(size), ground);
        font.draw(&mut canvas, PADDING, 0, text, INK);
        Some(canvas)
    };
    let (dark, light) = (on(Color::rgb(0, 0, 0))?, on(Color::rgb(0xff, 0xff, 0xff))?);
    let pixels =
        |canvas: &Canvas| -> Vec<Clear> { canvas.rows(Rect::of(size)).as_chunks::<4>().0.to_vec() };
    let letters = uncovered(&pixels(&dark), &pixels(&light));
    let pixels: Vec<Clear> =
        letters.into_iter().map(|letter| over_outline(letter, GROUND)).collect();
    Letters::new(Rect::of(size), &pixels).ok()
}

/// Labels.
impl<M: Clone + 'static> Ui<M> {
    /// Shows these over a surface from now on, and no others: the numbers of a scale, for a picture whose maker has no fonts. They are in the user's font,
    /// small and dim, below the controls and the subtitles, and take nothing from the pointer. Their places follow the size of the surface.
    ///
    /// One that would lie over another, or not all on the surface, is left out: the first in the list have the first claim. More than 100 are never shown.
    ///
    /// # Errors
    /// When the surface was removed.
    pub fn set_labels(
        &mut self,
        id: Id<Surface<M>>,
        mut labels: Vec<SurfaceLabel>,
    ) -> Result<(), UiError> {
        let Some(Node { kind: Kind::Surface(surface), .. }) = self.tree.get_mut(id.raw) else {
            return Err(UiError::Gone);
        };
        labels.truncate(MOST);
        surface.labels.set(labels, &mut self.fonts.get());
        Ok(())
    }

    /// After a layout: moves them to where they belong now.
    pub(crate) fn settle_labels(&mut self) {
        let Some(raw) = self.surface() else {
            return;
        };
        let window = Rect::of(self.size);
        if let Some(Node { kind: Kind::Surface(surface), rect, .. }) = self.tree.get_mut(raw) {
            surface.labels.settle(rect.intersect(window), &mut self.fonts.get());
        }
    }
}
