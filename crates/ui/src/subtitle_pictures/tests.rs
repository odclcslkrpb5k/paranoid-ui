use proptest::prelude::*;

use super::*;

const WHITE: [u8; 4] = [255, 255, 255, 255];

fn image(size: (i32, i32), pixel: impl Fn(i32, i32) -> [u8; 4]) -> Image {
    let pixels = (0..size.1).flat_map(|y| (0..size.0).map(move |x| (x, y)));
    Image::new(Size::new(size.0, size.1), pixels.map(|(x, y)| pixel(x, y)).collect()).unwrap()
}

/// All of it, made so large.
fn made(image: &Image, to: (i64, i64)) -> Vec<((i64, i64), Letters)> {
    draw(image, Part { whole: to, across: (0, to.0), down: (0, to.1) })
}

#[test]
fn at_its_own_size_every_pixel_stays() {
    let image = image((9, 7), |x, y| {
        let level = |n: i32| u8::try_from(n).unwrap();
        [level(x * 20), level(y * 30), 7, if (x + y) % 3 == 0 { 255 } else { 128 }]
    });
    let (corner, letters) = made(&image, (9, 7)).remove(0);
    assert_eq!((corner, letters.place()), ((0, 0), Rect::new(0, 0, 9, 7)));
    let weak = |[red, green, blue, opaque]: [u8; 4]| {
        [share(blue, opaque), share(green, opaque), share(red, opaque), opaque]
    };
    let wanted: Vec<Clear> = image.pixels().iter().copied().map(weak).collect();
    assert_eq!(letters.pixels().unwrap(), wanted);
}

/// A new pixel that has a small part of each of thousands: what is lost in rounding these is not lost for the colour.
#[test]
fn a_full_colour_stays_one_however_small_it_gets() {
    let long = image((8000, 1), |_, _| WHITE);
    for to in [1, 2, 7] {
        let [(_, letters)] = &made(&long, (to, 1))[..] else { panic!("one") };
        assert!(letters.pixels().unwrap().iter().all(|pixel| *pixel == [255; 4]), "{to}");
    }
}

#[test]
fn what_is_clear_around_costs_nothing() {
    let dot = image((1920, 1080), |x, y| if (x, y) == (960, 1000) { WHITE } else { [9, 9, 9, 0] });
    let (corner, letters) = made(&dot, (3840, 2160)).remove(0);
    let size = letters.place().size();
    assert!(size.w() <= 6 && size.h() <= 6, "{size:?}");
    assert!(corner.0.abs_diff(1920) <= 2 && corner.1.abs_diff(2000) <= 2, "{corner:?}");
    assert_eq!(made(&image((50, 50), |_, _| [255, 255, 255, 0]), (100, 100)).len(), 0);
    // One line at the top and one at the bottom.
    let two =
        image((800, 600), |_, y| if (20..60).contains(&y) || y > 550 { WHITE } else { [0; 4] });
    let high: Vec<i32> = made(&two, (1600, 1200)).iter().map(|one| one.1.place().h()).collect();
    assert!(matches!(high.as_slice(), [80..=82, 97..=99]), "{high:?}");
}

proptest! {
    /// One colour stays that colour at every size and in every part, and has no dark rim, whatever colour the clear pixels beside it have.
    #[test]
    fn colours_stay_what_they_are(
        size in (1..40_i32, 1..40_i32),
        to in (1..90_i64, 1..90_i64),
        clear in any::<[u8; 3]>(),
        holes in prop::collection::vec((0..40_i32, 0..40_i32), 0..30),
    ) {
        let [r, g, b] = clear;
        let image = image(size, |x, y| if holes.contains(&(x, y)) { [r, g, b, 0] } else { WHITE });
        for (_, letters) in made(&image, to) {
            for [blue, green, red, opaque] in letters.pixels().unwrap() {
                prop_assert_eq!([blue, green, red], [opaque; 3]);
                prop_assert!(!holes.is_empty() || opaque == 255);
            }
        }
    }

    /// A part is what a whole one has there.
    #[test]
    #[expect(clippy::arithmetic_side_effects, reason = "small numbers of a test")]
    fn a_part_is_the_same_as_in_the_whole(
        size in (1..30_i32, 1..30_i32),
        to in (1..70_i64, 1..70_i64),
        across in (0..70_i64, 0..70_i64),
        down in (0..70_i64, 0..70_i64),
        seed in any::<u8>(),
    ) {
        let image = image(size, |x, y| {
            let n = u8::try_from((x * 37 + y * 101 + i32::from(seed)) % 256).unwrap();
            // With clear rows here and there, so that it is cut.
            let is_clear = (y / 6 + i32::from(seed)) % 2 == 0;
            [n, n.wrapping_mul(3), n.wrapping_mul(7), if is_clear { 0 } else { n.wrapping_mul(5) }]
        });
        let some = |(a, b): (i64, i64), side: i64| (a.min(b).min(side), a.max(b).min(side));
        let (across, down) = (some(across, to.0), some(down, to.1));
        let at = |made: &[((i64, i64), Letters)], x: i64, y: i64| {
            let there = made.iter().filter_map(|(corner, letters)| {
                let (x, y) = (x - corner.0, y - corner.1);
                let size = letters.place().size();
                let is_in = (0..size.w().into()).contains(&x) && (0..size.h().into()).contains(&y);
                let place = usize::try_from(y * i64::from(size.w()) + x);
                is_in.then(|| letters.pixels().unwrap()[place.unwrap()])
            });
            let there: Vec<Clear> = there.collect();
            assert!(there.len() < 2, "nothing is blended twice");
            there.first().copied().unwrap_or_default()
        };
        let (whole, part) = (made(&image, to), draw(&image, Part { whole: to, across, down }));
        for (x, y) in [across.0, across.1 - 1].into_iter().zip([down.0, down.1 - 1]) {
            if across.0 < across.1 && down.0 < down.1 {
                prop_assert_eq!(at(&part, x, y), at(&whole, x, y), "{} {}", x, y);
            }
        }
    }

    /// Whatever a stranger's numbers are, nothing is larger than what is seen.
    #[test]
    fn a_place_can_be_anything(
        place in (any::<i32>(), any::<i32>(), any::<i32>(), any::<i32>()),
        near in (-300..300_i32, -300..300_i32, 0..900_i32, 0..900_i32),
        is_near in any::<bool>(),
        of in (-1..2000_i32, -1..2000_i32),
        film in (0..500_i32, 0..400_i32),
    ) {
        let (x, y, w, h) = if is_near { near } else { place };
        let picture = SubtitlePicture::new(image((3, 2), |_, _| WHITE), Rect::new(x, y, w, h), Size::new(of.0, of.1));
        let room = Room { rect: Rect::new(10, 20, 400, 300), ..Room::default() };
        let mut all = SubtitlePictures { all: vec![picture], ..SubtitlePictures::default() };
        all.settle(room.rect, room.place(Size::new(film.0, film.1)));
        for letters in all.letters() {
            prop_assert_eq!(letters.place().intersect(room.rect), letters.place());
        }
    }
}
