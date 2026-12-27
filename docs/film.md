# A film in a window

For pictures that this program did not draw, 60 a second and more: a video player's. The code is
`crates/x11/src/film.rs` and `crates/ui/src/surface.rs`; an example is `crates/gallery/src/bin/film.rs`. Capstan's session
agreed on the shape (2026-12-26).

```rust,ignore
let buffers = Buffers::new()?;
buffers.make_room(size)?;
let surface = ui.add_expanding(ui.root(), Surface::new(&buffers).on_news(Message::Film))?;
ui.show_film(surface, Showing { buffer, size, not_before: None })?;
```

- **The pixels never pass through this program.** Four memory files hold them, which another process may write to and
  which the X server reads. That process needs nothing but their descriptors: `buffers.file(buffer)`.
- **The files need no window.** They can be made before `run`, so the first picture can be under way while this program
  connects. They are empty at first; `make_room` makes them long enough, as often as the size changes.
- **A file never gets shorter:** it is sealed against that, so the X server cannot be made to read past its end. Before a
  picture is handed on, its size is compared with the file's length. What does not fit is refused.
- **Four, because one is shown, one is on its way, one waits, and one is written to.** The one that is shown stays in use, as
  the picture is drawn again from it when controls go or the window is uncovered.
- **`FilmNews::Room`** says how much room there is, whenever that changes: draw at that size. Nothing is scaled here.
- **`Window::fitting`** opens a film that is larger than the screen in a window that is not.
- **`FilmNews::Free`** says that a buffer may be written to again. Writing to one before that shows a torn picture and does no
  other harm.
- **`not_before`** is a `Time`, on the clock that sound servers use as well. The picture comes at the first refresh of the screen from
  then on. Only one waits: a newer one takes its place.
- **`FilmNews::Shown`** says when the picture came, by the X server's word, and how long it is from one refresh to the next. A
  compositor may take one more.
- **What lies in the surface lies over the picture,** at its lower edge. It is not transparent. A menu or a tip is a window of its own.
- **`Surface::on_wheel(|turn| ...)`** says how far a wheel was turned over the film, in 120ths of a step, up and down or to the side.
  `turn.by_fingers` is true for fingers on a touchpad, whose many small amounts come one by one. What a step of a wheel does is
  usually more than what the same amount from fingers should. It is told by what the driver says of the device, as GTK 3 does it: X
  has nothing better. A driver that is neither `libinput` nor `synaptics` says nothing, and then it counts as a wheel. Over a view that lies
  on the film, such as a slider, nothing is told.
- **`ui.set_subtitles(surface, top, bottom)`** shows text over it: see below.
- **`ui.keep_from_keyboard(controls)`** has Space reach the program, whichever button was clicked last. Give each control a key of its
  own then: Tab no longer finds them.
- **`ui.set_margin(0)`** lets a film reach the edges of the window, and `ui.set_fullscreen` those of the monitor
  ([windows.md](windows.md)).
- **Without shared memory, as on a remote display, every picture is refused.** Sending 60 a second there would show nothing useful.

Measured by Capstan's session on the owner's laptop, xfwm4 with its compositor, 1920x1080 at 60 Hz (2026-12-26): the example `film`
showed 2399 pictures in 40 seconds, 16653 us between them and 16667 at most, so no refresh was missed. The owner saw no tearing. On Xvfb:
360 pictures in 6 seconds.

## Subtitles

```rust,ignore
ui.set_subtitles(surface, vec![], vec![Subtitle::new("- Who is there?\n- Nobody.")])?;
```

Give all that is up now, at each change: a list for the top and one for the bottom, each from the top down. Two whose times overlap are
two in one list. Line breaks stay, and a line that is too wide is broken as well. A `Subtitle` can be `italic()`, and have a `color`.

- **They follow the film.** The letters are a 20th of its height. They lie above the controls, move when these come and go, and take
  nothing from the pointer. None of that is the application's to do.
- **A picture costs what it does without them.** The letters are cut out of the film in their exact shape, some 5,000 rectangles
  for two long lines. The X server is told those once for each text, and works with them by itself. So nothing is blended:
  the outline is opaque, and its outer edge is not smooth. On a film that does not show.
- **Another text does not make a picture late.** The picture under way was cut for the old letters. So the new ones wait for it, then the next
  picture is handed over, cut for them, and then they are drawn.
- **The text may be a stranger's.** Of one subtitle 1,000 characters are shown, and of each list eight. Thousands of marks on one letter
  are characters as all others. What has no room is left out, from the top.
- **Not there yet:** Arabic, Hebrew and Hindi cannot be read, as in all text here. Letters go from left to right, one glyph for each
  character.

Measured on Xvfb, which draws without a graphics card, with xfwm4 (2026-12-27). Pictures as large as the screen at 60 a second,
and two long lines that are others four times a second, for 6 seconds each (`film 6 full` and `film 6 full subtitles`), twice:

| Screen | Compositor | Late without them | Late with them |
| --- | --- | --- | --- |
| 2560x1440 | off | 0 and 0 of 358 | 0 and 1 |
| 2560x1440 | on | 1 and 0 of 357 | 1 and 0 |
| 3840x2160 | off | 2 and 2 of 355 | 2 and 12 |
| 3840x2160 | on, 30 a second is all it can do | 0 and 0 of 205 | 1 and 1 of 190 |

On a real screen it is still to be tried.
