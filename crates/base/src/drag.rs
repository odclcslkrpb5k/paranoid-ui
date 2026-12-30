//! Drag and drop, as every window system knows it.

use crate::geom::Point;

/// What is to become of what is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Copy,
    Move,
    Link,
    /// Whoever takes the drop asks the user.
    Ask,
}

/// Something dragged over a window, by this program or another.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DragOver {
    pub at: Point,
    /// What it can be had as, best first. Another program wrote these names.
    pub formats: Vec<String>,
    /// What the program it comes from allows.
    pub actions: Vec<Action>,
    /// The one of them the user asks for.
    pub asked: Action,
}

/// How a drag of ours ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragEnd {
    /// The user gave up, or the window went. Nobody uses what was offered.
    Cancelled,
    /// It was let go where nobody takes it: over another program that has no use for it, or over none. Nobody uses what was offered.
    Nowhere,
    /// The other program took nothing.
    Refused,
    /// The other program has the data, and says what it did. It may only now begin to use what the
    /// data names. `Move` is no reason to delete anything.
    Dropped(Action),
    /// It was dropped, and nobody knows what came of it. `given` when the other program has data.
    Lost { given: bool },
}
