//! The two sides of XDND, version 5, without a connection: what the messages of another program
//! mean, and what to tell it. Any program can send any message at any time.

use std::time::{Duration, Instant};

use paranoid_ui_base::{Action, DragEnd, DragOver, Point};

/// What this toolkit speaks, and the oldest it understands.
pub(crate) const VERSION: u8 = 5;
pub(crate) const OLDEST: u8 = 3;

/// How long a program we have dragged over may take to answer once the button is up.
const ANSWER: Duration = Duration::from_secs(2);

/// How long it may be silent after the drop.
const SILENCE: Duration = Duration::from_mins(1);

fn after(now: Instant, time: Duration) -> Instant {
    now.checked_add(time).unwrap_or(now)
}

/// Something to tell a window of another program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Say {
    Enter { window: u32, version: u8 },
    Position { window: u32, at: Point, time: u32, action: Action },
    Leave { window: u32 },
    Drop { window: u32, time: u32 },
}

/// Where the pointer is, on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) at: Point,
    pub(crate) time: u32,
    pub(crate) action: Action,
}

#[derive(Clone, Copy, Debug)]
struct Target {
    window: u32,
    version: u8,
    /// It has a position that it has not answered yet, and gets no other until then.
    waits: bool,
    /// What it would do with a drop.
    accepted: Option<Action>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// The button is down.
    Held,
    /// It is up, and the last position not answered yet.
    Releasing(Instant),
    Dropped {
        until: Instant,
        time: u32,
    },
    Over(DragEnd),
}

/// A drag of ours.
#[derive(Debug)]
pub(crate) struct Out {
    target: Option<Target>,
    place: Place,
    /// The target does not know the place yet.
    is_news: bool,
    stage: Stage,
    /// Some data has been given away.
    given: bool,
    /// Requests for data not yet answered.
    pub(crate) owed: usize,
    pub(crate) says: Vec<Say>,
}

impl Out {
    pub(crate) const fn new(place: Place) -> Self {
        Self {
            target: None,
            place,
            is_news: false,
            stage: Stage::Held,
            given: false,
            owed: 0,
            says: Vec::new(),
        }
    }

    pub(crate) const fn is_held(&self) -> bool {
        matches!(self.stage, Stage::Held)
    }

    /// The time of the drop, once there was one.
    pub(crate) const fn dropped(&self) -> Option<u32> {
        if let Stage::Dropped { time, .. } = self.stage { Some(time) } else { None }
    }

    pub(crate) const fn end(&self) -> Option<DragEnd> {
        if let Stage::Over(end) = self.stage { Some(end) } else { None }
    }

    /// What a drop would do now.
    pub(crate) fn accepted(&self) -> Option<Action> {
        self.target?.accepted
    }

    pub(crate) fn is_at(&self, window: u32) -> bool {
        self.target.is_some_and(|target| target.window == window)
    }

    pub(crate) fn version(&self) -> Option<u8> {
        self.target.map(|target| target.version)
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        match self.stage {
            Stage::Releasing(until) => Some(until),
            Stage::Dropped { until, .. } if self.owed == 0 => Some(until),
            Stage::Held | Stage::Dropped { .. } | Stage::Over(_) => None,
        }
    }

    /// The pointer moved, or the user asks for something else. `over` is the window there that takes
    /// drops, with the version it speaks.
    pub(crate) fn moved(&mut self, over: Option<(u32, u8)>, place: Place) {
        if !self.is_held() {
            return;
        }
        if self.target.map(|target| target.window) != over.map(|(window, _)| window) {
            self.leave();
            if let Some((window, version)) = over {
                self.says.push(Say::Enter { window, version });
                self.target = Some(Target { window, version, waits: false, accepted: None });
                self.is_news = true;
            }
        }
        self.is_news |= self.place.at != place.at || self.place.action != place.action;
        self.place = place;
        self.tell();
    }

    fn leave(&mut self) {
        if let Some(Target { window, .. }) = self.target.take() {
            self.says.push(Say::Leave { window });
        }
    }

