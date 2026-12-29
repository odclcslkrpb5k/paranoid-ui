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
- **`Surface::at_once`** is for pictures that are no film: what somebody types in, drawn by another process. They wait for no refresh.
- **`FilmNews::Shown`** says when the picture came, by the X server's word, and how long it is from one refresh to the next. A
  compositor may take one more.
- **What lies in the surface lies over the picture,** at its lower edge. It is not transparent. A menu or a tip is a window of its own.
- **`Surface::on_wheel(|turn| ...)`** says how far a wheel was turned over the film, in 120ths of a step, up and down or to the side.
  `turn.by_fingers` is true for fingers on a touchpad, whose many small amounts come one by one. What a step of a wheel does is
  usually more than what the same amount from fingers should. It is told by what the driver says of the device, as GTK 3 does it: X
  has nothing better. A driver that is neither `libinput` nor `synaptics` says nothing, and then it counts as a wheel. Over a view that lies
  on the film, such as a slider, nothing is told. A turn stays with what had its first step until the pointer moves or a second and a
  half have gone by: controls that come back under the pointer do not take it over. That is so for all widgets.
- **`ui.set_subtitles(surface, top, bottom)`** shows text over it, and **`ui.set_labels(surface, labels)`** the numbers of a scale: see below. **`ui.set_subtitle_pictures(surface, pictures)`** is for subtitles
  that are pictures.
- **`ui.keep_from_keyboard(controls)`** has Space reach the program, whichever button was clicked last. Give each control a key of its
  own then: Tab no longer finds them.
- **`ui.set_margin(0)`** lets a film reach the edges of the window, and `ui.set_fullscreen` those of the monitor
  ([windows.md](windows.md)).
- **Without shared memory, as on a remote display, every picture is refused.** Sending 60 a second there would show nothing useful.

Measured by Capstan's session on the owner's laptop, xfwm4 with its compositor, 1920x1080 at 60 Hz (2026-12-26): the example `film`
showed 2399 pictures in 40 seconds, 16653 us between them and 16667 at most, so no refresh was missed. The owner saw no tearing. On Xvfb:
360 pictures in 6 seconds.

## Labels

```rust,ignore
ui.set_labels(surface, vec![SurfaceLabel::new("20 kHz", 0.0, 0.0).pivot(0.0, 0.0), SurfaceLabel::new("1:00", 0.5, 1.0).pivot(0.5, 1.0)])?;
```

The numbers of a scale, for a picture whose maker has no fonts: a waveform, a map, a chart drawn elsewhere. Give all of them at each change.

- **A place is a part of the surface's width and height,** so it stays right in any window, also while the next picture is on its way. `pivot` says which point of the
  text goes there.
- **They are in the user's font,** light on a dark ground that lets some of the picture through. They lie below the controls and the subtitles, and take nothing from the pointer.
- **One that would lie over another, or not all on the surface, is left out.** The first in the list have the first claim, so put the important ones there: the ends, then the middle.
- **The same text is the same picture,** which the server keeps: another place, or another number beside it, costs nothing for the rest. At most 100, of 100 characters each.

Measured on Xvfb with xfwm4, 1920x1080, `film 7 full labels` against `film 7 full`, twice each (2026-12-28): thirty labels, of which one changes four times a second, make no
difference (418 and 418 pictures against 417 and 419, none late, at most 18.5 ms between two against 18.4). A real graphics card has yet to say the same.

## Subtitles

```rust,ignore
ui.set_subtitles(surface, vec![], vec![Subtitle::new("- Who is there?\n- Nobody.")])?;
```

Give all that is up now, at each change: a list for the top and one for the bottom, each from the top down. Two whose times overlap are
two in one list. Line breaks stay, and a line that is too wide is broken as well. A `Subtitle` can be `italic()`, and have a `color`.

- **They follow the film.** The letters are a 20th of its height. They lie above the controls, move when these come and go, and take
  nothing from the pointer. None of that is the application's to do.
