//! Draws the widgets.

use paranoid_ui_base::{Canvas, Color, Rect};
use paranoid_ui_text::Font;

use crate::fonts::Fonts;
use crate::layout::title_size;
use crate::theme::{
    ACTIVE, BEVEL, FACE, FIELD, FIELD_DISABLED, INDICATOR, PADDING, RAISED, SELECTION, SPACING,
    SUNKEN, TEXT, TEXT_DISABLED, TEXT_ON_FIELD, TITLE_GAP, TITLE_INDENT,
};
use crate::tree::{Raw, Tree};
use crate::widget::{Entry, Kind, Look, Panel, Toggle, ToggleStyle};

/// What of a widget's look its node does not say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct State {
    pub(crate) focus: Option<Raw>,
    /// Held down, with the pointer still on it.
    pub(crate) held: Option<Raw>,
}

#[derive(Clone, Copy, Debug)]
struct Condition {
    enabled: bool,
    focused: bool,
    held: bool,
}

/// Draws `raw` and what it holds, as far as the canvas's clip reaches.
pub(crate) fn paint<M>(
    tree: &Tree<M>,
    fonts: &mut Fonts,
    canvas: &mut Canvas,
    raw: Raw,
    state: State,
    enabled: bool,
) {
    let Some(node) = tree.get(raw).filter(|node| node.visible) else {
        return;
    };
    let enabled = enabled && node.enabled;
    let look =
        Condition { enabled, focused: state.focus == Some(raw), held: state.held == Some(raw) };
    canvas.clipped(node.rect, |canvas| {
        match &node.kind {
            Kind::Label(label) => {
                let font = match (enabled, label.bold) {
                    (false, _) => &mut fonts.italic,
                    (true, true) => &mut fonts.bold,
                    (true, false) => &mut fonts.regular,
                };
                let color = if enabled { TEXT } else { TEXT_DISABLED };
                paragraph(canvas, font, node.rect, &label.text, color);
            }
            Kind::Button(button) => push(canvas, fonts, node.rect, &button.text, false, look),
            Kind::Toggle(t) if t.style == ToggleStyle::Button => {
                push(canvas, fonts, node.rect, &t.text, t.on, look);
            }
            Kind::Toggle(toggle) => indicator(canvas, fonts, node.rect, toggle, look),
            Kind::Entry(entry) => {
                let font = if enabled { &mut fonts.regular } else { &mut fonts.italic };
                field(canvas, font, node.rect, entry, look);
            }
            Kind::Panel(panel) => edge(canvas, fonts, node.rect, panel),
            Kind::Column(_) | Kind::Row(_) => {}
        }
        for &child in &node.children {
            paint(tree, fonts, canvas, child, state, enabled);
        }
    });
}

/// Lines from the left, the block of them in the middle of the height.
fn paragraph(canvas: &mut Canvas, font: &mut Font, rect: Rect, text: &str, color: Color) {
    let lines = i32::try_from(text.split('\n').count()).unwrap_or(i32::MAX);
    let mut y = rect.middle(lines.saturating_mul(font.line_height()));
    for line in text.split('\n') {
        font.draw(canvas, rect.x(), y, line, color);
        y = y.saturating_add(font.line_height());
    }
}

/// A push button, or a toggle that looks like one.
fn push(canvas: &mut Canvas, fonts: &mut Fonts, rect: Rect, text: &str, on: bool, look: Condition) {
    let (fill, edges, ink) = colors(on, look);
    canvas.fill(rect, fill);
    canvas.bevel(rect, edges);
    let font = if look.enabled { &mut fonts.bold } else { &mut fonts.italic };
    let (x, y) = (rect.center(font.width(text)), rect.middle(font.line_height()));
    canvas.clipped(rect.inset(BEVEL), |canvas| font.draw(canvas, x, y, text, ink));
    if look.focused {
        canvas.dotted(rect.inset(3), ink);
    }
}

/// Fill, bevel and text of what can be pressed: amber while held, slate while on.
fn colors(on: bool, look: Condition) -> (Color, paranoid_ui_base::Edges, Color) {
    match (look.held, on, look.enabled) {
        (true, _, _) => (ACTIVE, SUNKEN, TEXT),
        (false, true, true) => (FIELD, SUNKEN, TEXT_ON_FIELD),
        (false, true, false) => (FIELD_DISABLED, SUNKEN, TEXT_DISABLED),
        (false, false, true) => (FACE, RAISED, TEXT),
        (false, false, false) => (FACE, RAISED, TEXT_DISABLED),
    }
}

