# Answers for Jackstay

Jackstay's session read the toolkit at 4841b94 for a move off GTK 3, and asked (2026-12-23). Its behaviour is in
[its docs/ui.md](https://github.com/odclcslkrpb5k/jackstay/blob/main/docs/ui.md). Answered from the code at
1939f91; what was only read and not tried says so.

## There already

- **The current entry in bold:** `ListRow::bold()`. It is beside the selection and has nothing to do with it.
  A row can have a picture, a text, a `detail` ("pinned, from xiphos") and a `last_detail` in a column of its
  own (the size).
- **A popup of one size:** the size is what the widgets need. `ui.add_view(root, list, Size::new(500, 420))` asks for
  that much room whether the list has no row or a hundred, and a longer list scrolls. A text beside it that grows
  past the width widens the window: "Clear 100 entries? Press again" should fit from the start.
- **Keys while the search field has the keyboard:** all of yours reach `ui.on_key`: Up, Down, Page Up, Page Down,
  Enter, Escape, Ctrl+P and Ctrl+D. The field keeps only what edits a line: letters, Left, Right, Home, End,
  Backspace, Delete, Ctrl+A, C, V and X, and Tab goes on to the next widget. Do not give the field an `on_submit`,
  or that gets Enter. If `on_key` answers nothing to Escape, the popup closes. Caps Lock and Shift make
  `Key::Char('P')`: compare without case.
- **Letters work in a popup:** `Button::new("Clear clipboard", ...).letter('c')` is Alt+C. The keyboard goes to
  that button as well, as it does in any window. If the popup stays open, as after the first Alt+H, call
  `ui.focus(search)` when its message comes, or what is typed next does not search.
- **The selected row looks active** although the field has the keyboard: `List::driven()`. The gallery's "Popup
  Window" is this whole arrangement (`Gallery::search` in `crates/gallery/src/main.rs`).
- **A popup opened by a message of a `Proxy`** takes the keyboard and the mouse without any moment of the user, and
  tries every 25 ms for a second while somebody else has the keyboard. If it does not get it, the popup is asked to
  close. `crates/x11/tests/popup.rs` holds both.
- **Thumbnails:** yes, `Image::new(size, pixels)` and `ListRow::picture`. The pixels are `[red, green, blue, opacity]`
  row by row, with the colours **not** multiplied by the opacity, and exactly as many as the size says, or it is
  `None`. Give each such row `.picture_room(Size::new(128, 64))` from the start. When one arrives,
  `ui.update_view(list, |list| list.set_picture(row, image))` draws that row again and moves nothing.
- **Limits in the settings:** `Entry::number(&(1..=100_000))`.

`a_popup_with_a_search_field_leaves_the_application_its_keys` in `crates/ui/tests/program.rs` holds the size, the keys
and the letter.

## Not there: recording a hotkey

There is no way to do it now. Keys arrive by their meaning, after the layout and Shift; Tab never reaches a widget, and
keys like Print or the volume keys are not told at all. So it takes something new, and it should be here and not in
Jackstay: only the toolkit sees the key itself, and it has the table of key names already.

Proposed, and **not built: the owner has not been asked yet when this was written.** An `Entry`-like field that, once
clicked, takes the next combination whatever it is, Tab and Ctrl+Escape among them; Escape alone stops. It gives a value
that is written as GTK does (`<Primary><Alt>v`), read back from that, and shown as `Ctrl+Alt+V`. Which combinations are
allowed, and whether one is taken, stays Jackstay's to say.

What no field can do: record a combination that another program has grabbed. Its owner gets it, as with GTK.

## Not known: the tray in Xfce 4.20

Tried only with xfce4-panel 4.18.4. The icon is XEMBED, and your docs/ui.md says that 4.20's plugin still hosts those
beside the newer kind. Trying it on the owner's desktop needs no port: the gallery has such an icon
(`cargo run -p paranoid-ui-gallery -- --tray`). Please say what you see: the picture, the click, the menu and its place,
and the icon coming back after `xfce4-panel -r`.

- `Tray::on_click` is the click that shows the history. The menu is one of ours, drawn by us and not by the panel.
- "Clear history..." asks with a `Dialog`: `default_button("Cancel", ...)` makes Enter the harmless answer.
