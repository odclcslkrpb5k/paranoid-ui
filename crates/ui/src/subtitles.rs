//! Subtitles over a film: light letters with a dark outline, and nothing else around them.
//!
//! They are drawn once for each text, into a picture of their own, and the X server blends that onto each picture of the film.
//! Before this they were cut out of the film in their shape, with nothing to blend. That took 83 ms a picture on a real
//! graphics card (2026-12-27): a server sends a picture to the card once for each rectangle that is left of it.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::thread;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_ui_text::{Align, Family, Layout, RichText, TextFace, TextSize};
use paranoid_ui_x11::Letters;

use crate::fonts::Fonts;
use crate::surface::Surface;
use crate::tree::{Id, Node, UiError};
use crate::ui::Ui;
use crate::widget::Kind;

/// The text comes from the film, and so from a stranger. What is beyond these is left out: so many characters of one
/// subtitle, and so many subtitles at the top and at the bottom.
const MAX_CHARS: usize = 1000;
const MAX_CUES: usize = 8;

/// The height of the letters is this part of the film's, and in a narrow window this part of its width.
const OF_HEIGHT: i32 = 20;
const OF_WIDTH: i32 = 30;

/// But no smaller than can be read, and no larger than text can be.
const SMALLEST: i32 = 14;
const LARGEST: i32 = 200;

/// The outline is this part of the letters' height, and at least so thick.
const OF_LETTERS: i32 = 16;
const THINNEST: i32 = 2;

/// How far the soft rim of the outline goes beyond it.
const SOFT: i32 = 1;

/// Nearly white, and nearly black: pure ones look as if they were lamps on most screens.
const LETTERS: Color = Color::rgb(0xf4, 0xf4, 0xf0);
const DARK: u8 = 0x08;

/// What is up at the top or the bottom of a film: one text, whose line breaks stay. A line that is too wide is broken too.
#[derive(Clone, PartialEq, Eq)]
pub struct Subtitle {
    text: Arc<str>,
    is_italic: bool,
    color: Color,
}

impl fmt::Debug for Subtitle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Subtitle").field("length", &self.text.len()).finish_non_exhaustive()
    }
}

impl Subtitle {
    /// Of more than 1,000 characters the rest is left out.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let end = text.char_indices().nth(MAX_CHARS).map_or(text.len(), |(at, _)| at);
        let text = text.get(..end).unwrap_or_default().trim_end();
        Self { text: text.into(), is_italic: false, color: LETTERS }
    }

    #[must_use]
    pub const fn italic(mut self) -> Self {
        self.is_italic = true;
        self
    }

    /// The outline stays dark, so it should be a light one.
    #[must_use]
    pub const fn color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

/// Where they go, and what they look like.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// The part of the film that no controls lie over.
    pub(crate) free: Rect,
    /// The height and width of all of it.
    pub(crate) film: Size,
    /// Which fonts.
    pub(crate) generation: u64,
}

impl Place {
    fn letters(&self) -> i32 {
        let part = |whole: i32, of: i32| whole.checked_div(of).unwrap_or(0);
        let size = part(self.film.h(), OF_HEIGHT).min(part(self.film.w(), OF_WIDTH));
        size.clamp(SMALLEST, LARGEST)
    }
}

/// One of them with its lines, and where they are.
struct Block {
    layout: Layout,
    at: Point,
    /// All that may be drawn on for it.
    around: Rect,
}

/// Those of one film.
#[derive(Default)]
pub(crate) struct Subtitles {
    top: Vec<Subtitle>,
    bottom: Vec<Subtitle>,
    place: Place,
    letters: Vec<Letters>,
}

impl Subtitles {
    pub(crate) fn letters(&self) -> Vec<Letters> {
        self.letters.clone()
    }

    /// Sets them for a place, if that is another.
    pub(crate) fn settle(&mut self, place: Place, fonts: &mut Fonts) {
        let is_other = place != self.place;
        self.place = place;
        if is_other && !(self.top.is_empty() && self.bottom.is_empty()) {
            self.set(fonts);
        }
    }

