# The editor

`Editor` is a text of many lines that the user writes in: notes, mail, a commit message, settings, code. It is a `View`; the code is in
`crates/ui/src/editor.rs`, its tests in `crates/ui/tests/editor.rs`.

```rust,ignore
let notes = Editor::new().with_text(&text).on_change(|| Message::Edited);
let notes = ui.add_view(ui.root(), notes, Size::new(400, 300))?;
// To save, on a thread or not:
let (version, text) = (ui.view(notes)?.version(), ui.view(notes)?.text());
std::fs::write(path, text)?;
ui.update_view(notes, |notes| { notes.saved(version); Response::none() })?;
```

- **`on_change` does not bring the text,** which may be long. `text()` has it when it is needed, and `is_changed()` says whether there is
  anything to save. Undoing back to what was saved counts as saved.
- **`saved` wants the version** that was written. What the user typed while a thread was writing is not saved then, and `is_changed()` says so.
- **For code:** `family(Family::Mono)`, `without_wrapping()`, `keeps_indent()`, `line_numbers()`.
- **`style`** says what the parts of a line look like, with the marks of `RichText`: colours, bold, a colour behind. It is told the text of the line
  and its number. For what goes over several lines, such as a comment, keep a table by line, made on a thread if need be, and call
  `restyle` when it is another.
- **In a form:** `tab_leaves()`. Without it Tab types one, and Ctrl and Tab goes to the next widget.
- **`read_only()`** is for text to be read and copied. The application can change it all the same.
- **Places are bytes** of the text, with one for the end of each line, whatever it is in the file. `select`, `replace`, `selection` and `part` go
  by them, and move an end to the start of the character it is in. What `replace` does can be undone.
- **`on_move`** and `line_and_column()` are for a status bar.

## What it does by itself

- **Undo** goes by what people think of as a step: a word typed, a run of characters deleted, a paste. Ctrl+Z, and Ctrl+Shift+Z or Ctrl+Y. It
  keeps 16 MiB of what was typed and deleted, then forgets the oldest.
- **The mouse** selects letters, words with a double click and lines with a triple one, and scrolls when held beyond the edge. The middle button
  pastes what was last selected anywhere. The right one has a menu.
- **Up and Down** keep to the place across, over short lines. Home and End are those of the line that is seen.
- **All scripts** are written as they are read ([text.md](text.md)), in one text side by side.
- **Line ends:** a file whose lines all end in `\r\n` is given back so. If only some do, those characters stay where they are, unseen.
- **What is pasted** loses control characters, which nobody would see. What the application sets keeps them.

## Finding

`FindBar::add(ui, column, Message::Find)` adds a bar with all of it: what to look for, on and back, capitals, whole words, how many there
are, and what to put in its place. Give its messages to `bar.act(ui, editor, what)`. The application has the shortcuts: `bar.open` for
Ctrl+F, which looks for what is selected, and `bar.close` for Escape. What was found is lit wherever it is in sight.

Without the bar: `look_for`, `find_next`, `replace_found`, `replace_all` and `found`.

- **A match is in one line.** After the last comes the first.
- **An `e` is not found in one with an accent on it,** and no half of any other character.
- **All at once** is one step to undo. If the text would get too long, nothing is replaced.

## For a view that follows it

A page made of the text beside it, say.

- **`take_edits`** gives each change since the last time: bytes, and what is in their place now, one after the other. Ask at `on_change`; it
  needs `keeps_edits()`. Each change counts one, `from` and `to` say which text the changes are for and which they make. `None` instead of
  changes means: read all of it again. That is so the first time, after `set_text`, and if over 1 MiB or 10,000 changes came between.
- **`in_sight`** says which lines are seen, from a place in the first to a place in the last. A `LinePoint` is a line and how much of its height
  is above: 12.5 is the middle of line 12, however often that is broken. At the start it is exactly line 0 and 0.0, and at the end exactly
  the last line and 1.0.
- **`on_sight`** tells when that changed by something the user did: the wheel, the scrollbar, the caret, typing, finding, undoing.
- **`scroll_to_line`** brings such a place to the top. That is the application's doing, and so `on_sight` is silent: two views can follow each other,
  and neither answers the other for ever.

## Large texts

A text is kept in pieces of 8 KiB at most, and only what is in sight is laid out. To type in the middle of 11 MB takes as long as in an empty text.
Two things follow from that. The scrollbar, and the end of a long line in `in_sight`, go by heights that are guessed until a line has been seen, and are a little off in a long text
of uneven lines. And a line of over 8 KiB is broken there even if lines are not broken otherwise.

It takes 64 MiB, or what `max_bytes` says. What goes over that is left out, with a beep.

## Files

Reading, saving, what other programs write and a recovery file are in a crate of their own: [document.md](document.md).

## Not there yet

Dragging what is selected elsewhere.
