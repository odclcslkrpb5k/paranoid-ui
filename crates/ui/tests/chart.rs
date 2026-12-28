//! Charts, driven without a window.

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Canvas, Chart, ClipboardAsk, Color, Event, FontFiles, Fonts, Id, Key, Modifiers, Point, Rect,
    Response, Series, Size, TEXT, TextSize, Ui,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const SCREEN: Size = Size::new(400, 240);

#[derive(Clone, Debug, PartialEq)]
struct Marked(Option<f64>);

struct Desk {
    ui: Ui<Marked>,
    chart: Id<Chart<Marked>>,
}

#[expect(clippy::unwrap_used, clippy::panic, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new(chart: Chart<Marked>) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let chart = ui.add_view(ui.root(), chart.on_mark(Marked), Size::new(100, 80)).unwrap();
        ui.event(Event::Active(true));
        ui.focus(chart).unwrap();
        ui.layout(SCREEN);
        Self { ui, chart }
    }

    fn view(&self) -> &Chart<Marked> {
        self.ui.view(self.chart).unwrap()
    }

    fn change(&mut self, change: impl FnOnce(&mut Chart<Marked>) -> Response<Marked>) {
        self.ui.update_view(self.chart, change).unwrap();
    }

    fn event(&mut self, event: Event) -> Vec<Marked> {
        self.ui.event(event);
        self.ui.take_messages()
    }

    fn picture(&mut self) -> Canvas {
        self.ui.layout(SCREEN);
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.paint(&mut canvas);
        canvas
    }

    /// The rectangle around all pixels of a colour.
    fn around(&mut self, color: Color) -> Rect {
        let canvas = self.picture();
        let all = (0..SCREEN.h()).flat_map(|y| (0..SCREEN.w()).map(move |x| (x, y)));
        all.filter(|&(x, y)| canvas.pixel(x, y) == Some(color))
            .fold(Rect::default(), |all, (x, y)| all.union(Rect::new(x, y, 1, 1)))
    }

    fn copied(&mut self) -> String {
        self.event(Event::Key(Key::Char('c'), CTRL));
        let asks = self.ui.take_clipboard_asks();
        let [ClipboardAsk::Offer(_, offer)] = &asks[..] else { panic!("nothing was copied") };
        String::from_utf8(offer.make(TEXT).unwrap()).unwrap()
    }
}

const BLUE: Color = CLASSIC.series[0];
const RED: Color = CLASSIC.series[1];

fn line(name: &str, points: &[(f64, f64)]) -> Series {
    Series::new(name).points(points.iter().copied())
}

#[test]
fn a_line_goes_where_its_values_are() {
    let chart = Chart::lines(vec![line("a", &[(0.0, 0.0), (10.0, 100.0)])]);
    let mut desk = Desk::new(chart.range(0.0, 100.0));
    let rising = desk.around(BLUE);
    assert!(rising.w() > 300 && rising.h() > 150, "{rising:?}");
    let canvas = desk.picture();
    let is_line =
        |x: i32, y: i32| (-3..=3).any(|d| canvas.pixel(x, y.saturating_add(d)) == Some(BLUE));
    let (middle_x, middle_y) =
        (rising.x().midpoint(rising.right()), rising.y().midpoint(rising.bottom()));
    assert!(is_line(middle_x, middle_y) && is_line(rising.x() + 3, rising.bottom() - 3));
    assert!(!is_line(rising.x() + 20, rising.y() + 20));
    // Half as high, it takes half of the room.
    desk.change(|chart| chart.set_series(vec![line("a", &[(0.0, 0.0), (10.0, 50.0)])]));
    let half = desk.around(BLUE);
    assert!(
        (half.h() * 2).abs_diff(rising.h()) < 8 && half.bottom() == rising.bottom(),
        "{half:?}"
    );
    // By itself, the room goes by the values.
    let mut desk = Desk::new(Chart::lines(vec![line("a", &[(0.0, 1040.0), (1.0, 1060.0)])]));
    assert!(desk.around(BLUE).h() > 150);
    let mut desk =
        Desk::new(Chart::lines(vec![line("a", &[(0.0, 1040.0), (1.0, 1060.0)])]).from_zero());
    assert!(desk.around(BLUE).h() < 20);
}

