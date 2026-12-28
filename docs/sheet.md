# The sheet

`Sheet` has cells to select and to type in: a list of prices, a time table, the values of a program. It is a `Table`'s sister. The application keeps the data
(`SheetData`, which is a `TableData` with three more questions that have answers already), and is asked for the cells in sight and no others. Its documentation
has an example.

**Which one?** A `Table` is for rows that are things: files, processes, mails. The user selects a row, sorts, and moves columns. A `Sheet` is for cells.

## Selecting

- **One cell has the keyboard,** in a frame, and there may be a range around it. With Ctrl there are several ranges, and with Shift a range grows. `cursor` and
  `selected` say which, and `on_select` when they are others.
- **The headings select all of a column or a row,** also when more come later, and the corner selects everything. `without_row_titles` leaves out those of the rows.
- **`keep_rows(1)` and `keep_columns(1)`** keep the first in sight while the rest scrolls. Where the window is too small for that, they scroll too, or nothing could be reached.
- Shift and Space select the row, Ctrl and Space the column, and Ctrl and A everything.
- Ctrl and an arrow go to where the cells with something in them end, and look no further than 100,000 cells for it.
- **Copying** gives text with tabs, as Excel and LibreOffice write it, and a table in HTML. Up to a million cells or 64 MiB; above that, and for several ranges, there is a beep.

## Editing

With `on_edit`, where `SheetData::can_edit` says so:

| Keys | What they do |
| --- | --- |
| Any letter | Type in the cell in place of what is there. The arrows then leave it |
| F2, a double click | Change the text that is there. The arrows go through it |
| Enter, Tab | Done, and down or to the right; with Shift back. Enter after some Tabs goes below where they began |
| Escape | Leave it as it was |
| Delete | Empty all that is selected |
| Ctrl+V | One text goes into all that is selected. A table goes in from the first cell on, and as often as the selected range has room for |
| Ctrl+D, Ctrl+R | Fill down or to the right with the first row or column |

- **The sheet changes nothing.** `on_edit` brings a `SheetEdit` with the cells and their texts. The application puts them into its data with `change`, or something else, or nothing. So
  it may refuse a text that is no number, and undo is its own to do.
- **All or nothing:** if one of the cells cannot be edited, or is not there, none is told of, and the user hears a beep.
- **`SheetData::text`** is what is edited and copied, and `cell` what is shown: "1234.5" and "1,234.50 EUR".
- Who turns to something else means what they have typed. Before a program saves, `finish` ends the typing, and its message comes first.
- What is pasted is a stranger's: at most a million cells and 64 MiB, and nothing unseen. A line end within a cell stays, for the application to do with it what it likes.
- An input method writes into cells as into any field.

Measured with some 1,700 cells in sight on 2560x1440, of a million rows and 200 columns (2026-12-28, a shared machine): 6 ms to draw all of them. Copying a million
cells takes 0.1 s, and filling them 0.2.

**Not there:** formulas, files, undo, merged cells, rows of different heights, moving cells with the mouse, and a handle to fill with.
