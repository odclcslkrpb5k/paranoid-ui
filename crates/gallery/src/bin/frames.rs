//! Draws a number of frames, each caused by news of the one before, and says what it heard. With
//! `--read` it waits until the server has read a frame, which a server elsewhere never says.

use paranoid_ui::{
    App, FrameNews, Id, Label, Options, Program, Ui, UiError, Window, WindowId, run,
};

/// Enough that a loop which sleeps between two of them is noticed.
const FRAMES: u32 = 20;

struct Frames {
    label: Id<Label>,
    after_read: bool,
    sent: u32,
}

impl App for Frames {
    type Message = FrameNews;

    #[expect(clippy::print_stdout, reason = "the test reads it")]
    fn update(
        &mut self,
        program: &mut Program<FrameNews>,
        from: Option<WindowId>,
        news: FrameNews,
    ) -> Result<(), UiError> {
        let is_next = match news {
            FrameNews::Sent { spent, .. } => {
                println!("sent {}", spent.as_micros());
                self.sent = self.sent.saturating_add(1);
                !self.after_read
            }
            FrameNews::Read { .. } => {
                println!("read");
                self.after_read
            }
        };
        if !is_next {
            return Ok(());
        }
        if self.sent >= FRAMES {
            program.quit();
        } else if let Some(ui) = from.and_then(|id| program.window(id)) {
            ui.set_text(self.label, &format!("Frame {}", self.sent))?;
        }
        Ok(())
    }
}

fn build(ui: &mut Ui<FrameNews>) -> Result<Id<Label>, UiError> {
    ui.on_frame(Some);
    ui.add(ui.root(), Label::new("Frame 0"))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let after_read = std::env::args().any(|arg| arg == "--read");
    run(Options::new("paranoid-ui-frames"), |program| {
        let label = program.open(Window::new("Frames"), build)?;
        let (_, label) = label.ok_or(UiError::Gone)?;
        Ok(Frames { label, after_read, sent: 0 })
    })?;
    Ok(())
}
