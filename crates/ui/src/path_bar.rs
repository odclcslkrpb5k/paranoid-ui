//! A path as a row of buttons. It began as the path bar of Quoin.

use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Button as MouseButton, DragOver, Edges, Key, Modifiers, Point, Rect};

use crate::drag::{Taking, Verdict};
use crate::menu::{Menu, MenuItem};
use crate::theme::Theme;
use crate::view::{Context, Measure, Painter, Response, TextStyle, View, ViewEvent};

/// For parts of the path that there is no room for.
const MORE: &str = "\u{2026}";

type OnChoose<V, M> = Box<dyn Fn(&V) -> M>;
type OnMenu<V, M> = Box<dyn Fn(&V, Rect) -> M>;
type Judge<V> = Box<dyn Fn(&V, &DragOver) -> Verdict>;
type Take<V, M> = Box<dyn Fn(&V, &DragOver) -> Taking<M>>;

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

#[derive(Clone, Debug, PartialEq, Eq)]
enum Part {
    Crumb(usize),
    /// Those that there is no room for.
    More(Range<usize>),
}

#[derive(Debug)]
struct Placed {
    part: Part,
    label: String,
    rect: Rect,
}

/// The way to a place, folders mostly, each a button with a value of the application's own. One of them is
/// shown in the window, which need not be the last: leave those below it there after a step up, and
/// the way back down is a click.
///
/// If there is no room for all, the one shown stays with those nearest to it, and a button "\u{2026}" at either end
/// has a menu of the others.
///
/// ```ignore
/// let path = PathBar::new()
///     .on_choose(|place: &Place| Message::Go(place.clone()))
///     .on_menu(|place, part| Message::Menu(place.clone(), part));
/// let path = ui.add_view(row, path, Size::new(100, 0))?;
/// // Whenever another place is shown:
/// ui.update_view(path, |path| path.show(crumbs, current))?;
/// // For `Message::Menu`:
/// ui.open_menu_by(path, Some(part), menu)?;
/// ```
///
/// Labels are shown as they are given. Characters in a file's name that do not show, or turn the rest around, are
/// the application's to replace.
pub struct PathBar<V, M> {
    crumbs: Vec<(String, V)>,
    /// Which of them is shown in the window.
    current: usize,
    placed: Vec<Placed>,
    /// The button that is held down.
    pressed: Option<usize>,
    /// The one that the keyboard is at.
    cursor: usize,
    /// The one that something is dragged over, and may be dropped on.
    drop_on: Option<usize>,
    on_choose: Option<OnChoose<V, M>>,
    on_menu: Option<OnMenu<V, M>>,
    drops: Option<(Judge<V>, Take<V, M>)>,
}

impl<V, M> fmt::Debug for PathBar<V, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PathBar").field("placed", &self.placed).finish_non_exhaustive()
    }
}

