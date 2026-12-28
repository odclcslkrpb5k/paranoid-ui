# Wish list

Components that no application needs now, and that would make others possible (owner, 2026-12-27). Nothing here is
begun, promised or in an order. What an application needs goes into [the plan](plan.md) instead, and whatever is begun moves
there. An entry says what it is for, what it is made of, what is missing first, and what it is not.

## A spreadsheet

The table to read (`Table`, [view.md](view.md)) was the first part of this, and is there since 2026-12-27. What is left, each of use
without the next:

1. **`Sheet`, to select in.** The same with a cell where the keyboard is, ranges of cells, headings for rows as well, and rows and
   columns that stay while the rest scrolls. Copying gives text with tabs, and HTML, as spreadsheets take them.
2. **Editing.** Typing in a cell, Enter and Tab to go on, pasting a range, filling down. The application hears of each change and
   may refuse it. Pasted text is a stranger's: limits on its size, its rows and its columns.

**Missing first:** an `Entry` cannot be put into a view. Editing needs one over a cell, which moves with it and has the clipboard and
dead keys.

**What it is not:** formulas, files (CSV, XLSX), charts, and undo. Those belong to a spreadsheet application, or to crates of their own.
Merged cells and rows of different heights are left out until somebody needs them: each makes scrolling through a million rows
harder.

## Charts

Lines and bars, for what is measured: load, traffic, temperatures, sizes.

- **Made of:** a view with axes, round numbers at them, and one or several series. A line that grows at the right as time passes, where
  only what is new is drawn. What is under the pointer is told in numbers.
- **How:** the data is thinned to the pixels there are, keeping the highest and the lowest: a peak must not be lost.
- **Missing first:** slanted lines with smooth edges. A `Painter` fills rectangles and draws pictures and text.
- **What it is not:** a library for statistics. No pies, nothing in three dimensions.
