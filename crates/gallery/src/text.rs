//! Text of mixed styles in a view that wraps and scrolls it: a small document.

use std::time::Duration;

use paranoid_ui::{
    Align, Color, Context, Family, Image, ImageFile, Layout, Mark, Measure, MouseButton, Painter,
    Point, Pointer, Rect, Response, RichText, Scroll, Size, TextFace, TextSize, View, ViewEvent,
};

use crate::Message;

/// Around the text, and between its parts.
const GAP: i32 = 8;

/// 120ths of a wheel's step in one pixel.
const WHEEL: i64 = 2;

/// The words that a click on says something about.
const LINK: &str = "a link";

#[derive(Debug, Default)]
pub(crate) struct Document {
    parts: Vec<(i32, Layout)>,
    size: Size,
    height: i32,
    position: i64,
    /// The picture in the text.
    badge: Option<Image>,
    /// Where the selection was begun, and where it ends now: the part, and the byte in it.
    selection: Option<(Place, Place)>,
    /// The left button is down, and where it went down.
    pressed: Option<Point>,
    /// The part of the link that the pointer is on.
    lit: Option<Rect>,
}

type Place = (usize, usize);

/// The room for the picture, which is half as large again as it is by itself.
const BADGE: Size = Size::new(135, 30);

/// How often the document moves on while the pointer is held outside it, and by how much.
const EVERY: Duration = Duration::from_millis(30);
const BY: i64 = 8;

/// The bytes of the first `part` in a text.
fn of(text: &str, part: &str) -> std::ops::Range<usize> {
    let start = text.find(part).unwrap_or(text.len());
    start..start.saturating_add(part.len())
}

/// The document, for ink on paper.
fn texts(size: TextSize, ink: Color, paper: Color) -> [RichText; 4] {
    let face = TextFace { family: Family::Sans, bold: false, italic: false, size };
    let new = |text: &str| RichText::new(text, face, ink);
    let faint = ink.over(paper, 28);
    let title = "Text of mixed styles";
    let body = "It wraps where Unicode says it may, and mixes bold, italic, struck out and code() \
                with a link. H2O and E=mc2 stand off the line, and \u{fffc} is room for a picture. \
                \u{4e2d}\u{6587}\u{4e5f}\u{53ef}\u{4ee5}\u{6362}\u{884c}\u{3002} \
                Emoji: \u{1f600} \u{1f44d}\u{1f3fd} \u{1f1e9}\u{1f1ea} \
                \u{1f468}\u{200d}\u{1f4bb} 1\u{fe0f}\u{20e3} \u{2764}\u{fe0f}";
    let digit = body.find("mc2").map_or(0, |at| at.saturating_add(2));
    let sub = body.find("H2O").map_or(0, |at| at.saturating_add(1));
    let code = "fn main() {\n\tprintln!(\"a tab, and letters of one width\");\n}";
    let small = |text: RichText, at: usize, rise| {
        let bytes = at..at.saturating_add(1);
        text.mark(bytes.clone(), Mark::Scale(75)).mark(bytes, Mark::Rise(rise))
    };
    let body_text = new(body)
        .mark(of(body, "bold"), Mark::Bold)
        .mark(of(body, "italic"), Mark::Italic)
        .mark(of(body, "struck out"), Mark::Strike)
        .mark(of(body, "code()"), Mark::Family(Family::Mono))
        .mark(of(body, "code()"), Mark::Behind(faint))
        .mark(of(body, LINK), Mark::Underline)
        .mark(of(body, "\u{fffc}"), Mark::Room(BADGE));
    [
        new(title).mark(0..title.len(), Mark::Bold).mark(0..title.len(), Mark::Scale(200)),
        small(small(body_text, sub, -3), digit, 5),
        new(code).mark(0..code.len(), Mark::Family(Family::Mono)).mark(0..2, Mark::Bold),
        new("In the middle,\nline by line.").align(Align::Center),
    ]
}

impl Document {
    fn top(&self) -> i32 {
        i32::try_from(self.scroll().position).unwrap_or(0)
    }

    /// The part of the document at a height, or the nearest, and the point in it.
    fn part_at(&self, at: Point) -> Option<(usize, &Layout, Point)> {
        let y = at.y.saturating_add(self.top());
        let after = self.parts.partition_point(|(top, _)| *top <= y);
        let number = after.saturating_sub(1);
        let (top, layout) = self.parts.get(number)?;
        Some((number, layout, Point::new(at.x.saturating_sub(GAP), y.saturating_sub(*top))))
    }

    /// The selection now goes to this point.
    fn select_to(&mut self, at: Point) -> Response<Message> {
        let to = self.part_at(at).map(|(number, layout, at)| (number, layout.nearest(at)));
        if let (Some((_, end)), Some(to)) = (&mut self.selection, to) {
            *end = to;
        }
        let is_outside = at.y < 0 || at.y >= self.size.h();
        let response = Response::none().redraw();
        if is_outside { response.timer(0, EVERY) } else { response.stop_timer(0) }
    }

    /// The bytes of a part that are selected.
    fn selected(&self, number: usize) -> std::ops::Range<usize> {
        let Some((a, b)) = self.selection else {
            return 0..0;
        };
        let (from, to) = (a.min(b), a.max(b));
        if number < from.0 || number > to.0 {
            return 0..0;
        }
        let end = self.parts.get(number).map_or(0, |(_, layout)| layout.text().len());
        (if number == from.0 { from.1 } else { 0 })..(if number == to.0 { to.1 } else { end })
    }

