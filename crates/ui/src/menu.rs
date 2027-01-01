//! Menus, and menus within them. Like the rest of `Ui` this knows no window system: it says which
//! popups there should be, and is told what happens in them.

use std::fmt;
use std::time::Duration;

use paranoid_ui_base::{Button, Canvas, Event, Key, Modifiers, Point, Rect, Size};

use crate::choices::OpenList;
use crate::fonts::Fonts;
use crate::scrollbar::arrow;
use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::{Edit, Ui};
use crate::view::{Axis, Editing};
use crate::widget::{Kind, Label};

/// Whether a key asks for the menu of what the keyboard is at.
pub(crate) fn is_menu_key(key: Key, held: Modifiers) -> bool {
    key == Key::Menu || key == Key::F(10) && held.shift
}

/// Resting on an item this long opens its menu, or closes another's: long enough to move across a
/// neighbour on the way. Near GTK 3's 225 ms.
const HOVER: Duration = Duration::from_millis(200);

/// A button that opened the menu and comes up on an item this soon was a click, not a choice.
const CLICK: Duration = Duration::from_millis(300);

/// Menus within menus.
const MAX_LEVELS: usize = 8;

#[derive(Clone)]
enum Action<M> {
    Send(M),
    Open(Menu<M>),
    /// Of a text field's own menu.
    Edit(Raw, Edit),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    None,
    Check(bool),
    Radio(bool),
}

/// One line of a menu.
#[derive(Clone)]
pub struct MenuItem<M> {
    label: String,
    shortcut: String,
    enabled: bool,
    mark: Mark,
    action: Action<M>,
}

impl<M> fmt::Debug for MenuItem<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MenuItem").field("label", &self.label).finish_non_exhaustive()
    }
}

impl<M> MenuItem<M> {
    fn with(label: impl Into<String>, action: Action<M>) -> Self {
        let label = label.into();
        Self { label, shortcut: String::new(), enabled: true, mark: Mark::None, action }
    }

    /// An item that sends a message.
    #[must_use]
    pub fn new(label: impl Into<String>, message: M) -> Self {
        Self::with(label, Action::Send(message))
    }

    /// An item that opens another menu beside it.
    #[must_use]
    pub fn submenu(label: impl Into<String>, menu: Menu<M>) -> Self {
        Self::with(label, Action::Open(menu))
    }

    pub(crate) fn edit(label: &str, raw: Raw, edit: Edit) -> Self {
        Self::with(label, Action::Edit(raw, edit))
    }

    /// The keys that do the same, shown at the right. Showing them is all this does.
    #[must_use]
    pub fn shortcut(mut self, keys: impl Into<String>) -> Self {
        self.shortcut = keys.into();
        self
    }

    #[must_use]
    pub const fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// Shows a check box. The application turns it: the item only sends its message.
    #[must_use]
    pub const fn check(mut self, on: bool) -> Self {
        self.mark = Mark::Check(on);
        self
    }

    /// Shows a radio button. The application turns it: the item only sends its message.
    #[must_use]
    pub const fn radio(mut self, on: bool) -> Self {
        self.mark = Mark::Radio(on);
        self
    }
}

/// A list of things to do, opened with `Ui::open_menu` or `Ui::open_menu_by`.
#[derive(Clone)]
pub struct Menu<M> {
    /// `None` is a line between groups.
    items: Vec<Option<MenuItem<M>>>,
    on_dismiss: Option<M>,
}

impl<M> fmt::Debug for Menu<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.items.iter().flatten()).finish()
    }
}

impl<M> Default for Menu<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> Menu<M> {
    #[must_use]
    pub const fn new() -> Self {
        Self { items: Vec::new(), on_dismiss: None }
    }

    #[must_use]
    pub fn item(mut self, item: MenuItem<M>) -> Self {
        self.items.push(Some(item));
        self
    }

    /// A line between groups.
    #[must_use]
    pub fn separator(mut self) -> Self {
        self.items.push(None);
        self
    }

    /// The message when the menu closes with nothing chosen. Only the outermost menu's counts.
    #[must_use]
    pub fn on_dismiss(mut self, message: M) -> Self {
        self.on_dismiss = Some(message);
        self
    }

