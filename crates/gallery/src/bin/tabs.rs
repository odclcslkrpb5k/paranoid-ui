//! Texts in tabs that go from window to window: drag a tab to another window's bar, or out of all, and it has a window of its own. Each text belongs to
//! the program, so what was typed, what can be undone and what is in sight go along. `tabs FILE...` opens files, to look at: nothing is saved.

use std::process::ExitCode;

use paranoid_ui::{
    App, Column, Editor, EditorPlace, EditorText, Family, Id, Options, Program, Size, TabBar,
    TabId, Ui, UiError, Window, WindowId, run,
};

#[derive(Clone, Copy, Debug)]
enum Message {
    /// The user has put it elsewhere in its bar, which is done.
    Moved,
    /// From another bar, before the tab with this number.
    Came(TabId, usize),
    Left(TabId),
    Close(TabId),
    Closed,
}

struct Page {
    tab: TabId,
    title: String,
    text: EditorText,
    column: Id<Column>,
    editor: Id<Editor<Message>>,
}

struct Tabbed {
    window: WindowId,
    bar: Id<TabBar<Message>>,
    pages: Vec<Page>,
}

/// What goes from window to window.
struct Moving {
    title: String,
    text: EditorText,
    place: Option<EditorPlace>,
}

impl Tabbed {
    /// Shows a text in a tab before the one of this number, and selects it.
    fn add(&mut self, ui: &mut Ui<Message>, at: usize, moving: Moving) -> Result<(), UiError> {
        let Moving { title, text, place } = moving;
        let tab = ui.insert_tab(self.bar, at, title.as_str())?;
        let column = ui.add_expanding(ui.root(), Column::new())?;
        let editor = Editor::showing(&text).family(Family::Mono).line_numbers();
        let editor = place.into_iter().fold(editor, Editor::at);
        let editor = ui.add_view(column, editor, Size::new(300, 200))?;
        ui.set_tab_page(self.bar, tab, column)?;
        ui.select_tab(self.bar, tab)?;
        ui.focus(editor)?;
        self.pages.push(Page { tab, title, text, column, editor });
        Ok(())
    }
}

struct Tabs {
    bars: Vec<Tabbed>,
}

impl Tabs {
    fn open(program: &mut Program<Message>, first: Moving) -> Result<Tabbed, UiError> {
        let window = Window::new(first.title.as_str()).size(Size::new(500, 400));
        let opened = program.open(window.on_closed(Message::Closed), |ui| {
            let bar = TabBar::new().on_close(Message::Close).on_move(|_, _| Message::Moved);
            let bar = bar.on_leave(Message::Left).on_arrive(Message::Came);
            ui.add(ui.root(), bar)
        })?;
        let (window, bar) = opened.ok_or(UiError::Gone)?;
        let mut new = Tabbed { window, bar, pages: Vec::new() };
        let ui = program.window(window).ok_or(UiError::Gone)?;
        new.add(ui, 0, first)?;
        Ok(new)
    }

    fn find(&self, tab: TabId) -> Option<(&Tabbed, &Page)> {
        let find = |bar: &Tabbed| bar.pages.iter().position(|page| page.tab == tab);
        let bar = self.bars.iter().find(|bar| find(bar).is_some())?;
        Some((bar, bar.pages.get(find(bar)?)?))
    }

    /// What a tab has, for another window. It stays until it is there.
    fn moving(&self, program: &mut Program<Message>, tab: TabId) -> Result<Moving, UiError> {
        let (bar, page) = self.find(tab).ok_or(UiError::Gone)?;
        let ui = program.window(bar.window).ok_or(UiError::Gone)?;
        let place = Some(ui.view(page.editor)?.place());
        Ok(Moving { title: page.title.clone(), text: page.text.clone(), place })
    }

    /// Takes a tab away, and its window with the last one.
    fn remove(&mut self, program: &mut Program<Message>, tab: TabId) -> Result<(), UiError> {
        let (bar, page) = self.find(tab).ok_or(UiError::Gone)?;
        let (window, id, column) = (bar.window, bar.bar, page.column);
        if let Some(ui) = program.window(window) {
            ui.remove_tab(id, tab)?;
            ui.remove(column)?;
        }
        for bar in &mut self.bars {
            bar.pages.retain(|page| page.tab != tab);
        }
        for bar in self.bars.extract_if(.., |bar| bar.pages.is_empty()) {
            program.close(bar.window);
        }
        Ok(())
    }
}

impl App for Tabs {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Moved => Ok(()),
            Message::Came(tab, at) => {
                let moving = self.moving(program, tab)?;
                let bar = self.bars.iter_mut().find(|bar| Some(bar.window) == from);
                if let Some((bar, ui)) = bar.zip(from.and_then(|from| program.window(from))) {
                    // First there, then gone.
                    bar.add(ui, at, moving)?;
                    let window = bar.window;
                    self.remove(program, tab)?;
                    program.raise(window);
                }
                Ok(())
            }
            Message::Left(tab) => {
                // One that is alone has a window of its own already.
                if self.find(tab).is_none_or(|(bar, _)| bar.pages.len() < 2) {
                    return Ok(());
                }
                let moving = self.moving(program, tab)?;
                self.bars.push(Self::open(program, moving)?);
                self.remove(program, tab)
            }
            Message::Close(tab) => self.remove(program, tab),
            Message::Closed => {
                self.bars.retain(|bar| Some(bar.window) != from);
                Ok(())
            }
        }
    }
}

fn start(program: &mut Program<Message>) -> Result<Tabs, UiError> {
    let files = std::env::args_os().skip(1).map(|path| {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        (path.to_string_lossy().into_owned(), EditorText::new(&text))
    });
    let mut texts: Vec<Moving> =
        files.map(|(title, text)| Moving { title, text, place: None }).collect();
    if texts.is_empty() {
        let new = |name: &str| Moving {
            title: name.to_owned(),
            text: EditorText::new(&format!("This is {name}.\n")),
            place: None,
        };
        texts = ["One", "Two", "Three"].map(new).into();
    }
    let mut texts = texts.into_iter();
    let mut bar = Tabs::open(program, texts.next().ok_or(UiError::Gone)?)?;
    let ui = program.window(bar.window).ok_or(UiError::Gone)?;
    for text in texts {
        bar.add(ui, usize::MAX, text)?;
    }
    Ok(Tabs { bars: vec![bar] })
}

fn main() -> ExitCode {
    match run(Options::new("paranoid-ui-tabs"), start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_lost) => ExitCode::FAILURE,
    }
}
