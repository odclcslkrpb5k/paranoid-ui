//! How an application, the guest, shows a window of its own in the window of another, the host (docs/embedding.md). Without the
//! toolkit, for programs that have window code of their own.
//!
//! - [`Host`] and [`Guest`] are the two ends of the line. The host asks, the guest answers, and then the host asks again. Nobody
//!   reads the line by himself: what the kernel does with closed lines and cut messages is seen to there.
//! - [`Question`] and [`Said`] are what is said. Each limit is in the type of what it holds for.
//! - [`memory`] is for what is too large for a message: pictures, and what is copied.
//!
//! The smallest application, for the tests of a host: one that never greets is ended.
//!
//! ```no_run
//! use paranoid_ui_guest::{Asked, Guest, Question, Said, take_line};
//! use rustix::event::{PollFd, PollFlags, poll};
//!
//! let Some(line) = take_line()? else { return Ok(()) };
//! let mut guest = Guest::new(line);
//! loop {
//!     match guest.hear() {
//!         Asked::Nothing => drop(poll(&mut [PollFd::new(&guest.socket()?, PollFlags::IN)], None)?),
//!         Asked::End(_) => return Ok(()),
//!         Asked::Question(question) => {
//!             if let Question::Open { .. } = question {
//!                 drop(guest.say(&Said::Here {}, None));
//!             } else if let Question::MayClose { ask } = question {
//!                 drop(guest.say(&Said::Ready { ask }, None));
//!             }
//!             guest.done(false);
//!         }
//!     }
//! }
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! **What the other side says is a stranger's.** Nothing here waits for it, and nothing it sends can hold up the thread that reads.

mod answer;
mod aside;
mod door;
mod guest;
mod host;
pub mod limits;
mod line;
pub mod memory;
mod open;
mod process;
mod question;

pub use answer::{Said, Shape};
pub use door::{Door, Ticket};
pub use guest::{Asked, Guest, NotSaid, take_line};
pub use host::{Answer, Busy, Heard, Host};
pub use line::Why;
pub use paranoid_ui_bytes::{
    Address, Bytes, Color, Held, Key, List, Nonsense, Place, Rectangle, Side, Text, in_sight,
    is_unseen,
};
pub use question::{Button, Question, Spot};

/// The version of all that is said. Any other is refused, so it is raised only for what an older program would take wrongly. What is only added counts in
/// [`KNOWS`].
pub const VERSION: u16 = 1;

/// What this program knows of what was added since, each with all before it. The first words of both sides say it, and neither says to the other what that one
/// doesn't know: each application is updated when its user likes (Quoin).
///
/// 1. Input methods.
/// 2. Moving a view.
/// 3. Sending a view home.
pub const KNOWS: u16 = 3;

#[cfg(test)]
mod tests {
    use super::*;

    /// All that is said, as it is released: programs that were built with it don't change when this does.
    const LIST: &str = include_str!("messages.txt");

    #[test]
    fn nothing_that_was_released_is_changed() {
        type Side = (&'static str, &'static [(u8, &'static str)], fn(u8) -> u16);
        let mut all = vec![];
        let sides: [Side; 4] = [
            ("Question", Question::all(), Question::since),
            ("Said", Said::all(), Said::since),
            ("Button", Button::all(), |_| 0),
            ("Shape", Shape::all(), |_| 0),
        ];
        for (side, messages, since) in sides {
            for (kind, message) in messages {
                let message = message.split_whitespace().collect::<Vec<_>>().join(" ");
                all.push((since(*kind), format!("{} {side} {kind} {message}", since(*kind))));
            }
        }
        // What is added is at the end.
        all.sort_by_key(|(since, _)| *since);
        let newest = all.last().map(|(since, _)| *since);
        let all: String = all.into_iter().map(|(_, line)| line + "\n").collect();
        assert_eq!(
            all, LIST,
            "no line here may change or go: programs of before would end the view. A new message has the next number of KNOWS in `since`, and a line at \
             the end"
        );
        assert_eq!(newest, Some(KNOWS), "the newest messages are what this side knows");
    }
}
