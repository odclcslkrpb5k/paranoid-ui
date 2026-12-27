# What Quoin needs

From the session that is porting Quoin, 2026-12-22, shortened. Its C tests say what a person does
and what must happen: `tests/test-view.c`, `test-window.c` and `test-devices.c` in
[quoin](https://github.com/odclcslkrpb5k/quoin). The C version stays in use meanwhile.

The full list, with every window and dialog, drag and drop, and how memory is counted, is
[its own](https://github.com/odclcslkrpb5k/quoin/blob/main/docs/toolkit-needs.md), and that one is right
where the two differ.

## The file view

- **Shape:** Quoin's view takes an event and returns new state and perhaps a message, and paints a
  rectangle from that state. The scrollbar's range and position are plain values.
- **Events:** presses with a click count, release, motion, wheel, keys with typed text, focus,
  resize, drag enter, motion, leave and drop.
- **Drawing:** rectangles, lines, a dotted outline, images with alpha, clipping. Text in plain,
  bold, italic and bold italic, shortened in the middle, or centred on at most two wrapped lines.
- **The wheel:** any direction scrolls the one way the content goes. In the Compact view an ordinary
  vertical wheel scrolls sideways.
- **Text widths** are wanted for every name in a folder of 100,000, most of them long before they
  are seen, so measuring must not draw the glyph. Quoin calls the toolkit's function and keeps no
  table.
- **The toolkit's figures to meet:** the cost of a frame, which is the same however many items there
  are; of measuring 100,000 widths; memory a window (the C version: 9 to 14 MB private, whole
  program); and time to the first frame. Scan times and bytes an entry are Quoin's own.
- **Font fallback cannot wait:** a file name shown as boxes is a file nobody can recognise.

## Easy to miss

- Pressing a selected item changes the selection only on release, or several files cannot be
  dragged. A drag starts past a small distance, and near an edge the view scrolls 24 px every 40 ms.
- Window shortcuts do not fire while a text field has the keyboard: Delete would trash files.
- After a resize the same items stay in view.
- The program outlives its windows, and a copy goes on after the last one closes: done
  ([windows.md](windows.md)).
- **Clipboard:** several formats at once, one of them private, each made when asked for. INCR both
  ways, 3 MB four times in a row, tested against a GTK owner.
- **Drag out:** data may arrive late. **Drag in:** a menu at the pointer decides after the drop. The
  accepted action changes as the pointer moves.
- Launching a program in front needs the user's last input event: a token, so that Wayland can too.
- Mouse buttons 8 and 9 are back and forward wherever the pointer is.
- The window has an icon and `_NET_WM_PID`.
- The primary selection only inside text fields. No session management.

## For the switch, asked for later the same day

- Fractions of a wheel's step from a touchpad (XInput 2).
- Tooltips, also for the full text of what is shortened.
- Text to select and copy but not edit.
- Tabs that can be dragged into another order, and scroll when they do not fit.
- The desktop's font, size and resolution, followed while running: the toolkit reads them.
- Telling the desktop that a launched window has appeared.
- **Memory:** a window has 8 to 14 MB of private memory in the C version. A fallback font held whole,
  and the copy of each frame shared with X, are the toolkit's largest parts.

Quoin moves to the toolkit whole or not at all. Whatever its trial finds is improved here.

**Asked for by Quoin's session, and there since 2026-12-27:** `Icon::Menu` and `Icon::Edit`, drawn after Quoin's own two pictures, which
its owner had approved; `Icon::Home`, and `PathBar::icons` to have it before the label of the home folder, or in place of it
(`icons_alone`); and `compact()` for a `Button` and a `Toggle::button`, 19 pixels high with a text and 20 with an icon where they are 27
and 28. They keep their raised edges (owner, 2026-12-27).

## Not needed at first

Session handling, animation, mnemonics. Right-to-left text is for much later, and dead keys (which have come since) and
input methods are not needed (its owner, 2026-12-22). Quoin finds and reads the theme's PNG icons
itself, and scales them to any size from 16 to 256 px; the toolkit only draws them.