#[test]
fn bars_stand_on_zero_and_hang_below_it() {
    let bars = |values: [f64; 3]| Series::new("a").values(values);
    let mut desk = Desk::new(Chart::bars(
        ["x", "y", "z"],
        vec![bars([4.0, 0.0, -2.0]), bars([2.0, 1.0, 4.0]).color(RED)],
    ));
    let canvas = desk.picture();
    let (blue, red) = (desk.around(BLUE), desk.around(RED));
    // Runs of a colour in a row: where the bars are.
    let runs = |y: i32, color: Color| {
        let row: Vec<bool> = (0..SCREEN.w()).map(|x| canvas.pixel(x, y) == Some(color)).collect();
        row.windows(2).filter(|pair| !pair[0] && pair[1]).count()
    };
    let legend = desk.around(BLUE).y();
    let zero = red.bottom();
    assert_eq!(runs(zero - 5, BLUE), 1, "the one of 4: {blue:?} {red:?} {legend}");
    assert_eq!(runs(zero - 5, RED), 3);
    assert_eq!(runs(zero + 5, BLUE), 1, "the one of -2");
    assert_eq!(runs(zero + 5, RED), 0);
    // Those that are nearly as high look so: zero is in sight.
    let mut desk = Desk::new(Chart::bars(["x", "y"], vec![bars([50.0, 60.0, 0.0])]));
    assert!(desk.around(BLUE).h() > 100);
    let mut desk = Desk::new(Chart::bars(["x"], vec![Series::new("a").values([50.0])]));
    assert!(desk.around(BLUE).h() > 100);
}

#[test]
fn the_pointer_tells_the_nearest_values() {
    let points = |k: f64| (0..11_u8).map(f64::from).map(|n| (n, n * k)).collect::<Vec<_>>();
    let mut desk =
        Desk::new(Chart::lines(vec![line("one", &points(1.0)), line("two", &points(2.0))]));
    let blank = desk.picture();
    let plot = desk.around(BLUE);
    let at = |share: i32| Point::new(plot.x() + plot.w() * share / 100, 100);
    assert_eq!(desk.event(Event::PointerMoved(at(52))), [Marked(Some(5.0))]);
    assert_eq!(desk.event(Event::PointerMoved(at(51))), [], "the same");
    assert_ne!(desk.picture().rows(Rect::of(SCREEN)), blank.rows(Rect::of(SCREEN)));
    assert_eq!(desk.event(Event::PointerMoved(at(98))), [Marked(Some(10.0))]);
    assert_eq!(desk.event(Event::PointerLeft), [Marked(None)]);
    assert_eq!(desk.picture().rows(Rect::of(SCREEN)), blank.rows(Rect::of(SCREEN)));
    // And the arrow keys go from one to the next.
    let mut key = |key| desk.event(Event::Key(key, PLAIN));
    assert_eq!(key(Key::Left), [Marked(Some(10.0))]);
    assert_eq!(key(Key::Left), [Marked(Some(9.0))]);
    assert_eq!(key(Key::Home), [Marked(Some(0.0))]);
    assert_eq!(key(Key::Left), []);
    assert_eq!(key(Key::Right), [Marked(Some(1.0))]);
    assert_eq!(key(Key::Escape), [Marked(None)]);
    assert_eq!(key(Key::Escape), []);
    // Another chart shows the same place, and says nothing.
    desk.change(|chart| chart.mark(Some(3.2)));
    assert_eq!((desk.view().marked(), desk.ui.take_messages()), (Some(3.0), vec![]));
}

