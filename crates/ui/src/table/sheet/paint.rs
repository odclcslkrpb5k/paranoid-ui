//! How a sheet looks.

use std::ops::Range;

use paranoid_ui_base::{Point, Rect};

use super::cells::CellRange;
use super::{Sheet, SheetData};
use crate::paint::typed_field;
use crate::table::columns::Placed;
use crate::table::paint::{CellLook, paint_cell};
use crate::table::room_in;
use crate::view::{Context, Painter, TextStyle, View as _};

/// The frame around the cell that has the keyboard.
const FRAME: i32 = 2;

/// Some of the cells, and where they can be seen.
struct Pane {
    place: Rect,
    rows: Range<usize>,
    columns: Vec<Placed>,
}

impl<D: SheetData, M: 'static> Sheet<D, M> {
    /// Up to four parts of the view: what stays in sight above, on the left and in the corner, and what scrolls.
    fn panes(&self, exposed: Rect) -> Vec<Pane> {
        let body = self.body();
        let (_, height) = self.kept_rows();
        let (kept, width) = self.kept_columns();
        let from = exposed.y().saturating_sub(self.head).max(0);
        let to = exposed.bottom().saturating_sub(self.head).min(body.h());
        let [staying, scrolling] = self.rows_within(from, to);
        let across = |is_kept: bool| {
            let left = if is_kept { body.x() } else { body.x().saturating_add(width) };
            let right = if is_kept { body.x().saturating_add(width) } else { body.right() };
            let place = Rect::new(left, body.y(), right.saturating_sub(left).max(0), body.h());
            let meets = |placed: &Placed| {
                let x = self.x_of(*placed);
                let end = x.saturating_add(placed.width);
                (placed.column < kept) == is_kept
                    && x < right.min(exposed.right())
                    && end > left.max(exposed.x())
            };
            let columns: Vec<Placed> =
                self.columns.placed().iter().copied().filter(meets).collect();
            (place, columns)
        };
        let mut panes = Vec::new();
        for is_kept in [false, true] {
            let (place, columns) = across(is_kept);
            for (rows, is_above) in [(&scrolling, false), (&staying, true)] {
                let place = if is_above {
                    Rect::new(place.x(), place.y(), place.w(), height.min(place.h()))
                } else {
                    place.skip_top(height)
                };
                if !rows.is_empty() && !columns.is_empty() && !place.is_empty() {
                    panes.push(Pane { place, rows: rows.clone(), columns: columns.clone() });
                }
            }
        }
        panes
    }

    pub(super) fn paint_cells(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let selected = self.selected();
        for pane in self.panes(painter.exposed()) {
            painter.clipped(pane.place, |painter| self.paint_pane(cx, painter, &pane, &selected));
        }
        // A line where what stays ends and what scrolls begins.
        let (body, ink) = (self.body(), cx.theme.text_on_view);
        let ((rows, height), (columns, width)) = (self.kept_rows(), self.kept_columns());
        if rows > 0 && rows < self.data.rows() {
            let y = body.y().saturating_add(height).saturating_sub(1);
            let w = small_width(self.columns.length(), body.w());
            painter.fill(Rect::new(body.x(), y, w, 1), ink);
        }
        if columns > 0 && columns < self.count {
            let x = body.x().saturating_add(width).saturating_sub(1);
            let h = small_width(self.top(self.data.rows()), body.h());
            painter.fill(Rect::new(x, body.y(), 1, h), ink);
        }
    }

    fn paint_pane(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        pane: &Pane,
        selected: &[CellRange],
    ) {
        let theme = cx.theme;
        let line = theme.text_on_view.over(theme.view, 0x30);
        let lit = if cx.focused { theme.selected } else { theme.selected_inactive };
        let is_single = self.selected.is_single();
        let cursor = self.cursor();
        for row in pane.rows.clone() {
            // Of many ranges, only those that this row is in.
            let ranges: Vec<&CellRange> =
                selected.iter().filter(|range| range.rows.contains(&row)).collect();
            let y = self.y_of(row);
            for &placed in &pane.columns {
                let room = Rect::new(self.x_of(placed), y, placed.width, self.line_step);
                let is_cursor = cursor == Some((row, placed.column));
                // The one that has the keyboard looks as it is, within a frame.
                let is_lit =
                    !is_cursor && ranges.iter().any(|range| range.columns.contains(&placed.column));
                let (behind, ink) = if is_lit {
                    (lit, theme.text_on_selected)
                } else {
                    (theme.view, theme.text_on_view)
                };
                if is_lit {
                    painter.fill(room, behind);
                }
                let is_right = self.columns.get(placed.column).is_some_and(|c| c.is_right);
                let cell = self.data.cell(row, placed.column);
                let ink = if cell.is_dim { ink.over(behind, 0xa0) } else { ink };
                let look = CellLook { mark: self.mark, line: self.line, is_right, is_lit, ink };
                paint_cell(theme, painter, room, &cell, look);
                painter.fill(room.skip_left(room.w().saturating_sub(1)), line);
                painter.fill(room.skip_top(room.h().saturating_sub(1)), line);
                if is_cursor {
                    // Over the lines at its right and below it, which are its own.
                    let color = if cx.focused { theme.text_on_view } else { lit };
                    frame(painter, room, if is_single { FRAME } else { 1 }, color);
                }
            }
        }
    }

    pub(super) fn paint_typed(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        if let Some(typed) = &self.typed {
            let rect = self.typed_rect();
            painter.clipped(self.pane(self.selected.cursor()), |painter| {
                let place = painter.placed(rect);
                let font = &mut painter.fonts.regular;
                typed_field(painter.canvas, font, cx.theme, place, &typed.entry);
            });
        }
    }

    pub(super) fn paint_headings(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (theme, exposed) = (cx.theme, painter.exposed());
        let above = Rect::new(0, 0, self.room.w(), self.head);
        let beside = Rect::new(0, self.head, self.side, self.body().h());
        let cursor = self.cursor();
        if !exposed.intersect(above).is_empty() {
            painter.fill(above, theme.face);
            let (kept, width) = self.kept_columns();
            for &placed in self.columns.placed() {
                let place = Rect::new(self.x_of(placed), 0, placed.width, self.head);
                let left = if placed.column < kept { 0 } else { width };
                let part = above.skip_left(self.side.saturating_add(left));
                if part.intersect(place).intersect(exposed).is_empty() {
                    continue;
                }
                let column = self.columns.get(placed.column);
                let title = column.map_or("", |column| &column.title);
                let look = Heading {
                    is_in: self.selected.has_column(placed.column),
                    is_at: cursor.is_some_and(|cursor| cursor.1 == placed.column),
                    is_right: column.is_some_and(|column| column.is_right),
                };
                painter
                    .clipped(part, |painter| self.paint_heading(cx, painter, place, title, look));
            }
            let end = i64::from(self.side).saturating_add(self.columns.length());
            let end = end.saturating_sub(self.scroll_aside().position);
            painter.edge(
                above.skip_left(small_width(end, self.room.w())),
                theme.raised(),
                theme.bevel,
            );
        }
        if self.side <= 0 {
            return;
        }
        if !exposed.intersect(beside).is_empty() {
            painter.fill(beside, theme.face);
            let from = exposed.y().saturating_sub(self.head).max(0);
            let to = exposed.bottom().saturating_sub(self.head).min(beside.h());
            let (_, height) = self.kept_rows();
            let [staying, scrolling] = self.rows_within(from, to);
            for (rows, part) in [(scrolling, beside.skip_top(height)), (staying, beside)] {
                painter.clipped(part, |painter| {
                    for row in rows {
                        let place = Rect::new(0, self.y_of(row), self.side, self.line_step);
                        let look = Heading {
                            is_in: self.selected.has_row(row),
                            is_at: cursor.is_some_and(|cursor| cursor.0 == row),
                            is_right: true,
                        };
                        self.paint_heading(cx, painter, place, &self.data.row_title(row), look);
                    }
                });
            }
        }
        // The corner, which selects everything.
        let corner = Rect::new(0, 0, self.side, self.head);
        painter.fill(corner, theme.face);
        painter.edge(corner, theme.raised(), theme.bevel);
    }

    fn paint_heading(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        place: Rect,
        title: &str,
        Heading { is_in, is_at, is_right }: Heading,
    ) {
        let theme = cx.theme;
        let (fill, edges, ink) = if is_in {
            (theme.selected, theme.sunken(), theme.text_on_selected)
        } else {
            (theme.face, theme.raised(), theme.text)
        };
        painter.fill(place, fill);
        painter.edge(place, edges, theme.bevel);
        let style = if is_at { TextStyle::Bold } else { TextStyle::Regular };
        let inside = room_in(place);
        let text = painter.measure().cut(style, title, inside.w());
        let width = painter.measure().width(style, &text);
        let free = if is_right { inside.w().saturating_sub(width).max(0) } else { 0 };
        let at = Point::new(inside.x().saturating_add(free), inside.middle(self.line));
        painter.clipped(inside, |painter| painter.text(at, style, &text, ink));
    }
}

/// How a heading looks.
#[derive(Clone, Copy)]
struct Heading {
    /// All of its row or column is selected.
    is_in: bool,
    /// The keyboard is there.
    is_at: bool,
    is_right: bool,
}

fn small_width(length: i64, most: i32) -> i32 {
    crate::table::small(length).clamp(0, most.max(0))
}

fn frame(painter: &mut Painter<'_>, rect: Rect, width: i32, color: paranoid_ui_base::Color) {
    let (w, h) = (rect.w(), rect.h());
    painter.fill(Rect::new(rect.x(), rect.y(), w, width), color);
    painter.fill(rect.skip_top(h.saturating_sub(width)), color);
    painter.fill(Rect::new(rect.x(), rect.y(), width, h), color);
    painter.fill(rect.skip_left(w.saturating_sub(width)), color);
}
