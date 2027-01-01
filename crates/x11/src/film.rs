//! Pictures that this program did not draw, on their way from shared memory to a part of a window: the
//! frames of a film. Whoever draws them writes into sealed memory files, and may be a process that is allowed
//! nothing else. Nothing here ever reads a pixel.
//!
//! That part of the window is not drawn to by anything else: what covers it is cut out of it, and it is cut
//! out of all other drawing. The Present extension puts a picture there between two refreshes of the screen, and
//! says when that was.

use std::collections::VecDeque;
use std::fmt;
use std::fs::File;
use std::io::{ErrorKind, Result as IoResult};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::os::unix::fs::FileExt as _;
use std::sync::Arc;
use std::time::Duration;

use paranoid_ui_base::{MAX_SIDE, Point, Rect, Size};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use rustix::time::{ClockId, clock_gettime};
use x11rb::connection::Connection as _;
use x11rb::protocol::present::{
    CompleteKind, CompleteMode, CompleteNotifyEvent, ConnectionExt as _, EventMask, Option as How,
};
use x11rb::protocol::render::{
    ConnectionExt as _, CreatePictureAux, PictOp, PictType, Pictformat, Pictforminfo,
    Picture as Paint,
};
use x11rb::protocol::shm::{ConnectionExt as _, Seg};
use x11rb::protocol::xfixes::{ConnectionExt as _, Region};
use x11rb::protocol::xproto::{
    ClipOrdering, ConnectionExt as _, CreateGCAux, Gcontext, ImageFormat, Pixmap, Rectangle,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::Error;
use crate::surface::{offset, side};

/// A moment on the system's clock that only ever goes forward (`CLOCK_MONOTONIC`), which sound servers use as
/// well. Unlike `std::time::Instant` it can be told to another process.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time(u64);

impl Time {
    #[must_use]
    pub fn now() -> Self {
        let now = clock_gettime(ClockId::Monotonic);
        let seconds = u64::try_from(now.tv_sec).unwrap_or(0);
        let rest = u64::try_from(now.tv_nsec).unwrap_or(0);
        Self(seconds.saturating_mul(1_000_000_000).saturating_add(rest))
    }

    #[must_use]
    pub const fn from_nanos(nanos: u64) -> Self {
        Self(nanos)
    }

    #[must_use]
    pub const fn nanos(self) -> u64 {
        self.0
    }

    #[must_use]
    pub fn after(self, by: Duration) -> Self {
        Self(self.0.saturating_add(nanos(by)))
    }

    #[must_use]
    pub fn before(self, by: Duration) -> Self {
        Self(self.0.saturating_sub(nanos(by)))
    }

    /// How long it is since then: nothing, if that is still to come.
    #[must_use]
    pub const fn since(self, then: Self) -> Duration {
        Duration::from_nanos(self.0.saturating_sub(then.0))
    }
}

fn nanos(time: Duration) -> u64 {
    u64::try_from(time.as_nanos()).unwrap_or(u64::MAX)
}

/// How many there are: one that is shown, one on its way, one that waits and one that is written to.
const COUNT: usize = 4;

/// One of the four.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Buffer(u8);

impl Buffer {
    /// Every one of them: all are free at first.
    pub const ALL: [Self; COUNT] = [Self(0), Self(1), Self(2), Self(3)];

    /// `None` for a number that none has: whoever said it is not to be believed.
    #[must_use]
    pub fn from_number(number: usize) -> Option<Self> {
        Self::ALL.get(number).copied()
    }

    #[must_use]
    pub fn number(self) -> usize {
        self.0.into()
    }
}

/// A file in memory, which can be sealed.
pub(crate) fn memory(name: &str) -> IoResult<File> {
    let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
    // Some systems refuse one that could be run as a program, and Linux before 6.3 does not know how to say that.
    let made = memfd_create(name, flags | MemfdFlags::NOEXEC_SEAL);
    Ok(File::from(made.or_else(|_old| memfd_create(name, flags))?))
}

/// Sees to it that nobody can make a file shorter: whoever reads it from memory would be ended by that.
fn keep_length(file: &File) -> IoResult<()> {
    Ok(fcntl_add_seals(file, SealFlags::SHRINK | SealFlags::SEAL)?)
}

/// Four memory files for pictures. They need no window and no connection, and are empty at first.
///
/// A picture is in the file from its start: rows from the top, without anything between them, of four bytes a
/// pixel, which are blue, green, red and one that does not count. Nobody can make a file shorter again, so the X
/// server cannot be made to read past its end.
#[derive(Clone, Debug)]
pub struct Buffers(Arc<[File; COUNT]>);

impl Buffers {
    /// # Errors
    /// When the system has no such files, or no more.
    pub fn new() -> IoResult<Self> {
        let file = || -> IoResult<File> {
            let file = memory("paranoid-ui film")?;
            keep_length(&file)?;
            Ok(file)
        };
        Ok(Self(Arc::new([file()?, file()?, file()?, file()?])))
    }

    fn get(&self, buffer: Buffer) -> &File {
        let [first, second, third, fourth] = &*self.0;
        match buffer.0 {
            0 => first,
            1 => second,
            2 => third,
            _ => fourth,
        }
    }

    /// For the process that writes to it.
    #[must_use]
    pub fn file(&self, buffer: Buffer) -> BorrowedFd<'_> {
        self.get(buffer).as_fd()
    }

    /// Makes each file long enough for a picture of this size. What is in them stays, and they never get
    /// shorter.
    ///
    /// # Errors
    /// When a side is not from 1 to 16,384, or the system refuses.
    pub fn make_room(&self, size: Size) -> IoResult<()> {
        let length = length(size).ok_or(ErrorKind::InvalidInput)?;
        for file in &*self.0 {
            if file.metadata()?.len() < length
                && let Err(why) = file.set_len(length)
                // Whoever writes may have made it longer meanwhile.
                && file.metadata()?.len() < length
            {
                return Err(why);
            }
        }
        Ok(())
    }

    /// Whether a picture of this size can be in a buffer. That stays so.
    fn holds(&self, buffer: Buffer, size: Size) -> bool {
        let is_there = |length| self.get(buffer).metadata().is_ok_and(|meta| meta.len() >= length);
        length(size).is_some_and(is_there)
    }
}