    /// The same with other messages. An item whose message has no other is left out.
    pub(crate) fn map<N>(self, turn: &dyn Fn(M) -> Option<N>) -> Menu<N> {
        let item = |item: MenuItem<M>| {
            let action = match item.action {
                Action::Send(message) => Action::Send(turn(message)?),
                Action::Open(menu) => Action::Open(menu.map(turn)),
                Action::Edit(raw, edit) => Action::Edit(raw, edit),
            };
            let MenuItem { label, shortcut, enabled, mark, .. } = item;
            Some(MenuItem { label, shortcut, enabled, mark, action })
        };
        let line = |line: Option<MenuItem<M>>| match line {
            Some(found) => item(found).map(Some),
            None => Some(None),
        };
        let items = self.items.into_iter().filter_map(line).collect();
        Menu { items, on_dismiss: self.on_dismiss.and_then(turn) }
    }

    fn choosable(&self, at: usize) -> bool {
        self.items.get(at).and_then(Option::as_ref).is_some_and(|item| item.enabled)
    }

    /// The height of each line, and the size of the whole.
    fn measure(&self, fonts: &mut Fonts, theme: &Theme) -> (Vec<i32>, Size) {
        let padding = i32::from(theme.menu_padding);
        let row = fonts.regular.line_height().saturating_add(padding.saturating_mul(2));
        let line = i32::from(theme.bevel).saturating_add(padding).saturating_mul(2);
        let heights: Vec<i32> =
            self.items.iter().map(|item| if item.is_some() { row } else { line }).collect();
        let columns = self.columns(fonts, theme);
        let width = columns.iter().fold(padding.saturating_mul(2), |sum, w| sum.saturating_add(*w));
        let height = heights.iter().fold(0_i32, |sum, h| sum.saturating_add(*h));
        (heights, Size::new(width, height).grow(theme.bevel.into()))
    }

    /// The widths of the marks, the labels, the shortcuts and the arrows, each with its gap.
    fn columns(&self, fonts: &mut Fonts, theme: &Theme) -> [i32; 4] {
        let items = || self.items.iter().flatten();
        let gap = i32::from(theme.spacing);
        let mark = i32::from(theme.indicator).saturating_add(gap);
        let has_marks = items().any(|item| item.mark != Mark::None);
        let has_menus = items().any(|item| matches!(item.action, Action::Open(_)));
        let label = items().map(|item| {
            // A disabled label is italic, and may be the wider for it.
            fonts.regular.width(&item.label).max(fonts.italic.width(&item.label))
        });
        let label = label.max().unwrap_or(0);
        let shortcut = items().map(|item| fonts.regular.width(&item.shortcut)).max().unwrap_or(0);
        let apart = gap.saturating_mul(3);
        [
            if has_marks { mark } else { 0 },
            label,
            if shortcut > 0 { shortcut.saturating_add(apart) } else { 0 },
            if has_menus { mark } else { 0 },
        ]
    }
}

/// Names a popup for as long as it is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PopupId(u64);

impl PopupId {
    pub(crate) const fn new(number: u64) -> Self {
        Self(number)
    }
}

/// A popup there should be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PopupPlan {
    pub id: PopupId,
    /// The popup it belongs to, or `None` for the window.
    pub parent: Option<PopupId>,
    /// What it opens by, in its parent.
    pub anchor: Rect,
    /// It opens beside the anchor, and not below.
    pub beside: bool,
    /// It takes no input, and the mouse and keyboard stay where they are.
    pub is_tip: bool,
    pub size: Size,
}

/// One open menu.
#[derive(Clone, Debug)]
struct Level {
    plan: PopupPlan,
    /// The item of the level before that it belongs to.
    from: usize,
    heights: Vec<i32>,
    /// What it got: the screen may be smaller than the menu.
    size: Size,
    scroll: i32,
    lit: Option<usize>,
    damage: Rect,
}

impl Level {
    /// Where an item is in the popup.
    fn place(&self, at: usize, bevel: i32) -> Rect {
        let above = self.heights.iter().take(at).fold(bevel, |sum, h| sum.saturating_add(*h));
        let height = self.heights.get(at).copied().unwrap_or(0);
        let width = self.size.w().saturating_sub(bevel.saturating_mul(2));
        Rect::new(bevel, above.saturating_sub(self.scroll), width, height)
    }

    fn scroll_to(&mut self, scroll: i32) {
        let end = self.plan.size.h().saturating_sub(self.size.h()).max(0);
        let scroll = scroll.clamp(0, end);
        if scroll != self.scroll {
            self.scroll = scroll;
            self.damage = Rect::of(self.size);
        }
    }

