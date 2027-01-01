//! Every widget in every state, for looking at on a real screen, and an example of an application.

mod choices;
mod costs;
mod rows;
mod table;
mod text;
mod tree;

use std::collections::BTreeMap;
use std::process::{Command, ExitCode};

use paranoid_ui::{
    Accept, Action, App, Button, ChoiceQuery, Column, Dialog, DragEnd, Dropdown, Editor, Entry,
    FileAnswer, FileDialog, FileEvent, FileRequest, Got, Grid, HostNews, Icon, Id, Image,
    KeepAlive, Key, Label, Launch, LaunchToken, List, ListRow, Menu, MenuItem, Offer, Options,
    Pager, Panel, Program, Progress, Rect, Row, SheetEdit, Shuttle, Shuttling, Size, Split, Stills,
    TEXT, TabBar, TabId, Toggle, Tray, Ui, UiError, ViewAsked, Want, Window, WindowId, run,
    take_line,
};

use choices::{add_choices, answer};
use rows::Rows;
use table::{PlanetTable, Wanted, planets};
use text::Document;
use tree::{GalleryTree, add_tree};

/// Enough for a handful of rows.
const LIST_HEIGHT: i32 = 130;

#[derive(Clone, Debug)]
enum Message {
    Greet,
    NameChanged,
    Shown(bool),
    Allowed(bool),
    /// Open the list's menu at the pointer, or by this part of the list.
    ListMenu(Option<Rect>),
    CopyRow,
    PasteInto(Got),
    Paste,
    Said(&'static str),
    /// This was selected in the document.
    Selected(String),
    /// Something was dropped on this row of the list, or on a button.
    Dropped(String, Got),
    /// What was dragged from the list has ended.
    Dragged(DragEnd),
    CloseTab(TabId),
    Quit,
    NewWindow,
    /// For the popup window.
    Colours(Colours),
    /// The shuttle was moved, and its film strip wants these stills.
    Shuttle(Shuttling),
    Stills(Stills),
    Fullscreen,
    /// Numbers were typed or pasted.
    Costs(SheetEdit),
    /// Turn a page of the table, or a column of it on or off.
    Table(Wanted),
    /// Start this program once more, and then with the token for it.
    NewProcess,
    Start(LaunchToken),
    About,
    /// Ask for another name for the row, and take it.
    Rename,
    Renamed,
    /// Ask for files to open, or for a name to save under.
    Choose {
        save: bool,
    },
    Files(FileEvent),
    /// A gallery window is gone.
    Closed,
    /// Something was chosen in a drop-down list, or typed.
    Chosen(String),
    /// The list that is fetched wants more.
    Want(ChoiceQuery),
    /// The tree wants what is below this row.
    Below(u64),
    /// Another program wants a gallery in its window.
    Show(ViewAsked),
    /// A window with changes is to be closed, or the user has said whether it may be.
    AskToClose,
    MayClose(bool),
    /// A button that only closes its window.
    Nothing,
}

/// The widgets of one gallery window that are needed again.
#[derive(Clone, Copy)]
struct Handles {
    name: Id<Entry<Message>>,
    greet: Id<Button<Message>>,
    status: Id<Label>,
    details: Id<Panel>,
    list: Id<Rows>,
    tabs: Id<TabBar<Message>>,
    shuttle: Id<Shuttle<Message>>,
    table: (Id<PlanetTable>, Pager<Message>),
    fetched: Id<Dropdown<Message>>,
    tree: Id<GalleryTree>,
    costs: costs::Handles,
}

/// What happens to the popup window, which has colours to search in and choose from.
#[derive(Clone, Copy, Debug)]
enum Colours {
    Open,
    Typed,
    Step(isize),
    Chosen,
    Closed,
}

/// The popup window, its field and its list.
type Search = (WindowId, Id<Entry<Message>>, Id<List<Message>>);

/// Every gallery window, and the window to rename in while there is one.
#[derive(Default)]
struct Gallery {
    windows: BTreeMap<WindowId, Handles>,
    popup: Option<Search>,
    /// While it has an icon in the tray.
    keep: Option<KeepAlive>,
    /// The dialog that asks for files, and the window it is for.
    files: Option<(WindowId, FileDialog<Message>)>,
    renaming: Option<(WindowId, WindowId, Id<Entry<Message>>)>,
    /// The window that asks whether it may be closed.
    closing: Option<WindowId>,
}

impl Gallery {
    /// A window of its own, or one in that of the program that asked.
    fn open(
        &mut self,
        program: &mut Program<Message>,
        asked: Option<&ViewAsked>,
    ) -> Result<(), UiError> {
        let window = Window::new("Gallery").size(Size::new(460, 0)).on_closed(Message::Closed);
        // For the tests: a file of this name is one with changes.
        let is_unsaved = asked.is_some_and(|asked| asked.path.ends_with("unsaved"));
        let window = match asked {
            Some(asked) => window.in_host(asked),
            None => window,
        };
        let window = if is_unsaved { window.on_close(Message::AskToClose) } else { window };
        if let Some((id, handles)) = program.open(window, build)? {
            self.windows.insert(id, handles);
            program.tell_host(id, HostNews::Unsaved(is_unsaved));
        }
        Ok(())
    }

