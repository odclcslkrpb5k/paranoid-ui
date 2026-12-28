//! How a table looks.

use paranoid_ui_base::{Color, Point, Rect};

use super::columns::Placed;
use super::{ASIDE, Hand, Table, TableCell, TableData, room_in};
use crate::theme::Theme;
use crate::view::{Axis, Context, Painter, TextStyle};

/// How it looks.
impl<D: TableData, M: 'static> Table<D, M> {
    pub(super) fn paint_rows(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (theme, exposed) = (cx.theme, painter.exposed());
        if exposed.is_empty() {
            return;
        }
        let window = self.window();
        if window.is_empty() {
            let width = painter.measure().width(TextStyle::Regular, &self.empty);
            let body = self.body();
            let at = Point::new(body.center(width), body.middle(self.line));
            painter.text(at, TextStyle::Regular, &self.empty, theme.text_on_view);
            return;
        }
        let first = self.place_at(exposed.y());
        let end = self.place_at(exposed.bottom().saturating_sub(1)).saturating_add(1);
        let (left, right) = (self.along(exposed.x()), self.along(exposed.right()));
        let columns: Vec<Placed> = self.columns.within(left, right).collect();
        for place in first..end.min(window.end) {
            let line = self.rect(place);
            let (mut ink, mut behind) = (theme.text_on_view, theme.view);
            let is_lit = self.is_chosen(place);
            if is_lit {
                behind = if cx.focused { theme.selected } else { theme.selected_inactive };
                ink = theme.text_on_selected;
                painter.fill(line, behind);
            }
            for &placed in &columns {
                let room = Rect::new(self.back(placed.left), line.y(), placed.width, line.h());
                let is_right = self.columns.get(placed.column).is_some_and(|c| c.is_right);
                let cell = self.cell_at(place, placed.column);
                let ink = if cell.is_dim { ink.over(behind, 0xa0) } else { ink };
                let look = CellLook { mark: self.mark, line: self.line, is_right, is_lit, ink };
                paint_cell(theme, painter, room, &cell, look);
            }
            if place == self.selected && cx.focus_visible && self.at_heading.is_none() {
                painter.dotted(line, ink);
            }
        }
        if self.columns.placed().len() < 2 {
            return;
        }
        // Between the columns, down to the end of the rows.
        let line = theme.text_on_view.over(theme.view, 0x30);
        let bottom = self.rect(window.end).y().min(exposed.bottom());
        let height = bottom.saturating_sub(exposed.y());
        for placed in columns {
            let x = self.back(placed.right()).saturating_sub(1);
            painter.fill(Rect::new(x, exposed.y(), 1, height.max(0)), line);
        }
    }

    pub(super) fn paint_headings(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        let all = Rect::new(0, 0, self.room.w(), self.head);
        if painter.exposed().intersect(all).is_empty() {
            return;
        }
        painter.clipped(all, |painter| {
            painter.fill(all, theme.face);
            for &placed in self.columns.placed() {
                let place = self.heading(placed);
                if !place.intersect(painter.exposed()).is_empty() {
                    self.paint_heading(cx, painter, placed, place);
                }
            }
            // What is beside them is of the same kind, and has nothing to press.
            let end = self.back(self.columns.length());
            let rest = all.skip_left(end.max(0));
            painter.edge(rest, theme.raised(), theme.bevel);
            if let Some(Hand::Moving { slot, .. }) = self.hand {
                let x = self.back(self.columns.line(slot)).min(self.room.w().saturating_sub(2));
                painter.fill(Rect::new(x.max(0), 0, 2, self.head), theme.text);
            }
        });
    }

    fn paint_heading(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        placed: Placed,
        place: Rect,
    ) {
        let theme = cx.theme;
        let Some(column) = self.columns.get(placed.column) else {
            return;
        };
        // One that can be pressed goes in, and only while the pointer is on it, as a button does.
        let is_held = match self.hand {
            Some(Hand::Heading { column, is_on, .. }) => column == placed.column && is_on,
            Some(Hand::Moving { column, .. }) => column == placed.column,
            Some(Hand::Border { .. }) | None => false,
        };
        let is_in = is_held && (column.sorts || matches!(self.hand, Some(Hand::Moving { .. })));
        let (fill, edges, ink) = if is_in {
            (theme.active, theme.sunken(), theme.text_on_active)
        } else {
            (theme.face, theme.raised(), theme.text)
        };
        painter.fill(place, fill);
        painter.edge(place, edges, theme.bevel);
        let inside = self.title_room(placed);
        if let Some((_, is_down)) = self.sorted.filter(|sorted| sorted.0 == placed.column) {
            let all = room_in(place);
            painter.arrow(all.skip_left(inside.w()), Axis::Vertical, is_down, ink);
        }
        if cx.focus_visible && self.at_heading == Some(placed.column) {
            painter.dotted(place.inset(i32::from(theme.bevel).saturating_add(1)), ink);
        }
        let text = painter.measure().cut(TextStyle::Regular, &column.title, inside.w());
        let width = painter.measure().width(TextStyle::Regular, &text);
        let free = if column.is_right { inside.w().saturating_sub(width).max(0) } else { 0 };
        let at = Point::new(inside.x().saturating_add(free), inside.middle(self.line));
        painter.clipped(inside, |painter| painter.text(at, TextStyle::Regular, &text, ink));
    }
}

/// What is not the cell's own.
#[derive(Clone, Copy)]
pub(super) struct CellLook {
    /// The side of a check mark, and the height of a line of text.
    pub(super) mark: i32,
    pub(super) line: i32,
    pub(super) is_right: bool,
    pub(super) is_lit: bool,
    pub(super) ink: Color,
}

pub(super) fn paint_cell(
    theme: &Theme,
    painter: &mut Painter<'_>,
    room: Rect,
    cell: &TableCell<'_>,
    CellLook { mark, line, is_right, is_lit, ink }: CellLook,
) {
    let inside = room_in(room);
    let before = cell.before(mark);
    let left = inside.w().saturating_sub(before).max(0);
    let text = painter.measure().cut(cell.style(), &cell.text, left);
    let width = painter.measure().width(cell.style(), &text);
    let free =
        if is_right && cell.branch.is_none() { left.saturating_sub(width).max(0) } else { 0 };
    let mut x = inside.x().saturating_add(free);
    if before > 0 {
        painter.clipped(inside, |painter| {
            if let Some(branch) = cell.branch {
                if let Some(sign) = cell.sign(inside, mark) {
                    painter.sign(sign, branch.is_open == Some(true), theme);
                }
                x = x.saturating_add(branch.left(mark));
                x = x.saturating_add(mark).saturating_add(ASIDE);
            }
            if let Some(is_on) = cell.check {
                let side = i32::from(theme.indicator);
                let place = Rect::new(x, inside.middle(side), side, side);
                painter.check(place, is_on, is_lit, theme);
                x = x.saturating_add(side).saturating_add(ASIDE);
            }
            if let Some(picture) = cell.picture {
                painter.image(Point::new(x, inside.middle(picture.size().h())), picture);
                x = x.saturating_add(picture.size().w()).saturating_add(ASIDE);
            }
        });
    }
    // A sign for what is left out may be wider than a very narrow column.
    painter.clipped(inside, |painter| {
        painter.text(Point::new(x, inside.middle(line)), cell.style(), &text, ink);
    });
}