    fn light(&mut self, lit: Option<usize>, bevel: i32) {
        if lit != self.lit {
            for at in [self.lit, lit].into_iter().flatten() {
                self.damage = self.damage.union(self.place(at, bevel));
            }
            self.lit = lit;
        }
    }
}

/// What resting on an item is about to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Soon {
    Open(usize, usize),
    /// Close what is open beyond this level.
    Close(usize),
}

/// The open menu, with those opened from it.
pub(crate) struct Open<M> {
    menu: Menu<M>,
    levels: Vec<Level>,
    since: Duration,
    /// A button went down in the menu itself.
    pressed: bool,
    soon: Option<(Duration, Soon)>,
}

impl<M> Open<M> {
    pub(crate) fn due(&self) -> Option<Duration> {
        self.soon.map(|(due, _)| due)
    }

    /// The menu shown at a level.
    fn at(&self, level: usize) -> Option<&Menu<M>> {
        let mut menu = &self.menu;
        for step in self.levels.iter().take(level.saturating_add(1)).skip(1) {
            let Some(MenuItem { action: Action::Open(next), .. }) = menu.items.get(step.from)?
            else {
                return None;
            };
            menu = next;
        }
        Some(menu)
    }

    fn index(&self, id: PopupId) -> Option<usize> {
        self.levels.iter().position(|level| level.plan.id == id)
    }
}

