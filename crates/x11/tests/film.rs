//! Films: what is really on the screen, and what is told of it. Another process would write the pictures.

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::FileExt as _;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Canvas, Color, Event, Rect, Size};
use paranoid_ui_x11::{
    Asked, Buffer, Buffers, Display, FilmNews, Incoming, Options, Room, Time, WindowId,
};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
use x11rb::rust_connection::RustConnection;

/// Far longer than anything here takes.
const PATIENCE: Duration = Duration::from_secs(20);

/// The server, a program of ours, and one that looks at the screen.
struct Desk {
    server: Child,
    display: Display,
    other: RustConnection,
    root: u32,
    buffers: Buffers,
}

impl Drop for Desk {
    fn drop(&mut self) {
        drop(self.server.kill());
        drop(self.server.wait());
    }
}

#[expect(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::arithmetic_side_effects,
    clippy::indexing_slicing,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new() -> Self {
        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", "400x300x24", "-nolisten", "tcp"])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("Xvfb is installed");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        let name = format!(":{}", number.trim());
        let start = Instant::now();
        // It names its display a moment before it listens.
        let (other, _) = loop {
            match RustConnection::connect(Some(&name)) {
                Ok(connection) => break connection,
                Err(why) => assert!(start.elapsed() < PATIENCE, "{why}"),
            }
            sleep(Duration::from_millis(5));
        };
        let root = other.setup().roots.first().unwrap().root;
        let display = Display::connect(Some(&name)).unwrap();
        Self { server, display, other, root, buffers: Buffers::new().unwrap() }
    }

    /// Opens a window as large as the screen.
    fn open(&mut self) -> WindowId {
        let size = Size::new(400, 300);
        let options = Options {
            title: "Film".into(),
            class: "test".into(),
            size,
            min_size: size,
            icon: None,
            resizable: true,
            parent: None,
            modal: false,
            popup: false,
            asked: Asked::Nobody,
        };
        let id = self.display.open(&options).unwrap();
        // It waits for an answer, so the server has done all of it.
        self.display.desktop().unwrap();
        id
    }

    /// Fills a buffer with a colour, as whoever draws the film would.
    fn draw(&self, buffer: usize, size: Size, color: Color) -> Buffer {
        let buffer = Buffer::from_number(buffer).unwrap();
        self.buffers.make_room(size).unwrap();
        let area = usize::try_from(size.w() * size.h()).unwrap();
        let pixel = color_bytes(color);
        let file = File::from(self.buffers.file(buffer).try_clone_to_owned().unwrap());
        file.write_all_at(&pixel.repeat(area), 0).unwrap();
        buffer
    }

    fn place(&mut self, id: WindowId, rect: Rect, covers: &[Rect]) {
        let room = Room { rect, covers: covers.to_vec(), ..Room::default() };
        self.display.set_film(id, Some((&self.buffers, room))).unwrap();
    }

    fn show(&mut self, id: WindowId, buffer: Buffer, size: Size) {
        self.display.show_film(id, (buffer, size), None).unwrap();
    }

    /// The next thing told of the film, as a program of ours would wait for it.
    fn news(&mut self) -> FilmNews {
        let start = Instant::now();
        loop {
            if let Some(Incoming::Film(_, news)) = self.display.next_incoming().unwrap() {
                return news;
            }
            assert!(start.elapsed() < PATIENCE, "waited too long");
            sleep(Duration::from_millis(1));
        }
    }

    fn await_shown(&mut self, wanted: Buffer) -> Time {
        loop {
            if let FilmNews::Shown { buffer, at, .. } = self.news()
                && buffer == wanted
            {
                return at;
            }
        }
    }

    /// Everything told by now.
    fn all_news(&mut self) -> Vec<Incoming> {
        self.display.desktop().unwrap();
        std::iter::from_fn(|| self.display.next_incoming().unwrap()).collect()
    }

    fn pixel(&mut self, x: i16, y: i16) -> Color {
        self.display.desktop().unwrap();
        let format = ImageFormat::Z_PIXMAP;
        let image = self.other.get_image(format, self.root, x, y, 1, 1, u32::MAX).unwrap();
        let data = image.reply().unwrap().data;
        Color::rgb(data[2], data[1], data[0])
    }
}

