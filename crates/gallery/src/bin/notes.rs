//! A small editor: how `Editor` and `paranoid-ui-document` go together. `notes FILE` opens the file, or a new
//! one of that name. Ctrl+S saves. Kill it with something unsaved, and it asks at the next start.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::thread;

use paranoid_ui::{
    App, Dialog, Editor, Family, Id, Key, Label, Options, Program, Proxy, Size, TextCopy, UiError,
    Version, Window, WindowId, run,
};
use paranoid_ui_document::{
    Document, Encoding, FileText, Found, Kept, Left, News, Over, ReadError, Recovery, RecoveryNews,
    SaveError, Saved, Watch, WithChanges, recovery_folder,
};

/// The most bytes of a file: what the editor takes.
const MOST: usize = 64 << 20;

type Failure = Box<dyn std::error::Error>;

#[derive(Clone)]
enum Message {
    Edited,
    Save,
    /// Though another program changed the file. The user was asked.
    SaveAnyway,
    /// The version of the editor's text that was written, or not.
    Saved(Version, Arc<Result<Saved, SaveError>>),
    /// Another program wrote the file.
    News(Arc<News>),
    /// Read what that one wrote, or go on with what is here.
    TakeTheirs(Arc<FileText>),
    KeepMine(Arc<FileText>),
    /// The save would write into the file: a recovery copy is to be there before.
    CopyFirst,
    Recovery(Arc<RecoveryNews>),
    Close,
    SaveAndClose,
    GiveUp,
    /// The dialog is closed, and nothing more.
    Nothing,
}

struct Notes {
    window: WindowId,
    editor: Id<Editor<Message>>,
    status: Id<Label>,
    document: Document,
    encoding: Encoding,
    /// What the next save replaces.
    over: Over,
    /// One save at a time, as each says what the next one replaces.
    is_saving: bool,
    closes_when_saved: bool,
    /// The recovery copy that a save waits for.
    saves_after: Option<u64>,
    /// The last copy could not be written yet, which stands below the text.
    lacks_copy: bool,
    recovery: Option<Recovery>,
    _watch: Option<Watch>,
}

impl Notes {
    fn say(&self, program: &mut Program<Message>, what: &str) -> Result<(), UiError> {
        program.window(self.window).map_or(Ok(()), |ui| ui.set_text(self.status, what))
    }

    fn is_changed(&self, program: &mut Program<Message>) -> Result<bool, UiError> {
        let Some(ui) = program.window(self.window) else { return Ok(false) };
        Ok(ui.view(self.editor)?.is_changed())
    }

    /// Saves on a thread. `is_safe`: a recovery copy of the text is on the disk, in case the file has to be written into.
    fn save(&mut self, program: &mut Program<Message>, is_safe: bool) -> Result<(), UiError> {
        let proxy = program.proxy();
        // Stays until the save is through, whatever becomes of the window.
        let keep = program.keep_alive();
        let Some(ui) = program.window(self.window) else { return Ok(()) };
        if self.is_saving && !is_safe {
            return Ok(());
        }
        self.is_saving = true;
        // It costs nothing here, however long the text is.
        let copy = ui.view(self.editor)?.shared().copy();
        let (document, encoding, over) = (self.document.clone(), self.encoding, self.over);
        let needs_copy = !is_safe && self.recovery.is_some();
        drop(thread::spawn(move || {
            let message = if needs_copy && matches!(document.in_place(), Ok(Some(_))) {
                Message::CopyFirst
            } else {
                let saved = document.save(&copy, encoding, over);
                Message::Saved(copy.version(), Arc::new(saved))
            };
            drop(proxy.send(message));
            drop(keep);
        }));
        Ok(())
    }

    fn saved(
        &mut self,
        program: &mut Program<Message>,
        version: Version,
        saved: &Result<Saved, SaveError>,
    ) -> Result<(), UiError> {
        self.is_saving = false;
        let closes = std::mem::take(&mut self.closes_when_saved);
        let saved = match saved {
            Ok(saved) => saved,
            Err(why @ (SaveError::Changed | SaveError::Exists)) => {
                let text = format!("Nothing was saved: {why}.");
                let dialog = Dialog::new(self.beside("Save"), "Save over it?", text)
                    .button("Save anyway", Message::SaveAnyway)
                    .default_button("Cancel", Message::Nothing);
                return dialog.open(program).map(drop);
            }
            Err(why) => return self.say(program, &format!("Not saved: {why}.")),
        };
        self.over = Over::Version(saved.version);
        if let Some(ui) = program.window(self.window) {
            ui.view(self.editor)?.saved(version);
        }
        // Typed while the thread was writing?
        let is_changed = self.is_changed(program)?;
        if let Some(recovery) = &self.recovery {
            if is_changed { recovery.changed() } else { recovery.clear() }
        }
        self.say(program, if is_changed { "Changed" } else { "Saved" })?;
        if closes && !is_changed {
            self.close(program);
        }
        Ok(())
    }