    fn selected_text(&self) -> String {
        let texts = self.parts.iter().enumerate().filter_map(|(number, (_, layout))| {
            layout.text().get(self.selected(number)).filter(|text| !text.is_empty())
        });
        texts.collect::<Vec<_>>().join("\n")
    }

    /// The part of the link that is at a point: it may be on two lines.
    fn link(&self, at: Point) -> Option<Rect> {
        self.parts.iter().find_map(|(top, layout)| {
            let corner = Point::new(GAP, top.saturating_sub(self.top()));
            let link = of(layout.text(), LINK);
            let mut rects = layout.rects(&link).into_iter();
            rects.find_map(|rect| Some(rect.moved(corner.x, corner.y)).filter(|r| r.contains(at)))
        })
    }
}

impl View<Message> for Document {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<Message> {
        self.size = cx.size;
        let room = cx.size.w().saturating_sub(GAP.saturating_mul(2));
        let mut top = GAP;
        self.parts.clear();
        for part in texts(text.typefaces().size(), cx.theme.text_on_view, cx.theme.view) {
            let layout = text.lay_out(&part, Some(room));
            let height = layout.size().h();
            self.parts.push((top, layout));
            top = top.saturating_add(height).saturating_add(GAP);
        }
        self.height = top;
        // A program with pictures from anywhere reads them on a thread.
        let file = ImageFile::new(include_bytes!("../../../fixtures/images/badge.svg"));
        let read = file.and_then(|file| file.read(BADGE, &text.typefaces().for_drawings()));
        self.badge = read.ok().map(|read| read.image);
        Response::none()
    }

    fn scroll(&self) -> Scroll {
        let scroll = Scroll {
            length: self.height.into(),
            page: self.size.h().into(),
            step: 20,
            ..Scroll::default()
        };
        Scroll { position: scroll.clamp(self.position), ..scroll }
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        match event {
            ViewEvent::ScrollTo(position) => self.position = position,
            ViewEvent::Wheel { amount, .. } => {
                let by = i64::from(amount) / WHEEL;
                self.position = self.scroll().clamp(self.scroll().position.saturating_add(by));
            }
            ViewEvent::Pressed { at, button: MouseButton::Left, count, .. } => {
                self.pressed = Some(at);
                self.selection = self.part_at(at).map(|(number, layout, at)| {
                    let byte = layout.nearest(at);
                    let word = if count == 2 {
                        layout.word_at(layout.index_at(at).unwrap_or(byte))
                    } else {
                        byte..byte
                    };
                    ((number, word.start), (number, word.end))
                });
            }
            ViewEvent::Moved { at, .. } if self.pressed.is_some() => return self.select_to(at),
            ViewEvent::Timer(_) => {
                let Some(at) = cx.pointer.filter(|_| self.pressed.is_some()) else {
                    return Response::none();
                };
                let by = if at.y < 0 { BY.saturating_neg() } else { BY };
                self.position = self.scroll().clamp(self.scroll().position.saturating_add(by));
                return self.select_to(at);
            }
            ViewEvent::Released { at, button: MouseButton::Left } => {
                let text = self.selected_text();
                let is_click = self.pressed.take() == Some(at) && text.is_empty();
                let response = Response::none().stop_timer(0);
                return if is_click && self.link(at).is_some() {
                    response.message(Message::Said("That was a link."))
                } else if text.is_empty() {
                    response
                } else {
                    response.message(Message::Selected(text))
                };
            }
            ViewEvent::Hover(at) => {
                let lit = at.and_then(|at| self.link(at));
                let before = std::mem::replace(&mut self.lit, lit);
                let parts = [before, lit].into_iter().flatten().filter(|_| before != lit);
                return parts.fold(Response::none(), Response::redraw_only);
            }
            ViewEvent::Cancelled => self.pressed = None,
            ViewEvent::Key(..) => return Response::unused(),
            ViewEvent::Pressed { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Focus(_)
            | _ => return Response::none(),
        }
        Response::none().redraw()
    }

    fn hovers(&self) -> bool {
        true
    }

    fn tip(&self, at: Point) -> Option<(Rect, String)> {
        self.link(at).map(|link| (link, String::from("It leads nowhere")))
    }

    fn pointer(&self, at: Point) -> Pointer {
        if self.link(at).is_some() { Pointer::Link } else { Pointer::Text }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        for (number, (top, layout)) in self.parts.iter().enumerate() {
            let at = Point::new(GAP, top.saturating_sub(self.top()));
            let place = Rect::new(at.x, at.y, layout.size().w(), layout.size().h());
            if place.bottom() < painter.exposed().y() || at.y > painter.exposed().bottom() {
                continue;
            }
            for rect in layout.rects(&self.selected(number)) {
                painter.fill(rect.moved(at.x, at.y), cx.theme.selected_inactive);
            }
            if let Some(lit) = self.lit {
                painter.fill(lit.intersect(place), cx.theme.selected_inactive);
            }
            painter.layout(at, layout);
            for (_, room) in layout.rooms() {
                if let Some(badge) = &self.badge {
                    let room = room.moved(at.x, at.y);
                    painter.image(Point::new(room.x(), room.y()), badge);
                }
            }
        }
    }
}