/// The bytes of a picture, if it can be one.
fn length(size: Size) -> Option<u64> {
    let is_side = |side: i32| (1..=MAX_SIDE).contains(&side);
    let area = size.w().checked_mul(size.h()).filter(|_| is_side(size.w()) && is_side(size.h()))?;
    u64::try_from(area).ok()?.checked_mul(4)
}

/// What becomes of the pictures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilmNews {
    /// How much room there is for a picture, with what lies over it: after the first layout and after each that
    /// changes it. Whoever draws at the size that is seen draws at this one.
    Room(Size),
    /// It came on the screen at that time, as the X server says. A compositor may take a refresh more. The next
    /// refreshes follow at the interval, as soon as that is known. For a picture that waited for no refresh this is the
    /// last one before it, on a real screen: it was there a little later, and nobody says when.
    Shown { buffer: Buffer, at: Time, interval: Option<Duration> },
    /// Another is there in its place, or was shown instead of it. It may be written to.
    Free(Buffer),
    /// It cannot be shown: the file is too short for it, the size is none, or this display shares no memory with
    /// us, as a remote one. It may be written to.
    Refused(Buffer),
}

/// A picture that is blended onto those of a film: subtitles. It is made once and shown with every picture.
#[derive(Clone)]
pub struct Letters {
    /// Where it is in the window.
    place: Rect,
    /// As in a `Buffer`, but that the fourth byte says how opaque a pixel is, and the colours are weakened by that already.
    file: Arc<File>,
}

impl fmt::Debug for Letters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Letters").field("place", &self.place).finish_non_exhaustive()
    }
}

/// The same picture, and not one that looks the same.
impl PartialEq for Letters {
    fn eq(&self, other: &Self) -> bool {
        self.place == other.place && Arc::ptr_eq(&self.file, &other.file)
    }
}

impl Eq for Letters {}

impl Letters {
    /// Rows from the top without anything between them, of blue, green, red and how opaque it is, by which the others are
    /// weakened already.
    ///
    /// # Errors
    /// When there are not as many pixels as the place has, or the system has no room for them.
    pub fn new(place: Rect, pixels: &[[u8; 4]]) -> IoResult<Self> {
        let bytes = pixels.as_flattened();
        if length(place.size()) != u64::try_from(bytes.len()).ok() {
            return Err(ErrorKind::InvalidInput.into());
        }
        let file = memory("paranoid-ui letters")?;
        file.write_all_at(bytes, 0)?;
        keep_length(&file)?;
        Ok(Self { place, file: Arc::new(file) })
    }

    #[must_use]
    pub const fn place(&self) -> Rect {
        self.place
    }

    /// The same picture with its corner somewhere else. The server need not be given it again.
    #[must_use]
    pub fn at(&self, corner: Point) -> Self {
        let place = Rect::new(corner.x, corner.y, self.place.w(), self.place.h());
        Self { place, file: Arc::clone(&self.file) }
    }

    /// What is in it, for tests.
    ///
    /// # Errors
    /// When the system cannot read it.
    pub fn pixels(&self) -> IoResult<Vec<[u8; 4]>> {
        let mut bytes = vec![0; usize::try_from(self.file.metadata()?.len()).unwrap_or(0)];
        self.file.read_exact_at(&mut bytes, 0)?;
        Ok(bytes.as_chunks::<4>().0.to_vec())
    }
}

