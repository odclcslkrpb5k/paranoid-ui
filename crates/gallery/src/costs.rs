//! What half a year costs: a sheet to type in, and bars that follow.

use paranoid_ui::{
    Chart, Id, Row, Series, Sheet, SheetData, SheetEdit, Size, TabBar, TableCell, TableColumn,
    TableData, Ui, UiError,
};

use crate::{LIST_HEIGHT, Message};

/// What is paid for.
const KINDS: [&str; 3] = ["Rent", "Power", "Books"];

/// Each month with that, in some currency.
const MONTHS: [(&str, [i64; 3]); 6] = [
    ("January", [840, 160, 35]),
    ("February", [840, 152, 80]),
    ("March", [840, 121, 0]),
    ("April", [870, 88, 45]),
    ("May", [870, 70, 210]),
    ("June", [870, 64, 20]),
];

/// Bars above this would leave no room for the others.
const MOST: i64 = 1_000_000;

pub(crate) struct Costs(Vec<(&'static str, [Option<i64>; 3])>);

impl Costs {
    fn series(&self) -> Vec<Series> {
        let series = KINDS.iter().enumerate().map(|(at, kind)| {
            let cost = |costs: &[Option<i64>; 3]| costs.get(at).copied().flatten();
            let values = self.0.iter().map(|(_, costs)| {
                let cost = cost(costs).and_then(|cost| i32::try_from(cost).ok());
                cost.map_or(f64::NAN, f64::from)
            });
            Series::new(*kind).values(values)
        });
        series.collect()
    }

    fn cost(&self, row: usize, column: usize) -> Option<i64> {
        self.0.get(row)?.1.get(column.checked_sub(1)?).copied().flatten()
    }
}

impl TableData for Costs {
    fn rows(&self) -> usize {
        self.0.len()
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        if column == 0 {
            return self.0.get(row).map_or_else(TableCell::default, |month| month.0.into());
        }
        self.cost(row, column).map_or_else(TableCell::default, |cost| cost.to_string().into())
    }
}

impl SheetData for Costs {
    fn can_edit(&self, _row: usize, column: usize) -> bool {
        column > 0
    }
}

pub(crate) type Handles = (Id<Sheet<Costs, Message>>, Id<Chart<Message>>);

pub(crate) fn add_costs(
    ui: &mut Ui<Message>,
    tabs: Id<TabBar<Message>>,
) -> Result<Handles, UiError> {
    let tab = ui.add_tab(tabs, "Costs")?;
    let page = ui.add(ui.root(), Row::new())?;
    ui.set_tab_page(tabs, tab, page)?;
    let costs = Costs(MONTHS.map(|(month, costs)| (month, costs.map(Some))).into());
    let chart = Chart::bars(MONTHS.map(|month| month.0), costs.series());
    let mut columns = vec![TableColumn::new("Month")];
    columns.extend(KINDS.map(|kind| TableColumn::new(kind).right().width(60)));
    let sheet = Sheet::new(columns, costs).keep_columns(1).on_edit(Message::Costs);
    let sheet = ui.add_view(page, sheet, Size::new(200, LIST_HEIGHT))?;
    Ok((sheet, ui.add_view(page, chart, Size::new(180, LIST_HEIGHT))?))
}

/// Takes over what is a whole number, or nothing. Anything else stays as it was, with a beep.
pub(crate) fn edited(
    ui: &mut Ui<Message>,
    (sheet, chart): Handles,
    edit: &SheetEdit,
) -> Result<(), UiError> {
    let mut is_wrong = false;
    ui.update_view(sheet, |sheet| {
        let response = sheet.change(|costs| {
            edit.each(|row, column, text| {
                let text = text.trim();
                let cost = text.parse().ok().filter(|cost| (0..=MOST).contains(cost));
                if cost.is_none() && !text.is_empty() {
                    is_wrong = true;
                    return;
                }
                let month =
                    costs.0.get_mut(row).and_then(|month| month.1.get_mut(column.checked_sub(1)?));
                if let Some(cell) = month {
                    *cell = cost;
                }
            });
        });
        if is_wrong { response.bell() } else { response }
    })?;
    let series = ui.view(sheet)?.data().series();
    ui.update_view(chart, |chart| chart.set_series(series))
}
