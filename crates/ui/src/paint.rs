//! Draws the widgets.

use std::borrow::Cow;
use std::ops::Range;

use paranoid_ui_base::{Canvas, Color, Edges, Point, Rect};
use paranoid_ui_text::{ELLIPSIS, Font};

use crate::entry::Line;
use crate::fonts::Fonts;
use crate::host::Attention;
use crate::host::Held;
use crate::icons::{ButtonIcon, Shown};
use crate::layout::{icon_gap, title_size};
use crate::split::paint_bar;
use crate::theme::Theme;
use crate::tree::{Raw, Tree};
use crate::widget::{Entry, Kind, Label, Look, Panel, Picture, Progress, Toggle, ToggleStyle};

/// What of a widget's look its node does not say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct State {
    pub(crate) focus: Option<Raw>,
    /// Held down, with the pointer still on it.
    pub(crate) held: Option<Raw>,
    pub(crate) focus_visible: bool,
    pub(crate) capture: Option<Raw>,
    pub(crate) pointer: Point,
    /// The part of which view's scrollbar is held down.
    pub(crate) bar: Option<(Raw, Held)>,
    /// The entry whose choices are shown.
    pub(crate) list: Option<Raw>,
    pub(crate) default: Option<Raw>,
    /// How far the block of a busy progress bar is on its way to and fro, out of `Progress::WHOLE`.
    pub(crate) phase: u16,
    pub(crate) drag_threshold: i32,
    /// The widget that would take what is dragged over it.
    pub(crate) drop: Option<Raw>,
    /// The arrow of which entry for numbers is held down: the upper one or not.
    pub(crate) arrow: Option<(Raw, bool)>,
}

#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "each is a look of its own")]
struct Condition {
    enabled: bool,
    focused: bool,
    /// Focused, and the keyboard was used last.
    outlined: bool,
    held: bool,
    /// Enter presses it.
    is_default: bool,
}

/// Around the picture of a film.
const BLACK: Color = Color::rgb(0, 0, 0);

