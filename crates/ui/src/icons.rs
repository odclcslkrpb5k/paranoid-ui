//! Icons that the toolkit draws itself: shapes in the ink of what they are on, so that they follow the theme and step back
//! with a button that is disabled. As large as the text beside them, whatever font that is in.

use std::sync::Arc;

use paranoid_ui_base::{Canvas, Color, Image, Point, Size};
use paranoid_ui_text::shape;

use crate::fonts::Fonts;

/// The square that the shapes are drawn in, from its top left corner.
const SQUARE: i32 = 16;

type Corner = (f32, f32);

/// An icon in one colour, for `Button::icon`, `Toggle::icon` and `Ui::set_icon`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Icon {
    Play,
    Pause,
    Stop,
    /// To the one before, and to the next: a triangle that runs into a bar.
    Previous,
    Next,
    /// One step back, and on: `Previous` and `Next` without the bar.
    Back,
    Forward,
    /// A loudspeaker, and one that is silent.
    Sound,
    Muted,
    /// To take away.
    Cross,
    /// Corners that point out, and corners that point in.
    Fullscreen,
    Restore,
    /// Three lines: the menu of a whole window.
    Menu,
    /// A pencil: to change what is written.
    Edit,
    /// A house: the home folder.
    Home,
}

/// The shapes of each, by their corners.
const PLAY: &[&[Corner]] = &[&[(4.0, 2.0), (13.0, 8.0), (4.0, 14.0)]];
/// Two bars.
const PAUSE: &[&[Corner]] = &[
    &[(4.0, 3.0), (7.0, 3.0), (7.0, 13.0), (4.0, 13.0)],
    &[(9.0, 3.0), (12.0, 3.0), (12.0, 13.0), (9.0, 13.0)],
];
/// A square.
const STOP: &[&[Corner]] = &[&[(3.0, 3.0), (13.0, 3.0), (13.0, 13.0), (3.0, 13.0)]];
/// A bar, and a triangle that points at it.
const PREVIOUS: &[&[Corner]] = &[
    &[(3.0, 3.0), (5.0, 3.0), (5.0, 13.0), (3.0, 13.0)],
    &[(13.0, 3.0), (13.0, 13.0), (5.0, 8.0)],
];
/// The other way round.
const NEXT: &[&[Corner]] = &[
    &[(3.0, 3.0), (11.0, 8.0), (3.0, 13.0)],
    &[(11.0, 3.0), (13.0, 3.0), (13.0, 13.0), (11.0, 13.0)],
];

/// The triangles of those two, in the middle.
const BACK: &[&[Corner]] = &[&[(11.0, 3.0), (11.0, 13.0), (4.0, 8.0)]];
const FORWARD: &[&[Corner]] = &[&[(5.0, 3.0), (12.0, 8.0), (5.0, 13.0)]];

/// The loudspeaker without what comes out of it.
const SPEAKER: &[Corner] =
    &[(1.0, 6.0), (4.0, 6.0), (8.0, 2.0), (8.0, 14.0), (4.0, 10.0), (1.0, 10.0)];
