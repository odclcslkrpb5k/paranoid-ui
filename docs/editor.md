# The editor

`Editor` is a text of many lines that the user writes in: notes, mail, a commit message, settings, code. It is a `View`; the code is in
`crates/ui/src/editor.rs`, its tests in `crates/ui/tests/editor.rs`.

```rust,ignore
let notes = Editor::new().with_text(&text).on_change(|| Message::Edited);
let notes = ui.add_view(ui.root(), notes, Size::new(400, 300))?;
// To save, on a thread or not:
let copy = ui.view(notes)?.shared().copy();
copy.write_to(File::create(path)?)?;
ui.view(notes)?.saved(copy.version());
```

- **`on_change` does not bring the text,** which may be long. `text()` has it when it is needed, and `is_changed()` says whether there is
  anything to save. Undoing back to what was saved counts as saved.
- **`saved` wants the version** that was written. What the user typed while a thread was writing is not saved then, and `is_changed()` says so.
- **For code:** `family(Family::Mono)`, `without_wrapping()`, `keeps_indent()`, `line_numbers()`.
- **`style`** says what the parts of a line look like, with the marks of `RichText`: colours, bold, a colour behind. It is told the text of the line
  and its number. For what goes over several lines, such as a comment, keep a table by line, made on a thread if need be, and call
  `restyle` when it is another.
- **Tab in code:** `indents_with(Indent::Spaces(4))`, or `Indent::Tab`, which `set_indent` changes while it is shown. Tab goes to the next stop. With several lines selected it puts them in by
  one step, and Shift and Tab takes them out, or the line of the caret: one step to undo, and the lines stay selected. Lines with nothing in them stay so. Backspace among the spaces that a line begins with goes back a stop.
  Without `indents_with` Tab types a tab, and Shift and Tab goes to the widget before; with it, Ctrl, Shift and Tab does.
- **`tab_width(letters)`** and `set_tab_width` say how wide a tab is shown: 8 letters otherwise.
- **In a form:** `tab_leaves()`. Without it Tab types one, and Ctrl and Tab goes to the next widget.
- **`read_only()`** is for text to be read and copied. The application can change it all the same.
- **Places are bytes** of the text, with one for the end of each line, whatever it is in the file. `LineEnds::read` gives a text so. `select`, `replace`, `selection` and `part` go
  by them, and move an end to the start of the character it is in. What `replace` does can be undone.
- **`on_move`** and `line_and_column()` are for a status bar. `EditorText` and `TextCopy` have it for any byte. It is quick in a line of any length: 0.03 ms in the middle of 100 MB
  without a line end (2026-12-30).
- **How it looks can change while it is shown:** `set_text_size`, `set_wrapping`, `set_line_numbers`. The first line in sight stays there, and the caret in sight if it was.

## The text belongs to the application

An `EditorText` is the text, how its lines end, and what can be undone. It is in no window, so no window can take it along. `Editor::new` makes one by itself, and `shared()` has
it. A program with windows and tabs makes them, and the editors show them:

```rust,ignore
let text = EditorText::from_copy(copy);         // `TextCopy::new(&read)` was made on the thread that read the file.
let editor = Editor::showing(&text);
```

- **Several editors may show one text,** in one window or in several. What is typed in one is seen in the others at the next frame, without a word from the application. Each has its own
  carets, selections and place, which stay where they are in the text. The history is the text's.
- **To move a tab to another window,** make an editor of the same text there, `Editor::showing(&text).at(old.place())`, and remove the old one when it is there. Nothing is read or
  copied.
- **`copy()`** is the text as it is now, for a thread: to be saved, searched or compared. It takes no time, whatever the length, and stays as it is while the user goes on typing. It
  has its `version()`, for `saved`, and its `number()`, for `edits_since`.
- **`changes_since(&earlier)`** says what to do to an earlier copy to have this one, in bytes of a file. It costs what was changed, and nothing for the rest. For the recovery file: [document.md](document.md).
- **`change(edits, ends, mark)`** is for what another program wrote: any number of places as one step to undo, and how the lines end now. Carets, selections and what is in sight stay at
  their text. `turn_into(text, mark)` does it for a whole new text, with one place from the first difference to the last. The text is then the other one, byte for byte.
- **`undone()`** has the mark of the step that was taken back last, so that a program can say: this takes back what another program wrote.
- **`edits_since(number)`** has the changes since then, for any number of followers.

A clone of an `EditorText` is the same text, and it stays on the thread of the windows.

## Several carets

`many_carets()` lets the user make them. Each types, deletes, moves and selects for itself.

| | |
|---|---|
| Ctrl and a click, or a drag | another caret, another selection |
| the middle button dragged, or the right one with Shift | a column |
| Alt, Shift and Up or Down | another above each, or below |
| Escape | the last one made |

- **`selections()`** has all of them in the order of the text, and `select_many(&all)` sets them: for "the next that is the same", or a caret for each line. The last of those given is the one that is brought in
  sight, and that `selection` and an input method go by. `on_move` tells when they are others.
- **What each does is worked out on the text before the key,** and all of it is one step to undo, with one entry for each place in `edits_since`. Undo goes by words as with one, and brings the carets back.
- **What lies over each other becomes one.** Two selections that only touch stay two. The last made says which way it goes; without it, back only if all of them do.
- **Copying from several and pasting into as many** gives each its own, and so does a text of as many lines from another program. Otherwise each gets all. One that has nothing selected copies its line.
- **A column** leaves out lines that do not go so far, unless none does.
- **Tab** goes to the next stop at each, or puts all lines in as soon as one selection goes over several.
- **Too much for one is too much for all:** then nothing is typed.
- **At most `MOST_CARETS`,** 10,000. Of more, the last are kept: ask before, if that matters.
- **What the middle button pastes** comes when it is let go, as it may become a drag.

