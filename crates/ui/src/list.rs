//! A list of rows with one selected, for applications that need nothing of their own. It is a `View`
//! like any other: add it with `Ui::add_view`, and change it with `Ui::update_view`.

use std::collections::BTreeSet;
use std::fmt;
use std::sync::Arc;

use paranoid_ui_base::{Button, Color, Image, Key, Modifiers, Point, Rect, Size};

use crate::menu::is_menu_key;
use crate::theme::Theme;
use crate::view::{Context, Measure, Painter, Response, Scroll, TextStyle, View, ViewEvent};

/// Between a row's edge and what is in it, and between the parts of a row.
const PADDING: i32 = 3;
const GAP: i32 = 12;
/// Above and below what is in a row together.
pub(crate) const AROUND: i32 = 2 * PADDING;

/// A step of the wheel, 120 parts, is some three rows of text.
const WHEEL: i64 = 2;

/// Asks for the menu of a row: its number, and where in the view to open it.
type OnMenu<M> = Box<dyn Fn(usize, Rect) -> M>;
type OnActivate<M> = Box<dyn Fn(usize, Modifiers) -> M>;
type OnRow<M> = Box<dyn Fn(usize) -> M>;

/// One row: a picture, a text, and something short at the right.
#[derive(Clone, Debug, Default)]
pub struct ListRow {
    text: String,
    detail: String,
    last: String,
    bold: bool,
    is_cut_at_end: bool,
    key: Option<u64>,
    check: Option<bool>,
    picture: Option<Arc<Image>>,
    /// Kept free for the picture, whether it is there or not.
    room: Size,
}

impl ListRow {
    /// Whether both are one and the same thing: by their keys, or else by what the user sees. A picture may have
    /// come since, and how long ago something was may have changed.
    fn stands_for(&self, other: &Self) -> bool {
        if let (Some(key), Some(other)) = (self.key, other.key) {
            return key == other;
        }
        let is_same_picture = match (&self.picture, &other.picture) {
            (Some(picture), Some(other)) => picture == other,
            (None, _) | (_, None) => true,
        };
        self.text == other.text && self.detail == other.detail && is_same_picture
    }

    #[must_use]
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// Dimmed, at the right.
    #[must_use]
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Dimmed too, after `detail`, in a column that is as wide in all rows.
    #[must_use]
    pub fn last_detail(mut self, detail: impl Into<String>) -> Self {
        self.last = detail.into();
        self
    }

    #[must_use]
    pub const fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// A box before all else that is on or off.
    #[must_use]
    pub const fn check(mut self, is_on: bool) -> Self {
        self.check = Some(is_on);
        self
    }

    /// How wide all that is in it is.
    pub(crate) fn width(&self, text: &mut Measure<'_>, theme: &Theme) -> i32 {
        let style = if self.bold { TextStyle::Bold } else { TextStyle::Regular };
        let parts = [
            self.check.map_or(0, |_| theme.indicator.into()),
            self.room.w(),
            text.width(style, &self.text),
            text.width(TextStyle::Regular, &self.detail),
            text.width(TextStyle::Regular, &self.last),
        ];
        let parts = parts.into_iter().filter(|&w| w > 0);
        parts.fold(0, |sum, w| sum.saturating_add(w).saturating_add(GAP))
    }

    /// Says what the row stands for. When rows are replaced while the user clicks on one, the click counts if the same
    /// thing is there still. Without a key that is judged by the look of the row, which goes wrong where that
    /// changes, or where two things look alike.
    #[must_use]
    pub const fn key(mut self, key: u64) -> Self {
        self.key = Some(key);
        self
    }

    /// Leaves out the end of a text that is too long, and not its middle: where it is the beginning of
    /// something longer, its end says nothing.
    #[must_use]
    pub const fn cut_at_end(mut self) -> Self {
        self.is_cut_at_end = true;
        self
    }

    /// Keeps this much room for a picture before the text. One that is larger is cut.
    #[must_use]
    pub const fn picture_room(mut self, room: Size) -> Self {
        self.room = room;
        self
    }

