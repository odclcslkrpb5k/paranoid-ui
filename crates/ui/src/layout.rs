//! Where everything goes: natural sizes from the leaves up, then rectangles from the root down.

use paranoid_ui_base::{Image, Rect, Size};

use crate::fonts::Fonts;
use crate::theme::Theme;
use crate::tree::{Raw, Tree};
use crate::widget::{Kind, Look, Panel, ToggleStyle};

/// Asks each node below `raw` how much room it wants. A hidden one wants none.
pub(crate) fn measure<M>(tree: &mut Tree<M>, fonts: &mut Fonts, theme: &Theme, raw: Raw) -> Size {
    let children = visible(tree, raw);
    let Some(node) = tree.get_mut(raw).filter(|node| node.visible) else {
        return Size::default();
    };
    let natural = match &mut node.kind {
        Kind::Tabs(bar) => bar.measure(fonts, theme),
        Kind::Progress(_) => {
            let high = i32::from(theme.scrollbar);
            Size::new(high.saturating_mul(8), high)
        }
        Kind::Label(label) => {
            let font = if label.bold { &mut fonts.bold } else { &mut fonts.regular };
            let line = font.line_height();
            label.lines(font, label.most.map_or(i32::MAX, i32::from)).iter().fold(
                Size::default(),
                |size, text| {
                    Size::new(size.w().max(font.width(text)), size.h().saturating_add(line))
                },
            )
        }
        Kind::Picture(picture) => picture.image.size(),
        Kind::View(host) => host.min,
        Kind::Button(button) => push(&button.text, button.icon.as_deref(), fonts, theme),
        Kind::Toggle(toggle) if toggle.style == ToggleStyle::Button => {
            push(&toggle.text, toggle.icon.as_deref(), fonts, theme)
        }
        Kind::Toggle(toggle) => {
            let text = fonts.regular.width(&toggle.text);
            let w = i32::from(theme.indicator)
                .saturating_add(theme.spacing.into())
                .saturating_add(text);
            Size::new(w, i32::from(theme.indicator).max(fonts.regular.line_height())).grow(2)
        }
        Kind::Entry(entry) => {
            control(fonts.regular.width("0").saturating_mul(entry.columns.into()), fonts, theme)
        }
        Kind::Column(column) => {
            let spacing = own(column.spacing, theme);
            stack(tree, fonts, theme, &children, spacing)
        }
        Kind::Row(row) => {
            let gaps = gaps(own(row.spacing, theme), children.len());
            children.iter().fold(Size::new(gaps, 0), |size, &child| {
                let child = measure(tree, fonts, theme, child);
                Size::new(size.w().saturating_add(child.w()), size.h().max(child.h()))
            })
        }
        Kind::Panel(panel) => {
            let title = title_size(panel, fonts);
            let edge = panel_edge(theme, panel);
            let inside = stack(tree, fonts, theme, &children, theme.spacing.into());
            let inside = Size::new(inside.w().max(title.w()), inside.h());
            let whole = inside.grow(edge);
            Size::new(whole.w(), whole.h().saturating_add(title.h()))
        }
    };
    if let Some(node) = tree.get_mut(raw) {
        node.natural = natural;
    }
    natural
}

/// A container's own spacing, or the theme's.
fn own(spacing: Option<u16>, theme: &Theme) -> i32 {
    spacing.map_or_else(|| theme.spacing.into(), i32::from)
}

/// From a panel's outside to what it holds: its bevel, twice for a groove, and the padding.
fn panel_edge(theme: &Theme, panel: &Panel) -> i32 {
    let padding = if panel.look == Look::Notice { theme.padding } else { theme.panel_padding };
    i32::from(theme.bevel).saturating_mul(2).saturating_add(padding.into())
}

/// A button or field around text this wide.
/// The size of a push button.
fn push(text: &str, icon: Option<&Image>, fonts: &mut Fonts, theme: &Theme) -> Size {
    let icon = icon.map_or_else(Size::default, Image::size);
    let text = fonts.bold.width(text);
    let width = icon.w().saturating_add(icon_gap(icon.w(), text, theme)).saturating_add(text);
    let edge = i32::from(theme.padding).saturating_add(theme.bevel.into());
    let least = control(width, fonts, theme);
    Size::new(least.w(), least.h().max(icon.grow(edge).h()))
}

