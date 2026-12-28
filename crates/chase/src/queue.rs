//! What waits to be asked. A forme is asked one thing at a time, so what comes meanwhile is put together: of what only
//! the newest counts, only that is kept. Nothing overtakes what the user did before it.

use std::collections::VecDeque;

use paranoid_ui_forme::Request;

/// How much of what the user does may wait. Whoever holds a key down for a forme that hangs has made enough.
const MOST: usize = 256;

#[derive(Debug, Default)]
pub(crate) struct Queue(VecDeque<Request>);

/// What only the newest counts of, by a number.
const fn newest(request: &Request) -> Option<u8> {
    match request {
        Request::Look { .. } => Some(1),
        Request::Room { .. } => Some(2),
        Request::File { .. } => Some(3),
        Request::Focus { .. } => Some(4),
        Request::Return { .. } => Some(5),
        Request::Wake {} => Some(6),
        Request::Key { .. }
        | Request::Press { .. }
        | Request::Release { .. }
        | Request::Move { .. }
        | Request::Leave {}
        | Request::Wheel { .. }
        | Request::Action { .. }
        | Request::Answer { .. } => None,
    }
}

impl Queue {
    /// `false` if there is no room for it.
    pub(crate) fn push(&mut self, request: Request) -> bool {
        if let (
            Some(Request::Move { .. } | Request::Leave {}),
            Request::Move { .. } | Request::Leave {},
        ) = (self.0.back(), &request)
        {
            self.0.pop_back();
        }
        if let (
            Some(Request::Wheel { place, across, down, held, fingers }),
            Request::Wheel {
                place: new_place,
                across: more_across,
                down: more_down,
                held: new_held,
                fingers: new_fingers,
            },
        ) = (self.0.back_mut(), &request)
            && held == new_held
            && fingers == new_fingers
        {
            *place = *new_place;
            *across = across.saturating_add(*more_across);
            *down = down.saturating_add(*more_down);
            return true;
        }
        if let Some(kind) = newest(&request) {
            let old = self.0.iter().position(|waiting| newest(waiting) == Some(kind));
            if let Some(old) = old {
                // In its place, if the user did nothing since. Otherwise that comes first, and the new one after it.
                let is_undisturbed =
                    self.0.iter().skip(old).all(|waiting| newest(waiting).is_some());
                if is_undisturbed && let Some(place) = self.0.get_mut(old) {
                    *place = request;
                    return true;
                }
                self.0.remove(old);
            }
        } else if self.0.len() >= MOST && !matches!(request, Request::Answer { .. }) {
            return false;
        }
        self.0.push_back(request);
        true
    }

    pub(crate) fn pop(&mut self) -> Option<Request> {
        self.0.pop_front()
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use paranoid_ui_forme::{Button, Bytes, Granted, Held, Key, Place, Side};

    use super::*;

    const HELD: Held = Held { shift: false, ctrl: false, alt: false, logo: false };

    fn all(requests: impl IntoIterator<Item = Request>) -> Vec<Request> {
        let mut queue = Queue::default();
        for request in requests {
            assert!(queue.push(request));
        }
        std::iter::from_fn(|| queue.pop()).collect()
    }

    fn key(c: char) -> Request {
        Request::Key { key: Key::Char(c), held: HELD, repeats: false }
    }

    fn room(side: u32) -> Request {
        let side = Side::new(side).unwrap();
        Request::Room { width: side, height: side }
    }

    const fn at(x: i32) -> Place {
        Place { x, y: 0 }
    }

    const fn wheel(x: i32, down: i32, fingers: bool) -> Request {
        Request::Wheel { place: at(x), across: 1, down, held: HELD, fingers }
    }

    #[test]
    fn only_the_newest_is_kept_where_only_that_counts() {
        let moves = (1..9).map(|x| Request::Move { place: at(x) });
        assert_eq!(all(moves), [Request::Move { place: at(8) }]);
        assert_eq!(all([Request::Move { place: at(1) }, Request::Leave {}]), [Request::Leave {}]);
        assert_eq!(all([room(1), Request::Wake {}, room(2)]), [room(2), Request::Wake {}]);
        let turned = all([wheel(1, 120, false), wheel(2, -40, false), wheel(3, 5, true)]);
        let added =
            Request::Wheel { place: at(2), across: 2, down: 80, held: HELD, fingers: false };
        assert_eq!(turned, [added, wheel(3, 5, true)]);
    }

    #[test]
    fn nothing_overtakes_what_the_user_did() {
        // The click is for the page as it was.
        let press = Request::Press { place: at(1), button: Button::Left, held: HELD, count: 1 };
        let waiting = all([room(1), press.clone(), room(2)]);
        assert_eq!(waiting, [press.clone(), room(2)]);
        // A place that the mouse was at when it clicked is not forgotten.
        let there = Request::Move { place: at(1) };
        let away = Request::Move { place: at(9) };
        let all = all([there.clone(), press.clone(), away.clone()]);
        assert_eq!(all, [there, press, away]);
    }

    #[test]
    fn keys_do_not_pile_up_for_ever_and_answers_are_never_lost() {
        let mut queue = Queue::default();
        let taken = (0..1000).filter(|_| queue.push(key('a'))).count();
        assert_eq!(taken, MOST);
        let answer = Request::Answer { ask: 1, bytes: Granted::Here(Bytes::default()) };
        assert!(queue.push(answer) && queue.push(room(1)));
    }
}