/// Draws `raw` and what it holds, as far as the canvas's clip reaches.
pub(crate) fn paint<M: 'static>(
    tree: &Tree<M>,
    fonts: &mut Fonts,
    theme: &Theme,
    canvas: &mut Canvas,
    raw: Raw,
    state: State,
    enabled: bool,
) {
    let Some(node) = tree.get(raw).filter(|node| node.visible) else {
        return;
    };
    let enabled = enabled && node.enabled;
    let look = Condition {
        enabled,
        focused: state.focus == Some(raw),
        outlined: state.focus == Some(raw) && state.focus_visible,
        is_default: state.default == Some(raw),
        held: state.held == Some(raw),
    };
    canvas.clipped(node.rect, |canvas| {
        match &node.kind {
            Kind::Label(label) => {
                let font = match (enabled, label.bold) {
                    (false, _) => &mut fonts.italic,
                    (true, true) => &mut fonts.bold,
                    (true, false) => &mut fonts.regular,
                };
                let is_dim = label.dim || !enabled;
                let color = if is_dim { theme.text_disabled } else { theme.text };
                let lines = label.lines(font, node.rect.w());
                paragraph(canvas, font, node.rect, &lines, color);
                if let (Some(letter), Some(line)) = (label.letter, lines.first()) {
                    let y = node.rect.middle(font.line_height());
                    underline(canvas, font, Point::new(node.rect.x(), y), line, letter, color);
                }
                if look.focused {
                    selected(canvas, font, theme, node.rect, label);
                }
            }
            Kind::Picture(Picture { image }) => {
                let (x, y) =
                    (node.rect.center(image.size().w()), node.rect.middle(image.size().h()));
                canvas.image(x, y, image, if enabled { u8::MAX } else { theme.disabled_alpha });
            }
            Kind::Button(button) => {
                let face = Face { text: &button.text, letter: button.letter, icon: &button.icon };
                push(canvas, fonts, theme, node.rect, face, button.is_recording(), look);
            }
            Kind::Toggle(t) if t.style == ToggleStyle::Button => {
                let face = Face { text: &t.text, letter: t.letter, icon: &t.icon };
                push(canvas, fonts, theme, node.rect, face, t.on, look);
            }
            Kind::Toggle(toggle) => indicator(canvas, fonts, theme, node.rect, toggle, look),
            Kind::Entry(entry) => {
                let font = if enabled { &mut fonts.regular } else { &mut fonts.italic };
                field(canvas, font, theme, node.rect, entry, look);
                let held = state.arrow.filter(|arrow| arrow.0 == raw).map(|arrow| arrow.1);
                entry.paint_arrows(canvas, theme, node.rect, held, enabled);
                entry.paint_eye(canvas, theme, node.rect, enabled);
                let is_open = state.list == Some(raw);
                entry.paint_drop_arrow(canvas, theme, node.rect, is_open, enabled);
            }
            Kind::Progress(progress) => bar(canvas, theme, node.rect, *progress, state.phase),
            Kind::Tabs(tabs) => tabs.paint(canvas, fonts, theme, node.rect, enabled, look.outlined),
            Kind::View(host) => {
                let attention = Attention {
                    focused: look.focused,
                    focus_visible: state.focus_visible,
                    captured: state.capture == Some(raw),
                    pointer: state.pointer,
                    bar: state.bar.filter(|bar| bar.0 == raw).map(|bar| bar.1),
                    drag_threshold: state.drag_threshold,
                    is_repeat: false,
                    enabled,
                };
                host.paint(canvas, fonts, theme, node.rect, attention, enabled);
            }
            Kind::Panel(panel) => edge(canvas, fonts, theme, node.rect, panel),
            Kind::Surface(_) => {
                canvas.fill(node.rect, BLACK);
                for over in node.children.iter().filter_map(|&child| tree.get(child)) {
                    if over.visible {
                        canvas.fill(over.rect, theme.face);
                    }
                }
            }
            Kind::Bar => paint_bar(canvas, theme, node.rect, look.outlined),
            Kind::Column(_) | Kind::Row(_) | Kind::Grid(_) | Kind::Split(_) => {}
        }
        // A view and a bar of tabs show the place themselves, which may be only a part of them.
        if state.drop == Some(raw) && !matches!(node.kind, Kind::View(_) | Kind::Tabs(_)) {
            let all = Edges { top_left: theme.drop_target, bottom_right: theme.drop_target };
            canvas.thick_bevel(node.rect, all, theme.bevel.saturating_mul(2));
        }
        for &child in &node.children {
            paint(tree, fonts, theme, canvas, child, state, enabled);
        }
    });
}

/// A line under the first place where a text has a letter, as a capital or not.
fn underline(
    canvas: &mut Canvas,
    font: &mut Font,
    at: Point,
    text: &str,
    letter: char,
    color: Color,
) {
    let is_it = |c: char| c.to_lowercase().eq(letter.to_lowercase());
    if let Some((start, found)) = text.char_indices().find(|&(_, c)| is_it(c)) {
        let y = at.y.saturating_add(font.ascent()).saturating_add(1);
        let end = start.saturating_add(found.len_utf8());
        for (x, width) in font.spans(text, start..end) {
            canvas.fill(Rect::new(at.x.saturating_add(x), y, width, 1), color);
        }
    }
}

/// What is selected of a label, over the label.
fn selected(canvas: &mut Canvas, font: &mut Font, theme: &Theme, rect: Rect, label: &Label) {
    let Some(selection) = label.line.as_ref().map(Line::selection).filter(|s| !s.is_empty()) else {
        return;
    };
    let out = label.left_out(font, rect.w());
    // An end within what is left out takes in the ellipsis.
    let (mut from, mut to) = (selection.start, selection.end);
    if let Some(out) = &out {
        from = if out.contains(&from) { out.start } else { from };
        to = if out.contains(&to) && to > out.start { out.end } else { to };
    }
    let shown = Shortened::new(&label.text, out);
    let spans = font.spans(&shown.text, shown.place(from)..shown.place(to));
    let height = font.line_height();
    let y = rect.middle(height);
    for (x, width) in spans {
        let place = Rect::new(rect.x().saturating_add(x), y, width, height);
        canvas.fill(place, theme.selection);
        canvas.clipped(place, |canvas| {
            font.draw(canvas, rect.x(), y, &shown.text, theme.text_on_selection);
        });
    }
}