    fn set(&mut self, fonts: &mut Fonts) {
        let Place { free, .. } = self.place;
        let apart = self.place.letters() / 2;
        // Those at the bottom have the first claim on the room, the lowest before all.
        let mut end = free.bottom().saturating_sub(apart);
        let (mut bottom, mut top) = (Vec::new(), Vec::new());
        for cue in self.bottom.iter().rev() {
            if let Some(layout) = lay_out(cue, self.place, fonts) {
                let y = end.saturating_sub(layout.size().h());
                bottom.push(block(layout, y.max(free.y()), end, self.place));
                end = y;
            }
        }
        let mut start = free.y().saturating_add(apart);
        for cue in &self.top {
            if let Some(layout) = lay_out(cue, self.place, fonts) {
                let height = layout.size().h();
                top.push(block(layout, start, end, self.place));
                start = start.saturating_add(height);
            }
        }
        let thick = (self.place.letters() / OF_LETTERS).max(THINNEST);
        let sides = [top, bottom];
        let draw = |side| draw(side, thick, free, fonts);
        self.letters = sides.iter().map(Vec::as_slice).filter_map(draw).collect();
    }
}

/// The room for lines, within that of the film.
fn width(place: Place) -> i32 {
    (place.free.w() / 10).saturating_mul(9).max(1)
}

fn lay_out(cue: &Subtitle, place: Place, fonts: &mut Fonts) -> Option<Layout> {
    let is_shown = !cue.text.trim().is_empty() && !place.free.is_empty();
    let size = TextSize::pixels(u16::try_from(place.letters()).unwrap_or(1));
    let face = TextFace { family: Family::Interface, bold: false, italic: cue.is_italic, size };
    let text = RichText::new(Arc::clone(&cue.text), face, cue.color).align(Align::Center);
    is_shown.then(|| fonts.typesetter.lay_out(&text, Some(width(place))))
}

/// A text with its top at `y`, in the room that ends at `end`.
fn block(layout: Layout, y: i32, end: i32, place: Place) -> Block {
    let free = place.free;
    let room = Rect::new(free.x(), free.y(), free.w(), end.saturating_sub(free.y()).max(0));
    let lines = Rect::new(free.center(layout.size().w()), y, layout.size().w(), layout.size().h());
    // Letters may lean out of their lines, and have an outline.
    let around = lines.inset((place.letters() / 3).saturating_neg()).intersect(room);
    Block { layout, at: Point::new(free.center(width(place)), y), around }
}

/// Pixels of blue, green, red and how opaque they are, by which the others are weakened already.
pub(crate) type Clear = [u8; 4];

/// Draws texts with their outline into one picture, within the free part of the film. None if there is nothing to be seen, or no memory for it.
fn draw(blocks: &[Block], thick: i32, free: Rect, fonts: &mut Fonts) -> Option<Letters> {
    let texts = blocks.iter().fold(Rect::default(), |all, block| all.union(block.around));
    // The lowest line ends where its letters do, and their outline with its soft rim goes on.
    let rim = thick.saturating_add(SOFT);
    let place =
        if texts.is_empty() { texts } else { texts.inset(rim.saturating_neg()).intersect(free) };
    // On black there is only the letters' light, and on white what they cover is missing.
    let mut on = |ground: Color| {
        let mut canvas = Canvas::new(place.size()).ok().filter(|_| !place.is_empty())?;
        canvas.fill(Rect::of(place.size()), ground);
        for block in blocks {
            let part = block.around.moved(place.x().saturating_neg(), place.y().saturating_neg());
            let at = Point::new(
                block.at.x.saturating_sub(place.x()),
                block.at.y.saturating_sub(place.y()),
            );
            canvas.clipped(part, |canvas| fonts.typesetter.draw(canvas, at, &block.layout));
        }
        Some(canvas)
    };
    let (dark, light) = (on(Color::rgb(0, 0, 0))?, on(Color::rgb(0xff, 0xff, 0xff))?);
    Letters::new(place, &outlined(&dark, &light, thick)).ok()
}

/// So many places of a row are looked at together: in most there is nothing.
const MANY: usize = 16;

/// From one place to before another, along a row.
type Span = (i32, i32);

