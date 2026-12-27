//! Subtitles over a film: light letters with a dark outline, and nothing else around them.
//!
//! The letters are cut out of the film in their exact shape. So a picture costs what it does without them, and only another
//! text costs anything. It also means that nothing is blended with the film: the outline is opaque, and its outer edge is not
//! smooth.

use std::fmt;
use std::ops::Range;
use std::sync::Arc;
use std::thread;

use paranoid_ui_base::{Canvas, Color, Point, Rect, Size};
use paranoid_ui_text::{Align, Family, Layout, RichText, TextFace, TextSize};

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

/// The outline is this part of the letters' height, and at least so thick: thinner, it does not hide that it has edges.
const OF_LETTERS: i32 = 16;
const THINNEST: i32 = 2;

/// The most rectangles that the letters of one subtitle are cut out by. Two long lines on the largest screens take 5,000.
/// Beyond this the shape is made coarser.
const MAX_PARTS: usize = 8000;

/// Nearly white, and nearly black: pure ones look as if they were lamps on most screens.
const LETTERS: Color = Color::rgb(0xf4, 0xf4, 0xf0);
const OUTLINE: Color = Color::rgb(0x08, 0x08, 0x08);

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

/// One of them, ready to be drawn.
struct Block {
    layout: Layout,
    at: Point,
    /// The letters with their outline.
    parts: Vec<Rect>,
}

/// Those of one film.
#[derive(Default)]
pub(crate) struct Subtitles {
    top: Vec<Subtitle>,
    bottom: Vec<Subtitle>,
    place: Place,
    blocks: Vec<Block>,
    letters: Arc<[Rect]>,
}

impl Subtitles {
    pub(crate) fn letters(&self) -> Arc<[Rect]> {
        Arc::clone(&self.letters)
    }

    /// Where they are: all of it changes if any does.
    fn bounds(&self) -> Rect {
        self.letters.iter().fold(Rect::default(), |all, &part| all.union(part))
    }

    /// Sets them for a place, if that is another, and says what is to be drawn again.
    pub(crate) fn settle(&mut self, place: Place, fonts: &mut Fonts) -> Rect {
        if place == self.place || self.top.is_empty() && self.bottom.is_empty() {
            self.place = place;
            return Rect::default();
        }
        self.place = place;
        self.set(fonts)
    }

    fn set(&mut self, fonts: &mut Fonts) -> Rect {
        let before = self.bounds();
        self.blocks.clear();
        let Place { free, .. } = self.place;
        let apart = self.place.letters() / 2;
        // Those at the bottom have the first claim on the room, the lowest before all.
        let mut end = free.bottom().saturating_sub(apart);
        for cue in self.bottom.iter().rev() {
            let Some(layout) = lay_out(cue, self.place, fonts) else {
                continue;
            };
            let y = end.saturating_sub(layout.size().h());
            let room = Rect::new(free.x(), free.y(), free.w(), end.saturating_sub(free.y()));
            self.blocks.extend(block(layout, y.max(free.y()), room, self.place, fonts));
            end = y;
        }
        let mut start = free.y().saturating_add(apart);
        for cue in &self.top {
            let Some(layout) = lay_out(cue, self.place, fonts) else {
                continue;
            };
            let height = layout.size().h();
            let room = Rect::new(free.x(), free.y(), free.w(), end.saturating_sub(free.y()));
            self.blocks.extend(block(layout, start, room, self.place, fonts));
            start = start.saturating_add(height);
        }
        self.letters = self.blocks.iter().flat_map(|block| &block.parts).copied().collect();
        before.union(self.bounds())
    }

    pub(crate) fn paint(&self, canvas: &mut Canvas, fonts: &mut Fonts) {
        let clip = canvas.clip();
        for block in &self.blocks {
            let bounds = block.parts.iter().fold(Rect::default(), |all, &part| all.union(part));
            if bounds.intersect(clip).is_empty() {
                continue;
            }
            for &part in &block.parts {
                canvas.fill(part, OUTLINE);
            }
            canvas.clipped(bounds, |canvas| {
                fonts.typesetter.draw(canvas, block.at, &block.layout);
            });
        }
    }
}

/// The room for lines, within that of the film.
fn width(place: Place) -> i32 {
    (place.free.w() / 10).saturating_mul(9).max(1)
}

fn rich(cue: &Subtitle, size: i32, color: Color) -> RichText {
    let size = TextSize::pixels(u16::try_from(size).unwrap_or(1));
    let face = TextFace { family: Family::Interface, bold: false, italic: cue.is_italic, size };
    RichText::new(Arc::clone(&cue.text), face, color).align(Align::Center)
}

fn lay_out(cue: &Subtitle, place: Place, fonts: &mut Fonts) -> Option<Layout> {
    let is_shown = !cue.text.trim().is_empty() && !place.free.is_empty();
    let text = rich(cue, place.letters(), cue.color);
    is_shown.then(|| fonts.typesetter.lay_out(&text, Some(width(place))))
}

