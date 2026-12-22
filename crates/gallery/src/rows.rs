//! A list the program draws itself: how an application makes a view.

use paranoid_ui::{
    Action, Context, Drag, DragOver, Key, Measure, MouseButton, Painter, Point, Rect, Response,
    Scroll, TEXT, Taking, TextStyle, Verdict, View, ViewEvent,
};

use crate::Message;

/// Between a row's edge and its text.
const PADDING: i32 = 3;

/// 120ths of a wheel's step in one pixel: three rows of about 20 pixels to a step.
const WHEEL: i64 = 2;

/// Rows of text, one of them selected.
#[derive(Debug, Default)]
pub(crate) struct Rows {
    names: Vec<String>,
    selected: usize,
    position: i64,
    row_height: i32,
    width: i32,
    page: i32,
    /// Where the left button went down.
    pressed: Option<Point>,
    /// The row that would take what is dragged over it.
    target: Option<usize>,
}

impl Rows {
    pub(crate) fn new(names: Vec<String>) -> Self {
        Self { names, ..Self::default() }
    }

    pub(crate) fn selected(&self) -> &str {
        self.names.get(self.selected).map_or("", |row| row)
    }

    /// Where a row is in the view, or far outside it.
    fn place(&self, row: usize) -> Rect {
        let top = i64::try_from(row).unwrap_or(i64::MAX).saturating_mul(self.row_height.into());
        let y = top.saturating_sub(self.scroll().position);
        Rect::new(0, i32::try_from(y).unwrap_or(i32::MAX), self.width, self.row_height)
    }

    fn row_at(&self, y: i32) -> usize {
        let down = self.scroll().position.saturating_add(y.into());
        let row = down.checked_div(self.row_height.into()).unwrap_or(0);
        usize::try_from(row).unwrap_or(0)
    }

    fn select(&mut self, row: usize) -> Response<Message> {
        self.selected = row.min(self.names.len().saturating_sub(1));
        let place = self.place(self.selected);
        let over = place.bottom().saturating_sub(self.page).max(0);
        let by = if place.y() < 0 { place.y() } else { over };
        self.position = self.scroll().position.saturating_add(by.into());
        Response::none().redraw()
    }
}

impl View<Message> for Rows {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        let line = text.line_height(TextStyle::Regular);
        self.row_height = line.saturating_add(PADDING.saturating_mul(2));
        self.width = cx.size.w();
        self.page = cx.size.h();
        Response::none()
    }

    fn scroll(&self) -> Scroll {
        let rows = i64::try_from(self.names.len()).unwrap_or(i64::MAX);
        let step = i64::from(self.row_height);
        let scroll = Scroll {
            length: rows.saturating_mul(step),
            page: self.page.into(),
            position: self.position,
            step,
            ..Scroll::default()
        };
        Scroll { position: scroll.clamp(self.position), ..scroll }
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        match event {
            ViewEvent::Pressed { at, button: MouseButton::Right, .. } => {
                self.select(self.row_at(at.y)).message(Message::ListMenu(None))
            }
            ViewEvent::Pressed { at, .. } => {
                self.pressed = Some(at);
                self.select(self.row_at(at.y))
            }
            ViewEvent::Moved { at, .. } => {
                let limit = cx.drag_threshold.unsigned_abs();
                let is_far =
                    |from: &Point| from.x.abs_diff(at.x) > limit || from.y.abs_diff(at.y) > limit;
                if self.pressed.take_if(|from| is_far(from)).is_none() {
                    return Response::none();
                }
                let row = self.selected().to_owned();
                let drag = Drag::new().text(&*row).label(row).on_end(Message::Dragged);
                Response::none().drag(drag.actions(&[Action::Copy, Action::Ask]))
            }
            ViewEvent::Key(Key::Menu, _) => {
                let place = self.place(self.selected);
                Response::none().message(Message::ListMenu(Some(place)))
            }
            ViewEvent::Key(Key::Down, _) => self.select(self.selected.saturating_add(1)),
            ViewEvent::Key(Key::Up, _) => self.select(self.selected.saturating_sub(1)),
            ViewEvent::Key(..) => Response::unused(),
            ViewEvent::ScrollTo(position) => {
                self.position = position;
                Response::none().redraw()
            }
            ViewEvent::Wheel { amount, .. } => {
                let by = i64::from(amount) / WHEEL;
                self.position = self.scroll().clamp(self.scroll().position.saturating_add(by));
                Response::none().redraw()
            }
            ViewEvent::Focus(_) => Response::none().redraw(),
            ViewEvent::Released { .. } | ViewEvent::Cancelled => {
                self.pressed = None;
                Response::none()
            }
            ViewEvent::Timer(_) | _ => Response::none(),
        }
    }

    fn drag_over(
        &mut self,
        _cx: &Context<'_>,
        over: Option<&DragOver>,
    ) -> (Verdict, Response<Message>) {
        let over = over.filter(|over| over.formats.iter().any(|format| format == TEXT));
        let before = self.target;
        self.target = over.map(|over| self.row_at(over.at.y)).filter(|&row| row < self.names.len());
        let is_ask = over.is_some_and(|over| over.actions.contains(&Action::Ask));
        let action = if is_ask { Action::Ask } else { Action::Copy };
        let verdict = if self.target.is_some() { Verdict::Yes(action) } else { Verdict::No };
        let places = [before, self.target].into_iter().flatten().map(|row| self.place(row));
        let changed = places.fold(Rect::default(), Rect::union);
        let is_same = before == self.target;
        (verdict, Response::none().redraw_only(if is_same { Rect::default() } else { changed }))
    }

    fn dropped(&mut self, _cx: &Context<'_>, over: &DragOver) -> Taking<Message> {
        let row = self.names.get(self.row_at(over.at.y)).cloned().unwrap_or_default();
        Taking::read(&[TEXT], |got| Message::Dropped(row, got))
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let exposed = painter.exposed();
        let (first, last) = (self.row_at(exposed.y()), self.row_at(exposed.bottom()));
        let shown = self.names.iter().enumerate().skip(first);
        for (row, name) in shown.take(last.saturating_sub(first).saturating_add(1)) {
            let place = self.place(row);
            let mut ink = cx.theme.text_on_view;
            if row == self.selected {
                let behind =
                    if cx.focused { cx.theme.selected } else { cx.theme.selected_inactive };
                painter.fill(place, behind);
                ink = cx.theme.text_on_selected;
            }
            if self.target == Some(row) {
                painter.fill(place, cx.theme.drop_target);
                ink = cx.theme.text_on_drop_target;
            }
            let room = place.inset(PADDING);
            let name = painter.measure().shorten(TextStyle::Regular, name, room.w());
            painter.text(Point::new(room.x(), room.y()), TextStyle::Regular, &name, ink);
            if row == self.selected && cx.focus_visible {
                painter.dotted(place, ink);
            }
        }
    }
}
