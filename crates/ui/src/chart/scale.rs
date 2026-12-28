//! Round numbers along an axis.

/// More marks than an axis has room for.
const MOST: usize = 100;

/// Seconds in the steps that clocks have.
const CLOCK: [f64; 18] = [
    1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0, 600.0, 900.0, 1800.0, 3600.0, 7200.0,
    10800.0, 21600.0, 43200.0, 86400.0,
];

/// What counts as round.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Steps {
    /// 1, 2 and 5, and ten times that, and so on.
    #[default]
    Tens,
    /// Seconds, minutes, hours and days.
    Clock,
}

/// From where to where an axis goes, and the marks on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Scale {
    pub(super) low: f64,
    pub(super) high: f64,
    pub(super) step: f64,
}

impl Steps {
    /// The first round step that is at least so long.
    fn at_least(self, length: f64) -> f64 {
        if self == Self::Clock && length > 0.5 {
            if let Some(&step) = CLOCK.iter().find(|&&step| step >= length) {
                return step;
            }
            return Self::Tens.at_least(length / 86400.0).max(1.0) * 86400.0;
        }
        if !length.is_finite() || length <= f64::MIN_POSITIVE {
            return 1.0;
        }
        let ten = 10_f64.powf(length.log10().floor());
        let round = [1.0, 2.0, 5.0, 10.0].map(|part| part * ten);
        // A step that is as good as long enough is: 0.3 is no more than three tenths.
        let step = round.into_iter().find(|&step| step >= length * (1.0 - 1e-9));
        step.filter(|step| step.is_finite() && *step > 0.0).unwrap_or(length)
    }
}

impl Scale {
    /// Around these values, with about so many steps. What is all the same gets some room.
    pub(super) fn new((low, high): (f64, f64), count: usize, steps: Steps) -> Self {
        let (low, high) = with_room(low, high);
        let count = f64::from(u16::try_from(count.clamp(1, MOST)).unwrap_or(1));
        Self { low, high, step: steps.at_least((high - low) / count) }
    }

    /// The same up to the next marks at both ends.
    pub(super) fn rounded(self) -> Self {
        let Self { low, high, step } = self;
        let (low, high) = ((low / step).floor() * step, (high / step).ceil() * step);
        if (high - low).is_finite() && low < high { Self { low, high, step } } else { self }
    }

    /// The marks within it.
    pub(super) fn marks(&self) -> Vec<f64> {
        let first = (self.low / self.step - 1e-9).ceil();
        let numbers = (0..=u32::try_from(MOST).unwrap_or(0)).map(|n| first + f64::from(n));
        // Counted, and not added up, which would drift.
        let marks = numbers.map(|n| n * self.step);
        let end = self.high + self.step * 1e-9;
        marks.take_while(|mark| mark.is_finite() && *mark <= end).map(|mark| mark + 0.0).collect()
    }

    /// How far along a value is, from 0 to 1.
    pub(super) fn share(&self, value: f64) -> f64 {
        (value - self.low) / (self.high - self.low)
    }

    pub(super) fn value(&self, share: f64) -> f64 {
        self.low + share * (self.high - self.low)
    }

    /// How many places behind the point the marks need.
    fn places(&self) -> u8 {
        let ten = self.step.log10().floor();
        (0..12_u8).find(|&n| f64::from(n) >= -ten - 1e-9).unwrap_or(12)
    }

    /// Whether a number needs no more places than the marks do.
    pub(super) fn is_all_said(&self, value: f64) -> bool {
        let part = value * 10_f64.powi(self.places().into());
        (part - part.round()).abs() < 1e-6
    }

    /// A number with as many places behind the point as the marks need, and `more`.
    pub(super) fn text(&self, value: f64, more: usize) -> String {
        let places = self.places();
        let text = format!("{value:.*}", usize::from(places).saturating_add(more));
        // Rounded to nothing, it is not below that.
        let is_nothing =
            text.starts_with('-') && !text.contains(|c: char| ('1'..='9').contains(&c));
        if is_nothing { text.trim_start_matches('-').to_owned() } else { text }
    }
}

