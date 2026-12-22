//! Every widget in every state, for looking at on a real screen, and an example of an application.

mod list;

use std::process::ExitCode;

use paranoid_ui::{
    App, Button, Entry, Got, Id, Label, Menu, MenuItem, Offer, Options, Panel, Rect, Row, Size,
    Toggle, Ui, UiError, Want, run,
};

use list::List;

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
    Quit,
}

struct Gallery {
    name: Id<Entry<Message>>,
    greet: Id<Button<Message>>,
    status: Id<Label>,
    details: Id<Panel>,
    list: Id<List>,
}

impl App for Gallery {
    type Message = Message;

    fn update(&mut self, ui: &mut Ui<Message>, message: Message) -> Result<(), UiError> {
        match message {
            Message::Greet => {
                let greeting = format!("Hello, {}.", ui.get(self.name)?.text());
                ui.set_text(self.status, &greeting)
            }
            Message::NameChanged => {
                let named = !ui.get(self.name)?.text().is_empty();
                ui.set_enabled(self.greet, named)
            }
            Message::Shown(shown) => ui.set_visible(self.details, shown),
            Message::Allowed(allowed) => ui.set_enabled(self.details, allowed),
            Message::ListMenu(None) => {
                ui.open_menu(list_menu());
                Ok(())
            }
            Message::ListMenu(part) => ui.open_menu_by(self.list, part, list_menu()),
            Message::CopyRow => {
                let row = ui.view(self.list)?.selected().to_owned();
                ui.copy(Offer::new().text(row));
                Ok(())
            }
            Message::Paste => {
                ui.paste(Want::text(), Message::PasteInto);
                Ok(())
            }
            Message::PasteInto(got) => {
                let text = got.text().unwrap_or_else(|| String::from("(nothing to paste)"));
                ui.set_text(self.status, text.lines().next().unwrap_or_default())
            }
            Message::Said(what) => ui.set_text(self.status, what),
            Message::Quit => {
                ui.quit();
                Ok(())
            }
        }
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
        .item(MenuItem::new("Rename...", Message::Quit).shortcut("F2").enabled(false))
        .separator()
        .item(MenuItem::submenu("Sort By", sort))
        .item(MenuItem::new("Hidden Files", Message::Said("Hidden files.")).check(true))
        .separator()
        .item(MenuItem::new("Quit", Message::Quit).shortcut("Ctrl+Q"))
        .on_dismiss(Message::Said("Nothing chosen."))
}

fn build(ui: &mut Ui<Message>) -> Result<Gallery, UiError> {
    let root = ui.root();

    let form = ui.add(root, Panel::titled("Entries"))?;
    let row = ui.add(form, Row::new())?;
    ui.add(row, Label::new("Name"))?;
    let name = Entry::new().value("Ada").on_change(|_| Message::NameChanged);
    let name = ui.add_expanding(row, name.on_submit(Message::Greet))?;
    let row = ui.add(form, Row::new())?;
    ui.add(row, Label::new("Secret"))?;
    ui.add_expanding(row, Entry::new().value("hunter2").secret())?;
    let off = ui.add(form, Entry::new().value("A disabled entry"))?;
    ui.set_enabled(off, false)?;

    let row = ui.add(root, Row::new())?;
    let checks = ui.add_expanding(row, Panel::titled("Check boxes"))?;
    ui.add(checks, Toggle::check("Show the details").on(true).on_change(Message::Shown))?;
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
    let list = ui.add_view(root, List::new(names.collect()), Size::new(0, LIST_HEIGHT))?;
    let row = ui.add(root, Row::new())?;
    let status = ui.add_expanding(row, Label::new("Ready."))?;
    let off = ui.add(row, Button::new("Disabled", Message::Quit))?;
    ui.set_enabled(off, false)?;
    let greet = ui.add(row, Button::new("Greet", Message::Greet))?;
    ui.add(row, Button::new("Quit", Message::Quit))?;
    Ok(Gallery { name, greet, status, details, list })
}

fn main() -> ExitCode {
    let mut options = Options::new("Gallery", "paranoid-ui-gallery");
    options.size = Size::new(460, 0);
    match run(options, |ui, _proxy| build(ui)) {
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
