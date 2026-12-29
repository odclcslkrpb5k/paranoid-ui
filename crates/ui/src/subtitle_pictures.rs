//! Subtitles that are pictures, as discs have them: made as large as the film is shown, and blended onto it by the X server as text is.

use std::fmt;
use std::sync::Arc;

use paranoid_ui_base::{Image, Point, Rect, Size};
use paranoid_ui_x11::{Letters, Room};

use crate::subtitles::{Clear, share, shared};
use crate::surface::Surface;
use crate::tree::{Id, Node, UiError};
use crate::ui::Ui;
use crate::widget::Kind;

/// They come from a file, and so from a stranger. More of them, or larger ones, are left out: discs have two at once, of 1920x1080.
const MAX_PICTURES: usize = 8;
const MAX_PIXELS: usize = 3840 * 2160;
const MAX_SIDE: i32 = 8192;

/// The longest side that one is made into, shown or not. No screen is so large, and no number below comes near its end.
const MAX_SHOWN: i64 = 1 << 20;

/// A subtitle that is a picture, and where it belongs.
#[derive(Clone)]
pub struct SubtitlePicture {
    image: Arc<Image>,
    place: Rect,
    of: Size,
}

impl fmt::Debug for SubtitlePicture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("SubtitlePicture");
        s.field("place", &self.place).field("of", &self.of).finish_non_exhaustive()
    }
}

/// The same image, and not one that looks the same.
impl PartialEq for SubtitlePicture {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.image, &other.image) && (self.place, self.of) == (other.place, other.of)
    }
}

impl Eq for SubtitlePicture {}

impl SubtitlePicture {
    /// `place` is where the image goes, counted in a frame of the size `of` that lies just over the picture of the film. It may reach
    /// beyond that frame, over the black around. The image is made as large as its place.
    ///
    /// Keep the image in an `Arc` and give the same again as long as it is up: then nothing is worked out twice.
    #[must_use]
    pub fn new(image: impl Into<Arc<Image>>, place: Rect, of: Size) -> Self {
        Self { image: image.into(), place, of }
    }

    fn is_bearable(&self) -> bool {
        let size = self.image.size();
        self.image.pixels().len() <= MAX_PIXELS && size.w().max(size.h()) <= MAX_SIDE
    }

    /// Where it is on a film that is shown there: from its left and top to its right and bottom.
    fn target(&self, film: Rect) -> Option<Target> {
        // Both edges by themselves, so that two that touch do so at every size.
        let edge = |at: i32, start: i32, side: i32, of: i32| {
            let twice = i64::from(at).saturating_mul(side.into()).saturating_mul(2);
            let twice = twice.saturating_add(of.into());
            Some(i64::from(start).saturating_add(twice.div_euclid(i64::from(of).checked_mul(2)?)))
        };
        if self.of.w() < 1 || self.of.h() < 1 || self.place.is_empty() || film.is_empty() {
            return None;
        }
        let across = |at| edge(at, film.x(), film.w(), self.of.w());
        let down = |at| edge(at, film.y(), film.h(), self.of.h());
        let target = Target {
            left: across(self.place.x())?,
            top: down(self.place.y())?,
            right: across(self.place.right())?,
            bottom: down(self.place.bottom())?,
        };
        let is_fine = |side: i64| (1..=MAX_SHOWN).contains(&side);
        (is_fine(target.width()) && is_fine(target.height())).then_some(target)
    }
}

/// A rectangle that may lie far outside.
#[derive(Clone, Copy, Debug)]
struct Target {
    left: i64,
    top: i64,
    right: i64,
    bottom: i64,
}

impl Target {
    const fn width(self) -> i64 {
        self.right.saturating_sub(self.left)
    }

    const fn height(self) -> i64 {
        self.bottom.saturating_sub(self.top)
    }

    /// The part of it that is seen in a rectangle, counted from its own corner.
    fn seen(self, within: Rect) -> Part {
        let along = |start: i64, side: i64, from: i32, to: i32| {
            let place = |at: i32| i64::from(at).saturating_sub(start).clamp(0, side);
            (place(from), place(to))
        };
        Part {
            whole: (self.width(), self.height()),
            across: along(self.left, self.width(), within.x(), within.right()),
            down: along(self.top, self.height(), within.y(), within.bottom()),
        }
    }

