//! Shows another application in a window of its own: `embed FILE PROGRAM [ARGUMENT...]`, or `embed FILE` by the first that is installed for text. All of the window is the application's, and the title is what it says,
//! so that an application's tests of its own window can be run in a view as well. It is also all that a host has to write.

use std::process::ExitCode;

use paranoid_ui::{
    AllInstalled, App, Application, Embed, EmbedFile, EmbedNews, EmbedsClosed, Id, Options,
    Program, Size, UiError, Window, WindowId, run,
};

#[derive(Clone, Debug)]
enum Message {
    Embed(EmbedNews),
    /// The user wants to close the window.
    Close,
    /// It is closed, or stays.
    Closed(bool),
}

struct Host {
    window: WindowId,
    embed: Id<Embed<Message>>,
    title: String,
}

impl App for Host {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        let Some(ui) = program.window(self.window) else { return Ok(()) };
        match message {
            Message::Close => {
                let all = [(self.window, self.embed)];
                program.close_embeds(&all, |closed| {
                    Message::Closed(matches!(closed, EmbedsClosed::All))
                });
                Ok(())
            }
            Message::Embed(EmbedNews::Title(title)) => {
                ui.set_title(title.as_str());
                self.title = title;
                Ok(())
            }
            Message::Embed(EmbedNews::Hangs(hangs)) => {
                ui.set_title(if hangs { "It does not answer" } else { &self.title });
                Ok(())
            }
            Message::Closed(true)
            | Message::Embed(EmbedNews::CloseMe | EmbedNews::Elsewhere | EmbedNews::Refused(_)) => {
                program.close(self.window);
                Ok(())
            }
            Message::Embed(EmbedNews::BringForward | EmbedNews::Asking) => {
                program.raise(self.window);
                Ok(())
            }
            Message::Embed(EmbedNews::Ended(_)) => {
                ui.set_title("It has ended");
                Ok(())
            }
            Message::Embed(EmbedNews::OpenOther { ask, .. }) => {
                ui.update_view(self.embed, |embed| embed.opened(ask, false))
            }
            Message::Embed(
                EmbedNews::Status(_)
                | EmbedNews::Progress { .. }
                | EmbedNews::Unsaved(_)
                | EmbedNews::File(_)
                | EmbedNews::OpenedAgain
                | EmbedNews::Unused(..),
            )
            | Message::Closed(false) => Ok(()),
        }
    }
}

fn start(
    program: &mut Program<Message>,
    file: EmbedFile,
    application: &Application,
) -> Result<Host, UiError> {
    let window = Window::new("Host").size(Size::new(460, 0)).on_close(Message::Close);
    let opened = program.open(window, |ui| {
        ui.set_margin(0);
        let root = ui.root();
        let embed = ui.add_embed(root, Size::new(100, 100), Message::Embed)?;
        ui.show_in(embed, application, file)?;
        ui.focus(embed)?;
        Ok(embed)
    })?;
    let (window, embed) = opened.ok_or(UiError::Gone)?;
    Ok(Host { window, embed, title: String::new() })
}

/// The first that is installed for text. Says which do not count.
fn installed() -> Option<Application> {
    let all = AllInstalled::read();
    for (path, why) in &all.refused {
        say(&format!("{}: {why}", path.display()));
    }
    all.for_media("text/plain").next().map(|found| found.application.clone())
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1);
    let Some(file) = arguments.next().and_then(|file| std::path::absolute(file).ok()) else {
        return say("usage: embed FILE [PROGRAM [ARGUMENT...]]");
    };
    let Some(file) = EmbedFile::new(&file, "text/plain") else {
        return say("the name of the file is too long");
    };
    let application = match arguments.next().map(std::path::absolute) {
        Some(Ok(program)) => {
            let name = program.file_name().unwrap_or_default().to_string_lossy().into_owned();
            Some(arguments.fold(Application::new(name, program), Application::argument))
        }
        Some(Err(why)) => return say(&why.to_string()),
        None => installed(),
    };
    let Some(application) = application else {
        return say("no application is installed that shows text in another's window");
    };
    match run(Options::new("embed"), |program| start(program, file, &application)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => say(&why.to_string()),
    }
}

#[expect(clippy::print_stderr, reason = "a program says why it ends")]
fn say(why: &str) -> ExitCode {
    eprintln!("embed: {why}");
    ExitCode::FAILURE
}
