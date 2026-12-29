//! Shows a file by another program, a forme, within a window of this one (docs/forme.md). The forme runs in a process
//! of its own, locked in, and draws; this side starts it, asks it, and believes nothing that it says.
//!
//! `Chase` is a widget. What the application has to do is little: pass its news back, look at what is `Told`, and answer
//! what is wanted.
//!
//! ```ignore
//! // Once for the program, on a thread: it reads the fonts.
//! let formes = Formes::new(&typefaces.all(), Size::new(5120, 1440))?;
//! // In a window:
//! let proxy = program.proxy();
//! let chase = Chase::new(Message::Chase, move |message| proxy.send(message).is_ok()).on_told(Message::Told);
//! let chase = ui.add_view(ui.root(), chase, Size::new(200, 200))?;
//! ui.update_view(chase, |chase| chase.open(&formes, &program, file))?;
//! // In `update`:
//! Message::Chase(news) => ui.update_view(chase, |chase| chase.hear(news))?,
//! ```

mod beside;
mod chase;
mod ends;
mod finder;
mod installed;
mod line;
mod queue;

pub use beside::Beside;
pub use chase::{Chase, ChaseNews, Formes, Program, Shown, Told, server};
pub use installed::{AllInstalled, Installed, Refused};
pub use line::End;
pub use paranoid_ui_forme::{Action, Problem, Where};