fn color_bytes(color: Color) -> [u8; 4] {
    let is = |known: Color| if color == known { 255 } else { 0 };
    [is(BLUE), is(GREEN), is(RED), 0]
}

const RED: Color = Color::rgb(255, 0, 0);
const GREEN: Color = Color::rgb(0, 255, 0);
const BLUE: Color = Color::rgb(0, 0, 255);
const BLACK: Color = Color::rgb(0, 0, 0);
const WHITE: Color = Color::rgb(255, 255, 255);

/// Where the film is, in a window of 400 by 300, and controls over its lower edge.
const ROOM: Rect = Rect::new(100, 50, 200, 200);
const CONTROLS: Rect = Rect::new(100, 220, 200, 30);
const SMALL: Size = Size::new(100, 100);
const FULL: Size = Size::new(200, 200);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn white() -> Canvas {
    let size = Size::new(400, 300);
    let mut canvas = Canvas::new(size).unwrap();
    canvas.fill(Rect::of(size), WHITE);
    canvas
}

#[test]
fn a_picture_is_in_its_place_and_nothing_else_draws_there() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.place(id, ROOM, &[]);
    assert_eq!(desk.pixel(200, 150), BLACK, "before there is one");
    let red = desk.draw(0, SMALL, RED);
    desk.show(id, red, SMALL);
    desk.await_shown(red);
    let (canvas, all) = (white(), Rect::new(0, 0, 400, 300));
    desk.display.present(id, &canvas, all).unwrap();
    for (x, y, color, what) in [
        (150, 100, RED, "its first corner"),
        (249, 199, RED, "its last"),
        (149, 100, BLACK, "beside it"),
        (250, 199, BLACK, "beside it"),
        (99, 150, WHITE, "outside"),
        (300, 150, WHITE, "outside"),
        (200, 250, WHITE, "outside"),
    ] {
        assert_eq!(desk.pixel(x, y), color, "{what}");
    }
    // Back to the window: what it draws is seen again.
    desk.display.set_film(id, None).unwrap();
    while !desk.display.ready(id) {
        desk.all_news();
    }
    desk.display.present(id, &canvas, all).unwrap();
    assert_eq!(desk.pixel(200, 150), WHITE);
}

#[test]
fn controls_lie_over_the_picture_and_it_comes_back_when_they_go() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.place(id, ROOM, &[CONTROLS]);
    let red = desk.draw(0, FULL, RED);
    desk.show(id, red, FULL);
    desk.await_shown(red);
    desk.display.present(id, &white(), Rect::new(0, 0, 400, 300)).unwrap();
    assert_eq!((desk.pixel(200, 219), desk.pixel(200, 220)), (RED, WHITE));
    // The film goes on under them.
    let green = desk.draw(1, FULL, GREEN);
    desk.show(id, green, FULL);
    desk.await_shown(green);
    assert_eq!((desk.pixel(200, 219), desk.pixel(200, 220)), (GREEN, WHITE));
    // Without another picture, for it may stand still.
    desk.place(id, ROOM, &[]);
    assert_eq!(desk.pixel(200, 220), GREEN);
}

/// The picture on its way was cut for the window as it was.
#[test]
fn controls_that_come_while_a_picture_is_on_its_way_are_drawn_again() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.place(id, ROOM, &[]);
    let red = desk.draw(0, FULL, RED);
    desk.show(id, red, FULL);
    desk.place(id, ROOM, &[CONTROLS]);
    let start = Instant::now();
    loop {
        let news = desk.all_news();
        let is_it = |news: &Incoming| matches!(news, Incoming::Window(_, Event::Exposed(rect)) if *rect == CONTROLS);
        if news.iter().any(is_it) {
            break;
        }
        assert!(start.elapsed() < PATIENCE, "nobody said that they are spoiled");
        sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_buffer_is_free_once_another_took_its_place_and_the_newest_waits() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.place(id, ROOM, &[]);
    let colors = [RED, GREEN, BLUE, RED];
    let [a, b, c, d] = [0, 1, 2, 3].map(|n| desk.draw(n, FULL, colors[n]));
    desk.show(id, a, FULL);
    let first = desk.await_shown(a);
    assert!(first <= Time::now().after(Duration::from_millis(50)), "it is on our clock");
    assert!(Time::now().since(first) < PATIENCE, "it is on our clock");
    // One is on its way, and of the others only the last.
    for buffer in [b, c, d] {
        desk.show(id, buffer, FULL);
    }
    assert_eq!(desk.news(), FilmNews::Free(c), "it was never seen");
    let FilmNews::Shown { buffer, at, interval } = desk.news() else { panic!("another") };
    assert_eq!(buffer, b);
    assert!(at > first && interval.is_some());
    assert_eq!(desk.news(), FilmNews::Free(a));
    desk.await_shown(d);
    assert_eq!(desk.news(), FilmNews::Free(b));
    assert!(desk.all_news().is_empty());
    assert_eq!(desk.pixel(200, 150), RED);
    // The same once more is still in use.
    desk.show(id, d, FULL);
    desk.await_shown(d);
    assert!(desk.all_news().is_empty());
}