    /// Asks whether the changes of a window may be thrown away, and does what the user says.
    fn close(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: &Message,
    ) -> Result<(), UiError> {
        if let Message::MayClose(may) = message {
            if let Some(window) = self.closing.take() {
                if *may { program.allow_close(window) } else { program.keep_open(window) }
            }
            // The button at the top has closed nothing yet.
            if let Some(dialog) = from {
                program.close(dialog);
            }
            return Ok(());
        }
        let Some(id) = from else { return Ok(()) };
        self.closing = Some(id);
        let window = Window::new("Unsaved").follows(id).modal().on_close(Message::MayClose(false));
        let dialog = Dialog::new(window, "Unsaved", "Throw the changes away?");
        let dialog = dialog.button("Throw away", Message::MayClose(true));
        dialog.default_button("Keep", Message::MayClose(false)).open(program).map(drop)
    }

    fn ask_name(
        &mut self,
        program: &mut Program<Message>,
        parent: WindowId,
        row: &str,
    ) -> Result<(), UiError> {
        let window = Window::new("Rename").size(Size::new(320, 0)).follows(parent).modal().fixed();
        let opened = program.open(window, |ui| {
            let root = ui.root();
            let entry = ui.add(root, Entry::new().value(row))?;
            let buttons = ui.add(root, Row::new())?;
            ui.add_expanding(buttons, Label::default())?;
            ui.add(buttons, Button::new("Cancel", Message::Nothing).closes())?;
            let rename = ui.add(buttons, Button::new("Rename", Message::Renamed).closes())?;
            ui.set_default(rename)?;
            // All but the extension.
            ui.select(entry, 0..row.rfind('.').unwrap_or(row.len()))?;
            ui.focus(entry)?;
            Ok(entry)
        })?;
        self.renaming = opened.map(|(id, entry)| (id, parent, entry));
        Ok(())
    }

    fn choose(
        &mut self,
        program: &mut Program<Message>,
        parent: WindowId,
        save: bool,
    ) -> Result<(), UiError> {
        let dialog = request(save).follows(parent).start(program, Message::Files)?;
        self.files = dialog.map(|dialog| (parent, dialog));
        Ok(())
    }

    /// Something happened in the file dialog.
    fn chosen(&mut self, program: &mut Program<Message>, event: FileEvent) -> Result<(), UiError> {
        let Some((parent, dialog)) = &mut self.files else {
            return Ok(());
        };
        let said = match dialog.update(program, event)? {
            FileAnswer::Waiting => return Ok(()),
            FileAnswer::Cancelled => String::from("No file."),
            FileAnswer::Open(paths) => format!("To open: {paths:?}"),
            FileAnswer::Save { path, replaces } => {
                format!("To {}: {}", if replaces { "replace" } else { "make" }, path.display())
            }
        };
        if let (Some(ui), Some(handles)) = (program.window(*parent), self.windows.get(parent)) {
            ui.set_text(handles.status, &said)?;
        }
        self.files = None;
        Ok(())
    }