    /// Shows a picture in the middle of its room, or at its own size if there is none.
    #[must_use]
    pub fn picture(mut self, picture: impl Into<Arc<Image>>) -> Self {
        self.set_picture(picture.into());
        self
    }

    fn set_picture(&mut self, picture: Arc<Image>) {
        if self.room == Size::default() {
            self.room = picture.size();
        }
        self.picture = Some(picture);
    }
}

/// Rows, the first of them selected.
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct List<M> {
    rows: Vec<ListRow>,
    /// Where each row ends, from the top of the first.
    ends: Vec<i64>,
    selected: usize,
    /// With `several`: all that are selected, and the row that Shift selects from. The row in `selected`
    /// is then where the keyboard is.
    chosen: Option<(BTreeSet<usize>, usize)>,
    position: i64,
    room: Size,
    line: i32,
    /// How wide the last column is.
    last: i32,
    /// What it says when it has no rows.
    empty: String,
    on_select: Option<OnRow<M>>,
    on_activate: Option<OnActivate<M>>,
    on_menu: Option<OnMenu<M>>,
    /// The row that the left button went down on, and what was held then.
    pressed: Option<(usize, Modifiers)>,
    /// Other rows were set since they were drawn: only this many of the first are what the user sees.
    seen: Option<usize>,
    /// The selected row is to be brought in sight once it is known where the rows are.
    is_to_reveal: bool,
    at_one_click: bool,
    is_driven: bool,
    /// None of the rows is what is shown elsewhere: the selected one looks like the others, until the list
    /// has the keyboard.
    is_elsewhere: bool,
    /// The row under the pointer is the selected one, and where the pointer was when it last chose one so.
    follows: bool,
    followed: Option<Point>,
}

impl<M> fmt::Debug for List<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("List");
        s.field("rows", &self.rows.len()).field("selected", &self.selected).finish_non_exhaustive()
    }
}

impl<M: 'static> Default for List<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M: 'static> List<M> {
    #[must_use]
    pub const fn new() -> Self {
        Self {
            rows: Vec::new(),
            ends: Vec::new(),
            selected: 0,
            chosen: None,
            position: 0,
            room: Size::new(0, 0),
            line: 0,
            last: 0,
            empty: String::new(),
            on_select: None,
            on_activate: None,
            on_menu: None,
            pressed: None,
            seen: None,
            is_to_reveal: false,
            at_one_click: false,
            is_driven: false,
            is_elsewhere: false,
            follows: false,
            followed: None,
        }
    }

    /// Lets the user select several rows, or none: with Ctrl one more or less, with Shift all from one
    /// to another, and with Ctrl and A every one. `chosen` says which.
    #[must_use]
    pub fn several(mut self) -> Self {
        self.chosen = Some((BTreeSet::from([0]), 0));
        self
    }

