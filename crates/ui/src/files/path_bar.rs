//! The folders that lead to the one shown, each a button. What has no room is behind "…". It is the path
//! bar of Quoin, without its menus and drops.

use std::ops::Range;
use std::path::{Path, PathBuf};

use paranoid_ui_base::{Button as MouseButton, Edges, Key, Modifiers, Point, Rect};

use super::text_of;
use crate::theme::Theme;
use crate::view::{Context, Measure, Painter, Response, TextStyle, View, ViewEvent};

/// For folders that there is no room for.
const MORE: &str = "\u{2026}";

/// What the root is called, here and among the places.
pub(super) const ROOT: &str = "File System";

/// One folder of the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Crumb {
    /// `None` for what is no folder: a click on it does nothing.
    pub(super) path: Option<PathBuf>,
    pub(super) label: String,
}

/// The folders down to `deep`: from home if it is in there, else from the root.
pub(super) fn crumbs(deep: &Path, home: Option<&Path>) -> Vec<Crumb> {
    let home = home.filter(|home| home.parent().is_some() && deep.starts_with(home));
    let mut crumbs = Vec::new();
    for path in deep.ancestors() {
        let label = path.file_name().map_or_else(|| ROOT.to_owned(), text_of);
        crumbs.push(Crumb { path: Some(path.to_owned()), label });
        if Some(path) == home {
            break;
        }
    }
    crumbs.reverse();
    crumbs
}

/// Which of the buttons there is room for: `current` always, and then those nearest to it, first the
/// folders that it is in. `more` is the width of a button for the rest, at either end.
fn fold(widths: &[i32], current: usize, room: i32, more: i32) -> Range<usize> {
    let sum = |widths: &[i32], from| widths.iter().fold(from, |sum: i32, &w| sum.saturating_add(w));
    if sum(widths, 0) <= room {
        return 0..widths.len();
    }
    let width = |range: Range<usize>| {
        let start = if range.start > 0 { more } else { 0 };
        let end = if range.end < widths.len() { more } else { 0 };
        sum(widths.get(range).unwrap_or_default(), start.saturating_add(end))
    };
    let mut shown = current..current.saturating_add(1);
    while let Some(start) = shown.start.checked_sub(1)
        && width(start..shown.end) <= room
    {
        shown.start = start;
    }
    while shown.end < widths.len() && width(shown.start..shown.end.saturating_add(1)) <= room {
        shown.end = shown.end.saturating_add(1);
    }
    shown
}

/// What a click on a button asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum PathDid {
    Go(PathBuf),
    /// Show these, which had no room, by this part of the bar.
    More(Vec<Crumb>, Rect),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Folder(usize),
    /// Those that there is no room for.
    More(Range<usize>),
}

#[derive(Debug)]
struct Placed {
    part: Part,
    label: String,
    rect: Rect,
}

pub(super) struct PathBar<M> {
    crumbs: Vec<Crumb>,
    /// Which of them is the folder shown.
    current: usize,
    placed: Vec<Placed>,
    /// The button that is held down.
    pressed: Option<usize>,
    /// The one that the keyboard is at.
    cursor: usize,
    did: Box<dyn Fn(PathDid) -> M>,
}

impl<M> PathBar<M> {
    pub(super) fn new(did: impl Fn(PathDid) -> M + 'static) -> Self {
        let did = Box::new(did);
        Self { crumbs: Vec::new(), current: 0, placed: Vec::new(), pressed: None, cursor: 0, did }
    }

    /// Shows other folders.
    pub(super) fn show(&mut self, crumbs: Vec<Crumb>, current: &Path) -> Response<M> {
        let is_it = |crumb: &Crumb| crumb.path.as_deref() == Some(current);
        self.current = crumbs.iter().position(is_it).unwrap_or(0);
        self.crumbs = crumbs;
        self.pressed = None;
        Response::none().layout()
    }

    /// The buttons' texts, with "[]" around the one of the folder that is shown.
    #[cfg(test)]
    pub(super) fn labels(&self) -> String {
        let label = |placed: &Placed| {
            let is_current = placed.part == Part::Folder(self.current);
            if is_current { format!("[{}]", placed.label) } else { placed.label.clone() }
        };
        self.placed.iter().map(label).collect::<Vec<_>>().join(" ")
    }

    /// Where a button is, by its text.
    #[cfg(test)]
    pub(super) fn place_of(&self, label: &str) -> Option<Rect> {
        self.placed.iter().find(|placed| placed.label == label).map(|placed| placed.rect)
    }

    fn at(&self, at: Point) -> Option<usize> {
        self.placed.iter().position(|placed| placed.rect.contains(at))
    }

    /// Does what a click on a button does.
    fn choose(&self, at: usize) -> Response<M> {
        let did = self.placed.get(at).and_then(|placed| match &placed.part {
            Part::Folder(folder) => self.crumbs.get(*folder)?.path.clone().map(PathDid::Go),
            Part::More(hidden) => {
                let hidden = self.crumbs.get(hidden.clone())?;
                Some(PathDid::More(hidden.to_vec(), placed.rect))
            }
        });
        let answer = Response::none().redraw();
        match did {
            Some(did) => answer.message((self.did)(did)),
            None => answer,
        }
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        if held.ctrl || held.alt || held.logo {
            return Response::unused();
        }
        let last = self.placed.len().saturating_sub(1);
        match key {
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = self.cursor.saturating_add(1).min(last),
            Key::Enter | Key::Char(' ') => return self.choose(self.cursor),
            Key::Tab
            | Key::Escape
            | Key::Backspace
            | Key::Delete
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::Menu
            | Key::F(_)
            | Key::Char(_) => return Response::unused(),
        }
        Response::none().redraw()
    }
}