    /// The place in the window of one that is counted from its corner.
    fn point(self, (x, y): (i64, i64)) -> Point {
        let near = |side: i64| i32::try_from(side).unwrap_or(i32::MAX);
        Point::new(near(self.left.saturating_add(x)), near(self.top.saturating_add(y)))
    }
}

/// What of a picture that is made so large is to be drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part {
    whole: (i64, i64),
    across: (i64, i64),
    down: (i64, i64),
}

/// One that was made. It lasts while its size does, wherever it goes.
struct Made {
    image: Arc<Image>,
    part: Part,
    /// Each with its corner, counted from that of the picture. None if there is nothing to be seen.
    letters: Vec<((i64, i64), Letters)>,
}

/// Those of one film.
#[derive(Default)]
pub(crate) struct SubtitlePictures {
    all: Vec<SubtitlePicture>,
    made: Vec<Made>,
    placed: Vec<Letters>,
}

impl SubtitlePictures {
    pub(crate) fn letters(&self) -> impl Iterator<Item = Letters> {
        self.placed.iter().cloned()
    }

    /// Makes and places them for a film that is shown there, as far as that is news.
    pub(crate) fn settle(&mut self, room: Rect, film: Rect) {
        let mut before = std::mem::take(&mut self.made);
        self.placed.clear();
        for picture in &self.all {
            let Some(target) = picture.target(film) else { continue };
            let part = target.seen(room);
            let is_it = |made: &Made| Arc::ptr_eq(&made.image, &picture.image) && made.part == part;
            let made = before.iter().position(is_it).map(|at| before.swap_remove(at));
            let made = made.unwrap_or_else(|| Made {
                image: Arc::clone(&picture.image),
                part,
                letters: draw(&picture.image, part),
            });
            let at = |(corner, letters): &((i64, i64), Letters)| letters.at(target.point(*corner));
            self.placed.extend(made.letters.iter().map(at));
            self.made.push(made);
        }
    }
}

/// What of the image a pixel is made of, along one side: the first that has a part in it, and how much each has, of `ONE`.
struct Mix {
    first: usize,
    weights: Vec<u16>,
}

/// All of a pixel. With a byte times this, and some of them added, there is room to spare in 32 bits.
const ONE: u32 = 1 << 14;

impl Mix {
    fn meets(&self, (from, to): (usize, usize)) -> bool {
        self.first < to && self.first.saturating_add(self.weights.len()) > from
    }
}

/// The mixes for some places of a side of `from` pixels that is made `to` long. Between two pixels the colour goes evenly from one to the
/// other; if it gets smaller, each new pixel has a part of all that it stands for.
fn mixes(from: i32, to: i64, (start, end): (i64, i64)) -> Vec<Mix> {
    let from = i64::from(from);
    // Counted in halves of the new pixels, `to` times finer than the old ones are: all are whole numbers, below 2^35.
    let step = to.saturating_mul(2);
    let reach = to.max(from).saturating_mul(2);
    let mix = |at: i64| {
        let middle = at.saturating_mul(2).saturating_add(1).saturating_mul(from).saturating_sub(to);
        let first = middle.saturating_sub(reach).div_euclid(step.max(1)).saturating_add(1);
        let last = middle.saturating_add(reach).saturating_sub(1).div_euclid(step.max(1));
        let last_there = from.saturating_sub(1);
        let (first, last) = (first.clamp(0, last_there), last.clamp(0, last_there));
        let near = |old: i64| {
            let far = old.saturating_mul(step).saturating_sub(middle).saturating_abs();
            reach.saturating_sub(far).max(0)
        };
        let all = (first..=last).map(near).fold(0_i64, i64::saturating_add).max(1);
        let weight = |old: i64| {
            let part = near(old).saturating_mul(ONE.into()).checked_div(all).unwrap_or(0);
            u16::try_from(part).unwrap_or(0)
        };
        let mut weights: Vec<u16> = (first..=last).map(weight).collect();
        // What rounding has left goes to the largest, or a full colour would not stay one.
        let left = ONE.saturating_sub(weights.iter().copied().map(u32::from).sum());
        let left = u16::try_from(left).unwrap_or(0);
        if let Some(largest) = weights.iter_mut().max() {
            *largest = largest.saturating_add(left);
        }
        Mix { first: usize::try_from(first).unwrap_or(0), weights }
    };
    (start..end).map(mix).collect()
}

