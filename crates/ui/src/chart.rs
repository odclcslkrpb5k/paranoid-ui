//! Lines and bars for what was measured. `docs/chart.md` says what it does and why it looks as it does.

use std::fmt;

use paranoid_ui_base::{Key, Modifiers, Offer, Point, Rect, Size};

pub use self::data::Series;
use self::data::{MOST_POINTS, extent};
use self::scale::{Scale, Steps};
use crate::view::{Context, Measure, Painter, Response, TextStyle, View, ViewEvent};

mod data;
mod paint;
mod scale;

/// Between texts and what they belong to.
const GAP: i32 = 6;

/// The most cells that are copied as a table.
const MOST_COPIED: usize = 1_000_000;

type Say = Box<dyn Fn(f64) -> String>;

#[derive(Debug)]
enum Kind {
    Lines,
    /// With what is below each group of bars.
    Bars(Vec<String>),
}

/// A line across, at a value that matters.
#[derive(Debug)]
struct Limit {
    value: f64,
    name: String,
}

/// Where the parts are in the view.
#[derive(Debug, Default)]
struct Places {
    /// The room for lines and bars.
    plot: Rect,
    /// A name for each series, with its key before it. Empty for a single one, whose name is the title's to say.
    legend: Vec<(Rect, String)>,
    down: Scale,
    across: Scale,
    line: i32,
}

/// Lines or bars, with round numbers beside them. The pointer, or the arrow keys, tell the numbers at a place.
///
/// ```
/// # use paranoid_ui::{Chart, Series};
/// # let (rent, power) = (vec![840.0, 840.0], vec![60.0, 67.0]);
/// let load: Chart<()> = Chart::lines(vec![Series::new("Load")]).clock().span(60.0).range(0.0, 100.0).unit("%");
/// // Every second: `ui.update_view(load, |chart| chart.push(0, seconds, percent))`.
///
/// let bars: Chart<()> = Chart::bars(["January", "February"], vec![Series::new("Rent").values(rent), Series::new("Power").values(power)]);
/// ```
pub struct Chart<M> {
    kind: Kind,
    series: Vec<Series>,
    steps: Steps,
    say_place: Option<Say>,
    say_value: Option<Say>,
    unit: String,
    range: Option<(f64, f64)>,
    has_zero: bool,
    span: Option<f64>,
    most: usize,
    limits: Vec<Limit>,
    /// The place whose values are told.
    marked: Option<f64>,
    room: Size,
    places: Places,
    on_mark: Option<Box<dyn Fn(Option<f64>) -> M>>,
}

impl<M> fmt::Debug for Chart<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Chart").field("series", &self.series.len()).finish_non_exhaustive()
    }
}

impl<M> Chart<M> {
    fn new(kind: Kind, series: Vec<Series>) -> Self {
        Self {
            kind,
            series,
            steps: Steps::Tens,
            say_place: None,
            say_value: None,
            unit: String::new(),
            range: None,
            has_zero: false,
            span: None,
            most: MOST_POINTS,
            limits: Vec::new(),
            marked: None,
            room: Size::default(),
            places: Places::default(),
            on_mark: None,
        }
    }

    /// A line for each series. Up to six have colours that can be told apart, and more would be hard to read: make two charts of them.
    #[must_use]
    pub fn lines(series: Vec<Series>) -> Self {
        Self::new(Kind::Lines, series)
    }

    /// Groups of bars with these names, and in each a bar of every series: `Series::values`. They stand on zero.
    #[must_use]
    pub fn bars<T: Into<String>>(names: impl IntoIterator<Item = T>, series: Vec<Series>) -> Self {
        Self::new(Kind::Bars(names.into_iter().map(Into::into).collect()), series)
    }

    /// The places are seconds, from any start: marks are at whole minutes and hours. They are told as "1:05" and "2:00:00", if `say_place` says nothing else.
    #[must_use]
    pub const fn clock(mut self) -> Self {
        self.steps = Steps::Clock;
        self
    }

