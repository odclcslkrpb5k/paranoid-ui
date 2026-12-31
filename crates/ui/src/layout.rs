//! Where everything goes: natural sizes from the leaves up, then rectangles from the root down.

use paranoid_ui_base::{Rect, Size};

use crate::fonts::Fonts;
use crate::icons::ButtonIcon;
use crate::record::PROMPT;
use crate::split;
use crate::theme::Theme;
use crate::tree::{Raw, Tree};
use crate::widget::{Grid, Kind, Look, Panel, ToggleStyle};

/// Asks each node below `raw` how much room it wants. A hidden one wants none.
pub(crate) fn measure<M: 'static>(
    tree: &mut Tree<M>,
    fonts: &mut Fonts,
    theme: &Theme,
    raw: Raw,
) -> Size {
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
        Kind::View(host) => host.measure(fonts, theme),
        Kind::Surface(surface) => {
            let least = surface.least;
            let over = stack(tree, fonts, theme, &children, 0);
            Size::new(least.w().max(over.w()), least.h().max(over.h()))
        }
        Kind::Button(button) => {
            let is_compact = button.is_compact;
            let size = push(&button.text, &button.icon, is_compact, fonts, theme);
            // Nothing moves when it begins to wait for a hotkey.
            let prompt = button
                .recorder
                .as_ref()
                .map(|_| push(PROMPT, &ButtonIcon::default(), is_compact, fonts, theme));
            Size::new(size.w().max(prompt.unwrap_or_default().w()), size.h())
        }
        Kind::Toggle(toggle) if toggle.style == ToggleStyle::Button => {
            push(&toggle.text, &toggle.icon, toggle.is_compact, fonts, theme)
        }
        Kind::Toggle(toggle) => {
            let text = fonts.regular.width(&toggle.text);
            let w = i32::from(theme.indicator)
                .saturating_add(theme.spacing.into())
                .saturating_add(text);
            Size::new(w, i32::from(theme.indicator).max(fonts.regular.line_height())).grow(2)
        }
        Kind::Entry(entry) => {
            let digits = fonts.regular.width("0").saturating_mul(entry.columns.into());
            control(digits.saturating_add(entry.beside(theme)), fonts, theme)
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
        Kind::Grid(grid) => {
            let (columns, spacing) = (grid.columns, own(grid.spacing, theme));
            let children = node.children.clone();
            for &child in &children {
                measure(tree, fonts, theme, child);
            }
            let cells = Cells::of(tree, &children, columns);
            let sum = |sizes: &[i32]| {
                sizes.iter().fold(gaps(spacing, sizes.len()), |sum, &size| sum.saturating_add(size))
            };
            Size::new(sum(&cells.widths), sum(&cells.heights))
        }
        Kind::Bar => Size::default(),
        Kind::Split(_) => {
            for &child in &children {
                measure(tree, fonts, theme, child);
            }
            match tree.get(raw).map(|node| &node.kind) {
                Some(Kind::Split(split)) => split::natural(tree, split, theme),
                _ => Size::default(),
            }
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

/// The size of a push button.
fn push(text: &str, icon: &ButtonIcon, is_compact: bool, fonts: &mut Fonts, theme: &Theme) -> Size {
    /// The room above and below what is on a button that is to be low.
    const LOW: i32 = 1;
    let icon = icon.size(fonts);
    let text = fonts.bold.width(text);
    let width = icon.w().saturating_add(icon_gap(icon.w(), text, theme)).saturating_add(text);
    let edge = i32::from(theme.padding).saturating_add(theme.bevel.into());
    let least = control(width, fonts, theme);
    if is_compact {
        let line = fonts.regular.line_height().max(fonts.bold.line_height());
        let around = LOW.saturating_add(theme.bevel.into()).saturating_mul(2);
        return Size::new(least.w(), line.max(icon.h()).saturating_add(around));
    }
    Size::new(least.w(), least.h().max(icon.grow(edge).h()))
}

/// The size of a compact push button with nothing but a text.
pub(crate) fn low_button_size(text: &str, fonts: &mut Fonts, theme: &Theme) -> Size {
    push(text, &ButtonIcon::default(), true, fonts, theme)
}

/// Between a button's picture and its text, if it has both.
pub(crate) fn icon_gap(icon: i32, text: i32, theme: &Theme) -> i32 {
    if icon > 0 && text > 0 { theme.spacing.into() } else { 0 }
}

/// A button or field around text this wide.
fn control(text: i32, fonts: &Fonts, theme: &Theme) -> Size {
    let line = fonts.regular.line_height().max(fonts.bold.line_height());
    Size::new(text, line).grow(i32::from(theme.padding).saturating_add(theme.bevel.into()))
}

/// The columns and rows of a grid.
struct Cells {
    widths: Vec<i32>,
    heights: Vec<i32>,
    /// Which columns take what room is left.
    takers: Vec<bool>,
}

impl Cells {
    /// Once every child is measured.
    fn of<M>(tree: &Tree<M>, children: &[Raw], columns: usize) -> Self {
        let mut cells = Self { widths: Vec::new(), heights: Vec::new(), takers: Vec::new() };
        for row in children.chunks(columns.max(1)) {
            let mut height = 0;
            for (column, &child) in row.iter().enumerate() {
                let shown = tree.get(child).filter(|node| node.visible);
                let size = shown.map_or_else(Size::default, |node| node.natural);
                let expands = shown.is_some_and(|node| node.expand);
                let known = cells.widths.get_mut(column).zip(cells.takers.get_mut(column));
                if let Some((width, takes)) = known {
                    *width = size.w().max(*width);
                    *takes |= expands;
                } else {
                    cells.widths.push(size.w());
                    cells.takers.push(expands);
                }
                height = size.h().max(height);
            }
            cells.heights.push(height);
        }
        cells
    }
}

/// Places the children of a grid.
fn arrange_grid<M>(
    tree: &mut Tree<M>,
    fonts: &mut Fonts,
    theme: &Theme,
    children: &[Raw],
    grid: Grid,
    rect: Rect,
) -> Rect {
    let spacing = own(grid.spacing, theme);
    let mut cells = Cells::of(tree, children, grid.columns);
    let wanted = cells
        .widths
        .iter()
        .fold(gaps(spacing, cells.widths.len()), |sum, &width| sum.saturating_add(width));
    let mut left_over = rect.w().saturating_sub(wanted).max(0);
    let mut takers = i32::try_from(cells.takers.iter().filter(|&&t| t).count()).unwrap_or(i32::MAX);
    for (width, _) in cells.widths.iter_mut().zip(&cells.takers).filter(|(_, takes)| **takes) {
        let share = left_over.checked_div(takers).unwrap_or(0);
        *width = width.saturating_add(share);
        left_over = left_over.saturating_sub(share);
        takers = takers.saturating_sub(1);
    }
    let mut damage = Rect::default();
    let mut below = rect;
    for (row, &height) in children.chunks(grid.columns.max(1)).zip(&cells.heights) {
        let mut free = Rect::new(below.x(), below.y(), below.w(), height.min(below.h()));
        for (&child, &width) in row.iter().zip(&cells.widths) {
            if tree.get(child).is_some_and(|node| node.visible) {
                let place = Rect::new(free.x(), free.y(), width.min(free.w()), free.h());
                damage = damage.union(arrange(tree, fonts, theme, child, place));
            }
            free = free.skip_left(width.saturating_add(spacing));
        }
        below = below.skip_top(height.saturating_add(spacing));
    }
    damage
}

fn stack<M: 'static>(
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

/// Shares out what is left over: as much for each, but for none more than it may have.
fn shares(mut left_over: i32, more: &[i32]) -> Vec<i32> {
    let mut shares: Vec<Option<i32>> = more.iter().map(|&more| (more == 0).then_some(0)).collect();
    loop {
        let takers = i32::try_from(shares.iter().filter(|share| share.is_none()).count());
        let mut takers = takers.unwrap_or(i32::MAX);
        let equal = left_over.checked_div(takers).unwrap_or(0);
        let open = || more.iter().copied();
        if shares.iter().zip(open()).any(|(share, more)| share.is_none() && more <= equal) {
            // Those have all they may, and leave the rest to the others.
            for (share, more) in shares.iter_mut().zip(open()) {
                if share.is_none() && more <= equal {
                    *share = Some(more);
                    left_over = left_over.saturating_sub(more);
                }
            }
            continue;
        }
        // The last one takes any odd pixels.
        let last = |share: Option<i32>| {
            share.unwrap_or_else(|| {
                let share = left_over.checked_div(takers).unwrap_or(0);
                left_over = left_over.saturating_sub(share);
                takers = takers.saturating_sub(1);
                share
            })
        };
        return shares.into_iter().map(last).collect();
    }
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
    let width = node.most.map_or(rect.w(), |most| rect.w().min(most.max(node.natural.w())));
    let rect = Rect::new(rect.x(), rect.y(), width, rect.h());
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
        | Kind::Bar
        | Kind::Tabs(_) => {
            return damage;
        }
        Kind::Split(_) => {
            let places = match tree.get(raw).map(|node| &node.kind) {
                Some(Kind::Split(split)) => split::places(tree, split, theme, rect),
                _ => Vec::new(),
            };
            return places.into_iter().fold(damage, |damage, (part, place)| {
                damage.union(arrange(tree, fonts, theme, part, place))
            });
        }
        // What lies over it is at its lower edge.
        Kind::Surface(_) => {
            let heights = children.iter().filter_map(|&raw| tree.get(raw).map(|n| n.natural.h()));
            let height = heights.fold(0_i32, i32::saturating_add);
            (rect.skip_top(rect.h().saturating_sub(height).max(0)), 0, false)
        }
        Kind::Column(column) => (rect, own(column.spacing, theme), false),
        Kind::Row(row) => (rect, own(row.spacing, theme), true),
        Kind::Grid(grid) => {
            let (grid, children) = (*grid, node.children.clone());
            return damage.union(arrange_grid(tree, fonts, theme, &children, grid, rect));
        }
        Kind::Panel(panel) => {
            let edge = panel_edge(theme, panel);
            (rect.skip_top(title_size(panel, fonts).h()).inset(edge), theme.spacing.into(), false)
        }
    };
    let length = |size: Size| if across { size.w() } else { size.h() };
    let sizes: Vec<_> = children
        .iter()
        .filter_map(|&raw| {
            let node = tree.get(raw)?;
            let wants = length(node.natural);
            // How much more it may have.
            let more = match node.most.filter(|_| across) {
                _ if !node.expand => 0,
                Some(most) => most.saturating_sub(wants).max(0),
                None => i32::MAX,
            };
            Some((raw, wants, more))
        })
        .collect();
    let wanted = sizes.iter().fold(gaps(spacing, sizes.len()), |sum, s| sum.saturating_add(s.1));
    let room = if across { inside.w() } else { inside.h() };
    let more: Vec<i32> = sizes.iter().map(|size| size.2).collect();
    let shares = shares(room.saturating_sub(wanted).max(0), &more);
    let mut free = inside;
    for ((child, wants, _), share) in sizes.into_iter().zip(shares) {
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn what_one_may_not_have_goes_to_the_others() {
        const ANY: i32 = i32::MAX;
        assert_eq!(shares(100, &[ANY, 0, ANY, ANY]), [33, 0, 33, 34]);
        assert_eq!(shares(100, &[ANY, 10]), [90, 10]);
        assert_eq!(shares(100, &[60, 10, ANY]), [45, 10, 45]);
        assert_eq!(shares(100, &[20, 40]), [20, 40], "and nobody has the rest");
        assert_eq!(shares(0, &[ANY, 5]), [0, 0]);
        assert_eq!(shares(100, &[]), []);
    }

    proptest! {
        #[test]
        fn nobody_has_more_than_they_may_and_nothing_is_wasted(
            left_over in 0..5000_i32,
            more in prop::collection::vec(prop_oneof![0..300_i32, Just(i32::MAX)], 0..9),
        ) {
            let shares = shares(left_over, &more);
            prop_assert!(shares.iter().zip(&more).all(|(share, more)| (0..=*more).contains(share)));
            let all = more.iter().fold(0_i32, |sum, &more| sum.saturating_add(more));
            prop_assert_eq!(shares.iter().sum::<i32>(), left_over.min(all));
        }
    }
}