/// The mixes that have to do with a part of the image, and how many were before them.
fn trimmed(mixes: Vec<Mix>, part: (usize, usize)) -> (i64, Vec<Mix>) {
    let start = mixes.iter().position(|mix| mix.meets(part)).unwrap_or(mixes.len());
    let some = mixes.into_iter().skip(start).take_while(|mix| mix.meets(part)).collect();
    (i64::try_from(start).unwrap_or(0), some)
}

/// Some rows and some columns of an image, each to before another.
type Block = ((usize, usize), (usize, usize));

/// Where an image is not clear: in one block, or in several if there are more clear rows than so many between them. The server blends all
/// of a block with every picture of the film, clear or not.
fn drawn(image: &Image, apart: usize) -> Vec<Block> {
    let width = usize::try_from(image.size().w()).unwrap_or(0).max(1);
    let mut blocks: Vec<Block> = Vec::new();
    for (y, row) in image.pixels().chunks_exact(width).enumerate() {
        let is_there = |&[.., opaque]: &[u8; 4]| opaque > 0;
        let Some(first) = row.iter().position(is_there) else { continue };
        let last = row.iter().rposition(is_there).unwrap_or(first);
        let (after, end) = (y.saturating_add(1), last.saturating_add(1));
        match blocks.last_mut() {
            Some((rows, columns)) if y.saturating_sub(rows.1) <= apart => {
                rows.1 = after;
                *columns = (columns.0.min(first), columns.1.max(end));
            }
            Some(_) | None => blocks.push(((y, after), (first, end))),
        }
    }
    blocks
}

/// Makes a part of an image that is so large, without what is clear around it.
fn draw(image: &Image, part: Part) -> Vec<((i64, i64), Letters)> {
    /// Blocks are this part of the image's height from each other.
    const APART: i64 = 8;
    let high = i64::from(image.size().h());
    // And so far that no row is made of two of them.
    let shared = high.checked_div(part.whole.1).unwrap_or(0).saturating_add(2).saturating_mul(2);
    let apart = usize::try_from(shared.max(high / APART)).unwrap_or(usize::MAX);
    drawn(image, apart).into_iter().filter_map(|block| draw_block(image, part, block)).collect()
}

/// `None` if nothing of it is seen, or there is no memory for it.
fn draw_block(image: &Image, part: Part, (rows, columns): Block) -> Option<((i64, i64), Letters)> {
    let (left, across) = trimmed(mixes(image.size().w(), part.whole.0, part.across), columns);
    let (top, down) = trimmed(mixes(image.size().h(), part.whole.1, part.down), rows);
    let count = |many: usize| i32::try_from(many).unwrap_or(0);
    let size = Size::new(count(across.len()), count(down.len()));
    if size.w() < 1 || size.h() < 1 {
        return None;
    }
    let width = usize::try_from(image.size().w()).unwrap_or(0).max(1);
    let from = down.first().map_or(0, |mix| mix.first);
    let to = down.last().map_or(0, |mix| mix.first.saturating_add(mix.weights.len()));
    // First every row that is needed is brought to its length, and then the rows are mixed. One that is clear stays empty.
    let old = Size::new(size.w(), count(to.saturating_sub(from)));
    let long = shared(old, to.saturating_sub(from), &|some| {
        let rows = image.pixels().chunks_exact(width).skip(from.saturating_add(some.start));
        rows.take(some.len()).map(|row| stretched(row, &across)).collect()
    });
    let rows = shared(size, down.len(), &|some| {
        let mixes = down.iter().skip(some.start).take(some.len());
        mixes.map(|mix| mixed(&long, from, mix, across.len())).collect()
    });
    let corner = (part.across.0.saturating_add(left), part.down.0.saturating_add(top));
    let place = Rect::of(size);
    Some((corner, Letters::new(place, &rows.concat()).ok()?))
}

/// A colour times its weight. All weights of a mix are `ONE` together, so no sum is above 255 times that.
fn weighed(part: u8, weight: u16) -> u32 {
    u32::from(part).wrapping_mul(weight.into())
}

/// A sum of colours, each times its weight.
const fn rounded(sum: u32) -> u8 {
    let [level, ..] = (sum.wrapping_add(ONE / 2) / ONE).to_le_bytes();
    level
}

