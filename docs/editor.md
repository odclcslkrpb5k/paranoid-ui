# The editor

`Editor` is a text of many lines that the user writes in: notes, mail, a commit message, settings, code. It is a `View`; the code is in
`crates/ui/src/editor.rs`, its tests in `crates/ui/tests/editor.rs`.

```rust,ignore
let notes = Editor::new().with_text(&text).on_change(|| Message::Edited);
let notes = ui.add_view(ui.root(), notes, Size::new(400, 300))?;
// To save:
std::fs::write(path, ui.view(notes)?.text())?;
ui.update_view(notes, |notes| { notes.saved(); Response::none() })?;
```

- **`on_change` does not bring the text,** which may be long. `text()` has it when it is needed, and `is_changed()` says whether there is
  anything to save. Undoing back to what was saved counts as saved.
- **For code:** `family(Family::Mono)`, `without_wrapping()`, `keeps_indent()`.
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

## Large texts

A text is kept in pieces of 8 KiB at most, and only what is in sight is laid out. To type in the middle of 11 MB takes as long as in an empty text.
Two things follow from that. The scrollbar goes by heights that are guessed until a line has been seen, and is a little off in a long text
of uneven lines. And a line of over 8 KiB is broken there even if lines are not broken otherwise.

It takes 64 MiB, or what `max_bytes` says. What goes over that is left out, with a beep.

## Not there yet

Finding and replacing, line numbers, colours for parts of the text, input methods, and dragging what is selected elsewhere.