/// The part of a window that a film has, and what lies over it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub rect: Rect,
    /// Widgets.
    pub covers: Vec<Rect>,
    /// Those at the top, say, and those at the bottom. Two small ones cost less than one that has both.
    pub letters: Vec<Letters>,
    /// Pictures are shown at once and wait for no refresh: for what is typed in, and no film.
    pub is_at_once: bool,
}

impl Room {
    /// Where a picture is: in the middle, and cut if it is larger.
    #[must_use]
    pub fn place(&self, size: Size) -> Rect {
        Rect::new(self.rect.center(size.w()), self.rect.middle(size.h()), size.w(), size.h())
    }

    /// What is seen of a picture, and what stays black around it.
    fn parts(&self, size: Size) -> (Vec<Rect>, Vec<Rect>) {
        let place = self.place(size);
        let picture = without(vec![place.intersect(self.rect)], &self.covers);
        (picture, without(without(vec![self.rect], &self.covers), &[place]))
    }

    /// Everything that is not the film's.
    fn outside(&self) -> Vec<Rect> {
        let all = Rect::new(0, 0, MAX_SIDE, MAX_SIDE);
        let mut outside = without(vec![all], &[self.rect]);
        outside.extend(self.covers.iter().map(|cover| cover.intersect(self.rect)));
        outside
    }
}

/// These rectangles without what the others cover.
fn without(rects: Vec<Rect>, covers: &[Rect]) -> Vec<Rect> {
    covers.iter().fold(rects, |rects, &cover| {
        let around = |rect: Rect| {
            let hole = rect.intersect(cover);
            if hole.is_empty() {
                return vec![rect];
            }
            let (right, bottom) = (hole.right(), hole.bottom());
            let beside = |x: i32, end: i32| Rect::new(x, hole.y(), end.saturating_sub(x), hole.h());
            let across = |y: i32, end: i32| Rect::new(rect.x(), y, rect.w(), end.saturating_sub(y));
            vec![
                across(rect.y(), hole.y()),
                beside(rect.x(), hole.x()),
                beside(right, rect.right()),
                across(bottom, rect.bottom()),
            ]
        };
        rects.into_iter().flat_map(around).filter(|rect| !rect.is_empty()).collect()
    })
}

fn rectangles(rects: &[Rect], origin: Point) -> Vec<Rectangle> {
    let one = |rect: &Rect| Rectangle {
        x: offset(rect.x().saturating_sub(origin.x)),
        y: offset(rect.y().saturating_sub(origin.y)),
        width: side(rect.w()),
        height: side(rect.h()),
    };
    rects.iter().map(one).collect()
}

/// What the server can do.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Support {
    /// A picture on the server's side can be the shared memory itself, so that it is copied once and not twice.
    is_direct: bool,
    /// How it blends pictures with those of a film: the formats of both. Without this there are no letters.
    formats: Option<Formats>,
}

/// What the pixels of a picture mean: of one that is opaque, and of one that says how opaque each is.
#[derive(Clone, Copy, Debug)]
struct Formats {
    opaque: Pictformat,
    clear: Pictformat,
}

impl Formats {
    fn of(connection: &RustConnection, depth: u8) -> Option<Self> {
        connection.render_query_version(0, 11).ok()?.reply().ok()?;
        let known = connection.render_query_pict_formats().ok()?.reply().ok()?.formats;
        let is_usual = |format: &&Pictforminfo| {
            let direct = format.direct;
            format.type_ == PictType::DIRECT
                && (direct.red_shift, direct.green_shift, direct.blue_shift) == (16, 8, 0)
                && (direct.red_mask, direct.green_mask, direct.blue_mask) == (0xff, 0xff, 0xff)
        };
        let find = |depth: u8, alpha: u16| {
            let is_it =
                |format: &&Pictforminfo| format.depth == depth && format.direct.alpha_mask == alpha;
            known.iter().filter(is_usual).find(is_it).map(|format| format.id)
        };
        Some(Self { opaque: find(depth, 0)?, clear: find(CLEAR, 0xff)? })
    }
}

/// The depth of a picture that says how opaque it is.
const CLEAR: u8 = 32;

impl Support {
    /// `None` when it cannot show films. Asked before anything else here is.
    pub(crate) fn of(connection: &RustConnection, depth: u8) -> Option<Self> {
        let shm = connection.shm_query_version().ok()?.reply().ok()?;
        let present = connection.present_query_version(1, 0).ok()?.reply().ok()?;
        // Regions came with the second version.
        let fixes = connection.xfixes_query_version(2, 0).ok()?.reply().ok()?;
        let is_enough = (shm.major_version, shm.minor_version) >= (1, 2)
            && present.major_version >= 1
            && fixes.major_version >= 2;
        let is_plain = shm.pixmap_format == u8::from(ImageFormat::Z_PIXMAP);
        let is_direct = shm.shared_pixmaps && is_plain;
        is_enough.then(|| Self { is_direct, formats: Formats::of(connection, depth) })
    }
}

/// A buffer as the server knows it.
#[derive(Clone, Copy, Debug)]
struct Attached {
    size: Size,
    segment: Seg,
    pixmap: Pixmap,
}

