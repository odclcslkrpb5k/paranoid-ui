//! How much may be said. Both sides read it here, so that an honest guest never says more than its host takes.

/// Bytes of a message. What is longer goes as memory.
pub const MESSAGE: usize = 64 << 10;
/// Messages in one answer, with its end.
pub const MESSAGES: usize = 256;
/// Bytes of one answer.
pub const ANSWER: usize = 1 << 20;
/// Descriptors in one answer.
pub const HANDED: usize = 16;
/// Bytes of all pictures' memories together: two of the largest screen there is, 7680x4320, with room for menus.
pub const PICTURES: u64 = 320 << 20;
/// Pictures' memories that a guest has at one time, those of its menus too.
pub const MEMORIES: usize = 24;
/// Questions of the guest's that wait for an answer: `OpenOther` and `WantToken`.
pub const ASKS: usize = 8;
/// Menus, lists and tips that are open at one time.
pub const POPUPS: usize = 8;
