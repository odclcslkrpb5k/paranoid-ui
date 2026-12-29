//! Long work in slices, without a clock.

use std::collections::BTreeMap;

/// How long a slice should take, in nanoseconds: longer would be felt while typing.
const AIM: u64 = 10_000_000;
/// What a unit is taken to cost before it is known: much, so that the first slice is short.
const GUESS: u64 = 1_000_000;
/// The least that one costs, so that no slice is without end.
const LEAST: u64 = 20;
/// By how much a cost changes at once, at most.
const STEP: u64 = 8;

/// The work of one slice. It ends after some 10 ms: how much that is, is learned from what the host says about how long
/// the last answers took.
#[derive(Debug, Default)]
pub struct Slice {
    /// Nanoseconds for a unit of each kind.
    costs: BTreeMap<u8, u64>,
    /// What this slice has done, by kind.
    done: BTreeMap<u8, u64>,
    /// What that is taken to have cost.
    spent: u64,
    /// Whether there was work in it that says nothing of what others cost.
    is_odd: bool,
}

impl Slice {
    /// Tells of work that was done, and says whether to go on. The kinds are the forme's own numbers: things that cost much more
    /// or much less than each other, such as a line that is coloured and a row of an image, must not have the same.
    pub fn go_on(&mut self, kind: u8, units: u64) -> bool {
        let done = self.done.entry(kind).or_default();
        *done = done.saturating_add(units);
        let cost = self.costs.get(&kind).copied().unwrap_or(GUESS);
        self.spent = self.spent.saturating_add(cost.saturating_mul(units));
        !self.is_over()
    }

    /// Tells of work whose cost nobody could know, such as an image or the first line in a language: it was the last of this slice,
    /// whatever it took. Nothing is learned from the slice, or the next lines would be taken to cost as much as an image.
    pub const fn end(&mut self) {
        self.spent = AIM;
        self.is_odd = true;
    }

    /// Whether it is time to end.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        self.spent >= AIM
    }

    /// A new slice, after the last one took so many nanoseconds.
    pub(crate) fn begin(&mut self, took: u64) {
        let guessed = std::mem::take(&mut self.spent).max(1);
        if std::mem::take(&mut self.is_odd) {
            self.done.clear();
            return;
        }
        // All its kinds get their share of the mistake: with slices of other mixtures each comes to its own.
        for kind in std::mem::take(&mut self.done).into_keys() {
            let cost = self.costs.get(&kind).copied().unwrap_or(GUESS);
            let right = u128::from(cost).saturating_mul(took.into()).checked_div(guessed.into());
            let right = right.and_then(|right| u64::try_from(right).ok()).unwrap_or(u64::MAX);
            let least = cost.checked_div(STEP).unwrap_or(0).max(LEAST);
            let most = cost.saturating_mul(STEP).min(AIM);
            self.costs.insert(kind, right.max(least).min(most.max(least)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(clippy::arithmetic_side_effects, reason = "small numbers of a test")]
    /// Works in slices of units that really cost so many nanoseconds, and returns how long each slice took.
    fn work(slice: &mut Slice, slices: usize, cost: impl Fn(u64) -> (u8, u64)) -> Vec<u64> {
        let (mut unit, mut all) = (0, Vec::new());
        for _ in 0..slices {
            let mut took = 0;
            loop {
                let (kind, cost) = cost(unit);
                unit += 1;
                took += cost;
                if !slice.go_on(kind, 1) {
                    break;
                }
            }
            slice.begin(took);
            all.push(took);
        }
        all
    }

    #[test]
    fn a_slice_comes_to_ten_milliseconds_whatever_a_unit_costs() {
        for cost in [100, 5_000, 300_000, 4_000_000] {
            let took = work(&mut Slice::default(), 12, |_| (1, cost));
            let last = took.last().copied().unwrap();
            assert!((8_000_000..15_000_000).contains(&last), "{cost}: {took:?}");
            // The first is a guess, and a careful one.
            assert!(took.iter().all(|took| *took <= 41_000_000), "{cost}: {took:?}");
        }
    }

    #[test]
    fn cheap_work_does_not_spoil_the_measure_of_dear_work() {
        let mut slice = Slice::default();
        work(&mut slice, 12, |_| (1, 1_000));
        work(&mut slice, 12, |_| (2, 2_000_000));
        // Back to the first: at once as many as before, and none too long.
        for took in work(&mut slice, 3, |_| (1, 1_000)) {
            assert!((8_000_000..15_000_000).contains(&took), "{took}");
        }
        for took in work(&mut slice, 3, |_| (2, 2_000_000)) {
            assert!((8_000_000..15_000_000).contains(&took), "{took}");
        }
    }

    #[test]
    fn work_without_a_measure_ends_the_slice_and_teaches_nothing() {
        let mut slice = Slice::default();
        work(&mut slice, 12, |_| (1, 100_000));
        assert!(slice.go_on(1, 1));
        slice.end();
        assert!(slice.is_over());
        slice.begin(1_600_000_000);
        assert!(!slice.is_over());
        // As many as before.
        let took = work(&mut slice, 1, |_| (1, 100_000));
        assert!(took.iter().all(|took| (8_000_000..15_000_000).contains(took)), "{took:?}");
    }

    #[test]
    fn no_measure_ends_it_for_good() {
        // A host that says nonsense, or a computer that slept.
        for took in [0, 1, u64::MAX] {
            let mut slice = Slice::default();
            for _ in 0..50 {
                slice.begin(took);
                slice.go_on(1, 1);
            }
            assert!(
                work(&mut slice, 30, |_| (1, 50_000)).last().is_some_and(|took| *took < 20_000_000)
            );
        }
    }
}