    fn renamed(&mut self, program: &mut Program<Message>) -> Result<(), UiError> {
        let Some((window, parent, entry)) = self.renaming.take() else {
            return Ok(());
        };
        let Some(ui) = program.window(window) else {
            return Ok(());
        };
        let name = format!("Renamed to {}.", ui.get(entry)?.text());
        if let (Some(ui), Some(handles)) = (program.window(parent), self.windows.get(&parent)) {
            ui.set_text(handles.status, &name)?;
        }
        Ok(())
    }
}

impl App for Gallery {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        // What concerns the whole program first.
        if matches!(message, Message::Quit) {
            program.quit();
            return Ok(());
        } else if let Message::Colours(what) = message {
            return self.search(program, what);
        } else if matches!(message, Message::NewProcess) {
            program.launch(Launch::new("Gallery").announced(), Message::Start);
            return Ok(());
        } else if let Message::Start(token) = message {
            start_another(token);
            return Ok(());
        } else if let Message::Files(event) = message {
            return self.chosen(program, event);
        } else if matches!(message, Message::NewWindow) {
            return self.open(program, None);
        } else if let Message::Show(asked) = &message {
            return self.open(program, Some(asked));
        } else if matches!(message, Message::AskToClose | Message::MayClose(_)) {
            return self.close(program, from, &message);
        } else if matches!(message, Message::Renamed) {
            return self.renamed(program);
        }
        let Some(id) = from else { return Ok(()) };
        let Some(&handles) = self.windows.get(&id) else { return Ok(()) };
        if matches!(message, Message::Closed) {
            self.windows.remove(&id);
        }
        let Some(ui) = program.window(id) else { return Ok(()) };
        let Handles { name, greet, status, details, list, tabs, .. } = handles;
        match message {
            Message::About => {
                let window = Window::new("About the Gallery").follows(id).modal();
                let text = "Every widget there is, for looking at on a real screen. This text is \
                            long enough to be broken into more than one line.";
                let dialog = Dialog::new(window, "Gallery", text);
                dialog.default_button("Close", Message::Nothing).open(program).map(drop)
            }
            Message::Rename => {
                let row = ui.view(list)?.selected().to_owned();
                self.ask_name(program, id, &row)
            }
            Message::Choose { save } => self.choose(program, id, save),
            Message::Greet => {
                let greeting = format!("Hello, {}.", ui.get(name)?.text());
                ui.set_text(status, &greeting)
            }
            Message::NameChanged => {
                let named = !ui.get(name)?.text().is_empty();
                ui.set_enabled(greet, named)
            }
            Message::Shown(shown) => ui.set_visible(details, shown),
            Message::Allowed(allowed) => ui.set_enabled(details, allowed),
            Message::ListMenu(None) => {
                ui.open_menu(list_menu());
                Ok(())
            }
            Message::ListMenu(part) => ui.open_menu_by(list, part, list_menu()),
            Message::CopyRow => {
                let row = ui.view(list)?.selected().to_owned();
                ui.copy(Offer::new().text(row));
                Ok(())
            }
            Message::Paste => {
                ui.paste(Want::text(), Message::PasteInto);
                Ok(())
            }
            Message::PasteInto(got) => {
                let text = got.text().unwrap_or_else(|| String::from("(nothing to paste)"));
                ui.set_text(status, text.lines().next().unwrap_or_default())
            }
            Message::Shuttle(_) | Message::Stills(_) | Message::Fullscreen => {
                film(ui, &handles, &message)
            }
            Message::Table(wanted) => table::change(ui, handles.table, wanted),
            Message::CloseTab(tab) => ui.remove_tab(tabs, tab),
            Message::Said(what) => ui.set_text(status, what),
            Message::Chosen(what) => ui.set_text(status, &what),
            Message::Want(query) => answer(ui, handles.fetched, &query),
            Message::Below(row) => tree::answer(ui, handles.tree, row),
            Message::Costs(edit) => costs::edited(ui, handles.costs, &edit),
            Message::Selected(text) => {
                ui.offer_selected_text(text);
                Ok(())
            }
            Message::Dropped(on, got) => dropped(ui, status, &on, &got),
            Message::Dragged(end) => ui.set_text(status, &format!("{end:?}")),
            // Dealt with above.
            Message::Quit
            | Message::NewProcess
            | Message::Colours(_)
            | Message::Start(_)
            | Message::Files(_)
            | Message::NewWindow
            | Message::Show(_)
            | Message::AskToClose
            | Message::MayClose(_)
            | Message::Renamed
            | Message::Closed
            | Message::Nothing => Ok(()),
        }
    }
}