/// Menus.
impl<M: Clone + 'static> Ui<M> {
    /// Opens a menu at the pointer, or where something was dropped if it answers that. Presses in the window are over: a view gets `Cancelled`.
    pub fn open_menu(&mut self, menu: Menu<M>) {
        let at = self.menu_at.unwrap_or(self.pointer);
        // Beside the pointer, so that the first item is not lit already.
        self.show_menu(menu, Rect::new(at.x.saturating_add(1), at.y, 1, 1));
    }

    /// Opens a menu below a widget, or below a part of it such as the item of a view, given from
    /// the view's top left corner.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn open_menu_by<W>(
        &mut self,
        id: Id<W>,
        part: Option<Rect>,
        menu: Menu<M>,
    ) -> Result<(), UiError> {
        let node = self.tree.get(id.raw).ok_or(UiError::Gone)?;
        let whole = if let Kind::View(host) = &node.kind { host.inside } else { node.rect };
        let anchor = part.map_or(whole, |part| part.moved(whole.x(), whole.y()).intersect(whole));
        self.show_menu(menu, anchor);
        Ok(())
    }

    pub(crate) fn show_menu(&mut self, menu: Menu<M>, anchor: Rect) {
        self.dismiss_menu();
        self.end_presses();
        if menu.items.is_empty() {
            self.messages.extend(menu.on_dismiss);
            return;
        }
        let since = self.clock;
        self.menu = Some(Open { menu, levels: Vec::new(), since, pressed: false, soon: None });
        self.push_level(0, anchor, false);
    }

    /// Opens the menu of an item, or the first of all.
    fn push_level(&mut self, from: usize, anchor: Rect, beside: bool) {
        self.last_popup = self.last_popup.saturating_add(1);
        let id = PopupId(self.last_popup);
        let Some(open) = &mut self.menu else {
            return;
        };
        let parent = open.levels.last().map(|level| level.plan.id);
        let plan = PopupPlan { id, parent, anchor, beside, is_tip: false, size: Size::default() };
        open.levels.push(Level {
            plan,
            from,
            heights: Vec::new(),
            size: Size::default(),
            scroll: 0,
            lit: None,
            damage: Rect::default(),
        });
        let Some((heights, size)) = open
            .at(open.levels.len().saturating_sub(1))
            .map(|menu| menu.measure(&mut self.fonts.get(), &self.theme))
        else {
            open.levels.pop();
            return;
        };
        if let Some(level) = open.levels.last_mut() {
            level.heights = heights;
            level.plan.size = size;
            level.size = size;
            level.damage = Rect::of(size);
        }
    }

    /// Closes the menu, or the list of choices that is open, with nothing chosen.
    pub fn dismiss_menu(&mut self) {
        if let Some(open) = self.menu.take() {
            self.messages.extend(open.menu.on_dismiss);
        }
        self.dismiss_embed_popups();
        self.close_list();
    }

    /// The popups there should be, each after the one it belongs to.
    #[must_use]
    pub fn popups(&self) -> Vec<PopupPlan> {
        let menus = self.menu.iter().flat_map(|open| &open.levels).map(|level| level.plan);
        let list = self.list.as_ref().map(OpenList::plan);
        menus.chain(list).chain(self.embed_plans()).chain(self.tip_plan()).collect()
    }

    /// Tells how large a popup came out.
    pub fn popup_resized(&mut self, id: PopupId, size: Size) {
        self.embed_popup_resized(id, size);
        self.list_resized(id, size);
        let Some(open) = &mut self.menu else {
            return;
        };
        if let Some(level) = open.index(id).and_then(|at| open.levels.get_mut(at))
            && level.size != size
        {
            level.size = size;
            level.damage = Rect::of(size);
        }
    }

    /// Takes one event from a popup. While it holds the mouse, points may lie outside it.
    pub fn popup_event(&mut self, id: PopupId, event: Event) {
        if let Event::Exposed(part) = event
            && self.tip_exposed(id, part)
        {
            return;
        }
        if self.embed_popup_event(id, event) || self.list_event(id, event) {
            return;
        }
        let Some(open) = &mut self.menu else {
            return;
        };
        let Some(at) = open.index(id) else {
            return;
        };
        match event {
            Event::PointerMoved(to) => self.menu_pointer(at, to),
            Event::Pressed(_, Button::Back | Button::Forward, ..)
            | Event::Active(_)
            | Event::Fullscreen(_)
            | Event::NoHold
            | Event::Fingers(_)
            | Event::PointerLeft => {}
            Event::Pressed(to, ..) => {
                let is_inside =
                    open.levels.get(at).is_some_and(|level| Rect::of(level.size).contains(to));
                if !is_inside {
                    self.dismiss_menu();
                    return;
                }
                open.pressed = true;
                self.menu_pointer(at, to);
                if let Some(item) = self.item_under(at, to) {
                    self.open_item(at, item);
                }
            }
            Event::Released(to, _) => {
                let is_choice = open.pressed || self.clock.saturating_sub(open.since) >= CLICK;
                if is_choice && let Some(item) = self.item_under(at, to) {
                    self.choose(at, item);
                }
            }
            Event::Wheel(_, amount, _) | Event::WheelAside(_, amount, _) => {
                if let Some(level) = open.levels.get_mut(at) {
                    // Three lines of about 20 pixels to a step of 120.
                    level.scroll_to(level.scroll.saturating_add(amount / 2));
                }
            }
            Event::Exposed(part) => {
                if let Some(level) = open.levels.get_mut(at) {
                    level.damage = level.damage.union(part);
                }
            }
            Event::Resized(size) => self.popup_resized(id, size),
            Event::KeyDown(_) | Event::KeyRepeats => drop(self.key_news(event)),
            Event::Key(key, _) => self.menu_key(key),
            Event::CloseRequested => self.dismiss_menu(),
        }
    }

    /// The enabled item under a point of a popup.
    fn item_under(&self, at: usize, to: Point) -> Option<usize> {
        let open = self.menu.as_ref()?;
        let level = open.levels.get(at)?;
        if !Rect::of(level.size).contains(to) {
            return None;
        }
        let bevel = self.theme.bevel.into();
        let under = (0..level.heights.len()).find(|&item| level.place(item, bevel).contains(to))?;
        open.at(at)?.choosable(under).then_some(under)
    }

    fn menu_pointer(&mut self, at: usize, to: Point) {
        let item = self.item_under(at, to);
        let bevel = self.theme.bevel.into();
        let due = self.clock.saturating_add(HOVER);
        let Some(open) = &mut self.menu else {
            return;
        };
        let next = open.levels.get(at.saturating_add(1)).map(|level| level.from);
        let opens = item.is_some_and(|item| {
            let menu = open.at(at).and_then(|menu| menu.items.get(item));
            matches!(menu, Some(Some(MenuItem { action: Action::Open(_), .. })))
        });
        let soon = match (item, next) {
            // On the item whose menu is open.
            (Some(item), Some(from)) if item == from => None,
            (Some(item), _) if opens => Some(Soon::Open(at, item)),
            (Some(_), Some(_)) => Some(Soon::Close(at)),
            _ => None,
        };
        if soon != open.soon.map(|(_, soon)| soon) {
            open.soon = soon.map(|soon| (due, soon));
        }
        // Off every item, the one whose menu is open stays lit.
        if let Some(level) = open.levels.get_mut(at) {
            level.light(item.or(next), bevel);
        }
        // Having come here, the items that led here are lit again.
        for step in 0..at {
            let from = open.levels.get(step.saturating_add(1)).map(|level| level.from);
            if let Some(level) = open.levels.get_mut(step) {
                level.light(from, bevel);
            }
        }
    }

    /// Does what resting on an item does, once it has rested long enough.
    pub(crate) fn menu_advance(&mut self) {
        let Some(open) = &mut self.menu else {
            return;
        };
        let Some((_, soon)) = open.soon.filter(|(due, _)| *due <= self.clock) else {
            return;
        };
        open.soon = None;
        match soon {
            Soon::Open(level, item) => self.open_item(level, item),
            Soon::Close(level) => open.levels.truncate(level.saturating_add(1)),
        }
    }

    /// Opens an item's menu, if it has one that is not open.
    fn open_item(&mut self, at: usize, item: usize) {
        let bevel = self.theme.bevel.into();
        let Some(open) = &mut self.menu else {
            return;
        };
        let next = at.saturating_add(1);
        let is_menu = open.at(at).and_then(|menu| menu.items.get(item)).is_some_and(|found| {
            matches!(found, Some(MenuItem { action: Action::Open(menu), enabled: true, .. })
                if !menu.items.is_empty())
        });
        let is_open = open.levels.get(next).is_some_and(|level| level.from == item);
        if !is_menu || is_open || next >= MAX_LEVELS {
            return;
        }
        open.soon = None;
        open.levels.truncate(next);
        let Some(level) = open.levels.get_mut(at) else {
            return;
        };
        level.light(Some(item), bevel);
        let anchor = level.place(item, bevel).intersect(Rect::of(level.size));
        self.push_level(item, anchor, true);
    }

    fn choose(&mut self, at: usize, item: usize) {
        let Some(open) = &self.menu else {
            return;
        };
        let Some(Some(found)) = open.at(at).and_then(|menu| menu.items.get(item)) else {
            return;
        };
        match &found.action {
            _ if !found.enabled => {}
            Action::Open(_) => self.open_item(at, item),
            Action::Send(message) => {
                self.messages.push(message.clone());
                self.menu = None;
            }
            &Action::Edit(raw, edit) => {
                self.menu = None;
                self.edit(raw, edit);
            }
        }
    }

    /// While a menu is open every key is its own.
    pub(crate) fn menu_key(&mut self, key: Key) {
        let Some(open) = &mut self.menu else {
            return;
        };
        // What opened the menu may still be held.
        if self.is_repeat && matches!(key, Key::Escape | Key::Enter | Key::Char(_)) {
            return;
        }
        let last = open.levels.len().saturating_sub(1);
        open.soon = None;
        let lit = open.levels.last().and_then(|level| level.lit);
        match key {
            Key::Escape | Key::Left if last > 0 => open.levels.truncate(last),
            Key::Escape | Key::Menu | Key::F(10) => self.dismiss_menu(),
            Key::Down => self.light_next(last, lit.map_or(0, |lit| lit.saturating_add(1)), true),
            Key::Up => self.light_next(last, lit.unwrap_or(0), false),
            Key::Home => self.light_next(last, 0, true),
            Key::End => self.light_next(last, 0, false),
            Key::Enter | Key::Char(' ') | Key::Right => {
                if let Some(lit) = lit {
                    let before = open.levels.len();
                    if key == Key::Right {
                        self.open_item(last, lit);
                    } else {
                        self.choose(last, lit);
                    }
                    let now = self.menu.as_ref().map_or(0, |open| open.levels.len());
                    if now > before {
                        self.light_next(before, 0, true);
                    }
                }
            }
            Key::Char(c) => self.light_letter(last, lit, c),
            Key::Left
            | Key::Tab
            | Key::Backspace
            | Key::Delete
            | Key::PageUp
            | Key::PageDown
            | Key::F(_) => {}
        }
    }

    /// Lights the first enabled item from `from` on, or before it going up, round the end.
    fn light_next(&mut self, at: usize, from: usize, down: bool) {
        let Some(menu) = self.menu.as_ref().and_then(|open| open.at(at)) else {
            return;
        };
        let count = menu.items.len();
        let mut order: Vec<usize> = (from..count).chain(0..from.min(count)).collect();
        if !down {
            order.reverse();
        }
        let next = order.into_iter().find(|&item| menu.choosable(item));
        self.light_and_show(at, next);
    }

    /// Lights the next item whose label starts with a letter.
    fn light_letter(&mut self, at: usize, lit: Option<usize>, letter: char) {
        let Some(menu) = self.menu.as_ref().and_then(|open| open.at(at)) else {
            return;
        };
        let from = lit.map_or(0, |lit| lit.saturating_add(1));
        let count = menu.items.len();
        let starts = |&item: &usize| {
            let label = menu.items.get(item).and_then(Option::as_ref).map(|item| &item.label);
            let first = label.and_then(|label| label.chars().next());
            menu.choosable(item)
                && first.is_some_and(|c| c.to_lowercase().eq(letter.to_lowercase()))
        };
        let next = (from..count).chain(0..from.min(count)).find(starts);
        if next.is_some() {
            self.light_and_show(at, next);
        }
    }

    fn light_and_show(&mut self, at: usize, item: Option<usize>) {
        let bevel = i32::from(self.theme.bevel);
        let Some(level) = self.menu.as_mut().and_then(|open| open.levels.get_mut(at)) else {
            return;
        };
        level.light(item, bevel);
        if let Some(item) = item {
            let place = level.place(item, bevel);
            let above = place.y().saturating_sub(bevel).min(0);
            let below = place.bottom().saturating_add(bevel).saturating_sub(level.size.h()).max(0);
            level.scroll_to(level.scroll.saturating_add(above).saturating_add(below));
        }
    }

    /// Draws what changed in a popup since the last time, and returns the rectangle it lies in.
    pub fn paint_popup(&mut self, id: PopupId, canvas: &mut Canvas) -> Rect {
        if let Some(damage) = self.paint_tip(id, canvas) {
            return damage;
        }
        if let Some(damage) = self.paint_embed_popup(id, canvas) {
            return damage;
        }
        if let Some(damage) = self.paint_list(id, canvas) {
            return damage;
        }
        let Some(open) = &mut self.menu else {
            return Rect::default();
        };
        let Some(at) = open.index(id) else {
            return Rect::default();
        };
        let Some(level) = open.levels.get_mut(at) else {
            return Rect::default();
        };
        let damage = level.damage.intersect(Rect::of(canvas.size()));
        level.damage = Rect::default();
        let level = level.clone();
        if let Some(menu) = open.at(at) {
            let (mut fonts, theme) = (self.fonts.get(), &self.theme);
            canvas.clipped(damage, |canvas| paint(menu, &level, canvas, &mut fonts, theme));
        }
        damage
    }
}

