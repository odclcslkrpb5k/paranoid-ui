//! Pictures of each format, as a program that shows any file reads them.

use paranoid_ui_base::{Image, Size};
use paranoid_ui_image::{Format, ImageError, ImageFile, NoFonts, ReadImage};
use proptest::prelude::*;

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../../../fixtures/images/", $name))
    };
}

const RGBA: &[u8] = fixture!("rgba.png");
const TURNED: &[u8] = fixture!("turned.jpg");
const CYAN: &[u8] = fixture!("cyan.jpg");
const PART: &[u8] = fixture!("part.gif");
const TURNED_WEBP: &[u8] = fixture!("turned.webp");
const MOVING: &[u8] = fixture!("moving.webp");
const BADGE: &[u8] = fixture!("badge.svg");

/// Room for any of them.
const ROOMY: Size = Size::new(1000, 1000);

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn read(bytes: &[u8], room: Size) -> ReadImage {
    ImageFile::new(bytes).unwrap().read(room, &NoFonts).unwrap()
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn pixel(image: &Image, x: i32, y: i32) -> [u8; 4] {
    let at = y.saturating_mul(image.size().w()).saturating_add(x);
    *image.pixels().get(usize::try_from(at).unwrap()).unwrap()
}

/// Of colours that went through JPEG.
fn is_near(pixel: [u8; 4], wanted: [u8; 3]) -> bool {
    let [r, g, b, a] = pixel;
    [r, g, b].iter().zip(wanted).all(|(&is, wanted)| is.abs_diff(wanted) < 12) && a == 255
}

#[test]
fn what_a_file_is_and_how_large_is_known_before_it_is_read() {
    let known = |bytes: &[u8]| {
        let file = ImageFile::new(bytes).unwrap();
        (file.format(), file.size())
    };
    assert_eq!(known(RGBA), (Format::Png, Size::new(2, 2)));
    assert_eq!(known(TURNED), (Format::Jpeg, Size::new(48, 64)), "it is stored on its side");
    assert_eq!(known(PART), (Format::Gif, Size::new(20, 10)));
    assert_eq!(known(TURNED_WEBP), (Format::Webp, Size::new(48, 64)), "on its side as well");
    assert_eq!(known(MOVING), (Format::Webp, Size::new(6, 4)));
    assert_eq!(known(BADGE), (Format::Svg, Size::new(90, 20)));
    for other in [&b""[..], b"plain text", b"RIFF\0\0\0\0WAVE", b"BM", b"<html></html>"] {
        assert!(matches!(ImageFile::new(other), Err(ImageError::Unknown)), "{other:?}");
    }
    // The first bytes of one, and nothing after them.
    for cut in [&b"\x89PNG"[..], b"\xff\xd8\xff", b"GIF89a", b"RIFF\0\0\0\0WEBP"] {
        assert!(ImageFile::new(cut).is_err_and(|why| !matches!(why, ImageError::Unknown)));
    }
}

#[test]
fn a_photograph_is_upright_and_as_large_as_asked() {
    // Stored: red and green above blue and yellow. Turned to the right that is this.
    let corners = [[30, 30, 220], [220, 30, 30], [230, 210, 40], [30, 180, 30]];
    let rooms = [ROOMY, Size::new(24, 99), Size::new(99, 8)];
    for (file, room) in [TURNED, TURNED_WEBP].iter().flat_map(|file| rooms.map(|room| (file, room)))
    {
        let read = read(file, room);
        assert!(read.is_whole);
        let (w, h) = (read.image.size().w(), read.image.size().h());
        let expected = [(48, 64), (24, 32), (6, 8)];
        assert!(expected.contains(&(w, h)), "{w} {h}");
        let places = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)];
        for ((x, y), wanted) in places.into_iter().zip(corners) {
            let pixel = pixel(&read.image, x, y);
            assert!(is_near(pixel, wanted), "{x} {y} of {w} {h}: {pixel:?} {wanted:?}");
        }
    }
}

#[test]
fn inks_are_shown_as_colours() {
    let read = read(CYAN, ROOMY);
    assert_eq!(read.image.size(), Size::new(16, 8));
    assert!(is_near(pixel(&read.image, 7, 4), [0, 255, 255]), "{:?}", pixel(&read.image, 7, 4));
}