In 11 MB of code, without a display, 1000x800 (2026-12-31, a shared cloud machine), with layout and paint:

| Carets | A letter | Undo | Right | Down |
| --- | --- | --- | --- | --- |
| 1 | 0.04 ms | 0.05 ms | 0.02 ms | 0.02 ms |
| 100 | 1.7 ms | 1.7 ms | 1.0 ms | 1.3 ms |
| 10,000 | 21 ms | 20 ms | 5 ms | 82 ms |

Up and Down have to lay out the line that each caret goes to.

## Marks beside the lines

For what has changed since the last commit, say. `with_marks(message)` makes room for them between the numbers and the text, and for where they are in all of the text at the right.

```rust,ignore
let copy = text.copy();                       // To a thread, which works out the marks of this very text.
ui.update_view(editor, |editor| editor.set_marks(&copy, marks))?;
```

- **A `LineMark`** has some lines, a colour and whether it is hollow. A range without lines is a wedge between two. The shapes tell too, so colour need not be the only sign.
- **They belong to the copy that they were made for.** What was typed meanwhile moves them to where their lines are now, and so does what is typed later, until the next come.
- **All at once, at each key if need be.** The same ones again draw nothing. A letter typed takes 0.07 ms without marks and 0.17 with 5,000, and drawing all of the view 0.9 and 1.4 ms (2026-12-30,
  1000x800, without a display, a shared cloud machine).
- **A press on one** sends the message with its number in the list. What it does is the application's: `select`, or `scroll_to_line`.
- **At the right** a mark is as far down as its lines are by their number. In a text where some parts have far longer lines than others that is not quite where the scrollbar's shuttle is.

## A block between two lines

For what was there before, say, with buttons to put it back. It is no part of the text: the caret goes past it, nothing finds what it says, and no edit has it.

```rust,ignore
let block = TextBlock::new(line, old_lines).mark(bytes, Mark::Behind(color)).button("Put back").button("Close");
ui.update_view(editor, |editor| editor.set_block(&copy, Some(block)))?;   // `None` takes it away.
```

- **It goes with its line,** and may come late from a thread, as the marks do: `copy` is the text that it was made for.
- **Its text** can be selected with the mouse and copied with Ctrl+C. The caret stays where it is.
- **`with_block(message)`** has the number of the button that was pressed. They look as a compact `Button` does. Without a text they are all there is. The buttons are for the mouse: give them to keys or a menu as well.
- **It is brought in sight,** as much of it as has room. There is one at a time, laid out as a whole: for some hundred lines, not for a file.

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

Without the bar: `look_for`, `find_next`, `replace_found`, `replace_all`, `found`, and `found_all` with the places of all, for a caret at each.

- **A match is in one line.** After the last comes the first.
- **An `e` is not found in one with an accent on it,** and no half of any other character.
- **All at once** is one step to undo. If the text would get too long, nothing is replaced.

## For a view that follows it

A page made of the text beside it, say.

- **`take_edits`** gives each change since the last time: bytes, and what is in their place now, one after the other. Ask at `on_change`. Each change
  counts one, `from` and `to` say which text the changes are for and which they make. `None` instead of changes means: read all of it again. That is so the first
  time, after another text was set, and if over 1 MiB of new text or 100,000 changes came between. For several followers there is `EditorText::edits_since`.
- **`in_sight`** says which lines are seen, from a place in the first to a place in the last. A `LinePoint` is a line and how much of its height
  is above: 12.5 is the middle of line 12, however often that is broken. At the start it is exactly line 0 and 0.0, and at the end exactly
  the last line and 1.0.
- **`on_sight`** tells when that changed by something the user did: the wheel, the scrollbar, the caret, typing, finding, undoing.
- **`scroll_to_line`** brings such a place to the top. That is the application's doing, and so `on_sight` is silent: two views can follow each other,
  and neither answers the other for ever.

## Large texts

A text is kept in pieces of 8 KiB at most, which are shared between its copies and never changed: a change makes new ones of the few that it touches. Only what is in sight is laid out.
Two things follow from that. The scrollbar, and the end of a long line in `in_sight`, go by heights that are guessed until a line has been seen, and are a little off in a long text
of uneven lines. And a line of over 8 KiB is broken there even if lines are not broken otherwise.

Measured without a display, 1000x800, code with numbers beside it, a letter in the middle with layout and paint, a copy held by somebody else at every tenth (2026-12-30, a shared cloud machine;
median of 400, the last column is the editor before that):

| | A letter | A copy | Loading | Memory | A letter, before |
| --- | --- | --- | --- | --- | --- |
| 10 KB | 0.06 ms | 0.0002 ms | 0.03 ms | | 0.06 ms |
| 11 MB | 0.06 ms | 0.0003 ms | 26 ms | 26 MB | 0.35 ms |
| 100 MB | 0.07 ms | 0.0001 ms | 265 ms, or on a thread | 191 MB, before 149 | 2.7 ms |

It takes 64 MiB, or what `max_bytes` says. What goes over that is left out, with a beep.

## Files

Reading, saving, what other programs write and a recovery file are in a crate of their own: [document.md](document.md).

## Not there yet

Dragging what is selected elsewhere.
