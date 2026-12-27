# Wish list

Components that no application needs now, and that would make others possible (owner, 2026-12-27). Nothing here is
begun, promised or in an order. What an application needs goes into [the plan](plan.md) instead, and whatever is begun moves
there. An entry says what it is for, what it is made of, what is missing first, and what it is not.

## A spreadsheet, and tables

Rows and columns of cells. Many programs have such data to show: processes, files, mail, log lines, the result of a query.
Few of them are spreadsheets. So it is a set, each part of use without the next:

1. **`Table`, to read.** Columns with a heading, a width and a side to stand on. They are dragged wider, moved, hidden, and sorted by
   at a click. The heading stays when the rows scroll. Rows are selected, one or several, as in `List`. Cells are text, a number,
   a check mark or a small picture.
2. **`Sheet`, to select in.** The same with a cell where the keyboard is, ranges of cells, headings for rows as well, and rows and
   columns that stay while the rest scrolls. Copying gives text with tabs, and HTML, as spreadsheets take them.
3. **Editing.** Typing in a cell, Enter and Tab to go on, pasting a range, filling down. The application hears of each change and
   may refuse it.

**How it would be made**

- **The application keeps the data.** The component asks for the cells in sight, and for no others. A million rows cost what a
  screenful does. Cells that come from a disk or a thread may come late, as the stills of the `Shuttle` do.
- **Sorting is the application's,** too: the component says which heading was clicked, and shows the arrow. It knows neither
  numbers nor dates nor languages.
- **Columns do not measure all rows.** A width that fits is worked out from the rows in sight, or given.
- **Pasted text is a stranger's:** limits on its size, its rows and its columns.

**Missing first**

- A view scrolls in one direction. This needs both, with two scrollbars.
- An `Entry` cannot be put into a view. Editing needs one over a cell, which moves with it and has the clipboard and dead keys.
- A pointer in the shape for dragging a border, if there is none by then.

**What it is not:** formulas, files (CSV, XLSX), charts, and undo. Those belong to a spreadsheet application, or to crates of their own.
Merged cells and rows of different heights are left out until somebody needs them: each makes scrolling through a million rows
harder.

**To find out early:** the time for a frame of 2,000 cells that all change, as in fast scrolling. Each is a text to be cut to its width.