/// The room around a button's text, on one side.
fn edge(theme: &Theme) -> i32 {
    i32::from(theme.padding).saturating_add(theme.bevel.into())
}

impl<M: 'static> View<M> for PathBar<M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        let around = edge(cx.theme).saturating_mul(2);
        let mut width = |label: &str| text.width(TextStyle::Bold, label).saturating_add(around);
        let more = width(MORE);
        let widths: Vec<i32> = self.crumbs.iter().map(|crumb| width(&crumb.label)).collect();
        let shown = fold(&widths, self.current, cx.size.w(), more);
        let mut parts = Vec::new();
        if shown.start > 0 {
            parts.push(Part::More(0..shown.start));
        }
        parts.extend(shown.clone().map(Part::Folder));
        if shown.end < widths.len() {
            parts.push(Part::More(shown.end..widths.len()));
        }
        let ends = i32::try_from(parts.len().saturating_sub(shown.len())).unwrap_or(0);
        // Only one that is alone can be wider than this.
        let most = cx.size.w().saturating_sub(more.saturating_mul(ends));
        let mut left = 0_i32;
        self.placed.clear();
        for part in parts {
            let (label, wants) = match &part {
                Part::More(_) => (MORE.to_owned(), more),
                Part::Folder(at) => {
                    let label = self.crumbs.get(*at).map_or("", |crumb| &crumb.label);
                    let wants = widths.get(*at).copied().unwrap_or(0).min(most);
                    let room = wants.saturating_sub(around);
                    (text.shorten(TextStyle::Bold, label, room), wants)
                }
            };
            self.placed.push(Placed { part, label, rect: Rect::new(left, 0, wants, cx.size.h()) });
            left = left.saturating_add(wants);
        }
        let current = |placed: &Placed| placed.part == Part::Folder(self.current);
        self.cursor = self.placed.iter().position(current).unwrap_or(0);
        Response::none()
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Pressed { at, button: MouseButton::Left, .. } => {
                self.pressed = self.at(at);
                self.cursor = self.pressed.unwrap_or(self.cursor);
                Response::none().redraw()
            }
            ViewEvent::Released { at, button: MouseButton::Left } => {
                let pressed = self.pressed.take();
                match pressed.filter(|_| self.at(at) == pressed) {
                    Some(button) => self.choose(button),
                    None => Response::none().redraw(),
                }
            }
            ViewEvent::Moved { .. } | ViewEvent::Focus(_) => Response::none().redraw(),
            ViewEvent::Cancelled => {
                self.pressed = None;
                Response::none().redraw()
            }
            ViewEvent::Key(key, held) => self.key(key, held),
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Wheel { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        painter.fill(Rect::of(cx.size), theme.face);
        for (at, placed) in self.placed.iter().enumerate() {
            let is_held = self.pressed == Some(at)
                && cx.pointer.is_some_and(|pointer| placed.rect.contains(pointer));
            let is_current = placed.part == Part::Folder(self.current);
            let (fill, ink) = if is_held {
                (theme.active, theme.text_on_active)
            } else if is_current {
                (theme.field, theme.text_on_field)
            } else {
                (theme.face, theme.text)
            };
            painter.fill(placed.rect, fill);
            let edges = if is_held || is_current {
                Edges { top_left: theme.shade, bottom_right: theme.light }
            } else {
                Edges { top_left: theme.light, bottom_right: theme.shade }
            };
            painter.canvas.thick_bevel(painter.placed(placed.rect), edges, theme.bevel);
            let height = painter.measure().line_height(TextStyle::Bold);
            let x = placed.rect.x().saturating_add(edge(theme));
            let start = Point::new(x, placed.rect.middle(height));
            painter.text(start, TextStyle::Bold, &placed.label, ink);
            if cx.focus_visible && at == self.cursor {
                painter.dotted(placed.rect.inset(i32::from(theme.bevel).saturating_add(1)), ink);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_at_home_or_at_the_root() {
        let labels = |deep: &str, home: &str| {
            let crumbs = crumbs(Path::new(deep), Some(Path::new(home)));
            crumbs.into_iter().map(|crumb| crumb.label).collect::<Vec<_>>().join("|")
        };
        assert_eq!(labels("/home/me/a/b", "/home/me"), "me|a|b");
        assert_eq!(labels("/home/me", "/home/me"), "me");
        assert_eq!(labels("/home/me2/a", "/home/me"), "File System|home|me2|a");
        assert_eq!(labels("/home/me", "/"), "File System|home|me");
        assert_eq!(labels("/", "/home/me"), "File System");
    }

    #[test]
    fn it_keeps_what_is_nearest_to_the_current_folder() {
        let widths = [50, 50, 50, 50, 50];
        assert_eq!(fold(&widths, 0, 250, 10), 0..5);
        assert_eq!(fold(&widths, 4, 249, 10), 1..5);
        assert_eq!(fold(&widths, 4, 160, 10), 2..5);
        assert_eq!(fold(&widths, 4, 159, 10), 3..5);
        assert_eq!(fold(&widths, 0, 170, 10), 0..3);
        assert_eq!(fold(&widths, 2, 120, 10), 1..3);
        // It is there even if it has no room, and nothing else.
        assert_eq!(fold(&widths, 3, 20, 10), 3..4);
        assert_eq!(fold(&[], 0, 20, 10), 0..0);
    }
}
