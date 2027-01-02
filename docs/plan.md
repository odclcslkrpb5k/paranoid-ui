# Plan

A GUI toolkit for X11 in Rust, to replace GTK in the owner's applications. In this order: secure,
fast, accurate.

## Decisions

- **No `unsafe` of ours.** Forbidden in every crate, with no exception. A shared frame is written
  to a sealed memory file with `pwrite` and mapped only by the X server. On Xvfb a whole 1920x1080
  frame took 1.8 ms this way and 4.7 ms through the socket (medians of 100, 2026-12-22). That is a
  virtual server on a shared machine; real hardware is still to be measured.
- **Messages, not callbacks.** One `Ui` owns every widget, and the application holds typed handles.
  Input makes a value of the application's own message type, and `update` handles it. No code of the
  application runs inside the toolkit's, so the re-entrancy and the use after free that GTK's signal
  handlers allow cannot be written. A handle kept too long finds nothing.
- **The toolkit knows no window system.** `Ui` takes events and gives messages and pixels. Tests
  drive it without a display.
- **Themes are values.** A `Theme` holds every colour and measure; an application passes one in and
  may switch while it runs (owner, 2026-12-22: the toolkit is themable). `CLASSIC` is the default
  and the only official one. Themes are written in Rust, not read from a file: a file format would
  be a parser to defend, and nobody has asked for one.
- **Input that another program made up is ignored.** X11 marks events sent with `SendEvent`. XTEST
  cannot be told from a real device; a program that can use it owns the session anyway.
- **Images come through paranoid-codecs** (owner, 2026-12-22). It has PNG, JPEG, GIF, WebP and SVG. A format it
  lacks is built there before anything here reads it. Icon themes are the first test: PNG icons
  first, with a small built-in set where a theme has none; the SVG codec later (owner, 2026-12-22).
- **Fonts are remembered, and always checked.** Asking fontconfig takes a process, and 15 to 45 ms before
  the first window. So a program starts with the fonts that were named last time
  (`~/.cache/paranoid-ui/fonts-2`), and a second later a thread asks again. If the answer is another, the
  program takes the right fonts at once and remembers them. Nothing tries to notice that fonts were
  installed or settings changed: whatever the reason, a wrong font is there for a second, once. From
  the start of a program to its first line of text, on Xvfb (2026-12-23): 27 ms before and 7.5 now, and
  46 and 9 on one core. Remembered too: all the other fonts that
  fontconfig would use, for a character that the usual one lacks, and the font for emoji. A line with a Chinese
  character and an emoji: 33 ms before, 9 now.
- **What is shown is never written down.** For a day (809304c to b879f57) the file named each character that had needed
  another font, and so told what a program had shown: a flaw that Jackstay's session found. Now it depends on
  the fonts there are and the styles in use alone, and a test compares the files of two programs. The old file is
  removed at each start. The names of the files have their format's version in them, so that programs with different
  versions of the toolkit leave each other's alone.
- **The least that works for text.** One glyph per character, whole-pixel advances, hinted. Widths
  equal FreeType's on the strings tested.
- **Kerning in whole pixels,** as GTK has it with hinted text (owner, 2026-12-24). It was the same as HarfBuzz's for every
  pair of 110 letters in 15 fonts. The width of a text is not the sum of its parts since: ask for all of it, or
  `width_to` for a place in it. 100,000 names take 10 ms to measure where it was 7, and 1 MB of prose no more
  than before.

## Wayland, some day

X11 is the target. Wayland will be one eventually, perhaps in years (owner, 2026-12-22). Nothing is
built for it now, but nothing public may assume what Wayland cannot do:

- **No screen positions.** A Wayland client never learns where its windows are. A menu or popup is
  placed against a widget or the pointer inside a window, and the window system does the rest.
- **No grabs or global input** in the public interface. A menu closes itself when told it was
  dismissed, however that was noticed.
- **Clipboard and drag and drop answer later, by message,** and act only in reply to input.
- **Launching a program in front** takes an opaque token from the toolkit, never an X11 time.
- **Window system types stay in their crate.**

What carries over: `Ui`, drawing and text know no window system, and `wl_shm` takes the same kind of
memory file in the same pixel format, so it needs no `unsafe` of ours either. What will be real work:
reading XKB keymaps, which Wayland hands to the client as text, and drawing title bars where the
compositor does not. Jackstay's popup, which opens at the pointer from a global key, has no plain
Wayland equivalent.

## Memory

- **A fallback font is read in parts** (`crates/text/src/sparse.rs`): 2.3 MB of the 19.5 MB of Noto Sans
  CJK, and each outline as it is needed. Mapping the file would need `unsafe`, and a file that changes
  under a mapping can kill the process. Every glyph of 118 faces was drawn both ways and was the same
  (2026-12-22, and again on 2026-12-27 with `paranoid-font`).
