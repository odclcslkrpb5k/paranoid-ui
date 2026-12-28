//! When a forme that ended is started anew, and when it is given up: a file that ends formes would start them for ever.

use std::time::Duration;

/// How many may end in a row without a picture.
const IN_A_ROW: usize = 4;
/// How many within a while, whatever they did before.
const RECENT: usize = 6;
const WHILE: Duration = Duration::from_secs(60);
/// One that lived so long and then used up what it had was no trouble, if that does not happen again and again.
const LONG: Duration = Duration::from_secs(60);
const SPARED: usize = 3;
/// How many while the user does nothing: a file must not start one every now and then all night.
const UNSEEN: usize = 12;

/// What is known of one that ended.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Life {
    /// When it ended, since any start.
    pub(crate) at: Duration,
    pub(crate) lived: Duration,
    pub(crate) had_picture: bool,
    /// It used up its heap or its processor time.
    pub(crate) is_used_up: bool,
}

#[derive(Debug, Default)]
pub(crate) struct Ends {
    in_a_row: usize,
    recent: Vec<Duration>,
    /// Those that were not counted since the user did something.
    spared: usize,
    /// All of them since then.
    unseen: usize,
}

impl Ends {
    /// Whether to start another.
    pub(crate) fn ended(&mut self, life: Life) -> bool {
        let Life { at, lived, had_picture, is_used_up } = life;
        self.unseen = self.unseen.saturating_add(1);
        if self.unseen > UNSEEN {
            return false;
        }
        if is_used_up && had_picture && lived >= LONG && self.spared < SPARED {
            self.spared = self.spared.saturating_add(1);
            return true;
        }
        self.in_a_row = if had_picture { 1 } else { self.in_a_row.saturating_add(1) };
        self.recent.retain(|end| at.saturating_sub(*end) < WHILE);
        self.recent.push(at);
        self.in_a_row < IN_A_ROW && self.recent.len() < RECENT
    }

    /// The user did something with it.
    pub(crate) const fn used(&mut self) {
        (self.spared, self.unseen) = (0, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How many are started if each ends in the same way, up to a hundred.
    fn starts(lived: u64, had_picture: bool, is_used_up: bool) -> usize {
        let mut ends = Ends::default();
        let mut at = Duration::ZERO;
        let lived = Duration::from_millis(lived);
        (0..100)
            .take_while(|_| {
                at = at.saturating_add(lived);
                ends.ended(Life { at, lived, had_picture, is_used_up })
            })
            .count()
    }

    #[test]
    fn a_file_that_ends_formes_does_not_start_them_for_ever() {
        assert_eq!(starts(10, false, false), 3, "the fourth in a row is the last");
        assert_eq!(starts(5_000, false, false), 3);
        assert_eq!(starts(10, true, false), 5, "with a picture each time, six in a minute");
        // A full heap at once is no excuse, and neither is one after a minute each time.
        assert_eq!(starts(10, false, true), 3);
        assert_eq!(starts(10, true, true), 5);
        assert_eq!(starts(61_000, false, true), 3);
    }

    #[test]
    fn one_that_ends_now_and_then_is_started_again_while_somebody_is_there() {
        assert_eq!(starts(30_000, true, false), UNSEEN);
        assert_eq!(starts(61_000, true, true), UNSEEN);
        let mut ends = Ends::default();
        for at in 0..100 {
            ends.used();
            let (at, lived) = (Duration::from_secs(30 * at), Duration::from_secs(30));
            assert!(ends.ended(Life { at, lived, had_picture: true, is_used_up: false }));
        }
    }

    #[test]
    fn what_was_used_up_counts_in_the_end() {
        let mut ends = Ends::default();
        let life = |at| Life {
            at: Duration::from_secs(at),
            lived: LONG,
            had_picture: true,
            is_used_up: true,
        };
        for at in 0..3 {
            assert!(ends.ended(life(at)));
        }
        assert_eq!((ends.spared, ends.recent.len()), (3, 0));
        assert!(ends.ended(life(4)));
        assert_eq!(ends.recent.len(), 1, "from now on they count");
        ends.used();
        assert!(ends.ended(life(5)));
        assert_eq!(ends.recent.len(), 1);
    }
}