/// Between a button's picture and its text, if it has both.
pub(crate) fn icon_gap(icon: i32, text: i32, theme: &Theme) -> i32 {
    if icon > 0 && text > 0 { theme.spacing.into() } else { 0 }
}

fn control(text: i32, fonts: &Fonts, theme: &Theme) -> Size {
    let line = fonts.regular.line_height().max(fonts.bold.line_height());
    Size::new(text, line).grow(i32::from(theme.padding).saturating_add(theme.bevel.into()))
}

fn stack<M>(
    tree: &mut Tree<M>,
    fonts: &mut Fonts,
    theme: &Theme,
    children: &[Raw],
    spacing: i32,
) -> Size {
    let gaps = gaps(spacing, children.len());
    children.iter().fold(Size::new(0, gaps), |size, &child| {
        let child = measure(tree, fonts, theme, child);
        Size::new(size.w().max(child.w()), size.h().saturating_add(child.h()))
    })
}

pub(crate) fn title_size(panel: &Panel, fonts: &mut Fonts) -> Size {
    if panel.title.is_empty() {
        return Size::default();
    }
    Size::new(fonts.regular.width(&panel.title), fonts.regular.line_height())
}

fn gaps(spacing: i32, count: usize) -> i32 {
    spacing.saturating_mul(i32::try_from(count.saturating_sub(1)).unwrap_or(0))
}

fn visible<M>(tree: &Tree<M>, raw: Raw) -> Vec<Raw> {
    let shown = |&child: &Raw| tree.get(child).is_some_and(|node| node.visible);
    tree.get(raw)
        .map_or_else(Vec::new, |node| node.children.iter().copied().filter(shown).collect())
}

/// Gives `raw` its rectangle and places its children in it. Returns what has to be drawn again.
pub(crate) fn arrange<M>(
    tree: &mut Tree<M>,
    fonts: &mut Fonts,
    theme: &Theme,
    raw: Raw,
    rect: Rect,
) -> Rect {
    let children = visible(tree, raw);
    let Some(node) = tree.get_mut(raw) else {
        return Rect::default();
    };
    let mut damage = Rect::default();
    if node.rect != rect {
        damage = node.rect.union(rect);
        node.rect = rect;
    }
    let (inside, spacing, across) = match &node.kind {
        Kind::Label(_)
        | Kind::Picture(_)
        | Kind::Button(_)
        | Kind::Toggle(_)
        | Kind::Entry(_)
        | Kind::View(_)
        | Kind::Progress(_)
        | Kind::Tabs(_) => {
            return damage;
        }
        Kind::Column(column) => (rect, own(column.spacing, theme), false),
        Kind::Row(row) => (rect, own(row.spacing, theme), true),
        Kind::Panel(panel) => {
            let edge = panel_edge(theme, panel);
            (rect.skip_top(title_size(panel, fonts).h()).inset(edge), theme.spacing.into(), false)
        }
    };
    let length = |size: Size| if across { size.w() } else { size.h() };
    let sizes: Vec<_> = children
        .iter()
        .filter_map(|&raw| tree.get(raw).map(|node| (raw, length(node.natural), node.expand)))
        .collect();
    let wanted = sizes.iter().fold(gaps(spacing, sizes.len()), |sum, s| sum.saturating_add(s.1));
    let room = if across { inside.w() } else { inside.h() };
    let mut left_over = room.saturating_sub(wanted).max(0);
    let mut takers = i32::try_from(sizes.iter().filter(|s| s.2).count()).unwrap_or(i32::MAX);
    let mut free = inside;
    for (child, wants, expand) in sizes {
        // Each taker gets an equal share of what is left, so the last one takes any odd pixels.
        let share = if expand { left_over.checked_div(takers).unwrap_or(0) } else { 0 };
        if expand {
            left_over = left_over.saturating_sub(share);
            takers = takers.saturating_sub(1);
        }
        let given = wants.saturating_add(share);
        let place = if across {
            Rect::new(free.x(), free.y(), given.min(free.w()), free.h())
        } else {
            Rect::new(free.x(), free.y(), free.w(), given.min(free.h()))
        };
        damage = damage.union(arrange(tree, fonts, theme, child, place));
        let used = given.saturating_add(spacing);
        free = if across { free.skip_left(used) } else { free.skip_top(used) };
    }
    damage
}