/// A text as it is drawn, without the part that is left out.
pub(crate) struct Shortened<'a> {
    pub(crate) text: Cow<'a, str>,
    out: Option<Range<usize>>,
}

impl<'a> Shortened<'a> {
    pub(crate) fn new(text: &'a str, out: Option<Range<usize>>) -> Self {
        let part = |part: Option<&'a str>| part.unwrap_or_default();
        let shown = out.as_ref().map_or(Cow::Borrowed(text), |out| {
            let (start, end) = (part(text.get(..out.start)), part(text.get(out.end..)));
            Cow::Owned([start, ELLIPSIS, end].concat())
        });
        Self { text: shown, out }
    }

    /// Whether a place in the whole text is one here.
    pub(crate) fn is_shown(&self, at: usize) -> bool {
        self.out.as_ref().is_none_or(|out| at <= out.start || at >= out.end)
    }

    /// Where a place in the whole text is here.
    pub(crate) fn place(&self, at: usize) -> usize {
        let Some(out) = &self.out else {
            return at;
        };
        let after = at.checked_sub(out.end);
        let after = after.map(|by| out.start.saturating_add(ELLIPSIS.len()).saturating_add(by));
        after.unwrap_or_else(|| at.min(out.start))
    }
}

/// Which of the places that a caret may stand at is nearest to a point, by how far from the left each is. Of two as near the later:
/// past the middle of a character is after it.
pub(crate) fn nearest(
    stops: impl Iterator<Item = usize>,
    goal: i32,
    mut x_of: impl FnMut(usize) -> i32,
) -> usize {
    let mut best = (u32::MAX, 0);
    for stop in stops {
        let away = x_of(stop).abs_diff(goal);
        if away <= best.0 {
            best = (away, stop);
        }
    }
    best.1
}

/// Lines from the left, the block of them in the middle of the height.
fn paragraph(canvas: &mut Canvas, font: &mut Font, rect: Rect, lines: &[String], color: Color) {
    let count = i32::try_from(lines.len()).unwrap_or(i32::MAX);
    let mut y = rect.middle(count.saturating_mul(font.line_height()));
    for line in lines {
        font.draw(canvas, rect.x(), y, line, color);
        y = y.saturating_add(font.line_height());
    }
}

/// What is on a push button.
#[derive(Clone, Copy)]
struct Face<'a> {
    text: &'a str,
    letter: Option<char>,
    icon: &'a ButtonIcon,
}

/// A push button, or a toggle that looks like one.
fn push(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    theme: &Theme,
    rect: Rect,
    Face { text, letter, icon }: Face<'_>,
    on: bool,
    look: Condition,
) {
    let (fill, edges, ink) = colors(theme, on, look);
    canvas.fill(rect, fill);
    // The bevel moves in by one for the edge, and the button stays the same size.
    let edge = i32::from(look.is_default);
    if look.is_default {
        let line = Edges { top_left: theme.text, bottom_right: theme.text };
        canvas.bevel(rect, line);
    }
    canvas.thick_bevel(rect.inset(edge), edges, theme.bevel);
    let size = icon.size(fonts);
    let font = if look.enabled { &mut fonts.bold } else { &mut fonts.italic };
    let width = font.width(text);
    let before = size.w().saturating_add(icon_gap(size.w(), width, theme));
    let left = rect.center(before.saturating_add(width));
    let (x, y) = (left.saturating_add(before), rect.middle(font.line_height()));
    canvas.clipped(rect.inset(theme.bevel.into()), |canvas| {
        let top = rect.middle(size.h());
        match &icon.0 {
            Shown::Nothing => {}
            Shown::Picture(picture) => {
                let alpha = if look.enabled { u8::MAX } else { theme.disabled_alpha };
                canvas.image(left, top, picture, alpha);
            }
            Shown::Icon(icon) => icon.draw(canvas, Point::new(left, top), size.h(), ink),
        }
        font.draw(canvas, x, y, text, ink);
        if let Some(letter) = letter {
            underline(canvas, font, Point::new(x, y), text, letter, ink);
        }
    });
    if look.outlined {
        // On a low button there is no room for it but beside the edge.
        let bevel = i32::from(theme.bevel);
        let above = rect.h().saturating_sub(font.line_height()) / 2;
        let inset = bevel.saturating_add(2).min(above.saturating_sub(1)).max(bevel);
        canvas.dotted(rect.inset(inset), ink);
    }
}

