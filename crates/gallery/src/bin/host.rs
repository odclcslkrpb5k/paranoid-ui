//! Shows a file by a program that is a forme: `host FORME FILE`. The title, the status and the link under the mouse are
//! this program's; the page is the forme's, which runs locked in, in a process of its own. `plain` of `paranoid-ui-forme-program` is
//! one for text.
//!
//! It opens nothing that a page asks for but pictures beside the file, and reads the file again when it was saved.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use paranoid_ui::{
    App, Id, ImageFile, Label, Options, Program, Size, UiError, Window, WindowId, run,
};
use paranoid_ui_chase::{Chase, ChaseNews, Formes, Program as Forme, Shown, Told};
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
    _watch: Option<Watch>,
}

impl Host {
    /// A picture beside the file, and nothing else: no name with a dot at its start, and none from elsewhere.
    fn picture(&self, name: &str) -> Option<Vec<u8>> {
        let folder = self.path.parent()?;
        let is_plain = |part| matches!(part, std::path::Component::Normal(_));
        let is_beside = Path::new(name).components().all(is_plain) && !name.starts_with('.');
        let path = Some(folder.join(name)).filter(|path| is_beside && !path.is_symlink())?;
        if !path.metadata().ok()?.is_file() {
            return None;
        }
        std::fs::read(path).ok().filter(|bytes| ImageFile::new(bytes).is_ok())
    }

    fn told(&mut self, program: &mut Program<Message>, told: Told) -> Result<(), UiError> {
        let answer = match &told {
            Told::WantFile { ask, name } => Some((*ask, self.picture(name))),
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
        if let Some((ask, bytes)) = answer {
            return ui.update_view(self.chase, |chase| {
                chase.answer(ask, bytes);
                paranoid_ui::Response::none()
            });
        }
        let line = match told {
            Told::Title(title) => {
                ui.set_title(title);
                return Ok(());
            }
            Told::Status(text) | Told::Notice(text) => text,
            Told::Link(link) => link.unwrap_or_default(),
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

fn start(program: &mut Program<Message>, forme: PathBuf, path: PathBuf) -> Result<Host, UiError> {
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
    let name = forme.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let forme = Forme { name, path: forme };
    Ok(Host { window, chase, status, forme, path, contents, _watch: watch })
}

fn main() -> ExitCode {
    let mut arguments = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(forme), Some(path)) = (arguments.next(), arguments.next()) else {
        #[expect(clippy::print_stderr, reason = "a program says how it is used")]
        {
            eprintln!("host FORME FILE");
        }
        return ExitCode::FAILURE;
    };
    let path = std::path::absolute(&path).unwrap_or(path);
    match run(Options::new("paranoid-ui-host"), |program| start(program, forme, path)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_lost) => ExitCode::FAILURE,
    }
}