#[test]
fn what_goes_on_forgets_what_is_out_of_sight() {
    let mut desk =
        Desk::new(Chart::lines(vec![Series::new("load")]).clock().span(60.0).range(0.0, 100.0));
    for second in 0..200_u8 {
        desk.change(|chart| chart.push(0, second.into(), 50.0));
        desk.change(|chart| chart.push(7, second.into(), 50.0));
    }
    let kept = desk.view().series()[0].all();
    assert_eq!((kept.first().unwrap().0, kept.last().unwrap().0, kept.len()), (138.0, 199.0, 62));
    let full = desk.around(BLUE);
    assert!(full.w() > 300);
    // At first it is short, and at the right.
    let mut desk = Desk::new(Chart::lines(vec![Series::new("load")]).span(60.0).range(0.0, 100.0));
    for second in 0..7_u8 {
        desk.change(|chart| chart.push(0, second.into(), 50.0));
    }
    let short = desk.around(BLUE);
    assert!(short.w() < 60 && short.right() == full.right(), "{short:?} {full:?}");
    let mut desk = Desk::new(Chart::lines(vec![Series::new("all")]).keeps(5));
    for second in 0..9_u8 {
        desk.change(|chart| chart.push(0, second.into(), 50.0));
    }
    assert_eq!(desk.view().series()[0].all().len(), 5);
    for span in [-1.0, 0.0, f64::NAN, f64::INFINITY] {
        let mut desk =
            Desk::new(Chart::lines(vec![line("a", &[(0.0, 1.0), (9.0, 2.0)])]).span(span));
        assert!(desk.around(BLUE).w() > 300, "all of it: {span}");
    }
}

#[test]
fn all_values_can_be_copied() {
    let series =
        vec![line("a\tb", &[(0.0, 1.5), (2.0, f64::NAN)]), line("c", &[(-1.0, 2.0), (0.0, 3.0)])];
    let mut desk = Desk::new(Chart::lines(series));
    assert_eq!(desk.copied(), "\ta b\tc\n-1\t\t2\n0\t1.5\t3\n2\t\t\n");
    let bars = vec![Series::new("Rent").values([840.0, 850.5])];
    let mut desk = Desk::new(Chart::bars(["January", "February"], bars));
    assert_eq!(desk.copied(), "\tRent\nJanuary\t840\nFebruary\t850.5\n");
}

#[test]
fn a_limit_is_in_sight_even_if_no_value_comes_near() {
    let low = [(0.0, 1.0), (1.0, 2.0)];
    let plain = Desk::new(Chart::lines(vec![line("a", &low)])).around(BLUE);
    let mut desk = Desk::new(Chart::lines(vec![line("a", &low)]).limit(10.0, "Limit"));
    let below = desk.around(BLUE);
    assert!(below.h() < plain.h() / 3 && below.y() > plain.y() + 50, "{below:?} {plain:?}");
}

proptest! {
    /// Any numbers, in a view of any size.
    #[test]
    fn nothing_does_harm(
        points in prop::collection::vec(prop::collection::vec((any::<f64>(), any::<f64>()), 0..20), 0..9),
        (is_bars, is_clock, has_range) in any::<(bool, bool, bool)>(),
        (low, high, span) in any::<(f64, f64, f64)>(),
        size in (1..500_i32, 1..300_i32),
        at in (0..500_i32, 0..300_i32),
        keys in prop::collection::vec(prop::sample::select(vec![Key::Left, Key::Right, Key::Home, Key::End, Key::Escape]), 0..5),
    ) {
        let series: Vec<Series> = points.into_iter().map(|points| Series::new("some name").points(points)).collect();
        let chart = if is_bars { Chart::bars(["a", "b", "c"], series) } else { Chart::lines(series) };
        let chart = if is_clock { chart.clock() } else { chart };
        let chart = if has_range { chart.range(low, high).span(span) } else { chart.limit(low, "x") };
        let mut desk = Desk::new(chart);
        let size = Size::new(size.0, size.1);
        desk.ui.layout(size);
        desk.event(Event::PointerMoved(Point::new(at.0, at.1)));
        for key in keys {
            desk.event(Event::Key(key, PLAIN));
        }
        let mut canvas = Canvas::new(size).unwrap();
        desk.ui.event(Event::Exposed(Rect::of(size)));
        desk.ui.paint(&mut canvas);
        prop_assert!(!desk.copied().is_empty());
        desk.change(|chart| chart.push(0, high, low));
        desk.ui.layout(size);
        desk.ui.paint(&mut canvas);
    }
}