    /// What it says in the middle when it has no rows.
    #[must_use]
    pub fn empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty = text.into();
        self
    }

    /// Says something else in the middle from now on, when it has no rows.
    pub fn set_empty_text(&mut self, text: impl Into<String>) -> Response<M> {
        self.empty = text.into();
        if self.rows.is_empty() { Response::none().redraw() } else { Response::none() }
    }

    /// The message when the user selects another row.
    #[must_use]
    pub fn on_select(mut self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_select = Some(Box::new(message));
        self
    }

    /// The message at a double click on a row, or at Enter.
    #[must_use]
    pub fn on_activate(self, message: impl Fn(usize) -> M + 'static) -> Self {
        self.on_activate_with(move |row, _| message(row))
    }

    /// The same, with what was held of Shift, Ctrl and the like: when Enter or the button went down, for
    /// people let go of Shift just before the button.
    #[must_use]
    pub fn on_activate_with(mut self, message: impl Fn(usize, Modifiers) -> M + 'static) -> Self {
        self.on_activate = Some(Box::new(message));
        self
    }

    /// The message that asks for the menu of a row, by the right button or the menu key, with where to open it: for
    /// `Ui::open_menu_by`. The row is selected by then. With `several` the menu is about all that `chosen` says, for a press on one
    /// of those leaves them so.
    #[must_use]
    pub fn on_menu(mut self, message: impl Fn(usize, Rect) -> M + 'static) -> Self {
        self.on_menu = Some(Box::new(message));
        self
    }

    /// One click is enough to activate a row.
    #[must_use]
    pub const fn at_one_click(mut self) -> Self {
        self.at_one_click = true;
        self
    }

    /// The selected row always looks as if the list had the keyboard: for one that is steered from a
    /// search field beside it.
    #[must_use]
    pub const fn driven(mut self) -> Self {
        self.is_driven = true;
        self
    }

    /// The row under the pointer is the selected one, as in a menu.
    pub(crate) const fn follows_pointer(mut self) -> Self {
        self.follows = true;
        self
    }

    /// The row that is selected and looks so.
    pub(crate) fn lit(&self) -> Option<usize> {
        self.selected().filter(|_| !self.is_elsewhere)
    }

    /// Selects the row that stands for what is shown beside the list, or says that none does.
    pub(crate) fn stand_for(&mut self, row: Option<usize>) -> Response<M> {
        self.is_elsewhere = row.is_none();
        self.select(row.unwrap_or(self.selected))
    }

    /// Replaces the rows. The same row number stays selected, or the last there is.
    pub fn set_rows(&mut self, rows: Vec<ListRow>) -> Response<M> {
        // A click that began on a row must not end on another in its place.
        self.pressed = self.pressed.filter(|&(row, _)| {
            self.rows.get(row).zip(rows.get(row)).is_some_and(|(old, new)| old.stands_for(new))
        });
        let same = |(old, new): &(&ListRow, &ListRow)| old.stands_for(new) && old.room == new.room;
        let same = self.rows.iter().zip(&rows).take_while(same).count();
        self.seen = Some(self.seen.map_or(same, |seen| seen.min(same)));
        self.rows = rows;
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        self.only(self.selected);
        Response::none().layout()
    }

    /// Shows a picture in the room a row has for one. Nothing moves, unless it had none.
    pub fn set_picture(&mut self, row: usize, picture: impl Into<Arc<Image>>) -> Response<M> {
        let place = self.place(row);
        let Some(row) = self.rows.get_mut(row) else {
            return Response::none();
        };
        let before = row.room;
        row.set_picture(picture.into());
        if row.room == before {
            Response::none().redraw_only(place)
        } else {
            Response::none().layout()
        }
    }

    #[must_use]
    pub const fn len(&self) -> usize {
        self.rows.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The selected row; nothing when there are no rows.
    #[must_use]
    pub fn selected(&self) -> Option<usize> {
        (!self.rows.is_empty()).then_some(self.selected)
    }

    /// Every selected row, from the top.
    #[must_use]
    pub fn chosen(&self) -> Vec<usize> {
        let one = || self.selected().into_iter().collect();
        let count = self.rows.len();
        self.chosen.as_ref().map_or_else(one, |(rows, _)| rows.range(..count).copied().collect())
    }

    fn only(&mut self, row: usize) {
        if let Some(chosen) = &mut self.chosen {
            *chosen = (BTreeSet::from([row]), row);
        }
    }

    /// Selects a row as Ctrl and Shift say, and sends the message if that changed anything.
    fn choose_with(&mut self, row: usize, held: Modifiers) -> Response<M> {
        let before = (self.selected, self.chosen.clone());
        let row = row.min(self.rows.len().saturating_sub(1));
        match &mut self.chosen {
            Some((rows, from)) if held.shift => {
                *rows = (row.min(*from)..=row.max(*from)).collect();
                self.selected = row;
                self.reveal();
            }
            Some((rows, from)) if held.ctrl => {
                if !rows.remove(&row) {
                    rows.insert(row);
                }
                (self.selected, *from) = (row, row);
                self.reveal();
            }
            _ => drop(self.select(row)),
        }
        self.tell(&before)
    }

    fn tell(&self, before: &(usize, Option<(BTreeSet<usize>, usize)>)) -> Response<M> {
        let response = Response::none().redraw();
        match &self.on_select {
            Some(message) if *before != (self.selected, self.chosen.clone()) => {
                response.message(message(self.selected))
            }
            _ => response,
        }
    }

    /// Selects a row, or the last there is, and brings it in sight. Sends no message.
    pub fn select(&mut self, row: usize) -> Response<M> {
        self.selected = row.min(self.rows.len().saturating_sub(1));
        self.only(self.selected);
        self.reveal();
        // Of rows that were just set, that has to come first.
        if self.is_to_reveal { Response::none().layout() } else { Response::none().redraw() }
    }

    /// Selects the row this many further down, or up for a negative number, but none past the ends.
    /// Sends no message.
    pub fn step(&mut self, by: isize) -> Response<M> {
        self.select(self.selected.saturating_add_signed(by))
    }

    fn reveal(&mut self) {
        self.is_to_reveal = self.seen.is_some();
        if self.is_to_reveal {
            return;
        }
        let (start, end) = self.span(self.selected);
        let page = i64::from(self.room.h());
        self.position = self.position.max(end.saturating_sub(page)).min(start);
        self.position = self.scroll().position;
    }

    /// Where a row begins and ends, from the top of the first.
    fn span(&self, row: usize) -> (i64, i64) {
        let end = |row: usize| self.ends.get(row).copied();
        let start = row.checked_sub(1).and_then(end).unwrap_or(0);
        (start, end(row).unwrap_or(start))
    }

    /// Where a row is in the view, or far outside it.
    fn place(&self, row: usize) -> Rect {
        let (start, end) = self.span(row);
        let small = |n: i64| i32::try_from(n).unwrap_or(i32::MAX);
        let y = small(start.saturating_sub(self.scroll().position));
        Rect::new(0, y, self.room.w(), small(end.saturating_sub(start)))
    }

    /// The row at this height in the view, or the number of rows below the last.
    fn row_at(&self, y: i32) -> usize {
        let down = self.scroll().position.saturating_add(y.into());
        self.ends.partition_point(|&end| end <= down)
    }

    fn activate(&self, response: Response<M>, held: Modifiers) -> Response<M> {
        match (&self.on_activate, self.selected()) {
            (Some(message), Some(row)) => response.message(message(row, held)),
            _ => response,
        }
    }
}

