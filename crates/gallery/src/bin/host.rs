//! Shows a file by a program that is a forme: `host FORME FILE`, or `host FILE` by the first one that is installed for text. The title, the status and the link under the mouse are
//! this program's; the page is the forme's, which runs locked in, in a process of its own. `plain` of `paranoid-ui-forme-program` is
//! one for text.
//!
//! It opens nothing that a page asks for but pictures beside the file, and reads the file again when it was saved.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use paranoid_ui::{App, Id, Label, Options, Program, Size, UiError, Window, WindowId, run};
use paranoid_ui_chase::{
    AllInstalled, Beside, Chase, ChaseNews, Formes, Program as Forme, Shown, Told, server,
};
use paranoid_ui_document::{Document, News, Watch};

/// The most bytes of a file.
const MOST: usize = 64 << 20;

#[derive(Clone)]
enum Message {
    Ready(Arc<std::io::Result<Formes>>),
    Chase(ChaseNews),
    Told(Told),
    Saved(Arc<News>),
}

struct Host {
    window: WindowId,
    chase: Id<Chase<Message>>,
    status: Id<Label>,
    forme: Forme,
    path: PathBuf,
    contents: Arc<Vec<u8>>,
    beside: Option<Beside>,
    _watch: Option<Watch>,
}

impl Host {
    fn told(&mut self, program: &mut Program<Message>, told: Told) -> Result<(), UiError> {
        let answer = match &told {
            Told::WantFile { ask, name } => Some((*ask, Some(name.clone()))),
            // This program has nothing that fetches them.
            Told::WantImage { ask, .. } => Some((*ask, None)),
            Told::Title(_)
            | Told::Status(_)
            | Told::Notice(_)
            | Told::Problem(_)
            | Told::Actions(_)
            | Told::State { .. }
            | Told::Link(_)
            | Told::Follow { .. }
            | Told::Unused(..)
            | Told::Restarted { .. }
            | Told::GivenUp { .. } => None,
        };
        let Some(ui) = program.window(self.window) else { return Ok(()) };
        if let Some((ask, name)) = answer {
            return ui.update_view(self.chase, |chase| {
                match name.zip(self.beside.as_ref()) {
                    Some((name, beside)) => chase.answer_from(ask, beside, &name),
                    None => chase.answer(ask, None),
                }
                paranoid_ui::Response::none()
            });
        }
        let line = match told {
            Told::Title(title) => {
                ui.set_title(title);
                return Ok(());
            }
            Told::Status(text) | Told::Notice(text) => text,
            // Whose it is comes first, whole.
            Told::Link(link) => {
                link.map_or_else(String::new, |link| format!("{} - {link}", server(&link)))
            }
            Told::Follow { address, .. } => format!("You clicked {address}"),
            Told::Restarted { why, .. } => format!("Started again: {why}"),
            Told::Problem(_)
            | Told::Actions(_)
            | Told::State { .. }
            | Told::WantFile { .. }
            | Told::WantImage { .. }
            | Told::Unused(..)
            | Told::GivenUp { .. } => return Ok(()),
        };
        ui.set_text(self.status, &line)
    }
}

impl App for Host {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        if let Message::Told(told) = message {
            return self.told(program, told);
        }
        let Some(ui) = program.window(self.window) else { return Ok(()) };
        match message {
            Message::Ready(formes) => match &*formes {
                Ok(formes) => {
                    let name = self.path.file_name().unwrap_or_default().to_string_lossy();
                    let file = Shown {
                        name: name.into_owned(),
                        media: String::from("text/plain"),
                        place: String::new(),
                        state: Vec::new(),
                        contents: Arc::clone(&self.contents),
                    };
                    ui.update_view(self.chase, |chase| chase.open(formes, &self.forme, file))
                }
                Err(why) => ui.set_text(self.status, &format!("No formes here: {why}")),
            },
            Message::Chase(news) => ui.update_view(self.chase, |chase| chase.hear(news)),
            Message::Saved(news) => match &*news {
                News::Changed(text) => {
                    self.contents = Arc::new(text.text.clone().into_bytes());
                    ui.update_view(self.chase, |chase| chase.renew(Arc::clone(&self.contents)))
                }
                News::Gone | News::Unreadable(_) => ui.set_text(self.status, "The file is gone"),
            },
            Message::Told(_) => Ok(()),
        }
    }
}

fn start(program: &mut Program<Message>, forme: Forme, path: PathBuf) -> Result<Host, UiError> {
    let contents = Arc::new(std::fs::read(&path).unwrap_or_default());
    let (news, saved, ready) = (program.proxy(), program.proxy(), program.proxy());
    let window = Window::new("Host").size(Size::new(700, 500));
    let opened = program.open(window, |ui| {
        let typefaces = ui.typefaces();
        // It asks fontconfig and reads some files.
        drop(std::thread::spawn(move || {
            let formes = Formes::new(&typefaces.all(), Size::new(3840, 2160));
            let formes = formes.map(|formes| formes.refresh(Duration::from_micros(16_667)));
            ready.send(Message::Ready(Arc::new(formes)))
        }));
        let chase = Chase::new(Message::Chase, move |message| news.send(message).is_ok());
        let chase = ui.add_view(ui.root(), chase.on_told(Message::Told), Size::new(200, 100))?;
        ui.focus(chase)?;
        Ok((chase, ui.add(ui.root(), Label::new(""))?))
    })?;
    let (window, (chase, status)) = opened.ok_or(UiError::Gone)?;
    let tell = move |news| drop(saved.send(Message::Saved(Arc::new(news))));
    let document = Document::open(&path, MOST).ok().map(|(document, _)| document);
    let watch = document.and_then(|document| document.watch(tell).ok());
    let beside = Beside::new(&path, None).ok();
    Ok(Host { window, chase, status, forme, path, contents, beside, _watch: watch })
}

#[expect(clippy::print_stderr, reason = "a program says how it is used")]
fn say(text: &str) -> ExitCode {
    eprintln!("{text}");
    ExitCode::FAILURE
}

/// The first that is installed for text. Says which do not count.
fn installed() -> Option<Forme> {
    let all = AllInstalled::read();
    for (path, why) in &all.refused {
        say(&format!("{}: {why:?}", path.display()));
    }
    all.for_media("text/plain").next().map(|forme| forme.program.clone())
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let (forme, path) = match (arguments.next(), arguments.next()) {
        (Some(forme), Some(path)) => {
            let name = forme.file_name().unwrap_or_default().to_string_lossy().into_owned();
            (Some(Forme::new(name, forme)), path)
        }
        (Some(path), None) => (installed(), path),
        (None, _) => return say("host FORME FILE, or host FILE"),
    };
    let Some(forme) = forme else { return say("No forme for text is installed") };
    let path = std::path::absolute(&path).unwrap_or(path);
    match run(Options::new("paranoid-ui-host"), |program| start(program, forme, path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_lost) => ExitCode::FAILURE,
    }
}