- **They are drawn once for each text,** into a picture of their own that says how opaque each pixel is. The X server keeps it, and
  blends it onto a copy of each picture of the film (RENDER). What that costs does not depend on the letters: one copy and one
  blend. The memory that the pictures come in is never drawn into.
- **Another text** comes with the next picture. If the film stands still, it is drawn at once where the old one was.
- **The text may be a stranger's.** Of one subtitle 1,000 characters are shown, and of each list eight. Thousands of marks on one letter
  are characters as all others. What has no room is left out, from the top.
- **Arabic, Hebrew, Hindi** and the like are set as they should be. Lines are in the middle, whichever way they go.

**What was tried first, and failed (2026-12-27):** to cut the letters out of the film in their exact shape, with nothing to blend. On Xvfb,
which has no graphics card, that cost nothing. On the owner's laptop, 1920x1080 with xfwm4's compositor, it brought the film from 60 pictures a
second to 12. The likely reason, seen in kind but not in size with the server's code for cards on a software card: the server sends a
picture that lies in shared memory to the card once for each rectangle that is seen of it, and there were 6,000. So a number from Xvfb
says little about a real screen, in either direction.

The way it is now, on Xvfb with xfwm4: `film 6 full` against `film 6 full subtitles`, with two long lines that are others four times a
second. It has no card to blend with, so large screens are where it is slow:

| Screen | Compositor | Late without them | Late with them |
| --- | --- | --- | --- |
| 1920x1080 | off and on | 0 of 418 | 0 of 418 |
| 2560x1440 | off | 0 of 358 | 3 of 355 |
| 2560x1440 | on | 1 of 356 | 38 of 319 |
| 3840x2160 | off | 2 of 355 | half as many pictures |

**On a real screen it costs nothing that can be measured.** The owner's laptop as above (Capstan's session, 2026-12-27, one run each, 20
seconds):

| | Pictures shown | Late | Between them, at most |
|---|---|---|---|
| `film 20 full` | 1198 | 0 | 16665 us |
| `film 20 full subtitles still` | 1195 | 0 | 16663 us |
| `film 20 full subtitles` | 1192 | 1 | 33333 us |

The owner saw no flicker as the text changed. A screen of 2560x1440 is still to be tried.

### Subtitles that are pictures

Blu-rays and DVDs have them (wished for by Capstan, 2026-12-29):

```rust,ignore
let picture = SubtitlePicture::new(image, place, of);   // `image`: an `Arc<Image>`, or an `Image`
ui.set_subtitle_pictures(surface, vec![picture])?;
```

Give all that are up now, at each change, with the same `Arc` for one that stays.

- **`place` is counted in a frame of the size `of`** that lies just over the picture of the film. It may reach beyond, over the black around: films are often
  cropped, and their subtitles are not. What is beyond the surface is cut.
- **They are made as large as the film is shown,** once for each size of it. If a window gets another size, they go with the picture that is still there, and are made again with the
  first of the new size. Before the first picture of a film there are none.
- **Smooth, and without dark rims:** colours are weakened by how opaque they are before they are mixed, so a clear pixel gives none.
- **They lie below the text** of `set_subtitles` and below the controls, and do not make room for these, as they could cover what they belong to.
- **What is clear costs nothing.** Only the block that has something in it is made and blended, or several, if there is much room between them.
- **They may be a stranger's.** Eight at most, and none of more than 3840x2160 pixels.
- **What one costs, once, on four slow cores:** 5 to 7 ms for two long lines of a disc, 1400x180, at 3840x2160. One that fills all of such a screen takes 30 to 40 ms: the film may
  lose two refreshes when it comes. After that the server blends it as it does text.

On Xvfb with xfwm4, compositor off, which has no card to blend with (2026-12-29, one run of 6 seconds each; late, of some 356):

| Screen | `full` | `full subtitles` | `full pictures`, another four times a second |
| --- | --- | --- | --- |
| 1920x1080 | 0 | 8 | 0 |
| 2560x1440 | 0 | 3 | 2 |
| 3840x2160 | 2 | half as many pictures | half as many pictures |

So they cost what text does. A real screen has yet to say the same of them.