fn paint<M>(menu: &Menu<M>, level: &Level, canvas: &mut Canvas, fonts: &mut Fonts, theme: &Theme) {
    let whole = Rect::of(level.size);
    let bevel = i32::from(theme.bevel);
    canvas.fill(whole, theme.face);
    canvas.thick_bevel(whole, theme.raised(), theme.bevel);
    let padding = i32::from(theme.menu_padding);
    let [marks, _, _, arrows] = menu.columns(fonts, theme);
    canvas.clipped(whole.inset(bevel), |canvas| {
        for (at, item) in menu.items.iter().enumerate() {
            let place = level.place(at, bevel);
            let Some(item) = item else {
                // A groove: the bevel of a line pushed in.
                let line = Rect::new(
                    place.x().saturating_add(padding),
                    place.middle(bevel.saturating_mul(2)),
                    place.w().saturating_sub(padding.saturating_mul(2)),
                    bevel,
                );
                canvas.fill(line, theme.shade);
                canvas.fill(line.moved(0, bevel), theme.light);
                continue;
            };
            let is_lit = level.lit == Some(at);
            if is_lit {
                canvas.fill(place, theme.selected);
            }
            let ink = match (item.enabled, is_lit) {
                (false, _) => theme.text_disabled,
                (true, true) => theme.text_on_selected,
                (true, false) => theme.text,
            };
            let inside = Rect::new(
                place.x().saturating_add(padding),
                place.y(),
                place.w().saturating_sub(padding.saturating_mul(2)),
                place.h(),
            );
            mark(canvas, theme, inside, item.mark);
            let font = if item.enabled { &mut fonts.regular } else { &mut fonts.italic };
            let y = inside.middle(font.line_height());
            font.draw(canvas, inside.x().saturating_add(marks), y, &item.label, ink);
            let right = inside.right().saturating_sub(arrows);
            let width = font.width(&item.shortcut);
            font.draw(canvas, right.saturating_sub(width), y, &item.shortcut, ink);
            if matches!(item.action, Action::Open(_)) {
                let side = i32::from(theme.indicator);
                let place =
                    Rect::new(inside.right().saturating_sub(side), place.y(), side, place.h());
                arrow(canvas, place, Axis::Horizontal, true, ink);
            }
        }
    });
}

