//! Pictures that this program did not draw, on their way from shared memory to a part of a window: the
//! frames of a film. Whoever draws them writes into sealed memory files, and may be a process that is allowed
//! nothing else. Nothing here ever reads a pixel.
//!
//! That part of the window is not drawn to by anything else: what covers it is cut out of it, and it is cut
//! out of all other drawing. The Present extension puts a picture there between two refreshes of the screen, and
//! says when that was.

use std::collections::VecDeque;
use std::fs::File;
use std::io::{ErrorKind, Result as IoResult};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::sync::Arc;
use std::time::Duration;

use paranoid_ui_base::{MAX_SIDE, Point, Rect, Size};
use rustix::fs::{MemfdFlags, SealFlags, fcntl_add_seals, memfd_create};
use rustix::time::{ClockId, clock_gettime};
use x11rb::connection::Connection as _;
use x11rb::protocol::present::{
    CompleteKind, CompleteMode, CompleteNotifyEvent, ConnectionExt as _, EventMask, Option as How,
};
use x11rb::protocol::shm::{ConnectionExt as _, Seg};
use x11rb::protocol::xfixes::{ConnectionExt as _, Region};
use x11rb::protocol::xproto::{
    ConnectionExt as _, CreateGCAux, Gcontext, ImageFormat, Pixmap, Rectangle,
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
            let flags = MemfdFlags::CLOEXEC | MemfdFlags::ALLOW_SEALING;
            let fd = memfd_create("paranoid-ui film", flags)?;
            fcntl_add_seals(&fd, SealFlags::SHRINK | SealFlags::SEAL)?;
            Ok(File::from(fd))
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
    /// refreshes follow at the interval, as soon as that is known.
    Shown { buffer: Buffer, at: Time, interval: Option<Duration> },
    /// Another is there in its place, or was shown instead of it. It may be written to.
    Free(Buffer),
    /// It cannot be shown: the file is too short for it, the size is none, or this display shares no memory with
    /// us, as a remote one. It may be written to.
    Refused(Buffer),
}

/// The part of a window that a film has, and what lies over it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Room {
    pub rect: Rect,
    /// Widgets.
    pub covers: Vec<Rect>,
    /// The shape of letters, which may be thousands of these. The server is told them once, and not with each picture.
    pub letters: Arc<[Rect]>,
}

impl Room {
    /// Where a picture is: in the middle, and cut if it is larger.
    fn place(&self, size: Size) -> Rect {
        Rect::new(self.rect.center(size.w()), self.rect.middle(size.h()), size.w(), size.h())
    }

    /// What is seen of a picture, and what stays black around it: both without regard to the letters.
    fn parts(&self, size: Size) -> (Vec<Rect>, Vec<Rect>) {
        let place = self.place(size);
        let picture = without(vec![place.intersect(self.rect)], &self.covers);
        (picture, without(without(vec![self.rect], &self.covers), &[place]))
    }

    /// Everything that is not the film's, but for the letters.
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
}

impl Support {
    /// `None` when it cannot show films. Asked before anything else here is.
    pub(crate) fn of(connection: &RustConnection) -> Option<Self> {
        let shm = connection.shm_query_version().ok()?.reply().ok()?;
        let present = connection.present_query_version(1, 0).ok()?.reply().ok()?;
        // Regions came with the second version.
        let fixes = connection.xfixes_query_version(2, 0).ok()?.reply().ok()?;
        let is_enough = (shm.major_version, shm.minor_version) >= (1, 2)
            && present.major_version >= 1
            && fixes.major_version >= 2;
        let is_plain = shm.pixmap_format == u8::from(ImageFormat::Z_PIXMAP);
        is_enough.then_some(Self { is_direct: shm.shared_pixmaps && is_plain })
    }
}