/// The letters as the server knows them.
#[derive(Clone, Copy, Debug)]
struct Drawn {
    place: Rect,
    pixmap: Pixmap,
    paint: Paint,
    opaque: Pictformat,
}

/// Where a picture of the film and the letters come together.
#[derive(Clone, Copy, Debug)]
struct Blend {
    size: Size,
    pixmap: Pixmap,
    paint: Paint,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Picture {
    buffer: Buffer,
    size: Size,
}

/// The last refresh that is known of, and the time from one to the next.
#[derive(Clone, Copy, Debug)]
struct Refresh {
    at: Time,
    number: u64,
    interval: Option<Duration>,
}

/// The film of one window.
#[derive(Debug)]
pub(crate) struct Film {
    window: u32,
    depth: u8,
    support: Support,
    buffers: Buffers,
    attached: [Option<Attached>; COUNT],
    room: Room,
    /// Draws where the film is, and everywhere else.
    inside: Gcontext,
    pub(crate) outside: Gcontext,
    region: Region,
    /// With what is in each, to know it again.
    letters: Vec<(Arc<File>, Drawn)>,
    blend: Option<Blend>,
    /// The window, for letters beside the picture.
    paint: Option<Paint>,
    /// The picture that is coming has other letters: where these and those are.
    owed: Option<Rect>,
    shown: Option<Picture>,
    /// The server was asked to show it, under this number.
    coming: Option<(Picture, u32)>,
    waiting: Option<(Picture, Option<Time>)>,
    serial: u32,
    refresh: Option<Refresh>,
    /// The picture that is coming was cut for another room.
    is_stale: bool,
    pub(crate) news: VecDeque<FilmNews>,
    /// What it has drawn over that is not its own.
    pub(crate) spoiled: Vec<Rect>,
}

/// Without knowing better: 60 a second.
const USUAL: Duration = Duration::from_nanos(16_666_667);

/// Refreshes are foretold for so many after the last that is known of, and no more: what is wrong with the interval
/// adds up. A film of 24 pictures a second needs three.
const FORESEEN: u64 = 4;

impl Film {
    pub(crate) fn new(
        connection: &RustConnection,
        (window, depth): (u32, u8),
        support: Support,
        buffers: Buffers,
    ) -> Result<Self, Error> {
        let (inside, outside) = (connection.generate_id()?, connection.generate_id()?);
        let (region, events) = (connection.generate_id()?, connection.generate_id()?);
        // Drawing with it is black.
        let look = CreateGCAux::new().graphics_exposures(0).foreground(0);
        connection.create_gc(inside, window, &look)?;
        connection.create_gc(outside, window, &look)?;
        connection.xfixes_create_region(region, &[])?;
        connection.present_select_input(events, window, EventMask::COMPLETE_NOTIFY)?;
        Ok(Self {
            window,
            depth,
            support,
            buffers,
            attached: [None; COUNT],
            room: Room::default(),
            inside,
            outside,
            region,
            letters: Vec::new(),
            blend: None,
            paint: None,
            owed: None,
            shown: None,
            coming: None,
            waiting: None,
            serial: 0,
            refresh: None,
            is_stale: false,
            news: VecDeque::new(),
            spoiled: Vec::new(),
        })
    }

    /// Whether it is about these files.
    pub(crate) fn is_of(&self, buffers: &Buffers) -> bool {
        Arc::ptr_eq(&self.buffers.0, &buffers.0)
    }

    /// Gives back what the server has for it. The window may go on.
    pub(crate) fn end(&mut self, connection: &RustConnection) -> Result<(), Error> {
        for attached in self.attached.iter_mut().filter_map(Option::take) {
            detach(connection, attached)?;
        }
        self.drop_letters(connection)?;
        self.drop_blend(connection)?;
        if let Some(paint) = self.paint.take() {
            connection.render_free_picture(paint)?;
        }
        connection.xfixes_destroy_region(self.region)?;
        connection.free_gc(self.inside)?;
        connection.free_gc(self.outside)?;
        Ok(())
    }

    pub(crate) fn set_room(
        &mut self,
        connection: &RustConnection,
        room: Room,
    ) -> Result<(), Error> {
        if room == self.room {
            return Ok(());
        }
        let before = std::mem::replace(&mut self.room, room);
        let is_other_text = before.letters != self.room.letters;
        if is_other_text {
            // Those that were there already stay: of thirty numbers often one is another.
            let mut old = std::mem::take(&mut self.letters);
            for letters in self.room.letters.clone() {
                let known = old.iter().position(|(file, _)| Arc::ptr_eq(file, &letters.file));
                let drawn = match known.map(|at| old.swap_remove(at).1) {
                    Some(drawn) => Some(Drawn { place: letters.place, ..drawn }),
                    None => self.take(connection, &letters)?,
                };
                self.letters.extend(drawn.map(|drawn| (letters.file, drawn)));
            }
            free(connection, old)?;
        }
        if before.rect == self.room.rect && before.covers == self.room.covers {
            // Only what is where other letters were, and where they are.
            let (old, new) = (&before.letters, &self.room.letters);
            let gone = old.iter().filter(|letters| !new.contains(letters));
            let come = new.iter().filter(|letters| !old.contains(letters));
            let both = gone.chain(come).map(Letters::place).fold(Rect::default(), Rect::union);
            if both.is_empty() {
                return Ok(());
            }
            if self.coming.is_some() {
                self.owed = Some(self.owed.unwrap_or_default().union(both));
                return Ok(());
            }
            return self.draw(connection, both);
        }
        clip(connection, self.outside, &self.room.outside())?;
        self.repair(connection)
    }

