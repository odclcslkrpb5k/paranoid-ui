//! The table of the gallery: the planets, on two pages, sorted by a click on a heading.

use paranoid_ui::{
    Id, Pager, Paging, Size, SortKey, Table, TableCell, TableColumn, TableData, Ui, UiError,
};

use crate::Message;

/// Its number from the Sun, its name, its diameter in km, the hours of its day, its moons, and whether it has rings.
type Planet = (u64, &'static str, u32, f64, u32, bool);

/// NASA's planetary fact sheet, and the moons known in 2025.
const PLANETS: [Planet; 8] = [
    (1, "Mercury", 4_879, 4222.6, 0, false),
    (2, "Venus", 12_104, 2802.0, 0, false),
    (3, "Earth", 12_756, 24.0, 1, false),
    (4, "Mars", 6_792, 24.7, 2, false),
    (5, "Jupiter", 142_984, 9.9, 97, true),
    (6, "Saturn", 120_536, 10.7, 274, true),
    (7, "Uranus", 51_118, 17.2, 29, true),
    (8, "Neptune", 49_528, 16.1, 16, true),
];

/// The headings are to be seen with some rows.
const LEAST: Size = Size::new(0, 130);

pub(crate) struct Planets(Vec<Planet>);

impl TableData for Planets {
    fn rows(&self) -> usize {
        self.0.len()
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        let Some(&(number, name, diameter, day, moons, has_rings)) = self.0.get(row) else {
            return TableCell::default();
        };
        match column {
            0 => name.into(),
            1 => diameter.to_string().into(),
            2 => format!("{day:.1}").into(),
            3 => moons.to_string().into(),
            4 => TableCell::default().check(has_rings),
            _ => TableCell::new(format!("Number {number} from the Sun")).dim(),
        }
    }

    fn sort_key(&self, row: usize, column: usize) -> SortKey<'_> {
        let Some(&(number, name, diameter, day, moons, has_rings)) = self.0.get(row) else {
            return SortKey::Nothing;
        };
        match column {
            0 => SortKey::Text(name.into()),
            1 => SortKey::Integer(diameter.into()),
            2 => SortKey::Number(day),
            3 => SortKey::Integer(moons.into()),
            4 => SortKey::Integer(has_rings.into()),
            _ => SortKey::Integer(i64::try_from(number).unwrap_or(i64::MAX)),
        }
    }

    fn key(&self, row: usize) -> Option<u64> {
        self.0.get(row).map(|planet| planet.0)
    }

    fn find(&self, key: u64) -> Option<usize> {
        self.0.iter().position(|planet| planet.0 == key)
    }
}

/// What the user wants of the columns.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Wanted {
    /// Show or hide a column.
    Turn(usize),
    Page(Paging),
    /// Another page is shown, by the keyboard.
    Paged,
}

pub(crate) type PlanetTable = Table<Planets, Message>;

pub(crate) fn planets() -> (PlanetTable, Size) {
    let columns = vec![
        TableColumn::new("Planet").sorts(),
        TableColumn::new("Diameter, km").right().sorts(),
        TableColumn::new("Day, h").right().sorts(),
        TableColumn::new("Moons").right().sorts(),
        TableColumn::new("Rings").sorts(),
        TableColumn::new("Place").grows().sorts(),
    ];
    let table = Table::new(columns, Planets(PLANETS.to_vec()))
        .several()
        .pages_of(5)
        .on_page(|_| Message::Table(Wanted::Paged))
        .on_turn_column(|column| Message::Table(Wanted::Turn(column)));
    (table, LEAST)
}

pub(crate) fn change(
    ui: &mut Ui<Message>,
    (table, pager): (Id<PlanetTable>, Pager<Message>),
    wanted: Wanted,
) -> Result<(), UiError> {
    match wanted {
        Wanted::Turn(column) => ui.update_view(table, |table| table.turn_column(column)),
        Wanted::Page(what) => pager.turn(ui, table, what),
        Wanted::Paged => pager.follow(ui, table),
    }
}