/// A check box or radio button: the indicator, then its label.
fn indicator<M>(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    rect: Rect,
    toggle: &Toggle<M>,
    look: Condition,
) {
    let inside = rect.inset(2);
    let mark = Rect::new(inside.x(), inside.middle(INDICATOR), INDICATOR, INDICATOR);
    let (fill, edges, _) = colors(toggle.on, look);
    if toggle.style == ToggleStyle::Radio {
        canvas.disc(mark, fill, edges);
    } else {
        canvas.fill(mark, fill);
        canvas.bevel(mark, edges);
    }
    let font = if look.enabled { &mut fonts.regular } else { &mut fonts.italic };
    let color = if look.enabled { TEXT } else { TEXT_DISABLED };
    let text = inside.skip_left(INDICATOR.saturating_add(SPACING));
    font.draw(canvas, text.x(), text.middle(font.line_height()), &toggle.text, color);
    if look.focused {
        let around =
            text.intersect(Rect::new(text.x(), text.y(), font.width(&toggle.text), text.h()));
        canvas.dotted(around.inset(-2), color);
    }
}

/// The part of an entry its text shows in.
pub(crate) fn field_inside(rect: Rect) -> Rect {
    let inside = rect.inset(BEVEL);
    Rect::new(
        inside.x().saturating_add(PADDING),
        inside.y(),
        inside.w().saturating_sub(PADDING.saturating_mul(2)),
        inside.h(),
    )
}

fn field<M>(canvas: &mut Canvas, font: &mut Font, rect: Rect, entry: &Entry<M>, look: Condition) {
    let (fill, ink) = match (look.enabled, look.focused) {
        (false, _) => (FIELD_DISABLED, TEXT_DISABLED),
        (true, true) => (ACTIVE, TEXT),
        (true, false) => (FIELD, TEXT_ON_FIELD),
    };
    canvas.fill(rect, fill);
    canvas.bevel(rect, SUNKEN);
    let inside = field_inside(rect);
    let (left, y) = (inside.x().saturating_sub(entry.scroll), inside.middle(font.line_height()));
    // One pixel more, for a caret after the last character that fits.
    let clip = Rect::new(inside.x(), inside.y(), inside.w().saturating_add(1), inside.h());
    canvas.clipped(clip, |canvas| {
        let text = entry.line.text();
        let shown = entry.shown(text);
        font.draw(canvas, left, y, &shown, ink);
        if !look.focused {
            return;
        }
        let mut x_of = |at: usize| {
            let before = entry.shown(text.get(..at).unwrap_or_default());
            left.saturating_add(font.width(&before))
        };
        let selection = entry.line.selection();
        let (from, to) = (x_of(selection.start), x_of(selection.end));
        let height = font.line_height();
        if selection.is_empty() {
            canvas.fill(Rect::new(from, y, 1, height), ink);
        } else {
            let selected = Rect::new(from, y, to.saturating_sub(from), height);
            canvas.fill(selected, SELECTION);
            canvas.clipped(selected, |canvas| font.draw(canvas, left, y, &shown, TEXT_ON_FIELD));
        }
    });
}

fn edge(canvas: &mut Canvas, fonts: &mut Fonts, rect: Rect, panel: &Panel) {
    match panel.look {
        Look::Raised => canvas.bevel(rect, RAISED),
        Look::Sunken => canvas.bevel(rect, SUNKEN),
        Look::Groove => {
            let title = title_size(panel, fonts);
            // The groove's top edge runs through the middle of the title.
            let groove = rect.skip_top(title.h() / 2);
            canvas.bevel(groove, SUNKEN);
            canvas.bevel(groove.inset(BEVEL), RAISED);
            if title.w() > 0 {
                let x = rect.x().saturating_add(TITLE_INDENT);
                let gap = TITLE_GAP.saturating_mul(2);
                let behind = Rect::new(x, rect.y(), title.w().saturating_add(gap), title.h());
                canvas.fill(behind, FACE);
                let x = x.saturating_add(TITLE_GAP);
                fonts.regular.draw(canvas, x, rect.y(), &panel.title, TEXT);
            }
        }
    }
}

/// Keeps the caret of a field in sight: how far its text is to be scrolled.
pub(crate) fn scroll<M>(font: &mut Font, entry: &Entry<M>, rect: Rect) -> i32 {
    let text = entry.line.text();
    let caret = font.width(&entry.shown(text.get(..entry.line.caret()).unwrap_or_default()));
    let room = field_inside(rect).w();
    let most = font.width(&entry.shown(text)).saturating_sub(room).max(0);
    entry.scroll.min(caret).max(caret.saturating_sub(room)).clamp(0, most)
}