fn with_room(low: f64, high: f64) -> (f64, f64) {
    if !low.is_finite() || !high.is_finite() || low > high {
        return (0.0, 1.0);
    }
    let least = (low.abs().max(high.abs()) * 1e-9).max(f64::MIN_POSITIVE * 1e9);
    if high - low >= least && (high - low).is_finite() {
        return (low, high);
    }
    let room = if low.abs() > 1e300 { return (0.0, 1.0) } else { (low.abs() * 0.1).max(1.0) };
    (low - room, high + room)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn texts(low: f64, high: f64, count: usize) -> Vec<String> {
        let scale = Scale::new((low, high), count, Steps::Tens);
        scale.marks().iter().map(|&mark| scale.text(mark, 0)).collect()
    }

    #[test]
    fn marks_are_round() {
        assert_eq!(texts(0.0, 100.0, 5), ["0", "20", "40", "60", "80", "100"]);
        assert_eq!(texts(0.0, 0.3, 3), ["0.0", "0.1", "0.2", "0.3"]);
        assert_eq!(texts(-7.0, 12.0, 4), ["-5", "0", "5", "10"]);
        assert_eq!(
            texts(1234.0, 1236.5, 5),
            ["1234.0", "1234.5", "1235.0", "1235.5", "1236.0", "1236.5"]
        );
        assert_eq!(texts(-0.01, 0.01, 2), ["-0.01", "0.00", "0.01"]);
        let clock = |low, high| Scale::new((low, high), 5, Steps::Clock).marks();
        assert_eq!(clock(100.0, 160.0), [105.0, 120.0, 135.0, 150.0]);
        assert_eq!(clock(0.0, 7200.0), [0.0, 1800.0, 3600.0, 5400.0, 7200.0]);
        assert_eq!(clock(0.0, 864_000.0 * 2.0).len(), 5, "days are counted in tens");
    }

    #[test]
    fn an_axis_ends_at_marks_and_one_value_has_room() {
        let scale = Scale::new((3.0, 97.0), 5, Steps::Tens).rounded();
        assert_eq!((scale.low, scale.high), (0.0, 100.0));
        let one = Scale::new((50.0, 50.0), 5, Steps::Tens).rounded();
        assert!(one.low < 50.0 && one.high > 50.0);
        assert!((one.value(one.share(47.0)) - 47.0).abs() < 1e-9);
        let vast = Scale::new((-1.62e308, 6e5), 1, Steps::Tens).rounded();
        assert!(
            (vast.high - vast.low).is_finite(),
            "both may be numbers, and what is between them none"
        );
        for (low, high) in [(f64::NAN, 1.0), (f64::NEG_INFINITY, 0.0), (2.0, 1.0), (1e308, 1e308)] {
            assert_eq!(texts(low, high, 2), ["0.0", "0.5", "1.0"], "{low} {high}");
        }
    }

    proptest! {
        #[test]
        fn any_range_has_some_marks_and_not_too_many(
            low in prop_oneof![any::<f64>(), -1e6..1e6_f64],
            high in prop_oneof![any::<f64>(), -1e6..1e6_f64],
            count in 1..20_usize,
            is_clock in any::<bool>(),
        ) {
            let steps = if is_clock { Steps::Clock } else { Steps::Tens };
            let scale = Scale::new((low, high), count, steps).rounded();
            let marks = scale.marks();
            prop_assert!((1..=count.saturating_add(3)).contains(&marks.len()), "{scale:?} {}", marks.len());
            prop_assert!(marks.is_sorted() && scale.low < scale.high);
            for mark in marks {
                prop_assert!((-0.001..1.001).contains(&scale.share(mark)));
                prop_assert!(!scale.text(mark, 0).is_empty());
            }
        }
    }
}