    /// Gives the server a picture of letters. `None` if it cannot have it: the film goes on without them.
    fn take(&self, connection: &RustConnection, letters: &Letters) -> Result<Option<Drawn>, Error> {
        let (Some(formats), Ok(file)) = (self.support.formats, letters.file.try_clone()) else {
            return Ok(None);
        };
        let place = letters.place;
        let (w, h) = (side(place.w()), side(place.h()));
        let (segment, pixmap) = (connection.generate_id()?, connection.generate_id()?);
        let (gc, paint) = (connection.generate_id()?, connection.generate_id()?);
        if connection.shm_attach_fd(segment, file, true)?.check().is_err() {
            return Ok(None);
        }
        connection.create_pixmap(CLEAR, pixmap, self.window, w, h)?;
        connection.create_gc(gc, pixmap, &CreateGCAux::new())?;
        let format = ImageFormat::Z_PIXMAP.into();
        connection
            .shm_put_image(pixmap, gc, w, h, 0, 0, w, h, 0, 0, CLEAR, format, false, segment, 0)
            .map(drop)?;
        connection.free_gc(gc)?;
        // The server has it all by then: requests are done in their order.
        connection.shm_detach(segment)?;
        connection.render_create_picture(paint, pixmap, formats.clear, &CreatePictureAux::new())?;
        Ok(Some(Drawn { place, pixmap, paint, opaque: formats.opaque }))
    }

    fn drop_letters(&mut self, connection: &RustConnection) -> Result<(), Error> {
        free(connection, std::mem::take(&mut self.letters))
    }

    fn drop_blend(&mut self, connection: &RustConnection) -> Result<(), Error> {
        if let Some(blend) = self.blend.take() {
            connection.render_free_picture(blend.paint)?;
            connection.free_pixmap(blend.pixmap)?;
        }
        Ok(())
    }

    /// The picture as it is to be seen, for the server: with the letters, if there are any over it. Nothing is drawn into
    /// the picture itself, which may be the memory that somebody else writes to.
    fn blended(
        &mut self,
        connection: &RustConnection,
        Attached { size, pixmap, .. }: Attached,
    ) -> Result<Pixmap, Error> {
        let place = self.room.place(size);
        let is_over = |letters: &&Drawn| !letters.place.intersect(place).is_empty();
        let over: Vec<Drawn> =
            self.letters.iter().map(|(_, drawn)| drawn).filter(is_over).copied().collect();
        let Some(format) = over.first().map(|letters| letters.opaque) else {
            return Ok(pixmap);
        };
        let (w, h) = (side(size.w()), side(size.h()));
        let blend = if let Some(blend) = self.blend.filter(|blend| blend.size == size) {
            blend
        } else {
            self.drop_blend(connection)?;
            let (pixmap, paint) = (connection.generate_id()?, connection.generate_id()?);
            connection.create_pixmap(self.depth, pixmap, self.window, w, h)?;
            let look = CreatePictureAux::new();
            connection.render_create_picture(paint, pixmap, format, &look)?;
            *self.blend.insert(Blend { size, pixmap, paint })
        };
        let whole = [Rect::of(size)];
        clip(connection, self.inside, &whole)?;
        connection.copy_area(pixmap, blend.pixmap, self.inside, 0, 0, 0, 0, w, h)?;
        for letters in over {
            let to = letters.place.moved(place.x().saturating_neg(), place.y().saturating_neg());
            put_letters(connection, letters, blend.paint, to)?;
        }
        Ok(blend.pixmap)
    }

    /// Letters that lie beside the picture, over what is black there.
    fn letters_on_black(
        &mut self,
        connection: &RustConnection,
        black: &[Rect],
    ) -> Result<(), Error> {
        let is_there = |place: Rect| black.iter().any(|part| !part.intersect(place).is_empty());
        let over: Vec<Drawn> =
            self.letters.iter().map(|one| one.1).filter(|drawn| is_there(drawn.place)).collect();
        let Some(format) = over.first().map(|letters| letters.opaque) else {
            return Ok(());
        };
        let paint = if let Some(paint) = self.paint {
            paint
        } else {
            let paint = connection.generate_id()?;
            let look = CreatePictureAux::new();
            connection.render_create_picture(paint, self.window, format, &look)?;
            *self.paint.insert(paint)
        };
        let parts = rectangles(black, Point::new(0, 0));
        connection.render_set_picture_clip_rectangles(paint, 0, 0, &parts)?;
        for letters in over {
            put_letters(connection, letters, paint, letters.place)?;
        }
        Ok(())
    }