/// What the popup window has to choose from.
const COLOURS: [&str; 9] =
    ["Amber", "Black", "Blue", "Brown", "Green", "Grey", "Red", "Slate", "White"];

impl Gallery {
    /// Opens the popup window, or does in it what its search field asks for.
    fn search(&mut self, program: &mut Program<Message>, what: Colours) -> Result<(), UiError> {
        if matches!(what, Colours::Open) {
            let window =
                Window::new("Colours").popup().on_closed(Message::Colours(Colours::Closed));
            let built = program.open(window, |ui| {
                let search =
                    Entry::new().hint("Search").on_change(|_| Message::Colours(Colours::Typed));
                let search =
                    ui.add(ui.root(), search.on_submit(Message::Colours(Colours::Chosen)))?;
                let list = List::new().driven().at_one_click().empty_text("No match");
                let list = list.on_activate(|_| Message::Colours(Colours::Chosen));
                let list = ui.add_view(ui.root(), list, Size::new(260, 130))?;
                ui.on_key(|key, _| {
                    let down = isize::from(key == Key::Down);
                    let step = down.saturating_sub(isize::from(key == Key::Up));
                    (step != 0).then_some(Message::Colours(Colours::Step(step)))
                });
                ui.focus(search)?;
                Ok((search, list))
            })?;
            self.popup = built.map(|(id, (search, list))| (id, search, list));
        }
        let Some((id, search, list)) = self.popup else {
            return Ok(());
        };
        if matches!(what, Colours::Chosen) {
            program.close(id);
        } else if matches!(what, Colours::Closed) {
            self.popup = None;
        }
        let Some(ui) = program.window(id) else {
            return Ok(());
        };
        if let Colours::Step(by) = what {
            return ui.update_view(list, |list| list.step(by));
        }
        let wanted = ui.get(search)?.text().to_lowercase();
        let found = COLOURS.iter().filter(|colour| colour.to_lowercase().contains(&wanted));
        let rows = found.map(|&colour| ListRow::new(colour).detail("a colour")).collect();
        ui.update_view(list, |list| list.set_rows(rows))
    }
}

/// The icon in the panel, with `--tray`: a click opens the popup window.
fn tray() -> Option<Tray<Message>> {
    let menu = Menu::new()
        .item(MenuItem::new("New Window", Message::NewWindow))
        .separator()
        .item(MenuItem::new("Quit", Message::Quit));
    let tray = Tray::new("Gallery", disc(48)?)
        .icon(disc(22)?)
        .tip("The gallery of Paranoid UI")
        .on_click(Message::Colours(Colours::Open))
        .menu(menu);
    Some(tray)
}

/// An amber disc on nothing.
fn disc(side: i32) -> Option<Image> {
    let far = |n: i32| n.saturating_mul(2).saturating_add(1).saturating_sub(side);
    let places = (0..side).flat_map(|y| (0..side).map(move |x| (far(x), far(y))));
    let pixels = places.map(|(x, y)| {
        let distance = x.saturating_mul(x).saturating_add(y.saturating_mul(y));
        if distance < side.saturating_mul(side) { [0xfe, 0xcb, 0x00, 0xff] } else { [0; 4] }
    });
    Image::new(Size::new(side, side), pixels.collect())
}

/// Starts this program again. A thread waits for it to end, or it would stay a zombie.
fn start_another(token: LaunchToken) {
    let started = std::thread::Builder::new().spawn(move || {
        let started = std::env::current_exe().and_then(|program| {
            let mut command = Command::new(program);
            token.give_to(&mut command);
            command.spawn()
        });
        match started {
            Ok(mut child) => drop(child.wait()),
            Err(_) => token.failed(),
        }
    });
    // Without a thread the token is dropped unused, and the desktop hears of that.
    drop(started);
}

