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

## An editor for text of many lines

An `Entry` has one line. Notes, mail, commit messages, settings files and code need more: this is the largest gap in the toolkit.

- **Made of:** a view that wraps or scrolls sideways, a caret, selection by mouse and keys, the clipboard, dead keys, and undo by the
  steps that people think in. Then line numbers, finding and replacing, and colours that the application gives to parts of
  the text, for code.
- **How:** in pieces, so that a letter typed in the middle of 10 MB costs what it does in an empty text. Only the lines in sight are
  laid out. The mixed styles, wrapping and selection of `RichText` are there already, for reading.
- **Missing first:** scrolling in two directions, unless it wraps. Input methods, as Chinese and Japanese need, are missing in an
  `Entry` too, and are missed more here.
- **What it is not:** a word processor, or an editor for programmers with all that is expected of one. It knows no languages.

## A tree

Rows that open to show more rows: folders, an outline, the parts of a message, groups of settings.

- **Made of:** `List` with depth, a sign to open and close, and Left and Right on the keyboard. With the columns of `Table` it is the
  usual view of processes or of files with their sizes, so the two should share their rows.
- **How:** the application gives the rows below one when it is opened, late if need be. Opening one with 100,000 below stays fast.
- **Missing first:** nothing. If `Table` is built before, it is made with this in mind.

## A split pane

Two areas with a border between them that is dragged: a list and what it shows, folders and files.

- **Made of:** a container for two, a bar with a bevel to take hold of, and a least size for each side. The keyboard moves it as well.
  The application is told where it was left, to keep that.
- **Missing first:** pointers in the shape for dragging a border, which `Table` wants too.

## A drop-down list

One of many, in the room of a button: a font, a country, a printer.

- **Made of:** a button that shows the choice, and a `List` in a popup below it. Typing goes to what starts so. A second kind has an
  `Entry` in place of the button, for what is not in the list.
- **How:** menus can be that popup for a few choices today. Hundreds need a list with a scrollbar in it.
- **Missing first:** a popup that holds a view. Menus draw themselves, and a popup window is one of its own at the pointer.

## Charts

Lines and bars, for what is measured: load, traffic, temperatures, sizes.

- **Made of:** a view with axes, round numbers at them, and one or several series. A line that grows at the right as time passes, where
  only what is new is drawn. What is under the pointer is told in numbers.
- **How:** the data is thinned to the pixels there are, keeping the highest and the lowest: a peak must not be lost.
- **Missing first:** slanted lines with smooth edges. A `Painter` fills rectangles and draws pictures and text.
- **What it is not:** a library for statistics. No pies, nothing in three dimensions.