fn mark(canvas: &mut Canvas, theme: &Theme, inside: Rect, mark: Mark) {
    let side = i32::from(theme.indicator);
    let place = Rect::new(inside.x(), inside.middle(side), side, side);
    let look = |on| {
        if on { (theme.field, theme.sunken()) } else { (theme.face, theme.raised()) }
    };
    match mark {
        Mark::None => {}
        Mark::Check(on) => {
            let (fill, edges) = look(on);
            canvas.fill(place, fill);
            canvas.thick_bevel(place, edges, theme.bevel);
        }
        Mark::Radio(on) => {
            let (fill, edges) = look(on);
            canvas.disc(place, fill, edges);
        }
    }
}

/// The menu of a text field.
pub(crate) fn edit_menu<M>(
    raw: Raw,
    has_selection: bool,
    is_secret: bool,
    has_text: bool,
) -> Menu<M> {
    let copies = has_selection && !is_secret;
    Menu::new()
        .item(MenuItem::edit("Cut", raw, Edit::Cut).shortcut("Ctrl+X").enabled(copies))
        .item(MenuItem::edit("Copy", raw, Edit::Copy).shortcut("Ctrl+C").enabled(copies))
        .item(MenuItem::edit("Paste", raw, Edit::Paste).shortcut("Ctrl+V"))
        .separator()
        .item(MenuItem::edit("Select All", raw, Edit::All).shortcut("Ctrl+A").enabled(has_text))
}