fn request(save: bool) -> FileRequest {
    if save {
        FileRequest::save("Untitled.md")
    } else {
        FileRequest::open_several().only("Markdown files", &["md", "markdown"])
    }
}

fn list_menu() -> Menu<Message> {
    let sort = Menu::new()
        .item(MenuItem::new("Name", Message::Said("Sorted by name.")).radio(true))
        .item(MenuItem::new("Date Modified", Message::Said("Sorted by date.")).radio(false))
        .item(MenuItem::new("Size", Message::Said("Sorted by size.")).radio(false));
    Menu::new()
        .item(MenuItem::new("Copy", Message::CopyRow).shortcut("Ctrl+C"))
        .item(MenuItem::new("Paste", Message::Paste).shortcut("Ctrl+V"))
        .item(MenuItem::new("Open...", Message::Choose { save: false }).shortcut("Ctrl+O"))
        .item(MenuItem::new("Save As...", Message::Choose { save: true }).shortcut("Ctrl+S"))
        .item(MenuItem::new("Rename...", Message::Rename).shortcut("F2"))
        .separator()
        .item(MenuItem::submenu("Sort By", sort))
        .item(MenuItem::new("Hidden Files", Message::Said("Hidden files.")).check(true))
        .separator()
        .item(MenuItem::new("Move to Trash", Message::Nothing).shortcut("Delete").enabled(false))
        .item(MenuItem::new("New Window", Message::NewWindow))
        .item(MenuItem::new("New Process", Message::NewProcess))
        .item(MenuItem::new("Popup Window", Message::Colours(Colours::Open)))
        .item(MenuItem::new("About...", Message::About))
        .item(MenuItem::new("Quit", Message::Quit).shortcut("Ctrl+Q"))
        .on_dismiss(Message::Said("Nothing chosen."))
}

