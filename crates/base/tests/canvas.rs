//! The canvas from outside: nothing drawn escapes the clip, and the bevel is lit from the top left.

use paranoid_ui_base::{Canvas, CanvasError, Color, Edges, Image, MAX_SIDE, Mask, Rect, Size};
use proptest::prelude::*;

const BLACK: Color = Color::rgb(0, 0, 0);
const INK: Color = Color::rgb(250, 120, 30);
const LIGHT: Color = Color::rgb(255, 255, 255);
const DARK: Color = Color::rgb(90, 90, 90);
const EDGES: Edges = Edges { top_left: LIGHT, bottom_right: DARK };

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn canvas(w: i32, h: i32) -> Canvas {
    Canvas::new(Size::new(w, h)).unwrap()
}

fn any_rect() -> impl Strategy<Value = Rect> {
    let near = -40..60_i32;
    let any = prop_oneof![4 => near, 1 => any::<i32>()];
    (any.clone(), any.clone(), any.clone(), any).prop_map(|(x, y, w, h)| Rect::new(x, y, w, h))
}

proptest! {
    #[test]
    fn drawing_never_leaves_the_clip_or_the_shape(clip in any_rect(), rect in any_rect(), shape in 0..6_u8) {
        let mut c = canvas(20, 16);
        c.clipped(clip, |c| match shape {
            0 => c.fill(rect, INK),
            1 => c.bevel(rect, EDGES),
            2 => c.dotted(rect, INK),
            3 => c.disc(rect, INK, EDGES),
            4 => c.image(rect.x(), rect.y(), &Image::new(Size::new(7, 5), vec![[9, 9, 9, 200]; 35]).unwrap(), 255),
            _ => c.mask(rect.x(), rect.y(), &Mask::new(7, vec![200; 7 * 5]), INK),
        });
        let shape = if shape >= 4 { Rect::new(rect.x(), rect.y(), 7, 5) } else { rect };
        for y in 0..16 {
            for x in 0..20 {
                let inside = clip.intersect(shape).contains(paranoid_ui_base::Point::new(x, y));
                prop_assert!(inside || c.pixel(x, y) == Some(BLACK), "{x},{y} was drawn");
            }
        }
        prop_assert_eq!(c.clip(), Rect::new(0, 0, 20, 16));
    }

    #[test]
    fn a_fill_covers_exactly_its_rectangle(rect in any_rect()) {
        let mut c = canvas(20, 16);
        c.fill(rect, INK);
        for y in 0..16 {
            for x in 0..20 {
                let inside = rect.contains(paranoid_ui_base::Point::new(x, y));
                prop_assert_eq!(c.pixel(x, y), Some(if inside { INK } else { BLACK }));
            }
        }
    }

    #[test]
    fn a_union_holds_both_and_an_intersection_is_in_both(a in any_rect(), b in any_rect()) {
        let (both, common) = (a.union(b), a.intersect(b));
        prop_assert!(a.is_empty() || both.intersect(a) == a);
        prop_assert!(common.is_empty() || (common.intersect(a) == common && common.intersect(b) == common));
    }
}

#[test]
fn a_union_at_the_ends_of_the_numbers_still_holds_both() {
    let far = [i32::MIN, -1_239_844_186, 0, 1_239_844_186, i32::MAX];
    for x in far {
        for w in [1, 100, i32::MAX] {
            let (a, b) = (Rect::new(x, 0, w, 1), Rect::new(i32::MIN, 0, i32::MAX, 1));
            assert_eq!(a.union(b).intersect(a), a, "{x} {w}");
            assert_eq!(a.union(b).intersect(b), b, "{x} {w}");
        }
    }
}

#[test]
fn what_lies_outside_the_clip_is_not_drawn() {
    let mut c = canvas(4, 1);
    c.clipped(Rect::new(1, 0, 2, 1), |c| {
        c.clipped(Rect::new(0, 0, 2, 1), |c| c.fill(Rect::new(-9, -9, 99, 99), INK));
    });
    let row: Vec<_> = (0..4).map(|x| c.pixel(x, 0).unwrap()).collect();
    assert_eq!(row, [BLACK, INK, BLACK, BLACK]);
}