/// A push button that a view has in it, and that is no widget: it looks as one does.
pub(crate) fn low_button(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    theme: &Theme,
    rect: Rect,
    text: &str,
    held: bool,
    enabled: bool,
) {
    let look = Condition { enabled, held, focused: false, outlined: false, is_default: false };
    let face = Face { text, letter: None, icon: &ButtonIcon::default() };
    push(canvas, fonts, theme, rect, face, false, look);
}

/// Fill, bevel and text of what can be pressed: amber while held, slate while on.
fn colors(theme: &Theme, on: bool, look: Condition) -> (Color, Edges, Color) {
    match (look.held, on, look.enabled) {
        (true, _, _) => (theme.active, theme.sunken(), theme.text_on_active),
        (false, true, true) => (theme.field, theme.sunken(), theme.text_on_field),
        (false, true, false) => (theme.field_disabled, theme.sunken(), theme.text_disabled),
        (false, false, true) => (theme.face, theme.raised(), theme.text),
        (false, false, false) => (theme.face, theme.raised(), theme.text_disabled),
    }
}

/// A check box or radio button: the indicator, then its label.
fn indicator<M>(
    canvas: &mut Canvas,
    fonts: &mut Fonts,
    theme: &Theme,
    rect: Rect,
    toggle: &Toggle<M>,
    look: Condition,
) {
    let side = i32::from(theme.indicator);
    let inside = rect.inset(2);
    let mark = Rect::new(inside.x(), inside.middle(side), side, side);
    let (fill, edges, _) = colors(theme, toggle.on, look);
    if toggle.style == ToggleStyle::Radio {
        canvas.disc(mark, fill, edges);
    } else {
        canvas.fill(mark, fill);
        canvas.thick_bevel(mark, edges, theme.bevel);
    }
    let font = if look.enabled { &mut fonts.regular } else { &mut fonts.italic };
    let color = if look.enabled { theme.text } else { theme.text_disabled };
    let text = inside.skip_left(side.saturating_add(theme.spacing.into()));
    let at = Point::new(text.x(), text.middle(font.line_height()));
    font.draw(canvas, at.x, at.y, &toggle.text, color);
    if let Some(letter) = toggle.letter {
        underline(canvas, font, at, &toggle.text, letter, color);
    }
    if look.outlined {
        let around =
            text.intersect(Rect::new(text.x(), text.y(), font.width(&toggle.text), text.h()));
        canvas.dotted(around.inset(-2), color);
    }
}

/// The part of an entry its text shows in, without what `Entry::beside` takes.
pub(crate) fn field_inside(theme: &Theme, rect: Rect, beside: i32) -> Rect {
    let inside = rect.inset(theme.bevel.into());
    let around = i32::from(theme.padding).saturating_mul(2).saturating_add(beside);
    Rect::new(
        inside.x().saturating_add(theme.padding.into()),
        inside.y(),
        inside.w().saturating_sub(around),
        inside.h(),
    )
}

/// A field that is typed in now, which is no widget: a cell of a sheet.
pub(crate) fn typed_field<M>(
    canvas: &mut Canvas,
    font: &mut Font,
    theme: &Theme,
    rect: Rect,
    entry: &Entry<M>,
) {
    let look =
        Condition { enabled: true, focused: true, outlined: false, held: false, is_default: false };
    field(canvas, font, theme, rect, entry, look);
}