/// Finds the shape of a text whose top is at `y`: what of it is in `room`. None if that is nothing.
fn block(layout: Layout, y: i32, room: Rect, place: Place, fonts: &mut Fonts) -> Option<Block> {
    let around = place.letters();
    let at = Point::new(room.center(width(place)), y);
    // Letters may lean out of their lines.
    let lines = Rect::new(room.center(layout.size().w()), y, layout.size().w(), layout.size().h());
    let whole = lines.inset((around / 3).saturating_neg());
    let seen = whole.intersect(room);
    let mut canvas = Canvas::new(seen.size()).ok().filter(|_| !seen.is_empty())?;
    // A colour that no letter has, to see where something was drawn.
    canvas.fill(Rect::of(seen.size()), NOTHING);
    let from = Point::new(at.x.saturating_sub(seen.x()), at.y.saturating_sub(seen.y()));
    fonts.typesetter.draw(&mut canvas, from, &layout);
    let thick = (around / OF_LETTERS).max(THINNEST);
    let parts = shape(&canvas, thick);
    let parts: Vec<Rect> = parts.into_iter().map(|part| part.moved(seen.x(), seen.y())).collect();
    (!parts.is_empty()).then_some(Block { layout, at, parts })
}

/// Behind the letters while their shape is looked for.
const NOTHING: Color = Color::rgb(0xff, 0x00, 0xff);

/// So many pixels of a row are looked at together: in most there is nothing.
const MANY: usize = 16;

/// From one place to before another, along a row.
type Span = (i32, i32);

/// Everything that is drawn on a canvas, and what is as near to that as the outline is thick.
fn shape(canvas: &Canvas, thick: i32) -> Vec<Rect> {
    let near = grown(&drawn(canvas), canvas.size(), thick);
    let mut step = 1;
    loop {
        let parts = bands(&near, step);
        // One of all rows is no more than half as many as there are pixels in a row.
        if parts.len() <= MAX_PARTS || step >= near.len() {
            return parts;
        }
        step = step.saturating_mul(2);
    }
}

