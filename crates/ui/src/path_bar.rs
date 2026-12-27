//! A path as a row of buttons. It began as the path bar of Quoin.

use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Button as MouseButton, DragOver, Edges, Key, Modifiers, Point, Rect};

use crate::drag::{Taking, Verdict};
use crate::icons::{Icon, side};
use crate::menu::{Menu, MenuItem};
use crate::theme::Theme;
use crate::view::{Context, Measure, Painter, Response, TextStyle, View, ViewEvent};

/// For parts of the path that there is no room for.
const MORE: &str = "\u{2026}";

type OnChoose<V, M> = Box<dyn Fn(&V) -> M>;
type OnMenu<V, M> = Box<dyn Fn(&V, Rect) -> M>;
type FindIcon<V> = Box<dyn Fn(&V) -> Option<Icon>>;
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
    /// As the user sees it: shortened, or nothing beside an icon that is alone.
    label: String,
    icon: Option<Icon>,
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
    icon: Option<FindIcon<V>>,
    /// A part that has an icon shows that and no label.
    is_alone: bool,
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
            icon: None,
            is_alone: false,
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

    /// Gives some parts an icon before their label: the home folder, say.
    #[must_use]
    pub fn icons(mut self, icon: impl Fn(&V) -> Option<Icon> + 'static) -> Self {
        self.icon = Some(Box::new(icon));
        self
    }

    /// Shows the icons of `icons` in place of the labels, where there is one. The label is then told when the pointer rests
    /// there, and is in the menu of those without room.
    #[must_use]
    pub const fn icons_alone(mut self) -> Self {
        self.is_alone = true;
        self
    }

    fn icon_of(&self, crumb: usize) -> Option<Icon> {
        let (_, value) = self.crumbs.get(crumb)?;
        self.icon.as_ref().and_then(|icon| icon(value))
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

    /// What a button is called: its text, or that which its icon stands for.
    fn name_of<'a>(&'a self, placed: &'a Placed) -> &'a str {
        match placed.part {
            Part::Crumb(crumb) if placed.icon.is_some() && placed.label.is_empty() => {
                self.crumbs.get(crumb).map_or("", |(label, _)| label)
            }
            Part::Crumb(_) | Part::More(_) => &placed.label,
        }
    }

    /// The buttons' texts as they were laid out last, with "[]" around that of the part that is shown: for tests. An icon
    /// that is alone is there as the text that it stands for.
    #[must_use]
    pub fn labels(&self) -> Vec<String> {
        let label = |placed: &Placed| {
            let is_current = placed.part == Part::Crumb(self.current);
            let name = self.name_of(placed);
            if is_current { format!("[{name}]") } else { name.to_owned() }
        };
        self.placed.iter().map(label).collect()
    }

    /// Where the button with this text is in the view: for tests.
    #[must_use]
    pub fn place_of(&self, label: &str) -> Option<Rect> {
        self.placed.iter().find(|placed| self.name_of(placed) == label).map(|placed| placed.rect)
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

/// What an icon takes before a label, or alone.
fn beside(label: &str, side: i32, theme: &Theme) -> i32 {
    let gap = if label.is_empty() { 0 } else { i32::from(theme.spacing) };
    side.saturating_add(gap)
}

/// The room around a button's text, on one side.
fn edge(theme: &Theme) -> i32 {
    i32::from(theme.padding).saturating_add(theme.bevel.into())
}

impl<V: 'static, M: 'static> View<M> for PathBar<V, M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        let around = edge(cx.theme).saturating_mul(2);
        let icon_side = side(text.fonts);
        let mut width = |label: &str| text.width(TextStyle::Bold, label).saturating_add(around);
        let more = width(MORE);
        let icons: Vec<Option<Icon>> = (0..self.crumbs.len()).map(|at| self.icon_of(at)).collect();
        let labels =
            self.crumbs.iter().zip(&icons).map(|((label, _), icon)| {
                if self.is_alone && icon.is_some() { "" } else { &**label }
            });
        let labels: Vec<&str> = labels.collect();
        let widths = labels.iter().zip(&icons).map(|(label, icon)| {
            width(label).saturating_add(icon.map_or(0, |_| beside(label, icon_side, cx.theme)))
        });
        let widths: Vec<i32> = widths.collect();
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
            let (label, wants, icon) = match &part {
                Part::More(_) => (MORE.to_owned(), more, None),
                Part::Crumb(at) => {
                    let label = labels.get(*at).copied().unwrap_or_default();
                    let icon = icons.get(*at).copied().flatten();
                    let taken = icon.map_or(0, |_| beside(label, icon_side, cx.theme));
                    let wants = widths.get(*at).copied().unwrap_or(0).min(most);
                    let room = wants.saturating_sub(around).saturating_sub(taken);
                    (text.shorten(TextStyle::Bold, label, room), wants, icon)
                }
            };
            let rect = Rect::new(left, 0, wants, cx.size.h());
            self.placed.push(Placed { part, label, icon, rect });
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

    /// All of a label that had to be shortened, or that an icon stands for.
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
            let mut start = start;
            if let Some(icon) = placed.icon {
                let side = side(painter.measure().fonts);
                painter.icon(Point::new(x, placed.rect.middle(side)), icon, side, ink);
                start.x = x.saturating_add(beside(&placed.label, side, theme));
            }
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
