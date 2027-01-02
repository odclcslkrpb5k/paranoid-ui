//! Shows another application in a window of its own: `embed FILE PROGRAM [ARGUMENT...]`, or `embed FILE` by the first that is installed for text. All of the window is the application's, and the title is what it says,
//! so that an application's tests of its own window can be run in a view as well. It is also all that a host has to write.

use std::process::ExitCode;

use paranoid_ui::{
    AllInstalled, App, Application, Embed, EmbedFile, EmbedNews, EmbedsClosed, Id, Key, Options,
    Program, Size, Ui, UiError, Window, WindowId, run,
};

#[derive(Clone, Debug)]
enum Message {
    Embed(EmbedNews),
    /// The user wants to close the window.
    Close,
    /// This one is closed, or stays.
    Closed(WindowId, bool),
    /// Ctrl+Shift+N: the application goes to a new window.
    Move,
    /// Ctrl+Shift+T: it may go to another `embed`, which is told how by what this prints.
    Ticket,
    /// Ctrl+Shift+W: it becomes a window of its own.
    Home,
}

/// One window, with what it shows.
struct View {
    window: WindowId,
    embed: Id<Embed<Message>>,
    title: String,
}

struct Host(Vec<View>);

impl Host {
    fn open(
        &mut self,
        program: &mut Program<Message>,
        fill: impl FnOnce(&mut Ui<Message>, Id<Embed<Message>>) -> Result<(), UiError>,
    ) -> Result<(WindowId, Id<Embed<Message>>), UiError> {
        let window = Window::new("Host").size(Size::new(460, 0)).on_close(Message::Close);
        let opened = program.open(window, |ui| {
            ui.set_margin(0);
            let root = ui.root();
            let embed = ui.add_embed(root, Size::new(100, 100), Message::Embed)?;
            ui.on_key(|key, held| {
                let Key::Char(letter) = key else { return None };
                match letter.to_ascii_lowercase() {
                    'n' if held.ctrl && held.shift => Some(Message::Move),
                    't' if held.ctrl && held.shift => Some(Message::Ticket),
                    'w' if held.ctrl && held.shift => Some(Message::Home),
                    _ => None,
                }
            });
            fill(ui, embed)?;
            ui.focus(embed)?;
            Ok(embed)
        })?;
        let (window, embed) = opened.ok_or(UiError::Gone)?;
        self.0.push(View { window, embed, title: String::new() });
        Ok((window, embed))
    }
}

impl App for Host {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        // What came of closing is about no window in particular, as it may be about several.
        let from = if let Message::Closed(window, _) = message { Some(window) } else { from };
        let view = self.0.iter_mut().find(|view| Some(view.window) == from);
        let Some((view, ui)) = view.and_then(|view| {
            let ui = program.window(view.window)?;
            Some((view, ui))
        }) else {
            return Ok(());
        };
        let here = (view.window, view.embed);
        match message {
            Message::Close => {
                program.close_embeds(&[here], move |closed| {
                    Message::Closed(here.0, matches!(closed, EmbedsClosed::All))
                });
                Ok(())
            }
            Message::Move => {
                let new = self.open(program, |_, _| Ok(()))?;
                program.move_embed(here, new)
            }
            Message::Ticket => {
                show(&program.embed_ticket(here.0, here.1).unwrap_or_default());
                Ok(())
            }
            Message::Home => program.send_home(here.0, here.1),
            Message::Embed(EmbedNews::Stays { is_too_old }) => {
                ui.set_title(if is_too_old { "It is too old" } else { "It stays" });
                Ok(())
            }
            Message::Embed(EmbedNews::Title(title)) => {
                ui.set_title(title.as_str());
                view.title = title;
                Ok(())
            }
            Message::Embed(EmbedNews::Hangs(hangs)) => {
                ui.set_title(if hangs { "It does not answer" } else { &view.title });
                Ok(())
            }
            Message::Closed(_, true)
            | Message::Embed(
                EmbedNews::CloseMe
                | EmbedNews::Elsewhere
                | EmbedNews::Refused(_)
                | EmbedNews::Moved,
            ) => {
                program.close(here.0);
                self.0.retain(|view| view.window != here.0);
                Ok(())
            }
            Message::Embed(EmbedNews::BringForward | EmbedNews::Asking) => {
                program.raise(here.0);
                Ok(())
            }
            Message::Embed(EmbedNews::Ended(_)) => {
                ui.set_title("It has ended");
                Ok(())
            }
            Message::Embed(EmbedNews::OpenOther { ask, .. }) => {
                ui.update_view(here.1, |embed| embed.opened(ask, false))
            }
            Message::Embed(
                EmbedNews::Status(_)
                | EmbedNews::Progress { .. }
                | EmbedNews::Unsaved(_)
                | EmbedNews::File(_)
                | EmbedNews::OpenedAgain
                | EmbedNews::Unused(..),
            )
            | Message::Closed(_, false) => Ok(()),
        }
    }
}

fn start(
    program: &mut Program<Message>,
    file: EmbedFile,
    application: &Application,
) -> Result<Host, UiError> {
    /// Shows what another `embed` has, by the ticket that it printed.
    const TICKET: &str = "PARANOID_UI_TICKET";
    let mut host = Host(Vec::new());
    host.open(program, |ui, embed| match std::env::var(TICKET) {
        Ok(ticket) => ui.take_embed(embed, &ticket, application, file),
        Err(_none) => ui.show_in(embed, application, file),
    })?;
    Ok(host)
}

#[expect(clippy::print_stdout, reason = "for who starts the other one")]
fn show(ticket: &str) {
    println!("{ticket}");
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