fn field<M>(
    canvas: &mut Canvas,
    font: &mut Font,
    theme: &Theme,
    rect: Rect,
    entry: &Entry<M>,
    look: Condition,
) {
    let (fill, ink) = match (look.enabled, look.focused) {
        (false, _) => (theme.field_disabled, theme.text_disabled),
        (true, true) => (theme.active, theme.text_on_active),
        (true, false) => (theme.field, theme.text_on_field),
    };
    canvas.fill(rect, fill);
    canvas.thick_bevel(rect, theme.sunken(), theme.bevel);
    let inside = field_inside(theme, rect, entry.beside(theme));
    let (left, y) = (inside.x().saturating_sub(entry.scroll), inside.middle(font.line_height()));
    // One pixel more, for a caret after the last character that fits.
    let clip = Rect::new(inside.x(), inside.y(), inside.w().saturating_add(1), inside.h());
    canvas.clipped(clip, |canvas| {
        let text = entry.line.text();
        if let Some(drawn) = entry.drawn().filter(|_| look.focused) {
            drawn.paint(canvas, (font, theme), Point::new(left, y), ink);
            return;
        }
        let shown = entry.shown(text);
        font.draw(canvas, left, y, &shown, ink);
        if text.is_empty() {
            font.draw(canvas, left, y, &entry.hint, ink.over(fill, 0xa0));
        }
        if !look.focused {
            return;
        }
        let selection = entry.line.selection();
        let height = font.line_height();
        if selection.is_empty() {
            let caret = left.saturating_add(entry.x_of(font, selection.start));
            canvas.fill(Rect::new(caret, y, 1, height), ink);
            return;
        }
        for (x, width) in entry.spans(font, selection) {
            let selected = Rect::new(left.saturating_add(x), y, width, height);
            canvas.fill(selected, theme.selection);
            canvas.clipped(selected, |canvas| {
                font.draw(canvas, left, y, &shown, theme.text_on_selection);
            });
        }
    });
}

fn edge(canvas: &mut Canvas, fonts: &mut Fonts, theme: &Theme, rect: Rect, panel: &Panel) {
    match panel.look {
        Look::Raised | Look::Notice => canvas.thick_bevel(rect, theme.raised(), theme.bevel),
        Look::Sunken => canvas.thick_bevel(rect, theme.sunken(), theme.bevel),
        Look::Groove => {
            let title = title_size(panel, fonts);
            // The groove's top edge runs through the middle of the title.
            let groove = rect.skip_top(title.h() / 2);
            canvas.thick_bevel(groove, theme.sunken(), theme.bevel);
            canvas.thick_bevel(groove.inset(theme.bevel.into()), theme.raised(), theme.bevel);
            if title.w() > 0 {
                let x = rect.x().saturating_add(theme.title_indent.into());
                let gap = i32::from(theme.title_gap).saturating_mul(2);
                let behind = Rect::new(x, rect.y(), title.w().saturating_add(gap), title.h());
                canvas.fill(behind, theme.face);
                let x = x.saturating_add(theme.title_gap.into());
                fonts.regular.draw(canvas, x, rect.y(), &panel.title, theme.text);
            }
        }
    }
}

/// A trough with a block in it as long as the share that is done, or a short one on the move.
fn bar(canvas: &mut Canvas, theme: &Theme, rect: Rect, progress: Progress, phase: u16) {
    canvas.fill(rect, theme.trough);
    canvas.thick_bevel(rect, theme.sunken(), theme.bevel);
    let inside = rect.inset(theme.bevel.into());
    let part = |whole: i32, share: u16| {
        let part = whole.saturating_mul(share.into());
        part.checked_div(Progress::WHOLE.into()).unwrap_or(0)
    };
    let block = if let Some(done) = progress.done {
        Rect::new(inside.x(), inside.y(), part(inside.w(), done), inside.h())
    } else {
        let length = inside.w() / 4;
        let along = part(inside.w().saturating_sub(length), phase);
        Rect::new(inside.x().saturating_add(along), inside.y(), length, inside.h())
    };
    canvas.fill(block, theme.selected);
    canvas.thick_bevel(block, theme.raised(), theme.bevel);
}

/// Keeps the caret of a field in sight: how far its text is to be scrolled.
pub(crate) fn scroll<M>(font: &mut Font, theme: &Theme, entry: &Entry<M>, rect: Rect) -> i32 {
    let (caret, width) = if let Some(drawn) = entry.drawn() {
        (font.width_to(&drawn.text, drawn.caret), font.width(&drawn.text))
    } else {
        let caret = entry.x_of(font, entry.line.caret());
        (caret, font.width(&entry.shown(entry.line.text())))
    };
    let room = field_inside(theme, rect, entry.beside(theme)).w();
    let most = width.saturating_sub(room).max(0);
    entry.scroll.min(caret).max(caret.saturating_sub(room)).clamp(0, most)
}