    /// Draws the picture again that is there already, and black around it.
    pub(crate) fn repair(&mut self, connection: &RustConnection) -> Result<(), Error> {
        self.is_stale |= self.coming.is_some();
        self.draw(connection, self.room.rect)
    }

    /// The same for a part of it.
    fn draw(&mut self, connection: &RustConnection, part: Rect) -> Result<(), Error> {
        let shown = self.shown.and_then(|shown| Some((shown, self.attachment(shown.buffer)?)));
        let size = shown.map_or_else(Size::default, |(shown, _)| shown.size);
        let (picture, black) = self.room.parts(size);
        let only = |rects: Vec<Rect>| -> Vec<Rect> {
            let rects = rects.into_iter().map(|rect| rect.intersect(part));
            rects.filter(|rect| !rect.is_empty()).collect()
        };
        let (picture, black) = (only(picture), only(black));
        let none = Point::new(0, 0);
        connection.change_gc(
            self.inside,
            &x11rb::protocol::xproto::ChangeGCAux::new().clip_mask(x11rb::NONE),
        )?;
        connection.poly_fill_rectangle(self.window, self.inside, &rectangles(&black, none))?;
        self.letters_on_black(connection, &black)?;
        if let Some((_, attached)) = shown.filter(|_| !picture.is_empty()) {
            let from = self.blended(connection, attached)?;
            clip(connection, self.inside, &picture)?;
            let place = self.room.place(size);
            let (x, y) = (offset(place.x()), offset(place.y()));
            let (w, h) = (side(size.w()), side(size.h()));
            connection.copy_area(from, self.window, self.inside, 0, 0, x, y, w, h)?;
        }
        Ok(())
    }

    fn attachment(&self, buffer: Buffer) -> Option<Attached> {
        self.attached.get(buffer.number()).copied().flatten()
    }

    /// Shows a picture at the first refresh that is not before a time, or as soon as it can be. Only one waits:
    /// a newer one takes its place.
    pub(crate) fn show(
        &mut self,
        connection: &RustConnection,
        (buffer, size): (Buffer, Size),
        not_before: Option<Time>,
    ) -> Result<(), Error> {
        if !self.buffers.holds(buffer, size) {
            self.news.push_back(FilmNews::Refused(buffer));
            return Ok(());
        }
        let before = self.waiting.replace((Picture { buffer, size }, not_before));
        self.free(before.map(|(picture, _)| picture.buffer));
        self.hurry(connection)
    }

    /// Says that a buffer is free, unless it is in use otherwise.
    fn free(&mut self, buffer: Option<Buffer>) {
        let in_use = [
            self.shown.map(|picture| picture.buffer),
            self.coming.map(|(picture, _)| picture.buffer),
            self.waiting.map(|(picture, _)| picture.buffer),
        ];
        if let Some(buffer) = buffer.filter(|&buffer| !in_use.contains(&Some(buffer))) {
            self.news.push_back(FilmNews::Free(buffer));
        }
    }

    /// When the picture that waits is to be handed to the server. `None` when none waits, or when the server
    /// has one still.
    pub(crate) fn due(&self) -> Option<Time> {
        let (_, not_before) = self.waiting.filter(|_| self.coming.is_none())?;
        let Some(time) = not_before else {
            return Some(Time(0));
        };
        let interval = self.refresh.and_then(|refresh| refresh.interval).unwrap_or(USUAL);
        // The server is told for which refresh it is, if we know that. Otherwise the next one after that
        // moment has to be it.
        let ahead = if self.refresh_for(time).is_some() {
            interval.saturating_mul(3).checked_div(2).unwrap_or(interval)
        } else {
            Duration::ZERO
        };
        Some(time.before(ahead))
    }

    /// The number of the first refresh that is not before a time.
    fn refresh_for(&self, time: Time) -> Option<u64> {
        let Refresh { at, number, interval } = self.refresh?;
        let interval = nanos(interval?).max(1);
        let ahead = time.0.saturating_sub(at.0);
        let count = ahead.div_ceil(interval);
        (count <= FORESEEN).then(|| number.saturating_add(count))
    }