#[test]
fn a_bevel_is_light_above_and_left_and_dark_below_and_right() {
    let mut c = canvas(6, 5);
    c.bevel(Rect::new(1, 1, 4, 3), EDGES);
    let row = |y| (0..6).map(|x| c.pixel(x, y).unwrap()).collect::<Vec<_>>();
    assert_eq!(row(0), [BLACK; 6]);
    assert_eq!(row(1), [BLACK, LIGHT, LIGHT, LIGHT, DARK, BLACK]);
    assert_eq!(row(2), [BLACK, LIGHT, BLACK, BLACK, DARK, BLACK]);
    assert_eq!(row(3), [BLACK, DARK, DARK, DARK, DARK, BLACK]);
    assert_eq!(row(4), [BLACK; 6]);
}

#[test]
fn a_disc_is_lit_from_the_top_left() {
    let mut c = canvas(13, 13);
    c.disc(Rect::new(0, 0, 13, 13), INK, EDGES);
    assert_eq!(c.pixel(6, 6), Some(INK));
    assert_eq!(c.pixel(0, 0), Some(BLACK));
    assert_eq!(c.pixel(6, 0), Some(LIGHT));
    assert_eq!(c.pixel(6, 12), Some(DARK));
}

#[test]
fn a_mask_blends_by_its_coverage_and_skips_what_is_clipped() {
    let mut c = canvas(3, 1);
    c.mask(-1, 0, &Mask::new(4, vec![255, 0, 128, 255]), LIGHT);
    assert_eq!(c.pixel(0, 0), Some(BLACK));
    assert_eq!(c.pixel(1, 0), Some(Color::rgb(128, 128, 128)));
    assert_eq!(c.pixel(2, 0), Some(LIGHT));
}

#[test]
fn an_image_is_drawn_through_its_own_transparency() {
    let pixels = vec![[250, 120, 30, 255], [255, 255, 255, 0], [255, 255, 255, 128]];
    let image = Image::new(Size::new(3, 1), pixels).unwrap();
    let mut c = canvas(4, 1);
    c.image(0, 0, &image, 255);
    let row = |c: &Canvas| (0..4).map(|x| c.pixel(x, 0).unwrap()).collect::<Vec<_>>();
    assert_eq!(row(&c), [INK, BLACK, Color::rgb(128, 128, 128), BLACK]);
    let mut c = canvas(4, 1);
    c.image(-2, 0, &image, 128);
    assert_eq!(row(&c), [Color::rgb(64, 64, 64), BLACK, BLACK, BLACK]);
}

#[test]
fn an_image_has_as_many_pixels_as_its_size_says() {
    assert!(Image::new(Size::new(2, 2), vec![[0; 4]; 3]).is_none());
    assert!(Image::new(Size::new(2, 2), vec![[0; 4]; 5]).is_none());
    assert!(Image::new(Size::new(0, 0), vec![]).is_some());
}

#[test]
fn rows_are_whole_rows_in_the_servers_byte_order() {
    let mut c = canvas(2, 3);
    c.fill(Rect::new(0, 0, 2, 3), BLACK);
    c.fill(Rect::new(0, 1, 1, 1), INK);
    assert_eq!(c.rows(Rect::new(1, 1, 1, 1)), [30, 120, 250, 255, 0, 0, 0, 255]);
    assert_eq!(c.rows(Rect::new(0, -9, 2, 99)).len(), 2 * 3 * 4);
    assert_eq!(c.rows(Rect::new(0, 7, 2, 2)), [0; 0]);
}

#[test]
fn the_size_limit_holds_at_its_boundary() {
    assert!(Canvas::new(Size::new(MAX_SIDE, 1)).is_ok());
    let over = Size::new(1, MAX_SIDE + 1);
    assert_eq!(Canvas::new(over).unwrap_err(), CanvasError::TooLarge(over));
    assert!(Canvas::new(Size::new(0, 0)).is_ok());
}