/// The same texts on black and on white, put together with an outline.
fn outlined(dark: &Canvas, light: &Canvas, thick: i32) -> Vec<Clear> {
    let size = dark.size();
    let width = usize::try_from(size.w()).unwrap_or(0).max(1);
    let height = usize::try_from(size.h()).unwrap_or(0);
    let dark = dark.rows(Rect::of(size)).as_chunks::<4>().0;
    let light = light.rows(Rect::of(size)).as_chunks::<4>().0;
    let covered = shared(size, height, &|part| {
        let rows = dark.chunks_exact(width).zip(light.chunks_exact(width));
        rows.skip(part.start).take(part.len()).map(|(dark, light)| uncovered(dark, light)).collect()
    });
    let spans: Vec<Vec<Span>> = covered.iter().map(|row| drawn(row)).collect();
    let near = shared(size, height, &|part| grown(&spans, part, size.w(), thick));
    let rows = shared(size, height, &|part| {
        let row = |y: usize| {
            let letters = covered.get(y).map_or(&[][..], |row| row);
            let mut around = near.iter().take(y.saturating_add(2)).skip(y.saturating_sub(1));
            if around.all(Vec::is_empty) {
                return vec![[0; 4]; letters.len()];
            }
            let edge = softened(&near, y, width);
            letters.iter().zip(edge).map(|(letter, edge)| over_outline(*letter, edge)).collect()
        };
        part.map(row).collect::<Vec<Vec<Clear>>>()
    });
    rows.concat()
}

/// A row of letters freed of the black and the white behind them.
pub(crate) fn uncovered(dark: &[Clear], light: &[Clear]) -> Vec<Clear> {
    /// So many pixels with nothing on them, as canvases have them.
    const BLACK: [Clear; MANY] = [[0, 0, 0, 0]; MANY];
    const WHITE: [Clear; MANY] = [[0xff, 0xff, 0xff, 0]; MANY];
    let mut row = Vec::with_capacity(dark.len());
    for (dark, light) in dark.chunks(MANY).zip(light.chunks(MANY)) {
        if dark == BLACK && light == WHITE {
            row.extend(BLACK);
        } else {
            row.extend(dark.iter().zip(light).map(|(dark, light)| covering(*dark, *light)));
        }
    }
    row
}

/// A share of a whole, both of 255.
pub(crate) fn share(of: u8, whole: u8) -> u8 {
    let product = u16::from(of).saturating_mul(whole.into()).saturating_add(127) / 255;
    u8::try_from(product).unwrap_or(u8::MAX)
}

/// What is drawn on black and on white, freed of both.
fn covering([blue, green, red, _]: Clear, light: Clear) -> Clear {
    let [through_blue, through_green, through_red, _] = light;
    // White comes through where nothing covers it. Of the three colours all say the same, but for rounding.
    let through = through_blue
        .saturating_sub(blue)
        .min(through_green.saturating_sub(green))
        .min(through_red.saturating_sub(red));
    [blue, green, red, 0xff_u8.saturating_sub(through)]
}

/// A letter's pixel with the outline behind it.
pub(crate) fn over_outline([blue, green, red, letter]: Clear, edge: u8) -> Clear {
    if letter == 0xff || edge == 0 {
        return [blue, green, red, letter];
    }
    let behind = share(edge, 0xff_u8.saturating_sub(letter));
    let dark = share(DARK, behind);
    [
        blue.saturating_add(dark),
        green.saturating_add(dark),
        red.saturating_add(dark),
        letter.saturating_add(behind),
    ]
}

/// Where a letter is in a row.
fn drawn(row: &[Clear]) -> Vec<Span> {
    /// The palest edge of a letter that has an outline, out of 255.
    const FAINT: u8 = 48;
    let mut spans: Vec<Span> = Vec::new();
    // Where the span began that goes on, if one does.
    let mut start: Option<i32> = None;
    let mut end = 0_i32;
    for (x, &[.., opaque]) in (0..).zip(row) {
        match (start, opaque >= FAINT) {
            (None, true) => start = Some(x),
            (Some(from), false) => {
                spans.push((from, x));
                start = None;
            }
            (None, false) | (Some(_), true) => {}
        }
        end = x.saturating_add(1);
    }
    spans.extend(start.map(|from| (from, end)));
    spans
}

