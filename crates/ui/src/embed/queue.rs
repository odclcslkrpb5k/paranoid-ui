//! What waits to be asked. An application is asked one thing at a time, so what comes meanwhile is put together. Nothing overtakes what the user
//! did before it, and no press or release is ever dropped for another.

use std::collections::VecDeque;

use paranoid_ui_guest::Question;

use super::Returned;

/// How much of what the user does may wait. Whoever holds a key down for an application that hangs has made enough.
const MOST: usize = 256;

#[derive(Debug, Default)]
pub(crate) struct Queue(VecDeque<(Question, Option<Returned>)>);

/// Of these only the newest counts, by a number.
const fn newest(question: &Question) -> Option<u8> {
    match question {
        Question::Room { .. } => Some(1),
        Question::Seen { .. } => Some(2),
        Question::Focus { .. } => Some(3),
        Question::Hello { .. }
        | Question::Open { .. }
        | Question::Speak {}
        | Question::Key { .. }
        | Question::Press { .. }
        | Question::Release { .. }
        | Question::Move { .. }
        | Question::Leave { .. }
        | Question::Wheel { .. }
        | Question::Cancel {}
        | Question::Composing { .. }
        | Question::Written { .. }
        | Question::Popup { .. }
        | Question::PopupGone { .. }
        | Question::Opened { .. }
        | Question::Token { .. }
        | Question::MayClose { .. }
        | Question::GoOn {}
        | Question::Close {}
        | Question::MoveTo {}
        | Question::GoHome { .. }
        | Question::Who { .. } => None,
    }
}

/// All that the user does.
const fn is_by_user(question: &Question) -> bool {
    is_input(question)
        || matches!(
            question,
            Question::Release { .. }
                | Question::Leave { .. }
                | Question::Cancel {}
                | Question::Written { .. }
        )
}

/// Input that the user makes as fast as they like.
const fn is_input(question: &Question) -> bool {
    matches!(
        question,
        Question::Key { .. }
            | Question::Press { .. }
            | Question::Move { .. }
            | Question::Wheel { .. }
            | Question::Composing { .. }
    )
}

impl Queue {
    pub(crate) fn push(&mut self, question: Question, returned: Option<Returned>) {
        if let Some(kind) = newest(&question) {
            self.0.retain(|(old, _)| newest(old) != Some(kind));
        }
        if let Some((last, _)) = self.0.back_mut() {
            match (last, &question) {
                (Question::Move { on, .. }, Question::Move { on: to, .. }) if on == to => {
                    self.0.pop_back();
                }
                // Each has all of the text that is being made.
                (Question::Composing { field, .. }, Question::Composing { field: to, .. })
                    if field == to =>
                {
                    self.0.pop_back();
                }
                (
                    Question::Wheel { on, place, across, down, held, fingers },
                    Question::Wheel {
                        on: new_on,
                        place: new_place,
                        across: more_across,
                        down: more_down,
                        held: new_held,
                        fingers: new_fingers,
                    },
                ) if (*on, *held, *fingers) == (*new_on, *new_held, *new_fingers) => {
                    *place = *new_place;
                    *across = across.saturating_add(*more_across);
                    *down = down.saturating_add(*more_down);
                    return;
                }
                _ => {}
            }
        }
        if self.0.len() < MOST || !is_input(&question) {
            self.0.push_back((question, returned));
        }
    }

    pub(crate) fn has(&self, is_it: impl Fn(&Question) -> bool) -> bool {
        self.0.iter().any(|(question, _)| is_it(question))
    }

    /// Before everything that waits: what the user did meanwhile is for afterwards.
    pub(crate) fn push_first(&mut self, question: Question) {
        self.0.push_front((question, None));
    }

    /// The next, or with `is_shut` the next that the user has nothing to do with.
    pub(crate) fn pop(&mut self, is_shut: bool) -> Option<(Question, Option<Returned>)> {
        if !is_shut {
            return self.0.pop_front();
        }
        let at = self.0.iter().position(|(question, _)| !is_by_user(question))?;
        self.0.remove(at)
    }
}

#[cfg(test)]
mod tests {
    use paranoid_ui_guest::{Button, Held, Place, Side};

    use super::*;

    fn all(queue: &mut Queue) -> Vec<Question> {
        std::iter::from_fn(|| queue.pop(false)).map(|(question, _)| question).collect()
    }

    const fn at(x: i32) -> Place {
        Place { x, y: 0 }
    }

    #[test]
    fn what_waits_is_put_together_and_nothing_overtakes_a_press() {
        let mut queue = Queue::default();
        let go = |x| Question::Move { on: 0, place: at(x) };
        let held = Held::default();
        let press = Question::Press { on: 0, place: at(2), button: Button::Left, held, time: 7 };
        let release = Question::Release { on: 0, place: at(4), button: Button::Left };
        let turn =
            |down| Question::Wheel { on: 0, place: at(4), across: 1, down, held, fingers: false };
        for question in
            [go(1), go(2), press.clone(), go(3), go(4), release.clone(), turn(30), turn(50)]
        {
            queue.push(question, None);
        }
        let turned =
            Question::Wheel { on: 0, place: at(4), across: 2, down: 80, held, fingers: false };
        assert_eq!(all(&mut queue), [go(2), press, go(4), release, turned]);
    }

    #[test]
    fn only_the_newest_room_counts_and_a_release_always_has_a_place() {
        let mut queue = Queue::default();
        let room = |width| Question::Room { width: Side::new(width).unwrap(), height: Side::ONE };
        queue.push(room(5), None);
        let key = paranoid_ui_guest::Key::Enter;
        for _ in 0..1000 {
            queue.push(Question::Key { key, held: Held::default(), repeats: true }, None);
        }
        queue.push(room(6), None);
        let release = Question::Release { on: 0, place: at(4), button: Button::Left };
        queue.push(release.clone(), None);
        let all = all(&mut queue);
        assert_eq!(all.len(), MOST + 1);
        assert_eq!(all[all.len() - 2..], [room(6), release]);
    }
}