fn build(ui: &mut Ui<Message>) -> Result<Handles, UiError> {
    let root = ui.root();
    ui.on_key(|key, held| {
        if key == Key::F(11) {
            return Some(Message::Fullscreen);
        }
        let save = key == Key::Char('s');
        (held.ctrl && (save || key == Key::Char('o'))).then_some(Message::Choose { save })
    });

    let form = ui.add(root, Panel::titled("Entries"))?;
    let row = ui.add(form, Row::new())?;
    let label = ui.add(row, Label::new("Name").letter('n'))?;
    let name = Entry::new().value("Ada").on_change(|_| Message::NameChanged);
    let name = ui.add_expanding(row, name.on_submit(Message::Greet))?;
    ui.set_label_for(label, name)?;
    let row = ui.add(form, Row::new())?;
    ui.add(row, Label::new("Secret"))?;
    ui.add_expanding(row, Entry::new().value("hunter2").secret())?;
    let off = ui.add(form, Entry::new().value("A disabled entry"))?;
    ui.set_enabled(off, false)?;

    let row = ui.add(root, Row::new())?;
    let checks = ui.add_expanding(row, Panel::titled("Check boxes"))?;
    ui.add(
        checks,
        Toggle::check("Show the details").letter('d').on(true).on_change(Message::Shown),
    )?;
    ui.add(checks, Toggle::check("Allow the details").on(true).on_change(Message::Allowed))?;
    let off = ui.add(checks, Toggle::check("Disabled").on(true))?;
    ui.set_enabled(off, false)?;
    let radios = ui.add_expanding(row, Panel::titled("Radio buttons"))?;
    ui.add(radios, Toggle::radio("Compact").on(true))?;
    ui.add(radios, Toggle::radio("Icons"))?;
    let off = ui.add(radios, Toggle::radio("Disabled"))?;
    ui.set_enabled(off, false)?;

    let details = ui.add(root, Panel::titled("Details"))?;
    let row = ui.add(details, Row::new())?;
    let raised = ui.add_expanding(row, Panel::raised())?;
    ui.add(raised, Label::new("Raised"))?;
    let sunken = ui.add_expanding(row, Panel::sunken())?;
    ui.add(sunken, Label::new("Sunken").bold())?;
    ui.add(row, Toggle::button("Stays down").on(true))?;

    let names = (1..=1000).map(|n| match n {
        3 => String::from("\u{4e2d}\u{6587}, \u{440}\u{443}\u{441}\u{441}\u{43a}\u{438}\u{439}, \u{3b5}\u{3bb}\u{3bb}\u{3b7}\u{3bd}\u{3b9}\u{3ba}\u{3ac}"),
        5 => format!("A name far too long to show whole, so its middle goes {}.tar.gz", "and ".repeat(20)),
        _ => format!("Row {n} of a thousand"),
    });
    let bar = TabBar::new().on_close(Message::CloseTab).on_move(|_, _| Message::Said("Moved."));
    let tabs = ui.add(root, bar)?;
    let first = ui.add_tab(tabs, "A list")?;
    ui.set_tab_tip(tabs, first, "/home/someone/a-list")?;
    let page = ui.add_expanding(root, Column::new())?;
    ui.set_tab_page(tabs, first, page)?;
    let list = ui.add_view(page, Rows::new(names.collect()), Size::new(0, LIST_HEIGHT))?;
    let second = ui.add_tab(tabs, "Progress")?;
    let page = ui.add(root, Column::new())?;
    ui.set_tab_page(tabs, second, page)?;
    let some = ui.add(page, Progress::new())?;
    ui.set_progress(some, 2, 5)?;
    ui.add(page, Progress::busy())?;
    let row = ui.add(page, Row::new())?;
    let play = Button::new("", Message::Said("Nothing is played.")).icon(Icon::Play);
    let play = ui.add(row, play)?;
    ui.set_tip(play, "Play")?;
    let shuttle = Shuttle::new(DAY).steps(60, 3600).film_strip(Size::new(48, 27));
    let shuttle = shuttle.on_move(Message::Shuttle).on_stills(Message::Stills);
    let shuttle = ui.add_view(row, shuttle, Size::new(100, 0))?;
    let grid = ui.add(page, Grid::new(3))?;
    for (name, letter, most, unit) in
        [("Entries kept", 'e', 9999, "unpinned"), ("Size", 'z', 512, "MiB, at most")]
    {
        let label = ui.add(grid, Label::new(name).letter(letter))?;
        let number = Entry::new().number(&(1..=most)).value("100");
        let number = ui.add(grid, number.on_number(|_| Message::Said("Another number.")))?;
        ui.set_label_for(label, number)?;
        ui.add(grid, Label::new(unit).dim())?;
    }
    let notice = ui.add(page, Panel::notice())?;
    let row = ui.add(notice, Row::new())?;
    ui.add_expanding(row, Label::new("The folder changed on disk."))?;
    ui.add(row, Button::new("Reload", Message::Said("Reloaded.")))?;
    let third = ui.add_tab(tabs, "A tab with a title too long to show")?;
    let page = ui.add(root, Column::new())?;
    ui.set_tab_page(tabs, third, page)?;
    ui.add_view(page, Document::default(), Size::new(0, LIST_HEIGHT))?;
    let table = add_table(ui, tabs)?;
    let fetched = add_choices(ui, tabs)?;
    let tree = add_tree(ui, tabs)?;
    let costs = costs::add_costs(ui, tabs)?;
    add_editor(ui, tabs)?;
    let row = ui.add(root, Row::new())?;
    let status = ui.add_expanding(row, Label::new("Ready.").shortened(150).selectable())?;
    let off = ui.add(row, Button::new("Disabled", Message::Quit))?;
    ui.set_enabled(off, false)?;
    let greet = ui.add(row, Button::new("Greet", Message::Greet).letter('g'))?;
    let accept = Accept::first_of(&[TEXT]).actions(&[Action::Ask, Action::Copy]);
    ui.set_tip(greet, "Says hello to whoever is named above (Enter)")?;
    ui.accept_drops(greet, accept, |got| Message::Dropped(String::from("Greet"), got))?;
    ui.add(row, Button::new("Quit", Message::Quit))?;
    Ok(Handles { name, greet, status, details, list, tabs, shuttle, table, fetched, tree, costs })
}

