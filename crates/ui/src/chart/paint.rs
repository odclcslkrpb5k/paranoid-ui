//! How a chart looks. The lines and bars are what is loud, and the rest steps back.

use paranoid_ui_base::{Color, Edges, Point, Rect};

use super::data::thinned;
use super::{Chart, GAP, Series};
use crate::theme::Theme;
use crate::view::{Context, Painter, TextStyle};

/// The key before a name.
pub(super) const KEY: i32 = 14;

/// The width of the lines, and the side of the mark on them.
const LINE: f64 = 2.0;
const DOT: f64 = 8.0;

/// The widest bar, and what is between two that stand side by side.
const WIDEST: f64 = 24.0;
const APART: f64 = 2.0;

/// The dashes of a limit, and between them.
const DASH: i32 = 6;
const DASH_EVERY: i32 = 10;

impl<M: 'static> Chart<M> {
    /// The colour of a series: its own, or the theme's by its number. There is none for more than the theme has, as they could not be told apart.
    fn color(&self, theme: &Theme, at: usize) -> Color {
        let own = self.series.get(at).and_then(|series| series.color);
        own.or_else(|| theme.series.get(at).copied()).unwrap_or(theme.text_disabled)
    }

    pub(super) fn paint_axes(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        let (plot, line) = (self.places.plot, self.places.line);
        let (faint, ink) = (theme.text_on_view.over(theme.view, 0x30), theme.text_on_view);
        for mark in self.places.down.marks() {
            let y = row(self.y_of(mark)).min(plot.bottom());
            painter.fill(Rect::new(plot.x(), y, plot.w(), 1), faint);
            let text = self.value_text(mark, 0);
            let room = plot.x().saturating_sub(GAP);
            let text = painter.measure().cut(TextStyle::Regular, &text, room.max(0));
            let width = painter.measure().width(TextStyle::Regular, &text);
            let at = Point::new(room.saturating_sub(width), y.saturating_sub(line / 2));
            painter.text(at, TextStyle::Regular, &text, ink);
        }
        // What bars stand on, or the foot of the chart.
        let zero = if self.is_bars() {
            0.0_f64.clamp(self.places.down.low, self.places.down.high)
        } else {
            self.places.down.low
        };
        let foot = row(self.y_of(zero)).min(plot.bottom());
        painter.fill(Rect::new(plot.x(), foot, plot.w(), 1), ink);
        let below = plot.bottom().saturating_add(line / 2);
        for mark in self.places.across.marks() {
            let x = row(self.x_of(mark));
            if !self.is_bars() {
                painter.fill(Rect::new(x, plot.bottom(), 1, GAP / 2), ink);
            }
            let text = self.place_text(mark, 0);
            let text = painter.measure().cut(TextStyle::Regular, &text, plot.w().max(0));
            let width = painter.measure().width(TextStyle::Regular, &text);
            // Not over the edge of the view.
            let most = self.room.w().saturating_sub(width).max(0);
            let at = Point::new(x.saturating_sub(width / 2).clamp(0, most), below);
            painter.text(at, TextStyle::Regular, &text, ink);
        }
    }

    pub(super) fn paint_lines(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (from, to) = self.window();
        let [across, down] = self.scales();
        // A line at the very top has all of its width.
        let room = self.places.plot.inset(-1);
        painter.clipped(room, |painter| {
            for (at, series) in self.series.iter().enumerate().rev() {
                let points = series.within(from, to).iter();
                let to = |&(place, value): &(f64, f64)| {
                    (place * across.0 + across.1, value * down.0 + down.1)
                };
                let places = points.map(to);
                painter.line(&thinned(places), LINE, self.color(cx.theme, at));
            }
        });
    }

    /// Where the bar of a series is in a group, and up to which value.
    fn bar(&self, at: usize, (place, value): (f64, f64)) -> Option<(Rect, bool)> {
        let group = self.x_of(place + 0.5) - self.x_of(place - 0.5);
        let count = u16::try_from(self.series.len()).map_or(1.0, f64::from).max(1.0);
        // Some of the room is left free between the groups.
        let each = ((group * 0.8 - APART * (count - 1.0)) / count).clamp(1.0, WIDEST).floor();
        let all = each * count + APART * (count - 1.0);
        let left = self.x_of(place) - all / 2.0;
        let x = left + f64::from(u16::try_from(at).ok()?) * (each + APART);
        let scale = &self.places.down;
        let end = self.y_of(value.is_finite().then(|| value.clamp(scale.low, scale.high))?);
        let zero = self.y_of(0.0_f64.clamp(scale.low, scale.high));
        let (top, bottom) = (row(end.min(zero)), row(end.max(zero)));
        let rect = Rect::new(row(x), top, row(each).max(1), bottom.saturating_sub(top));
        Some((rect, value < 0.0))
    }

    pub(super) fn paint_bars(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (from, to) = self.window();
        painter.clipped(self.places.plot, |painter| {
            for (at, series) in self.series.iter().enumerate() {
                let color = self.color(cx.theme, at);
                for &point in series.within(from, to) {
                    let Some((bar, is_below)) = self.bar(at, point) else {
                        continue;
                    };
                    let is_marked = self.marked == Some(point.0);
                    block(
                        painter,
                        bar,
                        if is_marked { lighter(color, 0x40) } else { color },
                        is_below,
                    );
                }
            }
        });
    }

    pub(super) fn paint_limits(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (plot, line) = (self.places.plot, self.places.line);
        let ink = cx.theme.text_on_view;
        for limit in &self.limits {
            let share = self.places.down.share(limit.value);
            if !(0.0..=1.0).contains(&share) {
                continue;
            }
            let y = row(self.y_of(limit.value));
            for x in (plot.x()..plot.right()).step_by(usize::try_from(DASH_EVERY).unwrap_or(1)) {
                let dash = Rect::new(x, y, DASH, 1).intersect(Rect::new(plot.x(), y, plot.w(), 1));
                painter.fill(dash, ink);
            }
            let text = [&*limit.name, " ", &self.value_text(limit.value, 0)].concat();
            let text = painter.measure().cut(TextStyle::Regular, &text, plot.w() / 2);
            let width = painter.measure().width(TextStyle::Regular, &text);
            // Above it, or below where there is no room above. On the ground, for lines may be there.
            let above = y.saturating_sub(line);
            let top = if above >= plot.y() { above } else { y.saturating_add(1) };
            let place = Rect::new(plot.right().saturating_sub(width), top, width, line);
            painter.fill(place, cx.theme.view);
            painter.text(Point::new(place.x(), place.y()), TextStyle::Regular, &text, ink);
        }
    }

    pub(super) fn paint_legend(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        for (at, (place, name)) in self.places.legend.iter().enumerate() {
            self.paint_key(painter, *place, self.color(cx.theme, at));
            let x = place.x().saturating_add(KEY).saturating_add(GAP);
            painter.text(Point::new(x, place.y()), TextStyle::Regular, name, cx.theme.text_on_view);
        }
    }

    /// A short line, or a small bar, at the left of a line of text.
    fn paint_key(&self, painter: &mut Painter<'_>, place: Rect, color: Color) {
        if self.is_bars() {
            let side = 10_i32.min(place.h());
            block(painter, Rect::new(place.x(), place.middle(side), side, side), color, false);
        } else {
            painter.fill(Rect::new(place.x(), place.middle(2), KEY, 2), color);
        }
    }

    /// The values at the place that the pointer or the keyboard is at.
    pub(super) fn paint_mark(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let (theme, plot) = (cx.theme, self.places.plot);
        if cx.focus_visible {
            painter.dotted(plot.inset(-2), theme.text_on_view);
        }
        let Some(place) = self.marked else {
            return;
        };
        let x = self.x_of(place);
        let values = self.series.iter().enumerate();
        let values: Vec<(usize, &Series, f64)> = values
            .filter_map(|(at, series)| Some((at, series, series.at(place)?)))
            .filter(|(.., value)| value.is_finite())
            .collect();
        if !self.is_bars() {
            painter.fill(Rect::new(row(x), plot.y(), 1, plot.h()), theme.text_on_view);
            painter.clipped(plot.inset(-4), |painter| {
                for &(at, _, value) in &values {
                    // With a ring of the ground around it, to be seen on any line.
                    let middle = [(x, self.y_of(value))];
                    painter.line(&middle, DOT + 4.0, theme.view);
                    painter.line(&middle, DOT, self.color(theme, at));
                }
            });
        }
        self.paint_told(cx, painter, place, &values);
    }

    fn paint_told(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        place: f64,
        values: &[(usize, &Series, f64)],
    ) {
        let (theme, plot, line) = (cx.theme, self.places.plot, self.places.line);
        let title = self.place_text(place, 1);
        let most = self.room.w() / 3;
        let title = painter.measure().cut(TextStyle::Regular, &title, most);
        // With a digit more than beside the chart, if any of them has more to say.
        let is_fine = values.iter().any(|(.., value)| !self.places.down.is_all_said(*value));
        let rows: Vec<(usize, String, String)> = values
            .iter()
            .map(|(at, series, value)| {
                let name = painter.measure().cut(TextStyle::Regular, &series.name, most);
                (*at, self.value_text(*value, is_fine.into()), name)
            })
            .collect();
        let mut width = |style, text: &str| painter.measure().width(style, text);
        let numbers =
            rows.iter().map(|(_, value, _)| width(TextStyle::Bold, value)).max().unwrap_or(0);
        let names =
            rows.iter().map(|(.., name)| width(TextStyle::Regular, name)).max().unwrap_or(0);
        let across = [KEY, GAP, numbers, GAP, names].into_iter().fold(0, i32::saturating_add);
        let across = across.max(width(TextStyle::Regular, &title)).saturating_add(GAP * 2);
        let lines = i32::try_from(rows.len()).unwrap_or(0).saturating_add(1);
        let height = line.saturating_mul(lines).saturating_add(GAP);
        // Beside the place, on the side that has room, and never under the pointer.
        let x = row(self.x_of(place));
        let right = x.saturating_add(GAP * 2);
        let left = if right.saturating_add(across) <= self.room.w() {
            right
        } else {
            x.saturating_sub(GAP * 2).saturating_sub(across).max(0)
        };
        let all = Rect::new(left, plot.y(), across, height);
        painter.fill(all, theme.tip);
        painter.edge(all, theme.raised(), theme.bevel);
        let (x, y) = (left.saturating_add(GAP), all.y().saturating_add(GAP / 2));
        painter.text(Point::new(x, y), TextStyle::Regular, &title, theme.text_on_tip);
        for (n, (at, value, name)) in (1..).zip(&rows) {
            let y = y.saturating_add(line.saturating_mul(n));
            self.paint_key(painter, Rect::new(x, y, KEY, line), self.color(theme, *at));
            let start = x.saturating_add(KEY).saturating_add(GAP);
            let free = numbers.saturating_sub(painter.measure().width(TextStyle::Bold, value));
            let at = Point::new(start.saturating_add(free), y);
            painter.text(at, TextStyle::Bold, value, theme.text_on_tip);
            let at = Point::new(start.saturating_add(numbers).saturating_add(GAP), y);
            painter.text(at, TextStyle::Regular, name, theme.text_on_tip);
        }
    }
}

/// A bar, raised as all that is solid here. One that is very thin is just its colour.
fn block(painter: &mut Painter<'_>, bar: Rect, color: Color, is_below: bool) {
    painter.fill(bar, color);
    if bar.w() >= 6 && bar.h() >= 3 {
        let (light, dark) = (lighter(color, 0x70), Color::rgb(0, 0, 0).over(color, 0x70));
        painter.edge(bar, Edges { top_left: light, bottom_right: dark }, 1);
    } else if bar.h() == 0 {
        // Nothing, or next to it, is still a value.
        let y = if is_below { bar.y() } else { bar.y().saturating_sub(1) };
        painter.fill(Rect::new(bar.x(), y, bar.w(), 1), color);
    }
}

fn lighter(color: Color, by: u8) -> Color {
    Color::rgb(0xff, 0xff, 0xff).over(color, by)
}

/// The pixel that a place is in.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "clamped to what has room; NaN becomes 0"
)]
fn row(place: f64) -> i32 {
    // Rounded: a mark is at the border between two pixels as often as not.
    place.round().clamp(-1e9, 1e9) as i32
}