    /// Shows the last of a line, so long, and forgets what is before: for what goes on and on. Before there is so much, the line begins at the right.
    /// Without a length above zero it shows all.
    #[must_use]
    pub const fn span(mut self, span: f64) -> Self {
        self.span = if span > 0.0 && span.is_finite() { Some(span) } else { None };
        self
    }

    /// How many points of a series are kept at most: 100,000 without this. The oldest go first.
    #[must_use]
    pub const fn keeps(mut self, points: usize) -> Self {
        self.most = points;
        self
    }

    /// From where to where the values go. Without this it follows from what there is to show.
    #[must_use]
    pub const fn range(mut self, low: f64, high: f64) -> Self {
        self.range = Some((low, high));
        self
    }

    /// Zero is always in sight. Bars have that anyway. For lines whose height matters, and not only how they change.
    #[must_use]
    pub const fn from_zero(mut self) -> Self {
        self.has_zero = true;
        self
    }

    /// Behind each value: "%", " MiB/s".
    #[must_use]
    pub fn unit(mut self, unit: impl Into<String>) -> Self {
        self.unit = unit.into();
        self
    }

    /// How a value is written, in place of the number and its unit.
    #[must_use]
    pub fn say_value(mut self, say: impl Fn(f64) -> String + 'static) -> Self {
        self.say_value = Some(Box::new(say));
        self
    }

    /// How a place along the chart is written: a time of the day, say.
    #[must_use]
    pub fn say_place(mut self, say: impl Fn(f64) -> String + 'static) -> Self {
        self.say_place = Some(Box::new(say));
        self
    }

    /// A dashed line across at a value that matters, with its name: "Limit". It is always in sight.
    #[must_use]
    pub fn limit(mut self, value: f64, name: impl Into<String>) -> Self {
        self.limits.push(Limit { value, name: name.into() });
        self
    }

    /// The message when the user looks at another place, or no longer at any: to show the same one in another chart with `mark`.
    #[must_use]
    pub fn on_mark(mut self, message: impl Fn(Option<f64>) -> M + 'static) -> Self {
        self.on_mark = Some(Box::new(message));
        self
    }

    #[must_use]
    pub fn series(&self) -> &[Series] {
        &self.series
    }

    /// Shows others.
    pub fn set_series(&mut self, series: Vec<Series>) -> Response<M> {
        self.series = series;
        self.changed()
    }

    /// Other groups of bars. Of a chart of lines nothing changes.
    pub fn set_names<T: Into<String>>(
        &mut self,
        names: impl IntoIterator<Item = T>,
    ) -> Response<M> {
        if let Kind::Bars(old) = &mut self.kind {
            *old = names.into_iter().map(Into::into).collect();
        }
        self.changed()
    }

    /// Adds a point to a series, by its number: what was measured just now. A series that is not there takes none.
    pub fn push(&mut self, series: usize, place: f64, value: f64) -> Response<M> {
        if let Some(series) = self.series.get_mut(series) {
            series.push((place, value));
        }
        self.changed()
    }

    /// Tells the values at a place, or at none.
    pub fn mark(&mut self, place: Option<f64>) -> Response<M> {
        self.marked = place.and_then(|place| self.nearest(place));
        Response::none().redraw()
    }

    /// The place whose values are told now.
    #[must_use]
    pub const fn marked(&self) -> Option<f64> {
        self.marked
    }

    fn changed(&mut self) -> Response<M> {
        let end = self.ends().map(|ends| ends.1);
        let before = self.span.zip(end).map_or(f64::NEG_INFINITY, |(span, end)| end - span);
        for series in &mut self.series {
            series.cut(before, self.most);
        }
        self.marked = self.marked.and_then(|place| self.nearest(place));
        Response::none().layout()
    }
}

/// What there is to show.
impl<M> Chart<M> {
    const fn is_bars(&self) -> bool {
        matches!(self.kind, Kind::Bars(_))
    }

