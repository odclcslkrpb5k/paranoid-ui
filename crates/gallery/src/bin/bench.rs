//! Prints how long the toolkit takes at what it promises, without a display. Run it built for
//! release: `cargo run --release -p paranoid-ui-gallery --bin bench`.

use std::time::Instant;

use paranoid_ui::{
    Canvas, Color, Event, Family, Fonts, Mark, Measure, Modifiers, Point, Rect, RichText, Size,
    Table, TableCell, TableColumn, TableData, TextFace, TextSize, TextStyle, Ui,
};

#[expect(clippy::print_stdout, reason = "printing is all this program does")]
fn say(what: &str, start: Instant) {
    println!("{what}: {:.2} ms", start.elapsed().as_secs_f64() * 1e3);
}

fn main() -> Result<(), paranoid_ui::FontsError> {
    let start = Instant::now();
    let mut fonts = Fonts::system("sans-serif", TextSize::pixels(13))?;
    say("finding and opening four fonts", start);

    let names: Vec<String> = (0..100_000_u32)
        .map(|n| match n % 50 {
            0 => format!("Protokoll-{n} \u{fc}ber \u{4e2d}\u{6587} {n}.txt"),
            _ => format!("Holiday photograph {n:06} (copy).jpeg"),
        })
        .collect();
    for pass in ["first", "second"] {
        let start = Instant::now();
        let mut text = Measure::new(&mut fonts);
        let widest = names.iter().map(|name| text.width(TextStyle::Regular, name)).max();
        say(&format!("the widths of 100,000 names, {pass} time (widest {widest:?})"), start);
    }
    lay_out(&mut fonts);
    drop(scroll_a_table(fonts));
    Ok(())
}

/// A million rows of made up numbers.
struct Million;

impl TableData for Million {
    fn rows(&self) -> usize {
        1_000_000
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        // In no order.
        format!("Cell {column} of {}", row.wrapping_mul(7919) % 1_000_003).into()
    }
}

/// All of a screen of 2560x1440 at each step: some 2,000 cells, and none as before.
fn scroll_a_table(fonts: Fonts) -> Result<(), Box<dyn std::error::Error>> {
    /// The frames that are measured.
    const FRAMES: u32 = 100;
    let size = Size::new(2560, 1440);
    let none = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
    let mut ui: Ui<()> = Ui::new(fonts)?;
    let columns = (0..30).map(|at| TableColumn::new(format!("Column {at}")).width(84));
    ui.add_view(ui.root(), Table::new(columns.collect(), Million), size)?;
    let mut canvas = Canvas::new(size)?;
    ui.layout(size);
    ui.event(Event::Exposed(Rect::of(size)));
    ui.paint(&mut canvas);
    let start = Instant::now();
    for _ in 0..FRAMES {
        ui.event(Event::Wheel(Point::new(900, 700), 2400, none));
        ui.layout(size);
        ui.paint(&mut canvas);
    }
    say(&format!("{FRAMES} frames of a table that scrolls by a page"), start);
    let columns = vec![TableColumn::new("Text").sorts()];
    let mut table: Table<Million, ()> = Table::new(columns, Million);
    let start = Instant::now();
    drop(table.sort_by(Some((0, true))));
    say("sorting a million rows by their texts", start);
    Ok(())
}

/// A long document: 4,000 paragraphs of 250 bytes, with links, code and bold text.
fn lay_out(fonts: &mut Fonts) {
    let words =
        "The quick brown fox jumps over the lazy dog, and then some more of `code` and links. ";
    let paragraph = words.repeat(3);
    let mut text = Measure::new(fonts);
    let faces = text.typefaces();
    let start = Instant::now();
    faces.load(Family::Sans);
    faces.load(Family::Mono);
    say("finding eight more fonts", start);
    let face = TextFace { family: Family::Sans, bold: false, italic: false, size: faces.size() };
    let rich = RichText::new(paragraph, face, Color::rgb(0, 0, 0))
        .mark(4..9, Mark::Bold)
        .mark(65..71, Mark::Family(Family::Mono))
        .mark(65..71, Mark::Scale(85))
        .mark(76..81, Mark::Underline)
        .mark(100..130, Mark::Italic);
    for pass in ["first", "second"] {
        let start = Instant::now();
        let height: i32 = (0..4000).map(|_| text.lay_out(&rich, Some(700)).size().h()).sum();
        say(&format!("4,000 paragraphs, 1 MB, {pass} time ({height} pixels high)"), start);
    }
}