    fn close(&mut self, program: &mut Program<Message>) {
        // Nothing is left to protect.
        if let Some(Err(why)) = self.recovery.take().map(Recovery::finish) {
            complain(&why);
        }
        program.close(self.window);
    }

    fn beside(&self, title: &str) -> Window<Message> {
        Window::new(title).follows(self.window).modal()
    }

    fn take(&mut self, program: &mut Program<Message>, text: &FileText) -> Result<(), UiError> {
        self.encoding = text.encoding;
        self.over = Over::Version(text.version);
        if let Some(ui) = program.window(self.window) {
            // With its line ends, and as a step that can be undone. What is in sight stays.
            let shared = ui.view(self.editor)?.shared();
            shared.turn_into(&text.text, None);
            shared.saved(shared.version());
        }
        if let Some(recovery) = &self.recovery {
            recovery.clear();
        }
        self.say(program, "Read again, as another program changed it")
    }

    fn news(&mut self, program: &mut Program<Message>, news: &News) -> Result<(), UiError> {
        match news {
            News::Changed(text) if self.is_changed(program)? => {
                let text = Arc::new(text.clone());
                let what = "Another program changed the file, and here is something unsaved.";
                Dialog::new(self.beside("Changed"), "Which text?", what)
                    .button("Read the file", Message::TakeTheirs(Arc::clone(&text)))
                    .default_button("Keep mine", Message::KeepMine(text))
                    .open(program)
                    .map(drop)
            }
            News::Changed(text) => self.take(program, text),
            News::Gone => {
                self.over = Over::Nothing;
                self.say(program, "The file is gone; saving makes it again")
            }
            News::Unreadable(why) => self.say(program, &format!("The file was changed: {why}")),
        }
    }

    /// Has a copy made of what is not saved yet, and returns its number.
    fn keep(&self, program: &mut Program<Message>) -> Result<Option<u64>, UiError> {
        let (Some(recovery), Some(ui)) = (&self.recovery, program.window(self.window)) else {
            return Ok(None);
        };
        let editor = ui.view(self.editor)?;
        if editor.is_changed() {
            let copy = editor.shared().copy();
            let (path, encoding) = (self.document.path().to_owned(), self.encoding);
            let over = if let Over::Version(version) = self.over { Some(version) } else { None };
            let text = WithChanges { text: copy, since: TextCopy::changes_since };
            let make = move || Kept { path: Some(path), encoding, over, text };
            return Ok(Some(recovery.keep(make)));
        }
        Ok(None)
    }

    fn ask_to_close(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        if !self.is_changed(program)? {
            self.close(program);
            return Ok(());
        }
        Dialog::new(self.beside("Close"), "Save the changes?", "They are not in the file yet.")
            .button("Discard", Message::GiveUp)
            .button("Cancel", Message::Nothing)
            .default_button("Save", Message::SaveAndClose)
            .open(program)
            .map(drop)
    }
}

impl App for Notes {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        _from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Edited => {
                let is_changed = self.is_changed(program)?;
                if let Some(recovery) = &self.recovery {
                    if is_changed { recovery.changed() } else { recovery.clear() }
                }
                self.say(program, if is_changed { "Changed" } else { "Saved" })
            }
            Message::Save => self.save(program, false),
            Message::SaveAnyway => {
                self.over = Over::Whatever;
                self.save(program, false)
            }
            Message::Saved(version, saved) => self.saved(program, version, &saved),
            Message::News(news) => self.news(program, &news),
            Message::TakeTheirs(text) => self.take(program, &text),
            Message::KeepMine(text) => {
                self.over = Over::Version(text.version);
                Ok(())
            }
            Message::Recovery(news) => match &*news {
                RecoveryNews::Wanted => self.keep(program).map(drop),
                RecoveryNews::Written(number) if self.saves_after == Some(*number) => {
                    self.saves_after = None;
                    self.save(program, true)
                }
                RecoveryNews::Written(_) if self.lacks_copy => {
                    self.lacks_copy = false;
                    self.say(program, "Changed")
                }
                RecoveryNews::Written(_) => Ok(()),
                RecoveryNews::Failed(why) => {
                    // It is tried again by itself.
                    self.lacks_copy = true;
                    self.say(program, &format!("No recovery copy: {why}"))?;
                    // A save was asked for, and is worth more than the copy it waits for.
                    if self.saves_after.take().is_some() {
                        self.save(program, true)
                    } else {
                        Ok(())
                    }
                }
            },
            // The file has to be written into, and could be half of each text if the machine stopped.
            Message::CopyFirst => {
                // That there can be none is told only once.
                self.saves_after = if self.lacks_copy { None } else { self.keep(program)? };
                if self.saves_after.is_none() { self.save(program, true) } else { Ok(()) }
            }
            Message::Close => self.ask_to_close(program),
            Message::SaveAndClose => {
                self.closes_when_saved = true;
                self.save(program, false)
            }
            Message::GiveUp => {
                self.close(program);
                Ok(())
            }
            Message::Nothing => Ok(()),
        }
    }
}