- **The canvas and the frame shared with the server are given back** after a second without a change.
  Each is as large as the window. The window needs neither to stay as it is: only what changed is drawn
  and sent, so the next canvas has only that on it.
- **Why a large canvas asks for 36 MiB of addresses:** glibc gives a block above 32 MiB back to the
  system at once, and may keep a smaller one. What is not drawn on takes no memory.
- **Measured with the gallery at 1920x1015 on Xvfb** (2026-12-22): 12.6 MB in use and 5.0 at rest, where
  it was 12.6 always. A key's effect is on the screen in 0.8 ms as before, and in 1.3 ms instead of 1.1
  after a rest.
- **Measured on the owner's desktop** by Quoin's session (2026-12-22, medians, taking turns with its GTK 3
  version, whose figure is first). Memory with 1,000 files: 9.4 and 3.0 MB, maximised 9.5 and 9.5; with
  one Chinese name 11.1 and 5.2, maximised 11.2 and 11.7. A wheel step with 100,000 files reached the
  screen in 19.3 and 1.8 ms, maximised 51 and 7.3. The trial had no toolbar, menus or icons.

## Where the look comes from

The palette and rules are the owner's "Classic" style, from a written description (2026-12-22). No
file or picture of the earlier GTK theme, which derives from GPL work, is here.

Chosen here, for the owner to confirm:
- Check boxes and radio buttons have an indicator of their own, as in the GTK port, and radio
  indicators are round. The style's HTML original bevels the whole label instead, which is
  `Toggle::button` here.
- A focused button has a dotted outline. The description gives buttons no focus look.
- A titled panel has an etched groove.

## Milestones

- **M1, done:** drawing, text, one window, `Label`, `Button`, `Toggle`, `Entry`, `Row`, `Column`,
  `Panel`, the gate.
The first application is Quoin, a file manager moving from C and GTK 3 to Rust (owner, 2026-12-22).
Its session's requirements, in [quoin.md](quoin.md), set the order.
Answers to what Jackstay, a clipboard history, asked for its own move are in [jackstay.md](jackstay.md).

- **M2, a file view, done:** the drawn view with its scrollbar, PNG images, font fallback, widths of
  100,000 names, timers, menus within menus, the clipboard.
- **M2.5, windows, done:** several windows, dialogs, a program that outlives them
  ([windows.md](windows.md)), text that wraps.
- **M3, for Quoin's first usable version, done:** tabs, which can be dragged, closed and scrolled; a
  progress bar; an information bar (`Panel::notice`); fractions of a wheel's step; the desktop's font,
  size, resolution and double click.
- **M3.5, for its switch, done:** drag and drop in and out ([drag.md](drag.md)), launch tokens with
  startup notification ([windows.md](windows.md)), tips, text to select and not edit, letters to
  press with Alt.
- **M4, Jackstay, done:** number fields, grids, a ready list, popup windows opened by a key from
  anywhere, an icon in the tray ([windows.md](windows.md)). Written from its code of 2026-12-21; its
  session has not reviewed them.
- **M5, Galley, done:** text of mixed styles that wraps and can be selected ([view.md](view.md)), and a
  file dialog ([windows.md](windows.md)). Its session reviewed the plan of these (2026-12-22). All that
  its session named as missing is here: SVG, JPEG, GIF, emoji in colour and dead keys. Only fonts with
  PNG pictures are read: one that paints them from outlines (`COLR`, which some systems ship) or holds
  them as Apple does (`sbix`) shows as if it were not there.

