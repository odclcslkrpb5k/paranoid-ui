//! Films: what is really on the screen, and what is told of it. Another process would write the pictures.

use std::fs::File;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::FileExt as _;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use paranoid_ui_base::{Canvas, Color, Event, Point, Rect, Size};
use paranoid_ui_x11::{
    Asked, Buffer, Buffers, Display, FilmNews, Incoming, Letters, Options, Room, Time, WindowId,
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
            at_pointer: false,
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

/// Typing is seen a refresh sooner so.
#[test]
fn what_is_no_film_waits_for_no_refresh() {
    let mut desk = Desk::new();
    let id = desk.open();
    let mut time = |is_at_once: bool| {
        let room = Room { rect: ROOM, is_at_once, ..Room::default() };
        desk.display.set_film(id, Some((&desk.buffers, room))).unwrap();
        let mut times: Vec<Duration> = (0..15)
            .map(|n| {
                let buffer = desk.draw(n % 2, SMALL, if n % 2 == 0 { RED } else { GREEN });
                let asked = Time::now();
                desk.show(id, buffer, SMALL);
                let at = desk.await_shown(buffer);
                // Not in step with the refreshes.
                sleep(Duration::from_millis(5));
                at.since(asked)
            })
            .collect();
        times.sort_unstable();
        times[times.len() / 2]
    };
    let (waited, at_once) = (time(false), time(true));
    assert!(at_once < Duration::from_millis(4), "{at_once:?}");
    assert!(waited > Duration::from_millis(6), "a film's pictures do wait: {waited:?}");
    assert_eq!(desk.pixel(200, 150), RED, "it is there");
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

/// Letters in a rectangle, all of one colour. The first row of them is half transparent.
#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "a test helper: a panic is the failure"
)]
fn letters(place: Rect, color: Color) -> Letters {
    let [blue, green, red, _] = color_bytes(color);
    let count = |side: i32| usize::try_from(side).unwrap();
    let mut pixels = vec![[blue / 2, green / 2, red / 2, 128]; count(place.w())];
    pixels.resize(count(place.w()) * count(place.h()), [blue, green, red, 255]);
    Letters::new(place, &pixels).unwrap()
}

fn with(letters: &[Letters]) -> Room {
    Room { rect: ROOM, covers: vec![CONTROLS], letters: letters.to_vec(), ..Room::default() }
}

#[test]
fn letters_are_blended_onto_every_picture_and_leave_nothing_behind() {
    let mut desk = Desk::new();
    let id = desk.open();
    let first = letters(Rect::new(150, 100, 20, 10), GREEN);
    let place = |desk: &mut Desk, letters: &[Letters]| {
        desk.display.set_film(id, Some((&desk.buffers, with(letters)))).unwrap();
    };
    place(&mut desk, std::slice::from_ref(&first));
    desk.display.present(id, &white(), Rect::new(0, 0, 400, 300)).unwrap();
    for (number, color) in [(0, RED), (1, BLUE), (2, RED)] {
        let buffer = desk.draw(number, FULL, color);
        desk.show(id, buffer, FULL);
        desk.await_shown(buffer);
        assert_eq!([desk.pixel(150, 101), desk.pixel(169, 109)], [GREEN; 2]);
        assert_eq!([desk.pixel(149, 101), desk.pixel(170, 105), desk.pixel(150, 110)], [color; 3]);
        // Half of each.
        let half = if color == RED { Color::rgb(127, 127, 0) } else { Color::rgb(0, 127, 127) };
        assert_eq!(desk.pixel(155, 100), half);
        assert_eq!(desk.pixel(200, 230), WHITE, "the controls");
        // The memory that the pictures come in belongs to whoever draws them.
        let mut pixel = [0; 4];
        let file = File::from(desk.buffers.file(buffer).try_clone_to_owned().unwrap());
        file.read_exact_at(&mut pixel, (55 * 200 + 55) * 4).unwrap();
        assert_eq!(pixel, color_bytes(color));
    }
    // Others while the film stands still: where the first were, it is there again.
    let second = letters(Rect::new(180, 100, 6, 6), BLUE);
    place(&mut desk, std::slice::from_ref(&second));
    assert_eq!([desk.pixel(150, 105), desk.pixel(182, 103)], [RED, BLUE]);
    // Two, and none.
    place(&mut desk, &[first.clone(), second]);
    assert_eq!([desk.pixel(150, 105), desk.pixel(182, 103)], [GREEN, BLUE]);
    place(&mut desk, &[]);
    assert_eq!([desk.pixel(150, 105), desk.pixel(182, 103)], [RED; 2]);
    // They lie over the black around a small picture too, and half over it.
    let small = desk.draw(0, SMALL, BLUE);
    desk.show(id, small, SMALL);
    desk.await_shown(small);
    let across = letters(Rect::new(140, 120, 20, 10), GREEN);
    place(&mut desk, &[across]);
    assert_eq!([desk.pixel(141, 125), desk.pixel(158, 125)], [GREEN; 2]);
    assert_eq!([desk.pixel(139, 125), desk.pixel(161, 125)], [BLACK, BLUE]);
    place(&mut desk, &[]);
    assert_eq!([desk.pixel(141, 125), desk.pixel(158, 125)], [BLACK, BLUE]);
}