    /// Hands the picture that waits to the server, if it is time to.
    pub(crate) fn hurry(&mut self, connection: &RustConnection) -> Result<(), Error> {
        if self.due().is_none_or(|due| due > Time::now()) {
            return Ok(());
        }
        let Some((picture, not_before)) = self.waiting.take() else {
            return Ok(());
        };
        let Some(attached) = self.attach(connection, picture)? else {
            self.news.push_back(FilmNews::Refused(picture.buffer));
            return Ok(());
        };
        let (w, h) = (side(picture.size.w()), side(picture.size.h()));
        if !self.support.is_direct {
            let (format, to) = (ImageFormat::Z_PIXMAP.into(), attached.pixmap);
            let (depth, segment) = (self.depth, attached.segment);
            connection
                .shm_put_image(
                    to,
                    self.inside,
                    w,
                    h,
                    0,
                    0,
                    w,
                    h,
                    0,
                    0,
                    depth,
                    format,
                    false,
                    segment,
                    0,
                )
                .map(drop)?;
        }
        let from = self.blended(connection, attached)?;
        self.owed = None;
        let place = self.room.place(picture.size);
        let origin = Point::new(place.x(), place.y());
        let (seen, _) = self.room.parts(picture.size);
        connection.xfixes_set_region(self.region, &rectangles(&seen, origin))?;
        self.serial = self.serial.wrapping_add(1);
        let target = not_before.and_then(|time| self.refresh_for(time)).unwrap_or(0);
        // Never by turning the whole screen over to it: what covers the picture would not be seen.
        let how = if self.room.is_at_once { How::COPY | How::ASYNC } else { How::COPY };
        connection.present_pixmap(
            self.window,
            from,
            self.serial,
            x11rb::NONE,
            self.region,
            offset(origin.x),
            offset(origin.y),
            x11rb::NONE,
            x11rb::NONE,
            x11rb::NONE,
            how.into(),
            target,
            0,
            0,
            &[],
        )?;
        self.coming = Some((picture, self.serial));
        self.is_stale = false;
        connection.flush()?;
        Ok(())
    }

    /// The buffer as the server knows it, for a picture of this size. `None` when the server will not have it.
    fn attach(
        &mut self,
        connection: &RustConnection,
        Picture { buffer, size }: Picture,
    ) -> Result<Option<Attached>, Error> {
        let before = self.attachment(buffer);
        if let Some(attached) = before.filter(|attached| attached.size == size) {
            return Ok(Some(attached));
        }
        if let Some(attached) = before {
            detach(connection, attached)?;
        }
        let made = self.make(connection, buffer, size)?;
        if let Some(slot) = self.attached.get_mut(buffer.number()) {
            *slot = made;
        }
        Ok(made)
    }

    fn make(
        &mut self,
        connection: &RustConnection,
        buffer: Buffer,
        size: Size,
    ) -> Result<Option<Attached>, Error> {
        let Ok(file) = self.buffers.get(buffer).try_clone() else {
            return Ok(None);
        };
        let segment = connection.generate_id()?;
        // For a picture right on it the server wants to be allowed to write, which nobody asks it to.
        let is_direct = self.support.is_direct;
        if connection.shm_attach_fd(segment, file, !is_direct)?.check().is_err() {
            return Ok(None);
        }
        let (w, h, depth) = (side(size.w()), side(size.h()), self.depth);
        let mut pixmap = connection.generate_id()?;
        let window = self.window;
        if is_direct {
            let made = connection.shm_create_pixmap(pixmap, window, w, h, depth, segment, 0)?;
            if made.check().is_ok() {
                return Ok(Some(Attached { size, segment, pixmap }));
            }
            // It says it can and cannot: by a copy from here on.
            self.support.is_direct = false;
            pixmap = connection.generate_id()?;
        }
        if connection.create_pixmap(depth, pixmap, window, w, h)?.check().is_err() {
            connection.shm_detach(segment)?;
            return Ok(None);
        }
        Ok(Some(Attached { size, segment, pixmap }))
    }

    /// The server has shown a picture, or passed it over.
    pub(crate) fn completed(
        &mut self,
        connection: &RustConnection,
        event: &CompleteNotifyEvent,
    ) -> Result<(), Error> {
        let is_it = |coming: &mut (Picture, u32)| coming.1 == event.serial;
        if event.kind != CompleteKind::PIXMAP {
            return Ok(());
        }
        let Some((picture, _)) = self.coming.take_if(is_it) else {
            return Ok(());
        };
        let at = Time(event.ust.saturating_mul(1000));
        self.count(at, event.msc);
        if event.mode == CompleteMode::SKIP {
            self.free(Some(picture.buffer));
            return self.hurry(connection);
        }
        let before = self.shown.replace(picture);
        if self.is_stale || before.is_some_and(|before| before.size != picture.size) {
            // It was drawn over what covers it by now, or leaves something of the last one.
            self.spoiled.extend(self.room.covers.iter().map(|c| c.intersect(self.room.rect)));
            self.repair(connection)?;
            // What was drawn of the last picture meanwhile has been read after this.
            connection.sync()?;
        }
        self.is_stale = false;
        let interval = self.refresh.and_then(|refresh| refresh.interval);
        self.news.push_back(FilmNews::Shown { buffer: picture.buffer, at, interval });
        self.free(before.map(|before| before.buffer));
        self.hurry(connection)?;
        // It came with other letters than there are now, and there is no next picture yet to bring them.
        match self.owed.take() {
            Some(part) if self.coming.is_none() => self.draw(connection, part),
            Some(_) | None => Ok(()),
        }
    }