- **M6, Capstan, begun:** what a video player needs (owner, 2026-12-26). Its plan is in its own repository; the shape of
  these was agreed with its session.
  - **A shuttle** with a film strip, done ([view.md](view.md)).
  - **A surface for pictures that the application did not draw,** with controls over it, done ([film.md](film.md)).
  - **Subtitles over the film,** done, and to be tried on a real screen ([film.md](film.md#subtitles)).
  - **Fullscreen,** and a pointer that is hidden while it rests, done ([windows.md](windows.md)).
  - **Keeping the screen awake.** Capstan's own, by `paranoid-dbus` (owner, 2026-12-26). Whether it works on the owner's
    desktop is to be tried.

- **M7, from the [wish list](wishlist.md), done:** what no application needed when it was built (owner, 2026-12-27), and nobody has used
  in a program yet. Views that scroll in two directions, and a table to read that sorts and has pages ([view.md](view.md)).
  Two panes with a bar between them that is dragged (`Split`). Drop-down lists: fixed, editable, to search in, fetched, and of
  several with chips. A tree, with columns or without. Both are in [view.md](view.md) too.

## The queue

In this order (owner, 2026-12-27; Chase put next on 2026-12-28). What a project needs meanwhile goes before it.

1. ~~Arabic, Hebrew, Hindi and other scripts that need shaping, in text that is shown.~~ Done (2026-12-27): [text.md](text.md). With it
   a fuzz target for fonts in the gate (TS-16, `tools/fuzz`).
2. ~~An editor for text of many lines.~~ Done (2026-12-28), with finding and replacing, line numbers and colours: [editor.md](editor.md).
3. **Chase:** a part of one application, a *forme*, in the window of another, drawn by a process of its own: [chase.md](chase.md), approved by the owner. The
   measuring is done (its step 5), the contract is read and agreed
   by the sessions of Quoin, Mainsheet and Galley ([forme.md](forme.md)). Built: the bytes (`crates/forme`), the side that is shown
   (`crates/forme-program`) and the widget that shows it (`crates/chase`). Mainsheet's session has read it, three times, and has no
   objection; what is installed as a forme is found (2026-12-29). Images from the network come later (owner, 2026-12-28). Next: somebody tries it on a real screen, and
   Galley's page becomes a forme.
4. ~~Input methods, for Chinese and Japanese, in an `Entry` and in an `Editor`.~~ Done (2026-12-28), and in the search field of lists:
   [input-methods.md](input-methods.md). Somebody who writes them every day has yet to try it.
5. ~~The spreadsheet's next parts: selecting cells and ranges, then editing.~~ Done (2026-12-28): [sheet.md](sheet.md). Formulas, files and undo are an
   application's.
6. ~~Charts, and before them slanted lines with smooth edges.~~ Done (2026-12-28): [chart.md](chart.md).
7. ~~A crate for documents beside the toolkit's: opening, encodings, saving in one step, watching and recovery.~~ Done (2026-12-28):
   [document.md](document.md).

**What Foresheet needs for its first version** (owner, 2026-12-30), an editor to replace Mousepad. Its list is `docs/toolkit-needs.md` in its repository; items 1 to 7, in that order:

1. ~~A text that lives outside a window.~~ 2. ~~A copy of it that costs nothing.~~ 3. ~~Going from line to line.~~ 4. ~~Several places changed as one step, for what another program wrote.~~
   Done (2026-12-30): [editor.md](editor.md).
5. ~~Tabs that are dragged to another window, and out.~~ 6. ~~A window brought to the front by another process's token.~~ 7. ~~Documents: recovery copies that can be waited for, one watcher for all, and more.~~
   Done (2026-12-30): [drag.md](drag.md), [windows.md](windows.md), [document.md](document.md).
8. ~~Marks beside the lines and the scrollbar.~~ 16. ~~Line and column of any byte.~~ 17. ~~Text size, wrapping and numbers changed while it is shown.~~ 18. ~~To be told when a window gets the keyboard.~~
   Done (2026-12-30). Later: 9, a block between two lines; 11 and 12, many carets; 15, to be tried, a first picture before the window is shown.
19. ~~What Tab does in an editor for code.~~ 11. and 12. ~~Several carets.~~ 9. ~~A block between two lines.~~ Done (2026-12-31), by its owner's word to go on with the list. 15. ~~A first picture before the window is shown.~~ Tried (2026-12-31), and not built in.
   From the start of `tabs` to its first pixels on Xvfb with xfwm4, 14 to 18 runs each, in turns, medians on a quiet machine: as it is 12 to 15 ms, and 36.5 with xfwm4's compositor. With the picture as the window's background, and the
   window asked for only then: 19 ms, and 36.4 to 51. The window manager then waits for the picture, which is drawn beside its work today. Asked for at once, with the picture handed over as the background while the
   window manager is at it: 13 ms, and 36.5. A millisecond at best, within what the runs differ. Then on a real one (2027-01-01):
   a laptop of its owner's with Xfce's compositor and 3840x1080 of screen, 20 runs each in turns, medians from the start to the picture as the X server has it:

   | Window | As it is | Window waits for the picture | Asked at once, picture as background |
   |---|---|---|---|
   | 500x400 | 58.7 ms | 59.4 | 60.8 |
   | 1400x800 | 102.4 ms | 94.4 | 101.0 |

   Nothing for a small window, and half a frame at best for a large one, where the runs differ by more. It stays as it is. Of the 58.7 ms some 7 go by before the program has asked for its window;
   it has drawn after 24.5, and the rest is the compositor's. Of the 102.4 it is 8, and drawn after 53.4. Reading the screen all the while costs the server something too, the same for each.
   The same with the compositor off, where the three differ by 4 ms at most: 30.4, 28.5 and 31.8 ms for the small window, and 49.7, 52.6 and 48.7 for the large one. So of a window's way to the screen, as it is:

   | | 500x400 | 1400x800 |
   |---|---|---|
   | The program, to start and to draw | about 8 ms | 13 |
   | Window manager and X server, which this cannot tell apart | 22 | 37 |
   | Compositing, with the wait for the screen's next picture | 28 | 53 |

   Why the second row grows with the window is not known; it is not our drawing, as a window that was drawn before it was asked for waits as long.
   **No window manager of our own for the sake of speed** (owner, 2027-01-01).

21. ~~All that is found, as ranges.~~ Done (2026-12-31). 22. ~~Saving in pieces.~~ 24. ~~A watch that does not read what is the same.~~ 23. ~~Recovery that writes changes only.~~ Done (2026-12-31): [document.md](document.md).
   Later: 13, new colours for some lines only, and what is left of 14, loading and finding on a thread.

**Quoin's tabs go to another process** (its user, 2026-12-31), or out into a new window: `TabBar::on_pull` and `on_drop`, `Ui::accept_drops_anywhere`. Done: [drag.md](drag.md).

**Whole applications in another's window,** able to do real work, and with no support code in the host (owner, 2027-01-01): this comes next, for Foresheet in a tab of Quoin first, and for local files only.
[embedding.md](embedding.md) is the contract. Quoin's, Foresheet's and Mainsheet's sessions have read it, and it says what is built in which order. The first two steps are done (2027-01-01): the messages and the line (`crates/guest`), and a view with
pictures, mouse, keys, menus and dialogs (`Program::serve`, `Ui::add_embed`). Closing is done too (`Program::close_embeds`, `allow_close`), and finding what is installed
(`AllInstalled`). Input methods work in a view. Copying and pasting need nothing on X11. A view moves to another window or program with all that it has
(`Program::move_embed`, `Ui::take_embed`), or becomes a window of its own (`Program::send_home`). Next: what the first use of it in two projects shows.

**Nothing new after that until the projects use what there is** (owner, 2026-12-29). What they report or miss is done at once.

Not in it, and missing: an accessibility interface, which nobody has asked for and which gets harder to add with each widget. It waits as well.

## WebAssembly, a stretch goal

A program made with this toolkit, in a browser. To be explored once the projects now moving to the toolkit have moved
(owner, 2026-12-23), and nothing is built for it before. What a trial in a copy showed that day, at 551caf7:

- **`base`, `image` and `text` compile for `wasm32-unknown-unknown` as they are.** `ui` cannot while it needs `x11` and
  `rustix`. Without those two and `app.rs` it has 15 errors, in `files`, `fonts`, `launch`, `program` and `store`: file
  systems, sockets, other programs. Compiling is all that was tried: threads and clocks compile, and fail when used.
- **New:** a crate in the place of `x11` that hands events in and puts the pixels on a canvas, and a loop that the browser
  calls. `Program` can be driven from outside already, as the tests do.
- **Differently there:** fonts come with the page (`Fonts::from_files`), windows and popups are parts of it, nothing works on
  a thread, and the file dialogs, the tray, drops of other programs and hotkeys have no meaning or are the browser's.
- **Missing first:** the output's scale, as below.
- **Costs:** the glue to JavaScript is generated `unsafe` code, to be kept in that one crate. A panic in the font parser is
  contained here, and most likely ends the program there. To a browser the page is a picture: no screen reader, no
  search, no keyboard of a telephone.
- **First step:** the gallery in a browser, to see how it feels and measure a frame.

## Scaling the output, a stretch goal

Everything is drawn in the pixels of the screen, for some 100 to the inch. The owner has no screen that needs more
(four of 27 inches, 2560x1440 each) and finds the controls right as they are (2026-12-24). Wayland and a browser will need it.

## Known gaps

- What a program copied is gone when it ends, unless a clipboard manager keeps it.
- Xvfb has no device that scrolls in fractions of a step. Quoin's session tried a touchpad on the
  owner's desktop (2026-12-22): no step counted twice. A mouse wheel with fine steps is untried.
- What a dead key has begun is not shown.
- What is left of text in other scripts is in [text.md](text.md), "Not there".
- The desktop's choices for smoothing and hinting text are not followed: letters are drawn as their font has them, without hints. With light
  hinting, GTK's usual, they are a little sharper there.
- No accessibility interface.
- The file dialogs mount drives (gvfs's service on the session's bus) and cannot let them go again. Phones are not among them. Bookmarks to
  other computers (`sftp://`) are kept and not shown. GNOME's switch for recent files, which it does not
  keep in `settings.ini`, is not followed. Previews are of pictures only.
- Pictures can be made smaller (`Image::fitted`), and no widget does it by itself.
- The tray icon is X11's own kind (XEMBED; owner, 2026-12-22). Wayland will need the D-Bus kind, and
  the interface would do for both.
- Fonts are parsed in the application's process: a fault in that costs the program ([panics.md](panics.md)).