/// Two bows, each out along its outer side and back along the inner one.
const SOUND: &[&[Corner]] = &[
    SPEAKER,
    &[
        (10.4, 4.6),
        (11.6, 6.1),
        (12.0, 8.0),
        (11.6, 9.9),
        (10.4, 11.4),
        (9.4, 10.4),
        (10.2, 9.3),
        (10.5, 8.0),
        (10.2, 6.7),
        (9.4, 5.6),
    ],
    &[
        (12.4, 2.4),
        (14.4, 4.9),
        (15.2, 8.0),
        (14.4, 11.1),
        (12.4, 13.6),
        (11.4, 12.6),
        (13.0, 10.5),
        (13.7, 8.0),
        (13.0, 5.5),
        (11.4, 3.4),
    ],
];
/// The loudspeaker and a cross.
const MUTED: &[&[Corner]] = &[
    SPEAKER,
    &[(10.4, 5.0), (15.4, 10.0), (14.4, 11.0), (9.4, 6.0)],
    &[(14.4, 5.0), (15.4, 6.0), (10.4, 11.0), (9.4, 10.0)],
];
/// Two bars across each other.
const CROSS: &[&[Corner]] = &[
    &[(4.5, 2.5), (13.5, 11.5), (11.5, 13.5), (2.5, 4.5)],
    &[(11.5, 2.5), (13.5, 4.5), (4.5, 13.5), (2.5, 11.5)],
];
/// Four corners, from the upper left one round.
const FULLSCREEN: &[&[Corner]] = &[
    &[(2.0, 2.0), (7.0, 2.0), (7.0, 4.0), (4.0, 4.0), (4.0, 7.0), (2.0, 7.0)],
    &[(9.0, 2.0), (14.0, 2.0), (14.0, 7.0), (12.0, 7.0), (12.0, 4.0), (9.0, 4.0)],
    &[(12.0, 9.0), (14.0, 9.0), (14.0, 14.0), (9.0, 14.0), (9.0, 12.0), (12.0, 12.0)],
    &[(2.0, 9.0), (4.0, 9.0), (4.0, 12.0), (7.0, 12.0), (7.0, 14.0), (2.0, 14.0)],
];
/// The same, turned in.
const RESTORE: &[&[Corner]] = &[
    &[(5.0, 2.0), (7.0, 2.0), (7.0, 7.0), (2.0, 7.0), (2.0, 5.0), (5.0, 5.0)],
    &[(9.0, 2.0), (11.0, 2.0), (11.0, 5.0), (14.0, 5.0), (14.0, 7.0), (9.0, 7.0)],
    &[(9.0, 9.0), (14.0, 9.0), (14.0, 11.0), (11.0, 11.0), (11.0, 14.0), (9.0, 14.0)],
    &[(2.0, 9.0), (7.0, 9.0), (7.0, 14.0), (5.0, 14.0), (5.0, 11.0), (2.0, 11.0)],
];

/// Three bars. This and the pencil are drawn after those of Quoin.
const MENU: &[&[Corner]] = &[
    &[(1.0, 3.0), (15.0, 3.0), (15.0, 5.0), (1.0, 5.0)],
    &[(1.0, 7.0), (15.0, 7.0), (15.0, 9.0), (1.0, 9.0)],
    &[(1.0, 11.0), (15.0, 11.0), (15.0, 13.0), (1.0, 13.0)],
];
/// The end, the shaft, the two edges of the bare wood, which is light, and the lead.
const EDIT: &[&[Corner]] = &[
    &[(10.7, 2.3), (12.0, 1.0), (13.0, 1.0), (15.0, 3.0), (15.0, 4.0), (13.7, 5.3)],
    &[(9.9, 2.8), (13.2, 6.1), (6.9, 12.4), (3.6, 9.1)],
    &[(2.3, 9.8), (3.4, 9.8), (2.2, 13.2), (1.0, 13.2)],
    &[(6.2, 11.9), (7.0, 12.8), (3.4, 14.8), (2.8, 13.8)],
    &[(1.1, 12.4), (3.6, 14.9), (0.8, 15.2)],
];
/// The roof, and the walls around the door.
const HOME: &[&[Corner]] = &[
    &[(8.0, 1.0), (15.5, 8.0), (0.5, 8.0)],
    &[(3.0, 8.0), (7.0, 8.0), (7.0, 14.0), (3.0, 14.0)],
    &[(7.0, 8.0), (9.0, 8.0), (9.0, 10.0), (7.0, 10.0)],
    &[(9.0, 8.0), (13.0, 8.0), (13.0, 14.0), (9.0, 14.0)],
];

impl Icon {
    /// Polygons that all go round the same way: where two meet, the ink is as dark as elsewhere.
    const fn shapes(self) -> &'static [&'static [Corner]] {
        match self {
            Self::Play => PLAY,
            Self::Pause => PAUSE,
            Self::Stop => STOP,
            Self::Previous => PREVIOUS,
            Self::Next => NEXT,
            Self::Back => BACK,
            Self::Forward => FORWARD,
            Self::Sound => SOUND,
            Self::Muted => MUTED,
            Self::Cross => CROSS,
            Self::Fullscreen => FULLSCREEN,
            Self::Restore => RESTORE,
            Self::Menu => MENU,
            Self::Edit => EDIT,
            Self::Home => HOME,
        }
    }

    pub(crate) fn draw(self, canvas: &mut Canvas, at: Point, side: i32, ink: Color) {
        let (left, top, mask) = shape(self.shapes(), side, SQUARE);
        canvas.mask(at.x.saturating_add(left), at.y.saturating_add(top), &mask, ink);
    }
}

