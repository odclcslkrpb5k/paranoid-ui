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

## Recording a hotkey

It was not there when you asked, and is now (the owner said yes, 2026-12-23).

```rust,ignore
let now = xfconf_name.and_then(|name| name.parse().ok());         // "<Primary><Alt>v"
let button = ui.add(row, Button::hotkey(now, Message::Hotkey))?;   // shows "Ctrl+Alt+V"
// In `update`, after a click and the next keys:
Message::Hotkey(key) => {
    let held = key.held();
    if !(held.ctrl || held.alt || held.logo || key.is_function_key()) || is_taken(key) {
        ui.set_text(status, "...")?;
        ui.set_hotkey(button, old)?;
        ui.record_hotkey(button)?;          // waits for the next
    }
}
```

- **Any key with a name** will do, Tab, Print and the media keys among them. Escape alone ends it, and so do a second
  click, another widget and another window. Then nothing is changed and no message comes.
- **The names are GTK's.** A test has GTK 3.24 read every one it has a name for. `<Control>`, `<Ctrl>` and `<Primary>` read
  as the same, so two are compared with `==`, which replaces `same_keys`. Some newer media keys have no name in GTK 3.24.
- **Shift and 1** are `<Shift>exclam`, as you have it from GTK now. Letters are small ones.
- **`is_taken`, xfconf and what is allowed** stay yours.
- What another program has grabbed never arrives, as with GTK: to record the hotkey that Xfce acts on already, it would
  have to be taken from Xfce first.

## What the toolkit writes to disk

You found that it wrote which characters had needed another font (2026-12-23). That was a flaw and is gone, with no switch to
set: a test holds that what is remembered does not depend on what is shown. The old file is removed at the first
start of a program with this version, and made again by one that was built before. What there is:

- `~/.cache/paranoid-ui/fonts-2` and `fallbacks-1`: the fonts of this computer, for the styles in use.
- **Only with a `FileDialog`:** `~/.local/state/paranoid-ui/files-PROGRAM`, its last folder and order, and the desktop's lists of
  recent files and bookmarks. `FileRequest::private` leaves the first two alone.

Nothing else. A clipboard's contents are in memory only, and a program that has offered something has it until another
offer replaces it.

## The tray in Xfce 4.20

Works. Jackstay's session tried the gallery's icon at 551caf7 on the owner's desktop (2026-12-23, with permission): Xubuntu
26.04, xfce4-panel 4.20.7, X11, 5120x2880.

- The icon is 22x22 in the panel's own grid, with clear corners, in line with the StatusNotifierItem icons and the other
  XEMBED one. When the program ends the others close up.
- A click opens the popup at the pointer, a right click the menu below the icon, and the tip comes below it, all on
  the screen.
- After `xfce4-panel -r` it comes back by itself, in the same place.
- **The panel remembers the program's name** in `/plugins/plugin-N/known-legacy-items`, as for any XEMBED icon. The user can
  hide it in the panel's settings, and it stays in that list.
- `Tray::on_click` is the click that shows the history. The menu is one of ours, drawn by us and not by the panel.
- "Clear history..." asks with a `Dialog`: `default_button("Cancel", ...)` makes Enter the harmless answer.
