//! Drop-down lists of every kind.

use paranoid_ui::{
    Choice, ChoiceQuery, Column, Dropdown, Entry, Grid, Id, Label, Size, TabBar, Ui, UiError,
};

use crate::Message;

/// The least width of a control.
const WIDTH: i32 = 220;

/// So many are fetched at once, and there are so many.
const PAGE: usize = 40;
const ALL: usize = 100_000;

/// Enough of them that the list has to scroll.
const COUNTRIES: [&str; 26] = [
    "Austria",
    "Belgium",
    "Brazil",
    "Canada",
    "Chile",
    "Denmark",
    "Egypt",
    "Finland",
    "France",
    "Germany",
    "Greece",
    "Guinea",
    "Hungary",
    "Iceland",
    "India",
    "Ireland",
    "Italy",
    "Japan",
    "Kenya",
    "Mexico",
    "New Zealand",
    "Norway",
    "Papua New Guinea",
    "Peru",
    "Portugal",
    "Sweden",
];

/// The usual sizes of a font, of which any other will do too.
const SIZES: [&str; 11] = ["8", "9", "10", "11", "12", "14", "18", "24", "36", "48", "72"];

/// Says what was chosen in the list of this name.
fn said(name: &'static str) -> impl Fn(&[u64]) -> Message {
    move |keys| Message::Chosen(format!("{name}: {keys:?}"))
}

pub(crate) fn add_choices(
    ui: &mut Ui<Message>,
    tabs: Id<TabBar<Message>>,
) -> Result<Id<Dropdown<Message>>, UiError> {
    let tab = ui.add_tab(tabs, "Choices")?;
    let page = ui.add(ui.root(), Column::new())?;
    ui.set_tab_page(tabs, tab, page)?;
    let grid = ui.add(page, Grid::new(2))?;
    let size = Size::new(WIDTH, 0);
    let countries = || Choice::numbered(COUNTRIES);

    ui.add(grid, Label::new("One of a few"))?;
    let few = Choice::numbered(["Small", "Middle", "Large"]);
    ui.add_view(grid, Dropdown::new(few).choose(&[1]).on_change(said("Few")), size)?;

    ui.add(grid, Label::new("Or any other text"))?;
    let text = Entry::new().choices(Choice::numbered(SIZES)).value("11");
    ui.add(grid, text.on_change(|text| Message::Chosen(format!("Text: {text}"))))?;

    ui.add(grid, Label::new("To search in"))?;
    let search = Dropdown::new(countries()).searchable().hint("Any country");
    ui.add_view(grid, search.on_change(said("Country")), size)?;

    ui.add(grid, Label::new("Fetched when wanted"))?;
    let fetched = Dropdown::new(Vec::new()).searchable().hint("One of 100,000");
    let fetched = fetched.on_want(Message::Want).on_change(said("Fetched"));
    let fetched = ui.add_view(grid, fetched, size)?;

    ui.add(grid, Label::new("Several"))?;
    let several = Dropdown::new(countries()).several().searchable().choose(&[1, 9, 21]);
    ui.add_view(grid, several.hint("No country").on_change(said("Countries")), size)?;
    Ok(fetched)
}

/// Plays the server that has them all. A real one is asked on a thread.
pub(crate) fn answer(
    ui: &mut Ui<Message>,
    fetched: Id<Dropdown<Message>>,
    query: &ChoiceQuery,
) -> Result<(), UiError> {
    let all = (0..ALL).map(|n| (n, format!("Part {n:05}")));
    let mut found = all.filter(|(_, name)| name.contains(&*query.text)).skip(query.from);
    let page = found.by_ref().take(PAGE);
    let page = page.map(|(n, name)| Choice::new(u64::try_from(n).unwrap_or(0), name)).collect();
    let has_more = found.next().is_some();
    ui.update_view(fetched, |list| list.supply(query, page, has_more))
}