impl<M: 'static> View<M> for List<M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        (self.room, self.line) = (cx.size, text.line_height(TextStyle::Regular));
        self.seen = None;
        let line = self.line.max(text.line_height(TextStyle::Bold));
        let widths = self.rows.iter().map(|row| text.width(TextStyle::Regular, &row.last));
        self.last = widths.max().unwrap_or(0);
        let mut end = 0_i64;
        self.ends.clear();
        self.ends.extend(self.rows.iter().map(|row| {
            let inside = line.max(row.room.h());
            end = end.saturating_add(inside.saturating_add(PADDING.saturating_mul(2)).into());
            end
        }));
        if self.is_to_reveal {
            self.reveal();
        }
        Response::none()
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            length: self.ends.last().copied().unwrap_or(0),
            page: self.room.h().into(),
            step: self.line.saturating_add(PADDING.saturating_mul(2)).into(),
            ..Scroll::default()
        };
        Scroll { position: scroll.clamp(self.position), ..scroll }
    }

    fn hovers(&self) -> bool {
        self.follows
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Pressed { at, button: Button::Left, count, held } => {
                let row = self.row_at(at.y);
                // What is not drawn yet was not meant.
                if row >= self.seen.unwrap_or(usize::MAX).min(self.rows.len()) {
                    return Response::none();
                }
                self.pressed = Some((row, held));
                let response = self.choose_with(row, held);
                let is_plain = !held.ctrl && !held.shift;
                if count == 2 && is_plain && !self.at_one_click {
                    self.activate(response, held)
                } else {
                    response
                }
            }
            ViewEvent::Pressed { at, button: Button::Right, .. } => self.press_right(at),
            ViewEvent::Released { at, button: Button::Left } if self.at_one_click => {
                // Let go elsewhere, it was not meant.
                let is_same = |&(row, _): &(usize, Modifiers)| {
                    self.selected() == Some(row) && self.place(row).contains(at)
                };
                let pressed = self.pressed.filter(is_same);
                self.pressed = None;
                let response = Response::none();
                match pressed {
                    Some((_, held)) => self.activate(response, held),
                    None => response,
                }
            }
            ViewEvent::Wheel { amount, .. } => {
                let by = i64::from(amount).checked_div(WHEEL).unwrap_or(0);
                self.position = self.scroll().position.saturating_add(by);
                self.position = self.scroll().position;
                Response::none().redraw()
            }
            ViewEvent::ScrollTo(position) => {
                self.position = position;
                Response::none().redraw()
            }
            // Enter held on a list goes no further than the first.
            ViewEvent::Key(Key::Enter, held) if held.types() && cx.is_repeat => Response::none(),
            ViewEvent::Key(key, held) if is_menu_key(key, held) => self.menu_by_key(),
            ViewEvent::Key(key, held) if held.types() => self.key(key, held),
            ViewEvent::Key(Key::Char('a'), held) if held.ctrl && !held.alt => self.all(),
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::Focus(_) => Response::none().redraw(),
            ViewEvent::Hover(Some(at)) => {
                let row = self.row_at(at.y);
                // One that came under it by scrolling was not pointed at.
                if self.followed == Some(at) || row >= self.rows.len() {
                    return Response::none();
                }
                (self.followed, self.selected) = (Some(at), row);
                self.is_elsewhere = false;
                Response::none().redraw()
            }
            ViewEvent::Cancelled => {
                self.pressed = None;
                Response::none()
            }
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Hover(None)
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        if self.rows.is_empty() {
            let width = painter.measure().width(TextStyle::Regular, &self.empty);
            let all = Rect::of(self.room);
            let at = Point::new(all.center(width), all.middle(self.line));
            painter.text(at, TextStyle::Regular, &self.empty, theme.text_on_view);
            return;
        }
        let exposed = painter.exposed();
        let (first, end) = (self.row_at(exposed.y()), self.row_at(exposed.bottom()));
        for (at, row) in self.rows.iter().enumerate().skip(first) {
            if at > end {
                break;
            }
            let place = self.place(at);
            let is_at = at == self.selected;
            let is_chosen = self.chosen.as_ref().map_or(is_at, |(rows, _)| rows.contains(&at));
            let is_selected = is_chosen && (cx.focused || !self.is_elsewhere);
            let mut ink = theme.text_on_view;
            let mut behind = theme.view;
            if is_selected {
                let is_active = cx.focused || self.is_driven;
                behind = if is_active { theme.selected } else { theme.selected_inactive };
                ink = theme.text_on_selected;
                painter.fill(place, behind);
            }
            self.paint_row(painter, place, row, (ink, ink.over(behind, 0xa0), is_selected), theme);
            if is_at && cx.focus_visible {
                painter.dotted(place, ink);
            }
        }
    }
}

