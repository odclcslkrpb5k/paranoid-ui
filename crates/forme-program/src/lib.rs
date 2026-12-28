//! For programs that show a file in the window of another program, the host (docs/forme.md). Such a program is a
//! `Page`: widgets in a `Ui`, and what they do. All the rest is here: the lock, the requests, the pictures.
//!
//! The whole of a forme:
//!
//! ```ignore
//! #[global_allocator]
//! static ARENA: Arena = Arena::new();
//!
//! fn main() {
//!     paranoid_ui_forme_program::start::<MyPage>(&ARENA)
//! }
//! ```
//!
//! **Once it is locked in, it can do nothing but compute.** A file, a thread, the environment or a clock ends it. It
//! needs `panic = "unwind"` in its release profile.

mod desk;
mod serve;
mod slice;
mod stage;

pub use desk::{Ask, Desk};
pub use paranoid_sandbox::Arena;
pub use paranoid_ui_forme as forme;
pub use serve::start;
pub use slice::Slice;
pub use stage::{Opened, Page, Stage, Stuck};