/// What there is to show at the start.
struct Start {
    document: Document,
    text: Option<FileText>,
    /// What an earlier run of this program did not save of the same file.
    left: Option<Left>,
    folder: Option<PathBuf>,
}

fn read(path: &Path) -> Result<Start, Failure> {
    let path = std::path::absolute(path)?;
    let (document, text) = match Document::open(&path, MOST) {
        Ok((document, text)) => (document, Some(text)),
        Err(ReadError::Missing) => (Document::at(&path, MOST), None),
        Err(why) => return Err(why.into()),
    };
    let folder = recovery_folder("paranoid-ui-notes");
    let found = folder.as_deref().map(|folder| Found::look(folder, MOST)).transpose()?;
    let mut left = found.unwrap_or_default().left.into_iter();
    // The rest is dropped, which leaves it for whoever opens those files.
    let left = left.find(|left| left.kept.path.as_ref() == Some(&path));
    Ok(Start { document, text, left, folder })
}

fn open(program: &mut Program<Message>, start: Start) -> Result<Notes, Failure> {
    let Start { document, text, left, folder } = start;
    let on_recovery =
        |proxy: Proxy<Message>| move |news| drop(proxy.send(Message::Recovery(Arc::new(news))));
    let (kept, recovery) = match (left, folder) {
        (Some(left), _) => {
            let (kept, recovery) = left.resume(on_recovery(program.proxy()))?;
            (Some(kept), Some(recovery))
        }
        (None, Some(folder)) => (None, Some(Recovery::new(&folder, on_recovery(program.proxy()))?)),
        (None, None) => (None, None),
    };
    let mut over = text.as_ref().map_or(Over::Nothing, |text| Over::Version(text.version));
    let mut encoding = text.as_ref().map(|text| text.encoding).unwrap_or_default();
    let shown = text.map(|text| text.text).unwrap_or_default();
    let is_recovered = kept.is_some();
    let title = document.path().display().to_string();
    let window = Window::new(title).size(Size::new(700, 500)).on_close(Message::Close);
    let opened = program.open(window, |ui| {
        ui.on_key(|key, held| (held.ctrl && key == Key::Char('s')).then_some(Message::Save));
        let editor =
            Editor::new().family(Family::Mono).with_text(&shown).on_change(|| Message::Edited);
        let editor = ui.add_view(ui.root(), editor, Size::new(200, 100))?;
        let status = ui.add(ui.root(), Label::new("Saved"))?;
        ui.focus(editor)?;
        if let Some(kept) = &kept {
            // Over what is in the file, so that undoing leads back to that.
            ui.view(editor)?.shared().turn_into(&kept.text, None);
            ui.set_text(status, "This was not saved when the program stopped")?;
        }
        Ok((editor, status))
    })?;
    if let Some(kept) = kept {
        encoding = kept.encoding;
        // If the file has changed since, saving asks first.
        over = kept.over.map_or(over, Over::Version);
    }
    let (window, (editor, status)) = opened.ok_or(UiError::Gone)?;
    let proxy = program.proxy();
    // Without a watch, saving still notices.
    let watch = document.watch(move |news| drop(proxy.send(Message::News(Arc::new(news))))).ok();
    let notes = Notes {
        window,
        editor,
        status,
        document,
        encoding,
        over,
        is_saving: false,
        closes_when_saved: false,
        saves_after: None,
        lacks_copy: false,
        recovery,
        _watch: watch,
    };
    // What was kept may have come into the file all the same.
    if is_recovered
        && !notes.is_changed(program)?
        && let Some(recovery) = &notes.recovery
    {
        recovery.clear();
    }
    Ok(notes)
}

#[expect(clippy::print_stderr, reason = "a program says what went wrong")]
fn complain(why: &dyn std::fmt::Display) {
    eprintln!("notes: {why}");
}

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1) else {
        complain(&"which file?");
        return ExitCode::FAILURE;
    };
    let ran = read(Path::new(&path)).and_then(|start| {
        let mut failed = None;
        let ran = run(Options::new("paranoid-ui-notes"), |program| {
            open(program, start).map_err(|why| {
                failed = Some(why);
                UiError::Gone
            })
        });
        failed.map_or_else(|| ran.map_err(Failure::from), Err)
    });
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            complain(&why);
            ExitCode::FAILURE
        }
    }
}