    /// The first place and the last.
    fn ends(&self) -> Option<(f64, f64)> {
        let of = |series: &Series| Some((series.points.first()?.0, series.points.last()?.0));
        self.series.iter().filter_map(of).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    }

    /// The part along the chart that is shown.
    fn window(&self) -> (f64, f64) {
        if let Kind::Bars(names) = &self.kind {
            // Each group has a room of 1, with its bars in the middle.
            let count = u32::try_from(names.len()).map_or(1.0, f64::from).max(1.0);
            return (-0.5, count - 0.5);
        }
        match (self.ends(), self.span) {
            (Some((_, end)), Some(span)) => (end - span, end),
            (Some(ends), None) => ends,
            (None, Some(span)) => (0.0, span),
            (None, None) => (0.0, 1.0),
        }
    }

    /// From the least to the most that is to be in sight.
    fn values(&self) -> (f64, f64) {
        let (from, to) = self.window();
        let shown = self.series.iter().map(|series| extent(series.inside(from, to)));
        let limits = self.limits.iter().map(|limit| Some((limit.value, limit.value)));
        let zero = (self.has_zero || self.is_bars()).then_some(Some((0.0, 0.0)));
        let all = shown.chain(limits.filter(|_| self.range.is_none())).chain(zero).flatten();
        all.reduce(|a, b| (a.0.min(b.0), a.1.max(b.1))).unwrap_or((0.0, 1.0))
    }

    /// The nearest place in sight that has a value.
    fn nearest(&self, place: f64) -> Option<f64> {
        let (from, to) = self.window();
        let near = self.series.iter().filter_map(|series| series.nearest(place.clamp(from, to)));
        let inside = near.filter(|near| (from..=to).contains(near));
        inside.min_by(|one, other| (one - place).abs().total_cmp(&(other - place).abs()))
    }

    /// The next place with a value, or the one before.
    fn next(&self, from: f64, is_forward: bool) -> Option<f64> {
        let (low, high) = self.window();
        let next = self.series.iter().filter_map(|series| {
            let points = &series.points;
            let at = if is_forward {
                points.partition_point(|point| point.0 <= from)
            } else {
                points.partition_point(|point| point.0 < from).checked_sub(1)?
            };
            points.get(at).map(|point| point.0).filter(|place| (low..=high).contains(place))
        });
        let order = |one: &f64, other: &f64| one.total_cmp(other);
        if is_forward { next.min_by(order) } else { next.max_by(order) }
    }

    fn value_text(&self, value: f64, more: usize) -> String {
        match &self.say_value {
            Some(say) => say(value),
            None => [&self.places.down.text(value, more), &*self.unit].concat(),
        }
    }

    fn place_text(&self, place: f64, more: usize) -> String {
        if let Some(say) = &self.say_place {
            return say(place);
        }
        if let Kind::Bars(names) = &self.kind {
            let is_it = |at: &(u32, &String)| (f64::from(at.0) - place).abs() < 0.5;
            let name = (0..u32::MAX).zip(names).find(is_it);
            return name.map_or_else(String::new, |(_, name)| name.clone());
        }
        match self.steps {
            Steps::Clock if self.places.across.step >= 1.0 => clock_text(place),
            Steps::Clock | Steps::Tens => self.places.across.text(place, more),
        }
    }