/// A row brought to another length, its colours weakened by how opaque they are before they are mixed: a clear pixel has no colour to give.
fn stretched(row: &[[u8; 4]], across: &[Mix]) -> Vec<Clear> {
    if row.iter().all(|&[.., opaque]| opaque == 0) {
        return Vec::new();
    }
    let weakened = |&[red, green, blue, opaque]: &[u8; 4]| match opaque {
        0 => [0; 4],
        u8::MAX => [blue, green, red, opaque],
        _ => [share(blue, opaque), share(green, opaque), share(red, opaque), opaque],
    };
    let row: Vec<Clear> = row.iter().map(weakened).collect();
    let mix = |mix: &Mix| {
        let some = row.get(mix.first..).unwrap_or_default();
        // The most common by far, when a picture is made larger.
        if let (&[one, two, ..], &[near, far]) = (some, mix.weights.as_slice()) {
            let mut mixed = one;
            for (one, two) in mixed.iter_mut().zip(two) {
                *one = rounded(weighed(*one, near).wrapping_add(weighed(two, far)));
            }
            return mixed;
        }
        let mut sums = [0_u32; 4];
        for (pixel, &weight) in some.iter().zip(&mix.weights) {
            for (sum, &part) in sums.iter_mut().zip(pixel) {
                *sum = sum.wrapping_add(weighed(part, weight));
            }
        }
        sums.map(rounded)
    };
    across.iter().map(mix).collect()
}

/// Rows mixed into one. `from` is the first that there is.
fn mixed(rows: &[Vec<Clear>], from: usize, mix: &Mix, width: usize) -> Vec<Clear> {
    let some = rows.iter().skip(mix.first.saturating_sub(from)).zip(&mix.weights);
    let some: Vec<(&Vec<Clear>, u16)> = some
        .filter(|(row, weight)| !row.is_empty() && **weight > 0)
        .map(|(row, &weight)| (row, weight))
        .collect();
    match some.as_slice() {
        [] => vec![[0; 4]; width],
        [(row, weight)] if u32::from(*weight) == ONE => (*row).clone(),
        &[(one, near), (two, far)] => {
            let mut mixed = one.clone();
            for (one, &two) in mixed.as_flattened_mut().iter_mut().zip(two.as_flattened()) {
                *one = rounded(weighed(*one, near).wrapping_add(weighed(two, far)));
            }
            mixed
        }
        some => {
            let mut sums = vec![0_u32; width.saturating_mul(4)];
            for (row, weight) in some {
                for (sum, &part) in sums.iter_mut().zip(row.as_flattened()) {
                    *sum = sum.wrapping_add(weighed(part, *weight));
                }
            }
            sums.as_chunks().0.iter().map(|sums| sums.map(rounded)).collect()
        }
    }
}

/// Subtitles that are pictures.
impl<M: Clone + 'static> Ui<M> {
    /// Shows these over a film from now on, and no others: subtitles as discs have them. They are made as large as the picture of the film is
    /// shown, and again when that has another size. They lie below the text of `set_subtitles` and below the controls, do not move for these,
    /// and take nothing from the pointer. As long as no picture of the film was shown there are none.
    ///
    /// The pictures may be anybody's. Of more than eight the rest is left out, and so is one with more pixels than 3840x2160.
    ///
    /// # Errors
    /// When the surface was removed.
    pub fn set_subtitle_pictures(
        &mut self,
        id: Id<Surface<M>>,
        mut pictures: Vec<SubtitlePicture>,
    ) -> Result<(), UiError> {
        let Some(Node { kind: Kind::Surface(surface), .. }) = self.tree.get_mut(id.raw) else {
            return Err(UiError::Gone);
        };
        pictures.truncate(MAX_PICTURES);
        pictures.retain(SubtitlePicture::is_bearable);
        if surface.pictures.all != pictures {
            surface.pictures.all = pictures;
            self.settle_subtitle_pictures(id.raw);
        }
        Ok(())
    }

    /// After a layout, or a picture of the film with another size.
    pub(crate) fn settle_subtitle_pictures(&mut self, raw: crate::tree::Raw) {
        let window = Rect::of(self.size);
        if let Some(Node { kind: Kind::Surface(surface), rect, .. }) = self.tree.get_mut(raw)
            && !(surface.pictures.all.is_empty() && surface.pictures.made.is_empty())
        {
            let room = Room { rect: rect.intersect(window), ..Room::default() };
            surface.pictures.settle(room.rect, room.place(surface.shown));
        }
    }
}

#[cfg(test)]
#[path = "subtitle_pictures/tests.rs"]
mod tests;
