//! Prints how long the toolkit takes at what it promises, without a display. Run it built for
//! release: `cargo run --release -p paranoid-ui-gallery --bin bench`.

use std::time::Instant;

use paranoid_ui::{Fonts, Measure, TextSize, TextStyle};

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
    Ok(())
}