    /// All that is there, as a table with tabs: the places, and a column for each series. None if it is too much.
    fn table(&self) -> Option<String> {
        let places = self.series.iter().flat_map(|series| &series.points);
        let mut places: Vec<f64> = places.map(|point| point.0).collect();
        places.sort_by(f64::total_cmp);
        places.dedup_by(|one, other| one.total_cmp(other).is_eq());
        let columns = self.series.len().saturating_add(1);
        if places.len().saturating_mul(columns) > MOST_COPIED {
            return None;
        }
        let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
        let mut all = String::new();
        for series in &self.series {
            all.push('\t');
            all.push_str(&clean(&series.name));
        }
        all.push('\n');
        for place in places {
            if self.is_bars() || self.say_place.is_some() {
                all.push_str(&clean(&self.place_text(place, 0)));
            } else {
                all.push_str(&place.to_string());
            }
            for series in &self.series {
                all.push('\t');
                if let Some(value) = series.at(place).filter(|value| value.is_finite()) {
                    all.push_str(&value.to_string());
                }
            }
            all.push('\n');
        }
        Some(all)
    }
}

/// "0:07", "12:30" and "1:00:00", as a stop watch has it. Before the start with a minus.
fn clock_text(seconds: f64) -> String {
    let sign = if seconds <= -0.5 { "-" } else { "" };
    let all = seconds.abs().round();
    let part = |of: f64, n: f64| (of / n).floor();
    let (hours, rest) = (part(all, 3600.0), all % 3600.0);
    let (minutes, seconds) = (part(rest, 60.0), rest % 60.0);
    if hours > 0.0 {
        format!("{sign}{hours:.0}:{minutes:02.0}:{seconds:02.0}")
    } else {
        format!("{sign}{minutes:.0}:{seconds:02.0}")
    }
}