/// A buffer as the server knows it.
#[derive(Clone, Copy, Debug)]
struct Attached {
    size: Size,
    segment: Seg,
    pixmap: Pixmap,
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
    /// What is seen of a picture of this size, from the picture's corner.
    seen: Region,
    seen_of: Option<Size>,
    /// The letters over it, and two to work with.
    letters: Region,
    scratch: Region,
    part: Region,
    shown: Option<Picture>,
    /// The server was asked to show it, under this number.
    coming: Option<(Picture, u32)>,
    waiting: Option<(Picture, Option<Time>)>,
    serial: u32,
    refresh: Option<Refresh>,
    /// The picture that is coming was cut for another room.
    is_stale: bool,
    /// Other letters are to be drawn before the next picture is handed over: since when.
    held: Option<Time>,
    pub(crate) news: VecDeque<FilmNews>,
    /// What it has drawn over that is not its own.
    pub(crate) spoiled: Vec<Rect>,
}

/// Without knowing better: 60 a second.
const USUAL: Duration = Duration::from_nanos(16_666_667);

/// The next picture waits no longer than this for other letters: whoever was to draw them may have no reason to any more.
const HOLD: Duration = Duration::from_millis(250);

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
        let (seen, events) = (connection.generate_id()?, connection.generate_id()?);
        let (letters, scratch) = (connection.generate_id()?, connection.generate_id()?);
        let part = connection.generate_id()?;
        // Drawing with it is black.
        let look = CreateGCAux::new().graphics_exposures(0).foreground(0);
        connection.create_gc(inside, window, &look)?;
        connection.create_gc(outside, window, &look)?;
        for region in [seen, letters, scratch, part] {
            connection.xfixes_create_region(region, &[])?;
        }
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
            seen,
            seen_of: None,
            letters,
            scratch,
            part,
            shown: None,
            coming: None,
            waiting: None,
            serial: 0,
            refresh: None,
            is_stale: false,
            held: None,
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
        for region in [self.seen, self.letters, self.scratch, self.part] {
            connection.xfixes_destroy_region(region)?;
        }
        connection.free_gc(self.inside)?;
        connection.free_gc(self.outside)?;
        Ok(())
    }

    pub(crate) fn set_room(
        &mut self,
        connection: &RustConnection,
        room: Room,
    ) -> Result<(), Error> {
        self.held = None;
        if room == self.room {
            return Ok(());
        }
        let before = std::mem::replace(&mut self.room, room);
        // Other subtitles, and all else as it was: only what they leave has to be drawn, which is far less than a picture.
        let is_text = before.rect == self.room.rect && before.covers == self.room.covers;
        self.seen_of = None;
        let none = Point::new(0, 0);
        connection.xfixes_set_region(self.letters, &rectangles(&self.room.letters, none))?;
        let outside = rectangles(&self.room.outside(), none);
        connection.xfixes_set_region(self.scratch, &outside)?;
        connection.xfixes_union_region(self.scratch, self.letters, self.scratch)?;
        connection.xfixes_set_gc_clip_region(self.outside, self.scratch, 0, 0)?;
        if is_text {
            self.draw(connection, Some(&before.letters))?;
        } else {
            self.repair(connection)?;
        }
        // One that waited for this goes first: it is cut for the letters now, and they have until it comes to be drawn.
        self.hurry(connection)
    }

    /// Whether this room can be set now. A picture that is under way was cut for the letters there are, and would be drawn over
    /// others: they have to wait for it, and then the next one waits for them.
    pub(crate) fn makes_way(&mut self, room: &Room) -> bool {
        let is_text = room.rect == self.room.rect && room.covers == self.room.covers;
        let is_in_the_way = is_text && self.coming.is_some() && room.letters != self.room.letters;
        if is_in_the_way && self.held.is_none() {
            self.held = Some(Time::now());
        }
        !is_in_the_way
    }

    /// Lets the film draw in these alone, or in what of them is in `part`, and not where letters are.
    fn clip(
        &self,
        connection: &RustConnection,
        rects: &[Rect],
        part: Option<Region>,
    ) -> Result<(), Error> {
        let rects = rectangles(rects, Point::new(0, 0));
        connection.xfixes_set_region(self.scratch, &rects)?;
        connection.xfixes_subtract_region(self.scratch, self.letters, self.scratch)?;
        if let Some(part) = part {
            connection.xfixes_intersect_region(self.scratch, part, self.scratch)?;
        }
        connection.xfixes_set_gc_clip_region(self.inside, self.scratch, 0, 0)?;
        Ok(())
    }

    /// Has the server know what is seen of a picture of this size.
    fn see(&mut self, connection: &RustConnection, size: Size) -> Result<(), Error> {
        if self.seen_of == Some(size) {
            return Ok(());
        }
        let place = self.room.place(size);
        let (seen, _) = self.room.parts(size);
        connection.xfixes_set_region(self.seen, &rectangles(&seen, Point::new(0, 0)))?;
        connection.xfixes_subtract_region(self.seen, self.letters, self.seen)?;
        let (x, y) = (offset(place.x().saturating_neg()), offset(place.y().saturating_neg()));
        connection.xfixes_translate_region(self.seen, x, y)?;
        self.seen_of = Some(size);
        Ok(())
    }

    /// Draws the picture again that is there already, and black around it.
    pub(crate) fn repair(&mut self, connection: &RustConnection) -> Result<(), Error> {
        self.draw(connection, None)
    }

    /// Draws all of that, or only what is in these.
    fn draw(&mut self, connection: &RustConnection, only: Option<&[Rect]>) -> Result<(), Error> {
        self.is_stale |= self.coming.is_some();
        let shown = self.shown.and_then(|shown| Some((shown, self.attachment(shown.buffer)?)));
        let size = shown.map_or_else(Size::default, |(shown, _)| shown.size);
        let (picture, black) = self.room.parts(size);
        let none = Point::new(0, 0);
        let part = only.map(|rects| {
            connection.xfixes_set_region(self.part, &rectangles(rects, none)).map(|_| self.part)
        });
        let part = part.transpose()?;
        self.clip(connection, &black, part)?;
        connection.poly_fill_rectangle(self.window, self.inside, &rectangles(&black, none))?;
        if let Some((_, attached)) = shown.filter(|_| !picture.is_empty()) {
            self.clip(connection, &picture, part)?;
            let place = self.room.place(size);
            let (x, y) = (offset(place.x()), offset(place.y()));
            let (w, h) = (side(size.w()), side(size.h()));
            let (from, to) = (attached.pixmap, self.window);
            connection.copy_area(from, to, self.inside, 0, 0, x, y, w, h)?;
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
        let held = self.held.map_or(Time(0), |since| since.after(HOLD));
        let Some(time) = not_before else {
            return Some(held);
        };
        let interval = self.refresh.and_then(|refresh| refresh.interval).unwrap_or(USUAL);
        // The server is told for which refresh it is, if we know that. Otherwise the next one after that
        // moment has to be it.
        let ahead = if self.refresh_for(time).is_some() {
            interval.saturating_mul(3).checked_div(2).unwrap_or(interval)
        } else {
            Duration::ZERO
        };
        Some(time.before(ahead).max(held))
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
        let place = self.room.place(picture.size);
        let origin = Point::new(place.x(), place.y());
        self.see(connection, picture.size)?;
        self.serial = self.serial.wrapping_add(1);
        let target = not_before.and_then(|time| self.refresh_for(time)).unwrap_or(0);
        connection.present_pixmap(
            self.window,
            attached.pixmap,
            self.serial,
            x11rb::NONE,
            self.seen,
            offset(origin.x),
            offset(origin.y),
            x11rb::NONE,
            x11rb::NONE,
            x11rb::NONE,
            // Never by turning the whole screen over to it: what covers the picture would not be seen.
            How::COPY.into(),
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
            let letters = self.room.letters.iter();
            self.spoiled.push(letters.fold(Rect::default(), |all, &part| all.union(part)));
            self.repair(connection)?;
            // What was drawn of the last picture meanwhile has been read after this.
            connection.sync()?;
        }
        self.is_stale = false;
        let interval = self.refresh.and_then(|refresh| refresh.interval);
        self.news.push_back(FilmNews::Shown { buffer: picture.buffer, at, interval });
        self.free(before.map(|before| before.buffer));
        self.hurry(connection)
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
