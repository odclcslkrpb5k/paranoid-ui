//! The eye in an entry for a secret, which shows what was typed. It is hidden again as soon as the
//! keyboard is elsewhere: whoever walks away from a password in sight should not have to think of it.

use paranoid_ui_base::{Canvas, Point, Rect};

use crate::theme::Theme;
use crate::tree::{Node, Raw};
use crate::ui::Ui;
use crate::widget::{Entry, Kind};

/// The eye, a character for each pixel.
const EYE: [&[u8]; 9] = [
    b"....#######....",
    b"..##.......##..",
    b".#...#####...#.",
    b"#...###..##...#",
    b"#...###..##...#",
    b"#...#######...#",
    b".#...#####...#.",
    b"..##.......##..",
    b"....#######....",
];

impl<M> Entry<M> {
    /// Whether the text is drawn as it is.
    pub(crate) const fn is_legible(&self) -> bool {
        !self.secret || self.is_revealed
    }

    /// What the control at the right takes of the field: the eye of a secret, or the arrows of a number.
    pub(crate) fn beside(&self, theme: &Theme) -> i32 {
        let bar = i32::from(theme.scrollbar);
        if self.secret {
            bar.saturating_add(i32::from(theme.padding).saturating_mul(2))
        } else if self.number.is_some() || self.suggestions().is_some() {
            bar
        } else {
            0
        }
    }

    /// Where the eye is, in an entry of this size.
    pub(crate) fn eye(&self, theme: &Theme, rect: Rect) -> Option<Rect> {
        let inside = rect.inset(theme.bevel.into());
        let left = inside.w().saturating_sub(self.beside(theme)).max(0);
        self.secret.then(|| inside.skip_left(left))
    }

    /// What pressing the eye does, in words.
    pub(crate) const fn eye_tip(&self) -> &'static str {
        if self.is_revealed { "Hide the password" } else { "Show the password" }
    }

    /// Stays pressed in while the secret is in sight.
    pub(crate) fn paint_eye(&self, canvas: &mut Canvas, theme: &Theme, rect: Rect, enabled: bool) {
        let Some(place) = self.eye(theme, rect) else {
            return;
        };
        let (fill, ink, edges) = match (enabled, self.is_revealed) {
            (true, true) => (theme.active, theme.text_on_active, theme.sunken()),
            (true, false) => (theme.face, theme.text, theme.raised()),
            (false, _) => (theme.face, theme.text_disabled, theme.raised()),
        };
        canvas.fill(place, fill);
        canvas.thick_bevel(place, edges, theme.bevel);
        let size = |length: usize| i32::try_from(length).unwrap_or(0);
        let width = EYE.first().map_or(0, |row| size(row.len()));
        let (left, top) = (place.center(width), place.middle(size(EYE.len())));
        canvas.clipped(place, |canvas| {
            for (y, row) in (top..).zip(EYE) {
                for (x, _) in (left..).zip(row).filter(|(_, pixel)| **pixel == b'#') {
                    canvas.fill(Rect::new(x, y, 1, 1), ink);
                }
            }
        });
    }
}

/// Secrets.
impl<M: Clone + 'static> Ui<M> {
    /// Shows a secret, or hides it.
    pub(crate) fn turn_eye(&mut self, raw: Raw) {
        if let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(raw) {
            entry.is_revealed = entry.secret && !entry.is_revealed;
            self.redraw(raw);
        }
    }

    pub(crate) fn hide_secret(&mut self, raw: Raw) {
        if let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(raw)
            && std::mem::take(&mut entry.is_revealed)
        {
            // Bullets are not as wide, and could all be out of sight.
            entry.scroll = 0;
            self.redraw(raw);
        }
    }

    /// A press on the eye. False when it is not on one.
    pub(crate) fn press_eye(&mut self, raw: Raw, at: Point) -> bool {
        let Some(Node { kind: Kind::Entry(entry), rect, .. }) = self.tree.get(raw) else {
            return false;
        };
        let is_on = entry.eye(&self.theme, *rect).is_some_and(|eye| eye.contains(at));
        if is_on {
            self.turn_eye(raw);
        }
        is_on
    }
}