/// How large icons are beside text in these fonts: 16 pixels, or for larger text a multiple of 8, so that upright edges
/// lie on whole pixels.
pub(crate) fn side(fonts: &Fonts) -> i32 {
    /// Half of the square.
    const STEP: i32 = 8;
    let line = fonts.regular.line_height();
    (line / STEP).saturating_mul(STEP).max(SQUARE)
}

/// What stands before the text of a button: a picture of the application's own, or an `Icon`.
#[derive(Clone, Debug, Default)]
pub struct ButtonIcon(pub(crate) Shown);

#[derive(Clone, Debug, Default)]
pub(crate) enum Shown {
    #[default]
    Nothing,
    Picture(Arc<Image>),
    Icon(Icon),
}

impl ButtonIcon {
    pub(crate) fn size(&self, fonts: &Fonts) -> Size {
        match &self.0 {
            Shown::Nothing => Size::default(),
            Shown::Picture(picture) => picture.size(),
            Shown::Icon(_) => {
                let side = side(fonts);
                Size::new(side, side)
            }
        }
    }
}

impl From<Icon> for ButtonIcon {
    fn from(icon: Icon) -> Self {
        Self(Shown::Icon(icon))
    }
}

impl From<Arc<Image>> for ButtonIcon {
    fn from(picture: Arc<Image>) -> Self {
        Self(Shown::Picture(picture))
    }
}

impl From<Image> for ButtonIcon {
    fn from(picture: Image) -> Self {
        Self(Shown::Picture(Arc::new(picture)))
    }
}

/// `None` takes it away.
impl From<Option<Arc<Image>>> for ButtonIcon {
    fn from(picture: Option<Arc<Image>>) -> Self {
        Self(picture.map_or(Shown::Nothing, Shown::Picture))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Icon; 15] = [
        Icon::Play,
        Icon::Pause,
        Icon::Stop,
        Icon::Previous,
        Icon::Next,
        Icon::Back,
        Icon::Forward,
        Icon::Sound,
        Icon::Muted,
        Icon::Cross,
        Icon::Fullscreen,
        Icon::Restore,
        Icon::Menu,
        Icon::Edit,
        Icon::Home,
    ];

    #[test]
    fn shapes_lie_in_the_square_and_go_round_the_same_way() {
        for (icon, shape) in
            ALL.iter().flat_map(|icon| icon.shapes().iter().map(move |s| (icon, s)))
        {
            let next = shape.iter().cycle().skip(1);
            let area: f32 = shape.iter().zip(next).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum();
            assert!(area > 1.0, "{icon:?} {area}");
            assert!(
                shape.iter().all(|&(x, y)| (0.0..=16.0).contains(&x) && (0.0..=16.0).contains(&y))
            );
        }
    }

    /// Rows of the icon, `#` for full ink and `+` for some.
    fn rows(icon: Icon, side: i32) -> Vec<String> {
        let mut canvas = Canvas::new(Size::new(side, side)).unwrap();
        canvas.fill(paranoid_ui_base::Rect::of(Size::new(side, side)), Color::rgb(255, 255, 255));
        icon.draw(&mut canvas, Point::new(0, 0), side, Color::rgb(0, 0, 0));
        let sign = |x, y| match canvas.pixel(x, y) {
            Some(color) if color == Color::rgb(255, 255, 255) => '.',
            Some(color) if color == Color::rgb(0, 0, 0) => '#',
            _ => '+',
        };
        (0..side).map(|y| (0..side).map(|x| sign(x, y)).collect()).collect()
    }

    #[test]
    fn upright_edges_are_sharp() {
        for (icon, row) in [
            (Icon::Pause, "....###..###...."),
            (Icon::Stop, "...##########..."),
            (Icon::Fullscreen, "..##........##.."),
            (Icon::Menu, "................"),
        ] {
            assert_eq!(rows(icon, 16)[5], row, "{icon:?}");
            assert!(!rows(icon, 32).concat().contains('+'), "{icon:?}");
        }
        assert_eq!(rows(Icon::Pause, 16)[2], "................");
    }

    #[test]
    fn each_can_be_told_from_the_others() {
        let mut drawn: Vec<_> = ALL.map(|icon| rows(icon, 16)).to_vec();
        drawn.sort();
        drawn.dedup();
        assert_eq!(drawn.len(), ALL.len());
    }
}
