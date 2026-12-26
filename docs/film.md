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
- **`ui.keep_from_keyboard(controls)`** has Space reach the program, whichever button was clicked last. Give each control a key of its
  own then: Tab no longer finds them.
- **`ui.set_margin(0)`** lets a film reach the edges of the window, and `ui.set_fullscreen` those of the monitor
  ([windows.md](windows.md)).
- **Without shared memory, as on a remote display, every picture is refused.** Sending 60 a second there would show nothing useful.

Measured by Capstan's session on the owner's laptop, xfwm4 with its compositor, 1920x1080 at 60 Hz (2026-12-26): the example `film`
showed 2399 pictures in 40 seconds, 16653 us between them and 16667 at most, so no refresh was missed. The owner saw no tearing. On Xvfb:
360 pictures in 6 seconds.