impl<V, M> Default for PathBar<V, M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V, M> PathBar<V, M> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            crumbs: Vec::new(),
            current: 0,
            placed: Vec::new(),
            pressed: None,
            cursor: 0,
            drop_on: None,
            on_choose: None,
            on_menu: None,
            drops: None,
        }
    }

    /// The message when a part is clicked, chosen by the keyboard or in the menu of those without room.
    #[must_use]
    pub fn on_choose(mut self, message: impl Fn(&V) -> M + 'static) -> Self {
        self.on_choose = Some(Box::new(message));
        self
    }

    /// The message that asks for the menu of a part, by the right button or the menu key, with where its
    /// button is: for `Ui::open_menu_by`.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(&V, Rect) -> M + 'static) -> Self {
        self.on_menu = Some(Box::new(message));
        self
    }

    /// Takes drops on the parts. `judge` and `take` are `View::drag_over` and `View::dropped` for the part
    /// that the pointer is over.
    #[must_use]
    pub fn takes(
        mut self,
        judge: impl Fn(&V, &DragOver) -> Verdict + 'static,
        take: impl Fn(&V, &DragOver) -> Taking<M> + 'static,
    ) -> Self {
        self.drops = Some((Box::new(judge), Box::new(take)));
        self
    }

    /// Shows another path: labels with their values, from the top down, and which of them is shown in the
    /// window.
    pub fn show(&mut self, crumbs: Vec<(String, V)>, current: usize) -> Response<M> {
        self.current = current.min(crumbs.len().saturating_sub(1));
        self.crumbs = crumbs;
        self.pressed = None;
        self.drop_on = None;
        Response::none().layout()
    }

    /// The buttons' texts as they were laid out last, with "[]" around that of the part that is shown: for tests.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        let label = |placed: &Placed| {
            let is_current = placed.part == Part::Crumb(self.current);
            if is_current { format!("[{}]", placed.label) } else { placed.label.clone() }
        };
        self.placed.iter().map(label).collect()
    }

    /// Where the button with this text is in the view: for tests.
    #[must_use]
    pub fn place_of(&self, label: &str) -> Option<Rect> {
        self.placed.iter().find(|placed| placed.label == label).map(|placed| placed.rect)
    }

    fn at(&self, at: Point) -> Option<usize> {
        self.placed.iter().position(|placed| placed.rect.contains(at))
    }

    /// The value of a button, if it is no `MORE`.
    fn value(&self, at: usize) -> Option<&V> {
        match self.placed.get(at)?.part {
            Part::Crumb(crumb) => self.crumbs.get(crumb).map(|(_, value)| value),
            Part::More(_) => None,
        }
    }

    /// Does what a click on a button does.
    fn choose(&self, at: usize) -> Response<M> {
        let answer = Response::none().redraw();
        let (Some(placed), Some(on_choose)) = (self.placed.get(at), &self.on_choose) else {
            return answer;
        };
        match &placed.part {
            Part::Crumb(crumb) => match self.crumbs.get(*crumb) {
                Some((_, value)) => answer.message(on_choose(value)),
                None => answer,
            },
            Part::More(hidden) => {
                let hidden = self.crumbs.get(hidden.clone()).unwrap_or_default();
                let items =
                    hidden.iter().map(|(label, value)| MenuItem::new(&**label, on_choose(value)));
                answer.menu(placed.rect, items.fold(Menu::new(), Menu::item))
            }
        }
    }

    fn menu(&self, at: usize) -> Response<M> {
        let asked = self.placed.get(at).zip(self.value(at)).zip(self.on_menu.as_ref());
        match asked {
            Some(((placed, value), message)) => {
                Response::none().message(message(value, placed.rect))
            }
            None => Response::none(),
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
            Key::Menu if self.on_menu.is_some() => return self.menu(self.cursor),
            Key::F(10) if held.shift && self.on_menu.is_some() => return self.menu(self.cursor),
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

impl<V: 'static, M: 'static> View<M> for PathBar<V, M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        let around = edge(cx.theme).saturating_mul(2);
        let mut width = |label: &str| text.width(TextStyle::Bold, label).saturating_add(around);
        let more = width(MORE);
        let widths: Vec<i32> = self.crumbs.iter().map(|(label, _)| width(label)).collect();
        let shown = fold(&widths, self.current, cx.size.w(), more);
        let mut parts = Vec::new();
        if shown.start > 0 {
            parts.push(Part::More(0..shown.start));
        }
        parts.extend(shown.clone().map(Part::Crumb));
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
                Part::Crumb(at) => {
                    let label = self.crumbs.get(*at).map_or("", |(label, _)| label);
                    let wants = widths.get(*at).copied().unwrap_or(0).min(most);
                    let room = wants.saturating_sub(around);
                    (text.shorten(TextStyle::Bold, label, room), wants)
                }
            };
            self.placed.push(Placed { part, label, rect: Rect::new(left, 0, wants, cx.size.h()) });
            left = left.saturating_add(wants);
        }
        let current = |placed: &Placed| placed.part == Part::Crumb(self.current);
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
            ViewEvent::Pressed { at, button: MouseButton::Right, .. } => {
                self.at(at).map_or_else(Response::none, |at| self.menu(at))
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
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn height(&self, theme: &Theme, text: &mut Measure<'_>) -> i32 {
        text.line_height(TextStyle::Bold).saturating_add(edge(theme).saturating_mul(2))
    }

    /// All of a label that had to be shortened.
    fn tip(&self, at: Point) -> Option<(Rect, String)> {
        let placed = self.placed.get(self.at(at)?)?;
        let Part::Crumb(crumb) = placed.part else {
            return None;
        };
        let (label, _) = self.crumbs.get(crumb)?;
        (*label != placed.label).then(|| (placed.rect, label.clone()))
    }

    fn drag_over(&mut self, _cx: &Context<'_>, over: Option<&DragOver>) -> (Verdict, Response<M>) {
        let at = over.and_then(|over| self.at(over.at));
        let judged = over
            .zip(at)
            .zip(self.drops.as_ref())
            .and_then(|((over, at), (judge, _))| self.value(at).map(|value| judge(value, over)));
        let verdict = judged.unwrap_or(Verdict::No);
        self.drop_on = at.filter(|_| verdict != Verdict::No);
        (verdict, Response::none().redraw())
    }

    fn dropped(&mut self, _cx: &Context<'_>, over: &DragOver) -> Taking<M> {
        let value = self.at(over.at).and_then(|at| self.value(at));
        match value.zip(self.drops.as_ref()) {
            Some((value, (_, take))) => take(value, over),
            None => Taking::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        painter.fill(Rect::of(cx.size), theme.face);
        for (at, placed) in self.placed.iter().enumerate() {
            let is_held = self.pressed == Some(at)
                && cx.pointer.is_some_and(|pointer| placed.rect.contains(pointer));
            let is_current = placed.part == Part::Crumb(self.current);
            let (fill, ink) = if self.drop_on == Some(at) {
                (theme.drop_target, theme.text_on_drop_target)
            } else if is_held {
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