#[test]
fn a_picture_waits_for_its_time_and_one_that_stands_still_costs_nothing() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.place(id, ROOM, &[]);
    let (a, b) = (desk.draw(0, FULL, RED), desk.draw(1, FULL, GREEN));
    for (buffer, wait) in [(a, 0), (b, 0), (a, 300), (b, 45), (a, 1500)] {
        let time = Time::now().after(Duration::from_millis(wait));
        desk.display.show_film(id, (buffer, FULL), Some(time)).unwrap();
        let at = desk.await_shown(buffer);
        // Xvfb has no screen, and its refreshes are not quite even.
        assert!(at.after(Duration::from_millis(3)) >= time, "too soon, after {wait} ms");
        let late = at.since(time);
        assert!(late < Duration::from_millis(200), "{late:?} late, after {wait} ms");
    }
}

#[test]
fn a_new_size_leaves_nothing_of_the_old_and_files_may_grow_for_it() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.place(id, ROOM, &[]);
    let red = desk.draw(0, FULL, RED);
    desk.show(id, red, FULL);
    desk.await_shown(red);
    let green = desk.draw(1, SMALL, GREEN);
    desk.show(id, green, SMALL);
    desk.await_shown(green);
    assert_eq!((desk.pixel(200, 150), desk.pixel(110, 60)), (GREEN, BLACK));
    // Larger than its room, and in a file that the server knew at another size.
    let large = Size::new(600, 400);
    let blue = desk.draw(0, large, BLUE);
    desk.show(id, blue, large);
    desk.await_shown(blue);
    assert_eq!((desk.pixel(100, 50), desk.pixel(299, 249)), (BLUE, BLUE));
    assert_ne!(desk.pixel(99, 50), BLUE);
}

#[test]
fn what_cannot_be_shown_is_refused_and_does_no_harm() {
    let mut desk = Desk::new();
    let id = desk.open();
    let buffer = desk.draw(0, SMALL, RED);
    desk.show(id, buffer, SMALL);
    assert_eq!(desk.news(), FilmNews::Refused(buffer), "the window has no room for a film");
    desk.place(id, ROOM, &[]);
    for size in [Size::new(100, 101), Size::new(0, 5), Size::new(-1, 5), Size::new(i32::MAX, 9)] {
        desk.show(id, buffer, size);
        assert_eq!(desk.news(), FilmNews::Refused(buffer), "{size:?}");
    }
    desk.show(id, buffer, SMALL);
    desk.await_shown(buffer);
    desk.show(id, buffer, SMALL);
    desk.display.close(id).unwrap();
    assert!(desk.all_news().is_empty());
}