/// How dark the outline is in each pixel of a row: at its rim it is the mean of the pixels around.
fn softened(near: &[Vec<Span>], y: usize, width: usize) -> Vec<u8> {
    // How many of the three rows go in at a place, less those that go out: each counts for itself and both neighbours.
    let mut turns = vec![0_i32; width.saturating_add(2)];
    let mut turn = |place: i32, by: i32| {
        let place = usize::try_from(place).unwrap_or(0).min(width);
        if let Some(turn) = turns.get_mut(place) {
            *turn = turn.saturating_add(by);
        }
    };
    let first = y.saturating_sub(1);
    for &(from, to) in near.iter().take(y.saturating_add(2)).skip(first).flatten() {
        for aside in -1..=1 {
            turn(from.saturating_add(aside), 1);
            turn(to.saturating_add(aside), -1);
        }
    }
    let mut count = 0_i32;
    let level = |turn: &i32| {
        count = count.saturating_add(*turn);
        // Nine pixels: the mean of them is that of what is there.
        u8::try_from(count.clamp(0, 9).saturating_mul(255) / 9).unwrap_or(u8::MAX)
    };
    turns.iter().take(width).map(level).collect()
}

/// Works out every row of a picture of this size, a large one on several threads: at 60 pictures a second a program has 16 ms
/// for all it does.
pub(crate) fn shared<T: Send>(
    size: Size,
    rows: usize,
    work: &(impl Fn(Range<usize>) -> Vec<Vec<T>> + Sync),
) -> Vec<Vec<T>> {
    /// Pixels that are not worth another thread, and how many threads there are at most.
    const FEW: i32 = 1 << 17;
    const THREADS: usize = 4;
    let threads = usize::try_from(size.w().saturating_mul(size.h()) / FEW).unwrap_or(0);
    let threads = threads.clamp(1, THREADS);
    if threads == 1 {
        return work(0..rows);
    }
    let each = rows.div_ceil(threads).max(1);
    let parts = (0..rows).step_by(each).map(|from| from..from.saturating_add(each).min(rows));
    thread::scope(|scope| {
        let start = |part: Range<usize>| {
            let own = part.clone();
            let started = thread::Builder::new().spawn_scoped(scope, move || work(own));
            (part, started.ok())
        };
        let running: Vec<_> = parts.map(start).collect();
        let done = running.into_iter().flat_map(|(part, started)| {
            // One that could not start, or ended badly, is done here.
            started.and_then(|started| started.join().ok()).unwrap_or_else(|| work(part))
        });
        done.collect()
    })
}

/// The spans of some rows with an outline around them that is so thick.
fn grown(rows: &[Vec<Span>], part: Range<usize>, width: i32, thick: i32) -> Vec<Vec<Span>> {
    let reach = usize::try_from(thick).unwrap_or(0);
    let across = usize::try_from(width).unwrap_or(0);
    // How many spans begin at each place, less those that end there.
    let mut turns = vec![0_i32; across.saturating_add(1)];
    let near = |y: usize| {
        let first = y.saturating_sub(reach);
        for (from_row, spans) in rows.iter().enumerate().skip(first) {
            let down = from_row.abs_diff(y);
            if down > reach {
                break;
            }
            // How far it reaches to the sides, so many rows from what it goes round.
            let far = reach.saturating_mul(reach).saturating_add(reach);
            let aside = far.saturating_sub(down.saturating_mul(down)).isqrt();
            let aside = i32::try_from(aside).unwrap_or(0);
            for &(from, to) in spans {
                let from = from.saturating_sub(aside).max(0);
                let to = to.saturating_add(aside).min(width);
                for (place, by) in [(from, 1), (to, -1)] {
                    let turn = usize::try_from(place).ok().and_then(|place| turns.get_mut(place));
                    if let Some(turn) = turn {
                        *turn = turn.saturating_add(by);
                    }
                }
            }
        }
        let (mut spans, mut depth, mut start) = (Vec::new(), 0_i32, 0);
        for (at, some) in (0..).step_by(MANY).zip(turns.chunks_mut(MANY)) {
            if some.iter().all(|&turn| turn == 0) {
                continue;
            }
            for (x, turn) in (at..).zip(some) {
                let turn = std::mem::take(turn);
                if turn == 0 {
                    continue;
                }
                let before = depth;
                depth = depth.saturating_add(turn);
                if before == 0 {
                    start = x;
                } else if depth == 0 {
                    spans.push((start, x));
                }
            }
        }
        spans
    };
    part.map(near).collect()
}

