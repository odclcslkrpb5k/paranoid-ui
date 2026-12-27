//! A program that starts without a window and opens two when a worker says so, for the tests. It
//! ends once both are closed.

use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use paranoid_ui::{App, KeepAlive, Label, Options, Program, UiError, Window, WindowId, run};

/// Long enough for a test to see that there is no window yet.
const WORK: Duration = Duration::from_millis(700);

#[derive(Clone)]
enum Message {
    Done,
}

/// Says when it is there and when it is dropped, as an application does that has jobs to stop.
struct Latecomer(Option<KeepAlive>);

impl Latecomer {
    #[expect(clippy::print_stdout, reason = "the test reads it")]
    fn new(keep: KeepAlive) -> Self {
        println!("started");
        Self(Some(keep))
    }
}

impl Drop for Latecomer {
    #[expect(clippy::print_stdout, reason = "the test reads it")]
    fn drop(&mut self) {
        println!("stopped");
    }
}

impl App for Latecomer {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        Message::Done: Message,
    ) -> Result<(), UiError> {
        for title in ["Late", "Later"] {
            program.open(Window::new(title), |ui| ui.add(ui.root(), Label::new("Done.")))?;
        }
        // The windows keep the program from here on.
        self.0 = None;
        Ok(())
    }
}

fn main() -> ExitCode {
    let start = |program: &mut Program<Message>| {
        let proxy = program.proxy();
        // Nobody waits for the thread: if the program has ended, there is nothing left to say.
        drop(thread::spawn(move || {
            thread::sleep(WORK);
            proxy.send(Message::Done)
        }));
        Ok(Latecomer::new(program.keep_alive()))
    };
    match run(Options::new("latecomer"), start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_lost) => ExitCode::from(3),
    }
}