/// Works out every row of a canvas of this size, a large one on several threads: at 60 pictures a second a program has 16 ms
/// for all it does.
fn shared(
    size: Size,
    rows: usize,
    work: &(impl Fn(Range<usize>) -> Vec<Vec<Span>> + Sync),
) -> Vec<Vec<Span>> {
    /// Pixels that are not worth another thread, and how many threads there are at most.
    const FEW: i32 = 1 << 18;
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

/// The spans of each row with an outline around them that is so thick.
fn grown(rows: &[Vec<Span>], size: Size, thick: i32) -> Vec<Vec<Span>> {
    let count = rows.len();
    shared(size, count, &|part| grown_part(rows, part, size.w(), thick))
}

/// The same for some of the rows.
fn grown_part(rows: &[Vec<Span>], part: Range<usize>, width: i32, thick: i32) -> Vec<Vec<Span>> {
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

/// Where something is drawn in each row.
fn drawn(canvas: &Canvas) -> Vec<Vec<Span>> {
    let size = canvas.size();
    let all = canvas.rows(Rect::of(size)).as_chunks::<4>().0;
    let width = usize::try_from(size.w()).unwrap_or(0).max(1);
    let spans = |row: &[[u8; 4]]| {
        let mut spans: Vec<Span> = Vec::new();
        // Where the span began that goes on, if one does.
        let mut start: Option<i32> = None;
        for (at, pixels) in (0..).step_by(MANY).zip(row.chunks(MANY)) {
            let is_same = |pixel: &[u8; 4]| is_drawn(*pixel) == start.is_some();
            if pixels.iter().fold(true, |all, pixel| all & is_same(pixel)) {
                continue;
            }
            for (x, pixel) in (at..).zip(pixels) {
                match (start, is_drawn(*pixel)) {
                    (None, true) => start = Some(x),
                    (Some(from), false) => {
                        spans.push((from, x));
                        start = None;
                    }
                    (None, false) | (Some(_), true) => {}
                }
            }
        }
        spans.extend(start.map(|from| (from, size.w())));
        spans
    };
    let rows = |part: Range<usize>| {
        all.chunks_exact(width).skip(part.start).take(part.len()).map(spans).collect()
    };
    shared(size, usize::try_from(size.h()).unwrap_or(0), &rows)
}

/// Whether there is more of a letter in a pixel, given as blue, green and red, than of `NOTHING`.
const fn is_drawn([blue, green, red, _]: [u8; 4]) -> bool {
    /// The palest edge of a letter that counts, out of 255: what is fainter is within the outline of the rest.
    const FAINT: u8 = 48;
    green >= FAINT || blue <= 0xff - FAINT || red <= 0xff - FAINT
}

/// Puts spans in order, and those together that meet.
fn join(spans: &mut Vec<Span>) {
    spans.sort_unstable();
    let mut joined: Vec<Span> = Vec::with_capacity(spans.len());
    for &(from, to) in spans.iter() {
        match joined.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => joined.push((from, to)),
        }
    }
    *spans = joined;
}

/// Rectangles for these rows, so many rows high at least. Rows that are alike share theirs.
fn bands(rows: &[Vec<Span>], step: usize) -> Vec<Rect> {
    let height = i32::try_from(step).unwrap_or(i32::MAX);
    let last = i32::try_from(rows.len()).unwrap_or(i32::MAX);
    let mut parts: Vec<Rect> = Vec::new();
    // Where the rectangles of the row before begin, and what they span.
    let (mut open, mut before): (usize, Vec<Span>) = (0, Vec::new());
    let mut y = 0_i32;
    for band in rows.chunks(step.max(1)) {
        let mut spans: Vec<Span> = band.iter().flatten().copied().collect();
        join(&mut spans);
        let end = y.saturating_add(height).min(last);
        if spans == before {
            for part in parts.iter_mut().skip(open) {
                *part = Rect::new(part.x(), part.y(), part.w(), end.saturating_sub(part.y()));
            }
        } else {
            open = parts.len();
            let part = |&(from, to): &Span| {
                Rect::new(from, y, to.saturating_sub(from), end.saturating_sub(y))
            };
            parts.extend(spans.iter().map(part));
            before = spans;
        }
        y = end;
    }
    parts
}

/// Subtitles.
impl<M: Clone + 'static> Ui<M> {
    /// Shows these over a film from now on, and no others: some at its top, and some at its bottom, each list from the top
    /// down. They are as large as the film is high, centred, and take nothing from the pointer. Those at the bottom are
    /// above the controls that lie over the film, and move when these come and go.
    ///
    /// The text may be anything. Of more than eight at the top or the bottom the rest is left out, and so is what has no
    /// room. Letters go from left to right, as everywhere here: Arabic and Hebrew cannot be read.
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
            let damage = subtitles.set(&mut self.fonts.get());
            self.damage = self.damage.union(damage);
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
            let damage = surface.subtitles.settle(place, &mut fonts);
            self.damage = self.damage.union(damage);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        /// Coarser shapes hold all of the finer ones, and at the finest nothing else.
        #[test]
        fn a_shape_is_what_was_drawn_and_what_is_near(
            dots in prop::collection::vec((0..30_i32, 0..20_i32), 0..12),
            thick in 2..5_i32,
            step in 1..9_usize,
        ) {
            let mut canvas = Canvas::new(Size::new(30, 20)).unwrap();
            canvas.fill(Rect::new(0, 0, 30, 20), NOTHING);
            for &(x, y) in &dots {
                canvas.fill(Rect::new(x, y, 1, 1), LETTERS);
            }
            let parts = shape(&canvas, thick);
            let has = |parts: &[Rect], at: Point| parts.iter().filter(|part| part.contains(at)).count();
            for at in (0..20).flat_map(|y| (0..30).map(move |x| Point::new(x, y))) {
                let far = |&(x, y): &(i32, i32)| x.abs_diff(at.x).pow(2).saturating_add(y.abs_diff(at.y).pow(2));
                let nearest = dots.iter().map(far).min();
                let is_near = nearest.is_some_and(|far| far <= thick.unsigned_abs().pow(2));
                let is_far = nearest.is_none_or(|far| far > thick.unsigned_abs().saturating_add(1).pow(2));
                let count = has(&parts, at);
                prop_assert!(count <= 1 && (!is_near || count == 1) && (!is_far || count == 0), "{at:?}");
            }
            let mut rows: Vec<Vec<Span>> = vec![Vec::new(); 20];
            for part in &parts {
                for y in part.y()..part.bottom() {
                    rows[usize::try_from(y).unwrap()].push((part.x(), part.right()));
                }
            }
            rows.iter_mut().for_each(join);
            let coarse = bands(&rows, step);
            for at in (0..20).flat_map(|y| (0..30).map(move |x| Point::new(x, y))) {
                prop_assert!(has(&coarse, at) >= has(&parts, at));
            }
            prop_assert!(coarse.iter().all(|part| part.bottom() <= 20));
        }
    }

    #[test]
    fn a_shape_that_needs_too_many_parts_is_made_coarser() {
        let mut canvas = Canvas::new(Size::new(1200, 600)).unwrap();
        canvas.fill(Rect::new(0, 0, 1200, 600), NOTHING);
        for y in (0..600).step_by(6) {
            for x in (0..1200).step_by(6) {
                canvas.fill(Rect::new(x + y / 6 % 2 * 3, y, 1, 1), LETTERS);
            }
        }
        let rows = drawn(&canvas);
        // On several threads it is the same.
        let alone = grown_part(&rows, 0..600, 1200, 2);
        assert!(alone == grown(&rows, canvas.size(), 2) && alone.iter().any(|row| row.len() > 100));
        let parts = shape(&canvas, 2);
        assert!((1..=MAX_PARTS).contains(&parts.len()), "{}", parts.len());
    }
}