#[test]
fn a_picture_has_its_header_and_red_first() {
    let mut c = canvas(1, 1);
    c.fill(Rect::new(0, 0, 1, 1), INK);
    assert_eq!(c.to_ppm(), b"P6\n1 1\n255\n\xfa\x78\x1e");
}

#[test]
fn one_canvas_does_for_pictures_of_every_size_up_to_its_own() {
    let mut c = Canvas::with_room(24).unwrap();
    assert_eq!(c.size(), Size::new(0, 0));
    assert!(c.reshape(Size::new(4, 6)), "as many pixels in another shape");
    c.fill(Rect::new(0, 0, 9, 9), INK);
    assert_eq!(c.rows(Rect::new(0, 0, 4, 6)).len(), 4 * 6 * 4);
    assert!(c.reshape(Size::new(3, 3)));
    assert_eq!(c.pixel(2, 2), Some(Color::rgb(0, 0, 0)), "nothing is left of the last one");
    assert_eq!(c.pixel(3, 0), None);
    c.fill(Rect::new(0, 0, 9, 9), INK);
    assert_eq!(c.pixel(2, 2), Some(INK));
    assert!(!c.reshape(Size::new(5, 5)));
    assert_eq!(c.size(), Size::new(3, 3), "it stays as it was");
    assert!(!c.reshape(Size::new(MAX_SIDE + 1, 0)));
}

#[test]
fn a_canvas_is_copied_where_it_may_be_and_nowhere_else() {
    let mut from = canvas(3, 2);
    // Six pixels that all differ, by rows.
    let bytes: Vec<u8> = (0..6).flat_map(|n| [n, 10 + n, 20 + n, 0]).collect();
    from.set_rows(0, &bytes);
    let pixel = |n: u8| Some(Color::rgb(20 + n, 10 + n, n));
    assert_eq!((from.pixel(0, 0), from.pixel(2, 1)), (pixel(0), pixel(5)));
    let mut to = canvas(4, 4);
    to.canvas(-1, 1, &from);
    let row = |c: &Canvas, y| [0, 1, 2, 3].map(|x| c.pixel(x, y));
    let black = Some(Color::rgb(0, 0, 0));
    assert_eq!(row(&to, 0), [black; 4]);
    assert_eq!(row(&to, 1), [pixel(1), pixel(2), black, black]);
    assert_eq!(row(&to, 2), [pixel(4), pixel(5), black, black]);
    to.clipped(Rect::new(3, 3, 1, 1), |c| c.canvas(2, 2, &from));
    assert_eq!(row(&to, 3), [black, black, black, pixel(4)]);
    // One row, more than there is room for, and one that is not there.
    from.set_rows(1, &[9; 100]);
    assert_eq!((from.pixel(2, 0), from.pixel(0, 1)), (pixel(2), Some(Color::rgb(9, 9, 9))));
    from.set_rows(7, &[1; 100]);
    from.set_rows(u32::MAX, &[1; 100]);
}

/// The C library gives the first large block back when it is free, and keeps later ones of its size.
#[test]
fn a_large_canvas_gives_its_memory_back_each_time() {
    let own = || {
        let all = std::fs::read_to_string("/proc/self/status").unwrap();
        let line = all.lines().find_map(|line| line.strip_prefix("RssAnon:")).unwrap();
        line.split_whitespace().next().unwrap().parse::<i32>().unwrap()
    };
    let before = own();
    for round in 0..3 {
        // 7,617 kB.
        let mut canvas = Canvas::new(Size::new(1920, 1015)).unwrap();
        let clear = own().saturating_sub(before);
        assert!(clear < 1000, "what is not drawn on costs nothing: {clear} kB, round {round}");
        canvas.fill(Rect::of(canvas.size()), Color::rgb(1, 2, 3));
        assert!(own().saturating_sub(before) > 7000);
        drop(canvas);
        let left = own().saturating_sub(before);
        assert!(left < 1000, "{left} kB left, round {round}");
    }
}
