//! The table of the gallery: the planets, sorted by a click on a heading.

use paranoid_ui::{Id, Response, Size, Table, TableCell, TableColumn, TableData, Ui, UiError};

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
    Sort(usize),
    Turn(usize),
}

pub(crate) type PlanetTable = Table<Planets, Message>;

pub(crate) fn planets() -> (PlanetTable, Size) {
    let columns = vec![
        TableColumn::new("Planet").sorts(),
        TableColumn::new("Diameter, km").right().sorts(),
        TableColumn::new("Day, h").right().sorts(),
        TableColumn::new("Moons").right().sorts(),
        TableColumn::new("Rings").sorts(),
        TableColumn::new("Place").grows(),
    ];
    let table = Table::new(columns, Planets(PLANETS.to_vec()))
        .several()
        .on_sort(|column| Message::Table(Wanted::Sort(column)))
        .on_turn_column(|column| Message::Table(Wanted::Turn(column)));
    (table, LEAST)
}

pub(crate) fn change(
    ui: &mut Ui<Message>,
    table: Id<PlanetTable>,
    wanted: Wanted,
) -> Result<(), UiError> {
    ui.update_view(table, |table| match wanted {
        Wanted::Turn(column) => table.turn_column(column),
        Wanted::Sort(column) => sort(table, column),
    })
}

/// By this column, and at the second click the other way round.
fn sort(table: &mut PlanetTable, column: usize) -> Response<Message> {
    let is_down = table.sorted() == Some((column, false));
    // What this has to say is all in what `change` says.
    let _arrow = table.sorted_by(Some((column, is_down)));
    table.change(|Planets(planets)| {
        planets.sort_by(|a, b| {
            let order = match column {
                0 => a.1.cmp(b.1),
                1 => a.2.cmp(&b.2),
                2 => a.3.total_cmp(&b.3),
                3 => a.4.cmp(&b.4),
                _ => a.5.cmp(&b.5),
            };
            if is_down { order.reverse() } else { order }
        });
    })
}