    fn tell(&mut self) {
        if let Some(target) = &mut self.target
            && self.is_news
            && !target.waits
        {
            let Place { at, time, action } = self.place;
            self.says.push(Say::Position { window: target.window, at, time, action });
            target.waits = true;
            self.is_news = false;
        }
    }

    /// A window says whether it would take the drop.
    pub(crate) fn status(&mut self, window: u32, accepted: Option<Action>) {
        let Some(target) = self.target.as_mut().filter(|target| target.window == window) else {
            return;
        };
        if !matches!(self.stage, Stage::Held | Stage::Releasing(_)) {
            return;
        }
        (target.waits, target.accepted) = (false, accepted);
        self.tell();
        if matches!(self.stage, Stage::Releasing(_)) {
            self.settle();
        }
    }

    /// The button is up.
    pub(crate) fn release(&mut self, now: Instant) {
        if self.is_held() {
            self.stage = Stage::Releasing(after(now, ANSWER));
            self.settle();
        }
    }

    /// Drops, or gives up, if the last word of the target is known.
    fn settle(&mut self) {
        let Stage::Releasing(until) = self.stage else {
            return;
        };
        match self.target {
            Some(Target { waits: true, .. }) => {}
            Some(Target { window, accepted: Some(_), .. }) => {
                let time = self.place.time;
                self.says.push(Say::Drop { window, time });
                self.stage = Stage::Dropped { until: after(until, SILENCE), time };
            }
            Some(_) | None => self.end_nowhere(),
        }
    }

    /// It was let go, and nobody takes it.
    fn end_nowhere(&mut self) {
        self.leave();
        self.stage = Stage::Over(DragEnd::Nowhere);
    }

    /// Ends it, unless it was dropped already.
    pub(crate) fn cancel(&mut self) {
        if matches!(self.stage, Stage::Held | Stage::Releasing(_)) {
            self.leave();
            self.stage = Stage::Over(DragEnd::Cancelled);
        }
    }

    const fn lose(&mut self) {
        self.stage = Stage::Over(DragEnd::Lost { given: self.given });
    }

    /// The window that got the drop says that it is done.
    pub(crate) fn finished(&mut self, window: u32, took: Option<Action>) {
        if !matches!(self.stage, Stage::Dropped { .. }) || !self.is_at(window) {
            return;
        }
        match took {
            Some(action) => self.stage = Stage::Over(DragEnd::Dropped(action)),
            // It may use what it was given all the same.
            None if self.given => self.lose(),
            None => self.stage = Stage::Over(DragEnd::Refused),
        }
    }

    pub(crate) fn vanished(&mut self, window: u32) {
        if !self.is_at(window) {
            return;
        }
        match self.stage {
            Stage::Held => self.target = None,
            Stage::Releasing(_) => {
                self.target = None;
                self.end_nowhere();
            }
            Stage::Dropped { .. } => self.lose(),
            Stage::Over(_) => {}
        }
    }

    pub(crate) fn asked(&mut self, now: Instant) {
        self.owed = self.owed.saturating_add(1);
        self.wait_longer(now);
    }

    pub(crate) fn answered(&mut self, given: bool, now: Instant) {
        self.owed = self.owed.saturating_sub(1);
        self.given |= given;
        self.wait_longer(now);
    }

    fn wait_longer(&mut self, now: Instant) {
        if let Stage::Dropped { until, .. } = &mut self.stage {
            *until = after(now, SILENCE);
        }
    }

    pub(crate) fn expire(&mut self, now: Instant) {
        if self.due().is_some_and(|due| due <= now) {
            match self.stage {
                // One that never answered is told to forget it.
                Stage::Releasing(_) => self.end_nowhere(),
                Stage::Dropped { .. } => self.lose(),
                Stage::Held | Stage::Over(_) => {}
            }
        }
    }
}

/// Something dragged over a window of ours.
#[derive(Clone, Debug)]
pub(crate) struct Over {
    pub(crate) source: u32,
    pub(crate) window: u32,
    /// With the atom each goes by there.
    pub(crate) formats: Vec<(String, u32)>,
    /// Those the source lists. It may name others with a position.
    pub(crate) actions: Vec<Action>,
    /// The last position.
    pub(crate) last: Option<(Point, Action)>,
    pub(crate) accepted: Option<Action>,
}