#[test]
fn letters_stay_over_every_picture_and_leave_nothing_behind() {
    let mut desk = Desk::new();
    let id = desk.open();
    let letters = [Rect::new(150, 100, 20, 4), Rect::new(152, 104, 6, 10)];
    let place = |desk: &mut Desk, letters: &[Rect]| {
        let room = Room { rect: ROOM, covers: vec![CONTROLS], letters: letters.into() };
        desk.display.set_film(id, Some((&desk.buffers, room))).unwrap();
    };
    place(&mut desk, &letters);
    desk.display.present(id, &white(), Rect::new(0, 0, 400, 300)).unwrap();
    for (number, color) in [(0, RED), (1, GREEN), (2, BLUE)] {
        let buffer = desk.draw(number, FULL, color);
        desk.show(id, buffer, FULL);
        desk.await_shown(buffer);
        assert_eq!([desk.pixel(150, 100), desk.pixel(157, 113)], [WHITE; 2]);
        assert_eq!([desk.pixel(149, 100), desk.pixel(159, 104), desk.pixel(151, 104)], [color; 3]);
        assert_eq!(desk.pixel(200, 230), WHITE, "the controls");
    }
    // Others, with no other picture: where the first were, the film is there again.
    place(&mut desk, &[Rect::new(180, 100, 5, 5)]);
    assert_eq!([desk.pixel(150, 100), desk.pixel(152, 104)], [BLUE; 2]);
    desk.display.present(id, &white(), Rect::new(180, 100, 5, 5)).unwrap();
    assert_eq!([desk.pixel(180, 100), desk.pixel(185, 100)], [WHITE, BLUE]);
    place(&mut desk, &[]);
    assert_eq!(desk.pixel(180, 100), BLUE);
    // They lie over the black around a small picture too.
    place(&mut desk, &letters);
    desk.display.present(id, &white(), Rect::new(0, 0, 400, 300)).unwrap();
    let last = desk.draw(0, Size::new(20, 20), RED);
    desk.show(id, last, Size::new(20, 20));
    desk.await_shown(last);
    let _ = desk.all_news();
    desk.display.present(id, &white(), Rect::new(0, 0, 400, 300)).unwrap();
    assert_eq!([desk.pixel(150, 100), desk.pixel(149, 100)], [WHITE, BLACK]);
}

#[test]
fn letters_that_come_while_a_picture_is_on_its_way_are_drawn_again() {
    let mut desk = Desk::new();
    let id = desk.open();
    let buffer = desk.draw(0, FULL, RED);
    desk.place(id, ROOM, &[]);
    desk.show(id, buffer, FULL);
    let part = Rect::new(150, 100, 20, 4);
    let room = Room { rect: ROOM, covers: vec![], letters: [part].into() };
    desk.display.set_film(id, Some((&desk.buffers, room))).unwrap();
    desk.display.present(id, &white(), part).unwrap();
    let start = Instant::now();
    let is_told = |news: &Incoming| matches!(news, Incoming::Window(_, Event::Exposed(rect)) if rect.intersect(part) == part);
    while !desk.all_news().iter().any(is_told) {
        assert!(start.elapsed() < PATIENCE, "waited too long");
        sleep(Duration::from_millis(1));
    }
}

/// Whether this comes on the screen in the end.
fn comes(desk: &mut Desk, wanted: Buffer) -> bool {
    let start = Instant::now();
    while start.elapsed() < PATIENCE {
        let is_it = |news: &Incoming| matches!(news, Incoming::Film(_, FilmNews::Shown { buffer, .. }) if *buffer == wanted);
        if desk.all_news().iter().any(is_it) {
            return true;
        }
        sleep(Duration::from_millis(1));
    }
    false
}

#[test]
fn other_letters_wait_for_the_picture_under_way_and_the_next_for_them() {
    let mut desk = Desk::new();
    let id = desk.open();
    let room = |letters: &[Rect]| Room { rect: ROOM, covers: vec![], letters: letters.into() };
    let with = room(&[Rect::new(150, 100, 20, 4)]);
    assert!(desk.display.makes_way(id, &with), "there is no film");
    desk.place(id, ROOM, &[]);
    assert!(desk.display.makes_way(id, &with), "nothing is under way");
    let [red, green, blue] =
        [(0, RED), (1, GREEN), (2, BLUE)].map(|(at, c)| desk.draw(at, FULL, c));
    desk.show(id, red, FULL);
    desk.show(id, green, FULL);
    assert!(!desk.display.makes_way(id, &with));
    assert!(desk.display.makes_way(id, &room(&[])), "it is no other room");
    desk.await_shown(red);
    assert!(desk.display.makes_way(id, &with), "the next is not under way yet");
    desk.display.set_film(id, Some((&desk.buffers, with.clone()))).unwrap();
    desk.display.present(id, &white(), Rect::new(150, 100, 20, 4)).unwrap();
    desk.await_shown(green);
    assert_eq!([desk.pixel(150, 100), desk.pixel(149, 100)], [WHITE, GREEN]);
    // Nobody draws them after all: the film goes on.
    desk.show(id, blue, FULL);
    let last = desk.draw(0, FULL, RED);
    desk.show(id, last, FULL);
    assert!(!desk.display.makes_way(id, &room(&[])));
    assert!(comes(&mut desk, last));
}