impl<M: 'static> List<M> {
    fn all(&mut self) -> Response<M> {
        let before = (self.selected, self.chosen.clone());
        let Some((rows, _)) = &mut self.chosen else {
            return Response::unused();
        };
        *rows = (0..self.rows.len()).collect();
        self.tell(&before)
    }

    /// Selects what the menu that follows is about, and asks for that.
    fn press_right(&mut self, at: Point) -> Response<M> {
        let row = self.row_at(at.y);
        // As for the left button.
        if self.on_menu.is_none() || row >= self.seen.unwrap_or(usize::MAX).min(self.rows.len()) {
            return Response::none();
        }
        let response = self.choose_for_menu(row);
        self.row_menu(response, row, Rect::new(at.x, at.y, 1, 1))
    }

    /// Selects a row and no other, unless it is among those that are selected.
    fn choose_for_menu(&mut self, row: usize) -> Response<M> {
        let is_chosen =
            self.chosen.as_ref().map_or(row == self.selected, |(rows, _)| rows.contains(&row));
        if is_chosen { Response::none() } else { self.choose_with(row, Modifiers::default()) }
    }

    fn row_menu(&self, response: Response<M>, row: usize, part: Rect) -> Response<M> {
        match &self.on_menu {
            Some(message) => response.message(message(row, part)),
            None => response,
        }
    }

    /// The menu of the row that the keyboard is at, below that row.
    fn menu_by_key(&mut self) -> Response<M> {
        if self.on_menu.is_none() || self.rows.is_empty() {
            return Response::unused();
        }
        let response = self.choose_for_menu(self.selected).redraw();
        self.reveal();
        let part = self.place(self.selected).intersect(Rect::of(self.room));
        self.row_menu(response, self.selected, part)
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        let last = self.rows.len().saturating_sub(1);
        let page = {
            let step = self.scroll().step.max(1);
            let rows = i64::from(self.room.h()).checked_div(step).unwrap_or(1).max(1);
            usize::try_from(rows).unwrap_or(1)
        };
        let to = if key == Key::Up {
            self.selected.saturating_sub(1)
        } else if key == Key::Down {
            self.selected.saturating_add(1)
        } else if key == Key::PageUp {
            self.selected.saturating_sub(page)
        } else if key == Key::PageDown {
            self.selected.saturating_add(page)
        } else if key == Key::Home {
            0
        } else if key == Key::End {
            last
        } else if key == Key::Enter && self.on_activate.is_some() {
            return self.activate(Response::none(), held);
        } else {
            return Response::unused();
        };
        self.choose_with(to, held)
    }

    fn paint_row(
        &self,
        painter: &mut Painter<'_>,
        place: Rect,
        row: &ListRow,
        (ink, dim, is_selected): (Color, Color, bool),
        theme: &Theme,
    ) {
        let mut inside = place.inset(PADDING);
        if let Some(is_on) = row.check {
            let side = i32::from(theme.indicator);
            let mark = Rect::new(inside.x(), inside.middle(side), side, side);
            painter.check(mark, is_on, is_selected, theme);
            inside = inside.skip_left(side.saturating_add(GAP / 2));
        }
        if let Some(picture) = &row.picture {
            let size = picture.size();
            let room =
                Rect::new(inside.x(), inside.middle(row.room.h()), row.room.w(), row.room.h());
            let at = Point::new(room.center(size.w()), room.middle(size.h()));
            painter.clipped(room, |painter| painter.image(at, picture));
        }
        if row.room.w() > 0 {
            inside = inside.skip_left(row.room.w().saturating_add(GAP));
        }
        let y = inside.middle(self.line);
        if self.last > 0 {
            let width = painter.measure().width(TextStyle::Regular, &row.last);
            let x = inside.right().saturating_sub(width);
            painter.text(Point::new(x, y), TextStyle::Regular, &row.last, dim);
            let left = inside.w().saturating_sub(self.last.saturating_add(GAP));
            inside = Rect::new(inside.x(), inside.y(), left.max(0), inside.h());
        }
        // The text has the first claim on half of the room.
        let half = inside.w() / 2;
        let detail = painter.measure().shorten(TextStyle::Regular, &row.detail, half);
        let width = painter.measure().width(TextStyle::Regular, &detail);
        let x = inside.right().saturating_sub(width);
        painter.text(Point::new(x, y), TextStyle::Regular, &detail, dim);
        let taken = if width > 0 { width.saturating_add(GAP) } else { 0 };
        let style = if row.bold { TextStyle::Bold } else { TextStyle::Regular };
        let room = inside.w().saturating_sub(taken);
        let mut measure = painter.measure();
        let text = if row.is_cut_at_end {
            measure.cut(style, &row.text, room)
        } else {
            measure.shorten(style, &row.text, room)
        };
        painter.text(Point::new(inside.x(), y), style, &text, ink);
    }
}