impl Over {
    /// As the application sees it. `None` before the first position.
    pub(crate) fn seen(&self) -> Option<DragOver> {
        let (at, asked) = self.last?;
        let mut actions = self.actions.clone();
        if !actions.contains(&asked) {
            actions.push(asked);
        }
        let formats = self.formats.iter().map(|(format, _)| format.clone()).collect();
        Some(DragOver { at, formats, actions, asked })
    }

    pub(crate) const fn is_from(&self, source: u32, window: u32) -> bool {
        self.source == source && self.window == window
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn place(x: i32) -> Place {
        Place { at: Point::new(x, 0), time: x.unsigned_abs(), action: Action::Copy }
    }

    fn said(out: &mut Out) -> Vec<Say> {
        std::mem::take(&mut out.says)
    }

    const fn position(window: u32, x: i32) -> Say {
        let time = x.unsigned_abs();
        Say::Position { window, at: Point::new(x, 0), time, action: Action::Copy }
    }

    #[test]
    fn a_window_has_one_position_at_a_time_and_then_the_newest() {
        let mut out = Out::new(place(0));
        out.moved(Some((7, 5)), place(1));
        assert_eq!(said(&mut out), [Say::Enter { window: 7, version: 5 }, position(7, 1)]);
        out.moved(Some((7, 5)), place(2));
        out.moved(Some((7, 5)), place(3));
        assert_eq!(said(&mut out), []);
        out.status(7, None);
        assert_eq!(said(&mut out), [position(7, 3)]);
        out.status(7, None);
        out.moved(Some((7, 5)), place(3));
        assert_eq!(said(&mut out), [], "it knows");
    }

    #[test]
    fn a_quick_drop_waits_for_the_answer_about_the_last_place() {
        let now = Instant::now();
        let mut out = Out::new(place(0));
        out.moved(Some((7, 5)), place(1));
        out.moved(Some((7, 5)), place(2));
        out.release(now);
        said(&mut out);
        out.status(7, None);
        assert_eq!(said(&mut out), [position(7, 2)], "no to the first place is not the last word");
        out.status(7, Some(Action::Copy));
        assert_eq!(said(&mut out), [Say::Drop { window: 7, time: 2 }]);
        out.finished(8, Some(Action::Move));
        assert_eq!(out.end(), None, "another window");
        out.finished(7, Some(Action::Copy));
        assert_eq!(out.end(), Some(DragEnd::Dropped(Action::Copy)));
    }

    #[test]
    fn a_window_that_never_answers_gets_no_drop() {
        let now = Instant::now();
        let mut out = Out::new(place(0));
        out.moved(Some((7, 5)), place(1));
        out.release(now);
        said(&mut out);
        out.expire(now);
        assert_eq!(out.end(), None);
        out.expire(now + ANSWER);
        assert_eq!(said(&mut out), [Say::Leave { window: 7 }]);
        assert_eq!(out.end(), Some(DragEnd::Nowhere));
    }

    /// A drag that window 7 has taken.
    fn dropped(now: Instant) -> Out {
        let mut out = Out::new(place(0));
        out.moved(Some((7, 5)), place(1));
        out.status(7, Some(Action::Copy));
        out.release(now);
        assert_eq!(out.dropped(), Some(1));
        out
    }

    #[test]
    fn after_the_drop_silence_ends_it_but_not_while_we_owe_data() {
        let now = Instant::now();
        let mut out = dropped(now);
        out.asked(now);
        assert_eq!(out.due(), None);
        out.expire(now + SILENCE * 9);
        assert_eq!(out.end(), None);
        out.answered(true, now + SILENCE * 9);
        out.expire(now + SILENCE * 9);
        assert_eq!(out.end(), None);
        out.expire(now + SILENCE * 10);
        assert_eq!(out.end(), Some(DragEnd::Lost { given: true }));
    }

    #[test]
    fn a_no_after_data_was_given_does_not_count_as_refused() {
        let now = Instant::now();
        for (given, end) in [(false, DragEnd::Refused), (true, DragEnd::Lost { given: true })] {
            let mut out = dropped(now);
            out.asked(now);
            out.answered(given, now);
            out.finished(7, None);
            assert_eq!(out.end(), Some(end));
        }
        let mut out = dropped(now);
        out.vanished(7);
        assert_eq!(out.end(), Some(DragEnd::Lost { given: false }));
    }

    #[derive(Clone, Debug)]
    enum Step {
        Moved(Option<u32>, i32),
        Status(u32, bool),
        Release,
        Cancel,
        Finished(u32, bool),
        Vanished(u32),
        Asked,
        Answered(bool),
        Wait(u64),
    }

    fn any_step() -> impl Strategy<Value = Step> {
        let window = || 1..4_u32;
        prop_oneof![
            4 => (prop::option::of(window()), 0..9_i32).prop_map(|(w, x)| Step::Moved(w, x)),
            4 => (window(), any::<bool>()).prop_map(|(w, yes)| Step::Status(w, yes)),
            1 => Just(Step::Release),
            1 => Just(Step::Cancel),
            1 => (window(), any::<bool>()).prop_map(|(w, yes)| Step::Finished(w, yes)),
            1 => window().prop_map(Step::Vanished),
            1 => Just(Step::Asked),
            1 => any::<bool>().prop_map(Step::Answered),
            1 => (0..90_u64).prop_map(Step::Wait),
        ]
    }

    proptest! {
        #[test]
        fn whatever_arrives_each_window_is_told_a_whole_story(
            steps in prop::collection::vec(any_step(), 1..60),
        ) {
            let mut now = Instant::now();
            let mut out = Out::new(place(0));
            // The window that was entered, whether it owes an answer, and whether it said yes.
            let mut inside: Option<(u32, bool, bool)> = None;
            let (mut dropped, mut given, mut end) = (false, false, None);
            for step in steps {
                match step {
                    Step::Moved(window, x) => out.moved(window.map(|w| (w, 5)), place(x)),
                    Step::Status(window, yes) => {
                        if let Some((w, waits, accepted)) = &mut inside && *w == window {
                            (*waits, *accepted) = (false, yes);
                        }
                        out.status(window, yes.then_some(Action::Copy));
                    }
                    Step::Release => out.release(now),
                    Step::Cancel => out.cancel(),
                    Step::Finished(w, yes) => out.finished(w, yes.then_some(Action::Copy)),
                    Step::Vanished(window) => {
                        inside = inside.filter(|(w, ..)| *w != window);
                        out.vanished(window);
                    }
                    Step::Asked => out.asked(now),
                    Step::Answered(yes) => {
                        // Once it is over, there are no requests left to answer.
                        given |= yes && end.is_none();
                        out.answered(yes, now);
                    }
                    Step::Wait(seconds) => {
                        now = after(now, Duration::from_secs(seconds));
                        out.expire(now);
                    }
                }
                for say in said(&mut out) {
                    prop_assert!(!dropped, "{say:?} after the drop");
                    match say {
                        Say::Enter { window, .. } => {
                            prop_assert_eq!(inside, None);
                            inside = Some((window, false, false));
                        }
                        Say::Position { window, .. } => {
                            prop_assert!(matches!(inside, Some((w, false, _)) if w == window));
                            inside = inside.map(|(w, _, yes)| (w, true, yes));
                        }
                        Say::Leave { window } => {
                            prop_assert_eq!(inside.take().map(|(w, ..)| w), Some(window));
                        }
                        Say::Drop { window, .. } => {
                            prop_assert_eq!(inside, Some((window, false, true)));
                            dropped = true;
                        }
                    }
                }
                prop_assert!(end.is_none() || end == out.end(), "it ended twice");
                end = out.end();
                match end {
                    Some(DragEnd::Cancelled | DragEnd::Nowhere) => {
                        prop_assert!(!dropped && inside.is_none());
                    }
                    Some(DragEnd::Refused) => prop_assert!(dropped && !given),
                    Some(DragEnd::Dropped(_) | DragEnd::Lost { .. }) => prop_assert!(dropped),
                    None => {}
                }
            }
        }
    }
}
