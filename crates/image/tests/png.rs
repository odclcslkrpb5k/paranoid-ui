//! PNG files of every kind of sample, and files that are not images.

use paranoid_ui_base::{Image, Size};
use paranoid_ui_image::{MAX_SIDE, from_png};

macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../../../fixtures/images/", $name))
    };
}

#[test]
fn every_kind_of_sample_becomes_red_green_blue_and_opacity() {
    let image = |w, h, pixels: &[[u8; 4]]| Image::new(Size::new(w, h), pixels.to_vec()).unwrap();
    let grey = image(2, 1, &[[10, 10, 10, 255], [200, 200, 200, 255]]);
    assert_eq!(from_png(fixture!("grey.png")).unwrap(), grey);
    let grey_alpha = image(2, 1, &[[10, 10, 10, 255], [200, 200, 200, 128]]);
    assert_eq!(from_png(fixture!("grey-alpha.png")).unwrap(), grey_alpha);
    let rgb = image(2, 1, &[[1, 2, 3, 255], [4, 5, 6, 255]]);
    assert_eq!(from_png(fixture!("rgb.png")).unwrap(), rgb);
    let rgba = image(2, 2, &[[1, 2, 3, 255], [4, 5, 6, 0], [7, 8, 9, 128], [250, 120, 30, 255]]);
    assert_eq!(from_png(fixture!("rgba.png")).unwrap(), rgba);
}

#[test]
fn what_is_too_large_or_no_png_is_refused() {
    assert_eq!(MAX_SIDE, 2048, "wide.png is one more");
    assert!(from_png(fixture!("wide.png")).is_err());
    assert!(from_png(b"").is_err());
    assert!(from_png(b"GIF89a").is_err());
}

#[test]
fn a_file_cut_short_anywhere_never_panics() {
    let whole = fixture!("rgba.png");
    let read = (0..whole.len()).filter(|&n| from_png(&whole[..n]).is_ok()).count();
    assert!(read < whole.len() / 2, "{read} cuts still gave an image");
}