/// Where things are.
impl<M: 'static> Chart<M> {
    /// Finds the room for the names, the numbers and the rest.
    fn arrange(&mut self, text: &mut Measure<'_>) {
        let line = text.line_height(TextStyle::Regular);
        let all = Rect::of(self.room).inset(GAP);
        let (legend, height) = self.legend(all, line, text);
        let below = all.skip_top(height);
        // The names of the places, below the lower half of the last number, and half a line for the upper half of the first.
        let foot = line.saturating_add(line / 2);
        let top = below.y().saturating_add(line / 2);
        let plot_height = below.bottom().saturating_sub(foot).saturating_sub(top).max(0);
        let steps = plot_height.checked_div(line.saturating_mul(2).max(1)).unwrap_or(1).clamp(1, 8);
        let steps = usize::try_from(steps).unwrap_or(1);
        let down = match self.range {
            Some(range) => Scale::new(range, steps, Steps::Tens),
            None => Scale::new(self.values(), steps, Steps::Tens).rounded(),
        };
        self.places.down = down;
        let widths = self.places.down.marks().into_iter();
        let widths = widths.map(|mark| text.width(TextStyle::Regular, &self.value_text(mark, 0)));
        let side = widths.max().unwrap_or(0).min(all.w() / 2);
        let left = all.x().saturating_add(side).saturating_add(GAP);
        let width = all.right().saturating_sub(left).max(0);
        let plot = Rect::new(left, top, width, plot_height);
        // As many places as have room for their names. How long these are goes by how many there are.
        let mut across = Scale::new(self.window(), 8, self.steps);
        for count in (1..=8).rev() {
            across = Scale::new(self.window(), count, self.steps);
            self.places.across = across.clone();
            let marks = across.marks();
            let widest =
                marks.iter().map(|&mark| text.width(TextStyle::Regular, &self.place_text(mark, 0)));
            let step = f64::from(plot.w()) * across.step / (across.high - across.low);
            if f64::from(widest.max().unwrap_or(0).saturating_add(GAP * 2)) <= step {
                break;
            }
        }
        self.places = Places { plot, legend, down: self.places.down.clone(), across, line };
    }

    /// The names of the series in as many lines as they need, and the height of that.
    fn legend(&self, all: Rect, line: i32, text: &mut Measure<'_>) -> (Vec<(Rect, String)>, i32) {
        if self.series.len() < 2 {
            return (Vec::new(), 0);
        }
        let key = paint::KEY.saturating_add(GAP);
        let (mut x, mut y) = (all.x(), all.y());
        let mut places = Vec::new();
        for series in &self.series {
            // A stranger's name must not take all the room.
            let name = text.cut(TextStyle::Regular, &series.name, (all.w() / 2).max(0));
            let width = text.width(TextStyle::Regular, &name).saturating_add(key);
            if x > all.x() && x.saturating_add(width) > all.right() {
                (x, y) = (all.x(), y.saturating_add(line));
            }
            places.push((Rect::new(x, y, width, line), name));
            x = x.saturating_add(width).saturating_add(GAP * 3);
        }
        (places, y.saturating_add(line).saturating_add(GAP).saturating_sub(all.y()))
    }

    /// How far from the left of the view a place is, and how far from its top a value.
    fn x_of(&self, place: f64) -> f64 {
        let Places { plot, across, .. } = &self.places;
        f64::from(plot.x()) + across.share(place) * f64::from(plot.w())
    }

    /// The same for very many points: what to multiply a place and a value with, and what to add then.
    fn scales(&self) -> [(f64, f64); 2] {
        let line = |of: &dyn Fn(f64) -> f64, Scale { low, high, .. }: &Scale| {
            let by = (of(*high) - of(*low)) / (high - low);
            (by, of(*low) - low * by)
        };
        let Places { down, across, .. } = &self.places;
        [line(&|place| self.x_of(place), across), line(&|value| self.y_of(value), down)]
    }

    fn y_of(&self, value: f64) -> f64 {
        let Places { plot, down, .. } = &self.places;
        f64::from(plot.bottom()) - down.share(value) * f64::from(plot.h())
    }

    fn point_at(&mut self, at: Option<Point>) -> Response<M> {
        let Places { plot, across, .. } = &self.places;
        let inside = at.filter(|&at| plot.contains(at) && plot.w() > 0);
        let place = inside.map(|at| {
            let along = f64::from(at.x.saturating_sub(plot.x())) + 0.5;
            across.value(along / f64::from(plot.w()))
        });
        self.go(place.and_then(|place| self.nearest(place)))
    }

    fn go(&mut self, to: Option<f64>) -> Response<M> {
        if self.marked == to {
            return Response::none();
        }
        self.marked = to;
        let response = Response::none().redraw();
        self.on_mark.iter().fold(response, |response, message| response.message(message(to)))
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        if key == Key::Char('c') && held.ctrl && !held.shift && !held.alt && !held.logo {
            return match self.table() {
                Some(table) => Response::none().copy(Offer::new().text(table)),
                None => Response::none().bell(),
            };
        }
        if held != Modifiers::default() {
            return Response::unused();
        }
        let (low, high) = self.window();
        let to = match (key, self.marked) {
            (Key::Left, Some(from)) => self.next(from, false).or(self.marked),
            (Key::Right, Some(from)) => self.next(from, true).or(self.marked),
            // The newest is what is wanted mostly.
            (Key::Left | Key::Right | Key::End, _) => self.nearest(high),
            (Key::Home, _) => self.nearest(low),
            (Key::Escape, Some(_)) => None,
            _ => return Response::unused(),
        };
        self.go(to)
    }
}

impl<M: 'static> View<M> for Chart<M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        self.room = cx.size;
        self.arrange(text);
        Response::none()
    }

    fn hovers(&self) -> bool {
        true
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Hover(at) => self.point_at(at),
            ViewEvent::Pressed { at, .. } | ViewEvent::Moved { at, .. } => self.point_at(Some(at)),
            ViewEvent::Key(key, held) => self.key(key, held),
            ViewEvent::Focus(_) => Response::none().redraw(),
            ViewEvent::Released { .. }
            | ViewEvent::Cancelled
            | ViewEvent::Wheel { .. }
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        self.paint_axes(cx, painter);
        if self.is_bars() {
            self.paint_bars(cx, painter);
        } else {
            self.paint_lines(cx, painter);
        }
        self.paint_limits(cx, painter);
        self.paint_legend(cx, painter);
        self.paint_mark(cx, painter);
    }
}