#[test]
fn an_image_on_a_part_of_the_screen_stays_there() {
    let read = read(PART, ROOMY);
    assert_eq!((read.image.size(), read.is_whole), (Size::new(20, 10), true));
    let inked: Vec<(i32, i32)> = (0..10)
        .flat_map(|y| (0..20).map(move |x| (x, y)))
        .filter(|&(x, y)| pixel(&read.image, x, y) == [200, 10, 10, 255])
        .collect();
    assert_eq!(inked, [(6, 3), (7, 3), (8, 3), (9, 3), (6, 4), (7, 4), (8, 4), (9, 4)]);
    assert_eq!(pixel(&read.image, 0, 0), [0; 4]);
}

#[test]
fn an_animation_shows_its_first_image() {
    let read = read(MOVING, ROOMY);
    assert_eq!((read.image.size(), read.is_whole), (Size::new(6, 4), true));
    assert_eq!(pixel(&read.image, 1, 2), [200, 10, 10, 255]);
    assert_eq!(pixel(&read.image, 4, 0), [10, 20, 200, 128]);
    assert_eq!(pixel(&read.image, 0, 0)[3], 0);
}

#[test]
fn a_drawing_is_sharp_at_any_size() {
    for (room, size) in [
        (Size::new(90, 90), (90, 20)),
        (Size::new(45, 90), (45, 10)),
        (Size::new(900, 200), (900, 200)),
        (Size::new(i32::MAX, i32::MAX), (4096, 910)),
    ] {
        let read = read(BADGE, room);
        assert_eq!((read.image.size().w(), read.image.size().h()), size);
        let (w, h) = size;
        assert_eq!(pixel(&read.image, w / 9, h / 2), [0x55, 0x55, 0x55, 255]);
        assert_eq!(pixel(&read.image, w * 8 / 9, h / 2), [0x44, 0xcc, 0x11, 255]);
        assert!(pixel(&read.image, 0, 0)[3] < 200, "its corners are round");
    }
    // Others are made smaller only.
    assert_eq!(read(RGBA, ROOMY).image.size(), Size::new(2, 2));
    assert_eq!(ImageFile::new(RGBA).unwrap().size_in(Size::new(0, -5)), Size::new(1, 1));
}

#[test]
fn a_file_cut_short_says_so() {
    let whole = ImageFile::new(TURNED).unwrap().read(ROOMY, &NoFonts).unwrap();
    let cut = read(&TURNED[..TURNED.len() - 40], ROOMY);
    assert!(whole.is_whole && !cut.is_whole);
    assert_eq!(cut.image.size(), whole.image.size());
}

#[test]
fn a_drawing_made_to_take_for_ever_ends() {
    // Each group has the one before it ten times: ten thousand million squares.
    let mut bomb = String::from("<svg xmlns='http://www.w3.org/2000/svg' width='64' height='64'>");
    bomb.push_str("<g id='a0'><rect width='9' height='9'/></g>");
    for level in 1..=10 {
        let uses = format!("<use href='#a{}'/>", level - 1).repeat(10);
        bomb.extend([format!("<g id='a{level}'>{uses}</g>")]);
    }
    bomb.push_str("</svg>");
    let read = read(bomb.as_bytes(), ROOMY);
    assert!(!read.is_whole);
}

proptest! {
    /// Whatever is wrong with a file, there is an error or a picture of the size that was said.
    #[test]
    fn a_damaged_file_costs_itself_at_most(
        which in 0..7_usize,
        damage in prop::collection::vec((any::<prop::sample::Index>(), any::<u8>()), 0..8),
        keep in any::<prop::sample::Index>(),
        is_cut in any::<bool>(),
        room in (1..200_i32, 1..200_i32),
    ) {
        let mut data = [RGBA, TURNED, CYAN, PART, BADGE, TURNED_WEBP, MOVING][which].to_vec();
        for (at, value) in damage {
            let length = data.len();
            data[at.index(length)] = value;
        }
        if is_cut {
            data.truncate(keep.index(data.len()));
        }
        let room = Size::new(room.0, room.1);
        if let Ok(file) = ImageFile::new(&data)
            && i64::from(file.size().w()).saturating_mul(file.size().h().into()) < 4_000_000
            && let Ok(read) = file.read(room, &NoFonts)
        {
            prop_assert_eq!(read.image.size(), file.size_in(room));
        }
    }
}