/// The menu of a text of many lines in a view.
pub(crate) fn text_menu<M>(raw: Raw, editing: Editing) -> Menu<M> {
    let Editing { has_selection, has_text, can_change, can_undo, can_redo } = editing;
    let item = |label, edit, keys: &str, enabled| {
        MenuItem::edit(label, raw, edit).shortcut(keys).enabled(enabled)
    };
    let mut menu = Menu::new();
    if can_change {
        menu = menu
            .item(item("Undo", Edit::Undo, "Ctrl+Z", can_undo))
            .item(item("Redo", Edit::Redo, "Ctrl+Shift+Z", can_redo))
            .separator()
            .item(item("Cut", Edit::Cut, "Ctrl+X", has_selection));
    }
    menu = menu.item(item("Copy", Edit::Copy, "Ctrl+C", has_selection));
    if can_change {
        menu = menu.item(item("Paste", Edit::Paste, "Ctrl+V", true));
    }
    menu.separator().item(item("Select All", Edit::All, "Ctrl+A", has_text))
}

/// A menu for an entry or a label to select from, if `raw` is one.
pub(crate) fn menu_of<M>(node: &Node<M>, raw: Raw) -> Option<Menu<M>> {
    if let Kind::Label(Label { line: Some(line), .. }) = &node.kind {
        let has_selection = !line.selection().is_empty();
        let all = MenuItem::edit("Select All", raw, Edit::All).shortcut("Ctrl+A");
        return Some(
            Menu::new()
                .item(
                    MenuItem::edit("Copy", raw, Edit::Copy)
                        .shortcut("Ctrl+C")
                        .enabled(has_selection),
                )
                .separator()
                .item(all.enabled(!line.text().is_empty())),
        );
    }
    let Kind::Entry(entry) = &node.kind else {
        return None;
    };
    let has_selection = !entry.line.selection().is_empty();
    let menu = edit_menu(raw, has_selection, entry.secret, !entry.text().is_empty());
    if !entry.secret {
        return Some(menu);
    }
    let show = MenuItem::edit("Show Password", raw, Edit::Reveal).check(entry.is_revealed);
    Some(menu.separator().item(show))
}