#[test]
fn letters_that_come_while_a_picture_is_on_its_way_are_seen_with_no_other() {
    let mut desk = Desk::new();
    let id = desk.open();
    desk.display.set_film(id, Some((&desk.buffers, with(&[])))).unwrap();
    let red = desk.draw(0, FULL, RED);
    desk.show(id, red, FULL);
    let text = letters(Rect::new(150, 100, 20, 10), GREEN);
    desk.display.set_film(id, Some((&desk.buffers, with(&[text])))).unwrap();
    desk.await_shown(red);
    assert_eq!(desk.pixel(155, 105), GREEN);
    // And the other way round: they go while one that has them is on its way.
    let blue = desk.draw(1, FULL, BLUE);
    desk.show(id, blue, FULL);
    desk.display.set_film(id, Some((&desk.buffers, with(&[])))).unwrap();
    desk.await_shown(blue);
    assert_eq!(desk.pixel(155, 105), BLUE);
}

/// Thirty numbers beside a picture, of which one changes: the rest stay, and are where they were.
#[test]
fn letters_that_were_there_stay_when_others_come_or_all_move() {
    let mut desk = Desk::new();
    let id = desk.open();
    let place = |desk: &mut Desk, letters: &[Letters]| {
        desk.display.set_film(id, Some((&desk.buffers, with(letters)))).unwrap();
    };
    let all: Vec<Letters> =
        (0..30).map(|n| letters(Rect::new(110 + n * 6, 100, 4, 4), GREEN)).collect();
    place(&mut desk, &all);
    let red = desk.draw(0, FULL, RED);
    desk.show(id, red, FULL);
    desk.await_shown(red);
    let at = |desk: &mut Desk, n: i16| desk.pixel(112 + n * 6, 102);
    assert_eq!([at(&mut desk, 0), at(&mut desk, 29)], [GREEN; 2]);
    let mut others = all.clone();
    others[7] = letters(all[7].place(), BLUE);
    others.swap_remove(0);
    place(&mut desk, &others);
    assert_eq!([0, 6, 7, 8, 29].map(|n| at(&mut desk, n)), [RED, GREEN, BLUE, GREEN, GREEN]);
    // The same pictures somewhere else.
    let moved: Vec<Letters> =
        others.iter().map(|one| one.at(Point::new(one.place().x(), 130))).collect();
    place(&mut desk, &moved);
    assert_eq!([at(&mut desk, 6), at(&mut desk, 7)], [RED; 2]);
    assert_eq!([desk.pixel(112 + 36, 132), desk.pixel(112 + 42, 132)], [GREEN, BLUE]);
    place(&mut desk, &[]);
    assert_eq!(desk.pixel(112 + 42, 132), RED);
}

#[test]
fn letters_have_as_many_pixels_as_their_place() {
    let place = Rect::new(0, 0, 3, 2);
    let pixels = [[1, 2, 3, 4]; 6];
    assert_eq!(Letters::new(place, &pixels).unwrap().pixels().unwrap(), pixels);
    assert!(Letters::new(place, &pixels[1..]).is_err());
    assert!(Letters::new(Rect::default(), &[]).is_err());
}