fn add_editor(ui: &mut Ui<Message>, tabs: Id<TabBar<Message>>) -> Result<(), UiError> {
    let tab = ui.add_tab(tabs, "Notes")?;
    let page = ui.add(ui.root(), Column::new())?;
    ui.set_tab_page(tabs, tab, page)?;
    let notes = "Write here.\n\nA line that is too long for the window is broken where Unicode says that it may be, and what \
                 was typed can be undone.\n\u{5e9}\u{5dc}\u{5d5}\u{5dd} is Hebrew, and begins on the right.\n";
    ui.add_view(page, Editor::new().with_text(notes), Size::new(0, LIST_HEIGHT))?;
    Ok(())
}

fn add_table(
    ui: &mut Ui<Message>,
    tabs: Id<TabBar<Message>>,
) -> Result<(Id<PlanetTable>, Pager<Message>), UiError> {
    let tab = ui.add_tab(tabs, "A table")?;
    let page = ui.add(ui.root(), Column::new())?;
    ui.set_tab_page(tabs, tab, page)?;
    let (table, least) = planets();
    let panes = ui.add_split(page, Split::stacked().second(24))?;
    let table = ui.add_view(panes.first, table, least)?;
    ui.add(
        panes.second,
        Label::new("The bar above this can be dragged, or moved by its arrow keys."),
    )?;
    let pager = Pager::add(ui, page, |what| Message::Table(Wanted::Page(what)))?;
    pager.follow(ui, table)?;
    Ok((table, pager))
}

/// The seconds of a day, which the shuttle goes along.
const DAY: i64 = 86_400;

/// Asks what to do with something that was dropped.
fn dropped(ui: &mut Ui<Message>, status: Id<Label>, on: &str, got: &Got) -> Result<(), UiError> {
    let text = got.text().unwrap_or_else(|| String::from("nothing"));
    let what = format!("{} on {on}", text.lines().next().unwrap_or_default());
    ui.set_text(status, &what)?;
    let copy = MenuItem::new("Copy Here", Message::Said("Copied."));
    let cancel = MenuItem::new("Cancel", Message::Said("Cancelled."));
    ui.open_menu(Menu::new().item(copy).separator().item(cancel));
    Ok(())
}

/// What a player of films needs.
fn film(ui: &mut Ui<Message>, handles: &Handles, message: &Message) -> Result<(), UiError> {
    if let Message::Shuttle(what) = message {
        return ui.set_text(handles.status, &format!("{what:?}"));
    }
    let Message::Stills(Stills { size, times }) = message else {
        ui.set_fullscreen(!ui.is_fullscreen());
        return Ok(());
    };
    times.iter().try_for_each(|&time| {
        ui.update_view(handles.shuttle, |shuttle| shuttle.set_still(time, &sky(time, *size)))
    })
}

/// How bright the sky is at a time of the day: a still of a very slow film.
fn sky(time: i64, size: Size) -> Image {
    let from_noon = time.abs_diff(DAY / 2);
    let light = from_noon.saturating_mul(255).checked_div(43_200).unwrap_or(0);
    let light = 255_u8.saturating_sub(u8::try_from(light).unwrap_or(255));
    let area = size.w().saturating_mul(size.h());
    let pixels = vec![[light / 3, light / 2, light, 255]; usize::try_from(area).unwrap_or(0)];
    Image::new(size, pixels).unwrap_or_default()
}

fn main() -> ExitCode {
    // First of all, before there is a thread: what this program starts must not have it.
    let line = take_line().ok().flatten();
    let start = |program: &mut Program<Message>| {
        let mut gallery = Gallery::default();
        if let Some(line) = line {
            program.serve(line, Message::Show);
            return Ok(gallery);
        }
        gallery.open(program, None)?;
        if std::env::args().any(|arg| arg == "--tray") {
            // The icon is there without a window too.
            gallery.keep = Some(program.keep_alive());
            program.set_tray(tray())?;
        }
        Ok(gallery)
    };
    match run(Options::new("paranoid-ui-gallery"), start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            #[expect(clippy::print_stderr, reason = "a program says why it ends")]
            {
                eprintln!("paranoid-ui-gallery: {why}");
            }
            ExitCode::FAILURE
        }
    }
}