    /// Notes a refresh.
    fn count(&mut self, at: Time, number: u64) {
        /// Of screens there are.
        const LIKELY: std::ops::Range<Duration> =
            Duration::from_millis(1)..Duration::from_millis(200);
        let known = self.refresh.and_then(|refresh| refresh.interval);
        let measured = self.refresh.and_then(|before| {
            let count = number.checked_sub(before.number).filter(|&count| count > 0)?;
            let interval = nanos(at.since(before.at)).checked_div(count)?;
            Some(Duration::from_nanos(interval)).filter(|interval| LIKELY.contains(interval))
        });
        // One that came late, or was told late, counts for little.
        let mean = |(known, new): (Duration, Duration)| {
            known.saturating_mul(7).saturating_add(new).checked_div(8).unwrap_or(known)
        };
        let interval = known.zip(measured).map(mean).or(measured).or(known);
        self.refresh = Some(Refresh { at, number, interval });
    }
}

fn detach(connection: &RustConnection, attached: Attached) -> Result<(), Error> {
    connection.free_pixmap(attached.pixmap)?;
    connection.shm_detach(attached.segment)?;
    Ok(())
}

/// The server need not keep these any longer.
fn free(connection: &RustConnection, letters: Vec<(Arc<File>, Drawn)>) -> Result<(), Error> {
    for (_, Drawn { paint, pixmap, .. }) in letters {
        connection.render_free_picture(paint)?;
        connection.free_pixmap(pixmap)?;
    }
    Ok(())
}

/// Blends letters onto a picture, with their corner at that of a rectangle.
fn put_letters(
    connection: &RustConnection,
    letters: Drawn,
    onto: Paint,
    to: Rect,
) -> Result<(), Error> {
    let (x, y) = (offset(to.x()), offset(to.y()));
    let (w, h) = (side(to.w()), side(to.h()));
    let (over, none) = (PictOp::OVER, x11rb::NONE);
    connection.render_composite(over, letters.paint, none, onto, 0, 0, 0, 0, x, y, w, h)?;
    Ok(())
}

/// Lets a graphics context draw in these alone.
fn clip(connection: &RustConnection, gc: Gcontext, rects: &[Rect]) -> Result<(), Error> {
    let rects = rectangles(rects, Point::new(0, 0));
    connection.set_clip_rectangles(ClipOrdering::UNSORTED, gc, 0, 0, &rects)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn any_rect() -> impl Strategy<Value = Rect> {
        (0..30_i32, 0..30_i32, 0..20_i32, 0..20_i32).prop_map(|(x, y, w, h)| Rect::new(x, y, w, h))
    }

    proptest! {
        #[test]
        fn every_pixel_is_drawn_by_one(rect in any_rect(), covers in prop::collection::vec(any_rect(), 0..4), w in 0..30_i32, h in 0..30_i32) {
            let room = Room { rect, covers, ..Room::default() };
            let size = Size::new(w, h);
            let (picture, black) = room.parts(size);
            let outside = room.outside();
            for at in (0..40).flat_map(|y| (0..40).map(move |x| Point::new(x, y))) {
                let count = |rects: &[Rect]| rects.iter().filter(|rect| rect.contains(at)).count();
                let is_covered = room.covers.iter().any(|cover| cover.contains(at));
                let is_ours = rect.contains(at) && !is_covered;
                let is_picture = is_ours && room.place(size).contains(at);
                prop_assert_eq!(count(&picture), usize::from(is_picture));
                prop_assert_eq!(count(&black), usize::from(is_ours && !is_picture));
                prop_assert_eq!(count(&outside) > 0, !is_ours);
            }
        }
    }

    #[test]
    fn a_file_grows_and_never_shrinks_and_holds_what_fits() {
        let buffers = Buffers::new().unwrap();
        let (small, large) = (Size::new(10, 10), Size::new(20, 10));
        let first = Buffer::ALL[0];
        assert!(!buffers.holds(first, small), "it is empty");
        buffers.make_room(large).unwrap();
        buffers.make_room(small).unwrap();
        assert!(buffers.holds(first, large) && !buffers.holds(first, Size::new(20, 11)));
        assert!(buffers.get(first).set_len(10).is_err(), "it is sealed");
        for size in [(0, 5), (5, -1), (MAX_SIDE + 1, 1)] {
            let size = Size::new(size.0, size.1);
            assert!(buffers.make_room(size).is_err() && !buffers.holds(first, size), "{size:?}");
        }
        assert_eq!(Buffer::from_number(3).map(Buffer::number), Some(3));
        assert_eq!(Buffer::from_number(4), None);
    }
}
