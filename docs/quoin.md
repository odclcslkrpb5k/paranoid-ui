# What Quoin needs

From the session that is porting Quoin, 2026-12-22, shortened. Its C tests say what a person does
and what must happen: `tests/test-view.c`, `test-window.c` and `test-devices.c` in
[quoin](https://github.com/odclcslkrpb5k/quoin). The C version stays in use meanwhile.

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
- **The program outlives its windows.** A copy goes on after the last one closes. `Proxy` belongs to
  the program, and the application decides when to exit.
- **Clipboard:** several formats at once, one of them private, each made when asked for. INCR both
  ways, 3 MB four times in a row, tested against a GTK owner.
- **Drag out:** data may arrive late. **Drag in:** a menu at the pointer decides after the drop. The
  accepted action changes as the pointer moves.
- Launching a program in front needs the user's last input event: a token, so that Wayland can too.
- Mouse buttons 8 and 9 are back and forward wherever the pointer is.
- The window has an icon and `_NET_WM_PID`.
- The primary selection only inside text fields. No session management.

## Not needed at first

Session handling, animation, mnemonics, right-to-left text, dead keys. Quoin finds and reads the
theme's PNG icons itself, and scales them to any size from 16 to 256 px; the toolkit only draws
them.

## Before the view's trait is built

Quoin's session reviews its shape first, against: keyboard focus shown or not, more than one press
in flight during a drag, items arriving and moving things while the pointer is down, and painting
only the exposed rectangle.