/// Subtitles.
impl<M: Clone + 'static> Ui<M> {
    /// Shows these over a film from now on, and no others: some at its top, and some at its bottom, each list from the top
    /// down. They are as large as the film is high, centred, and take nothing from the pointer. Those at the bottom are
    /// above the controls that lie over the film, and move when these come and go.
    ///
    /// The text may be anything. Of more than eight at the top or the bottom the rest is left out, and so is what has no
    /// room.
    ///
    /// # Errors
    /// When the surface was removed.
    pub fn set_subtitles(
        &mut self,
        id: Id<Surface<M>>,
        top: Vec<Subtitle>,
        bottom: Vec<Subtitle>,
    ) -> Result<(), UiError> {
        let Some(Node { kind: Kind::Surface(surface), .. }) = self.tree.get_mut(id.raw) else {
            return Err(UiError::Gone);
        };
        let few = |mut cues: Vec<Subtitle>| {
            cues.truncate(MAX_CUES);
            cues
        };
        let (top, bottom) = (few(top), few(bottom));
        let subtitles = &mut surface.subtitles;
        if (&subtitles.top, &subtitles.bottom) != (&top, &bottom) {
            (subtitles.top, subtitles.bottom) = (top, bottom);
            subtitles.set(&mut self.fonts.get());
        }
        Ok(())
    }

    /// After a layout: moves them to where they belong now.
    pub(crate) fn settle_subtitles(&mut self) {
        let Some(raw) = self.surface() else {
            return;
        };
        let Some(Node { kind: Kind::Surface(_), rect, children, .. }) = self.tree.get(raw) else {
            return;
        };
        let film = rect.intersect(Rect::of(self.size));
        let nodes = children.iter().filter_map(|&child| self.tree.get(child));
        let controls = nodes.filter(|node| node.visible).map(|node| node.rect.y());
        let floor = controls.min().unwrap_or(film.bottom()).max(film.y()).min(film.bottom());
        let free = Rect::new(film.x(), film.y(), film.w(), floor.saturating_sub(film.y()));
        let mut fonts = self.fonts.get();
        let place = Place { free, film: film.size(), generation: fonts.generation };
        if let Some(Node { kind: Kind::Surface(surface), .. }) = self.tree.get_mut(raw) {
            surface.subtitles.settle(place, &mut fonts);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        /// The outline is dark where a letter is near, and nothing is where none is.
        #[test]
        fn an_outline_is_as_thick_as_it_should_be(
            dots in prop::collection::vec((0..30_i32, 0..20_i32), 0..12),
            thick in 2..5_i32,
        ) {
            let size = Size::new(30, 20);
            let on = |ground: Color| {
                let mut canvas = Canvas::new(size).unwrap();
                canvas.fill(Rect::of(size), ground);
                for &(x, y) in &dots {
                    canvas.fill(Rect::new(x, y, 1, 1), LETTERS);
                }
                canvas
            };
            let pixels = outlined(&on(Color::rgb(0, 0, 0)), &on(Color::rgb(255, 255, 255)), thick);
            prop_assert_eq!(pixels.len(), 600);
            let all = (0..20).flat_map(|y| (0..30).map(move |x| (x, y)));
            for ((x, y), [_, green, _, opaque]) in all.zip(pixels) {
                let far = |dot: &(i32, i32)| dot.0.abs_diff(x).pow(2).saturating_add(dot.1.abs_diff(y).pow(2));
                let nearest = dots.iter().map(far).min();
                let is_inside = (1..29).contains(&x) && (1..19).contains(&y);
                let thick = thick.unsigned_abs();
                if dots.contains(&(x, y)) {
                    prop_assert!(opaque == 255 && green == 0xf4, "a letter at {x}, {y}");
                } else if is_inside && nearest.is_some_and(|far| far <= thick.saturating_sub(1).pow(2)) {
                    prop_assert!(opaque > 200 && green <= DARK, "{opaque} at {x}, {y}");
                } else if nearest.is_none_or(|far| far > thick.saturating_add(3).pow(2)) {
                    prop_assert_eq!(opaque, 0, "at {}, {}", x, y);
                }
                prop_assert!(green <= opaque, "weakened by how opaque it is");
            }
        }
    }

    #[test]
    fn several_threads_find_the_same_as_one() {
        let rows = |part: Range<usize>| part.map(|row| vec![row; 3]).collect::<Vec<_>>();
        for count in [0, 1, 7, 600] {
            assert_eq!(shared(Size::new(4000, 600), count, &rows), rows(0..count));
        }
    }
}
