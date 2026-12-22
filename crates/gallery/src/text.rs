//! Text of mixed styles in a view that wraps and scrolls it: a small document.

use paranoid_ui::{
    Align, Color, Context, Family, Layout, Mark, Measure, MouseButton, Painter, Point, Rect,
    Response, RichText, Scroll, Size, TextFace, TextSize, View, ViewEvent,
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
}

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
                \u{4e2d}\u{6587}\u{4e5f}\u{53ef}\u{4ee5}\u{6362}\u{884c}\u{3002}";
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
        .mark(of(body, "\u{fffc}"), Mark::Room(Size::new(30, 24)));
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

    fn is_link(&self, at: Point) -> bool {
        let y = at.y.saturating_add(self.top());
        self.parts.iter().any(|(top, layout)| {
            let place = Point::new(at.x.saturating_sub(GAP), y.saturating_sub(*top));
            layout.index_at(place).is_some_and(|byte| of(layout.text(), LINK).contains(&byte))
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

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<Message> {
        match event {
            ViewEvent::ScrollTo(position) => self.position = position,
            ViewEvent::Wheel { amount, .. } => {
                let by = i64::from(amount) / WHEEL;
                self.position = self.scroll().clamp(self.scroll().position.saturating_add(by));
            }
            ViewEvent::Pressed { at, button: MouseButton::Left, .. } if self.is_link(at) => {
                return Response::none().message(Message::Said("That was a link."));
            }
            ViewEvent::Key(..) => return Response::unused(),
            ViewEvent::Pressed { .. }
            | ViewEvent::Moved { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Focus(_)
            | _ => return Response::none(),
        }
        Response::none().redraw()
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        for (top, layout) in &self.parts {
            let at = Point::new(GAP, top.saturating_sub(self.top()));
            let place = Rect::new(at.x, at.y, layout.size().w(), layout.size().h());
            if place.bottom() < painter.exposed().y() || at.y > painter.exposed().bottom() {
                continue;
            }
            painter.layout(at, layout);
            for (_, room) in layout.rooms() {
                painter.fill(room.moved(at.x, at.y), cx.theme.selected);
            }
        }
    }
}
