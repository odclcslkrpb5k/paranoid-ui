# The application-drawn view

A widget whose content the application keeps and draws: a file view, a document. The toolkit gives it
events and a place to paint, and draws the scrollbar beside it. The code is
`crates/ui/src/view.rs`; its tests are `crates/ui/tests/view.rs`. Quoin's session reviewed the shape
on 2026-12-22, and most of what follows is there because of that review.

```rust,ignore
pub trait View<M>: Any {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M>;
    fn scroll(&self) -> Scroll;
    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M>;
    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>);
}
```

## Responses

`layout`, `event` and `update_view` all answer with a `Response`, in the same words: messages, a part
to draw again, everything to draw again, a new layout, timers, a bell.

- **Several messages** may be given, and keep their order. The application's `update` has handled
  all of them before the next event is given to anyone.
- **`ui.update_view(id, |view| ...)`** does only what its response says. An icon that arrived is
  `Response::none().redraw_only(cell)`: nothing is measured or laid out.
- **`unused()`** passes a key on to the application's `on_key`.

## Layout and scrolling

- **`layout` is called** when the room, the fonts or the theme changed, or a response asked for it. All
  of the view is drawn afterwards. It may send messages: which items came into sight, or that the
  selection lost one.
- **Up to twice in a row:** first with all the room. If `scroll` then says that there is more than a
  page, the bar is shown and `layout` is called again with the room beside it. The bar then stays,
  even if everything fits now. Messages of both calls are delivered.
- **Do not write down a new scroll position in `layout`.** The first call may see more room than there
  will be. Keep what the position means (an item, and how far into it), work out the number in
  `scroll`, and change it only in `event`.
- **Widths may be kept** as long as `text.generation()` stays the same.
- **The view owns the position.** The scrollbar is a picture of `scroll()`, and moving it sends
  `ScrollTo`. Its lengths are `i64`. The axis may change while running, and the bar moves with it.
- **The wheel has no direction:** either wheel gives 120ths of a step, positive for further on.
  Of two fingers on a touchpad, the way they mostly go counts, and what they drift aside is dropped.

## Pointer

- **Points are the view's own,** from its top left corner, whatever its scroll position. They fall
  outside it while a button is held.
- **Several buttons may be down.** From the first press in the view until the last release, every
  press, move and release goes to it. `Moved` arrives only while a button is down. A press made
  elsewhere never shows here, not even its release.
- **A press gives the view the keyboard first:** `Focus(true)` comes before `Pressed`.
- **Clicks count on:** 1, 2, 3, 4, while each press is within 400 ms and 5 pixels of the last, with the
  same button. Act on exactly 2 for a double click.
- **Back and forward buttons** never reach the view. They go to `ui.on_button`, wherever they fall.
- **`Cancelled` ends all presses at once,** and no release follows: the window lost the keyboard, the
  view was disabled or hidden, a menu opened, or a drag began.
- **A menu** is opened by the application, in answer to a message: `ui.open_menu` at the pointer, or
  `ui.open_menu_by(id, Some(rect), menu)` by an item, whose rectangle is the view's own.
- **A new layout while a button is down** makes up no movement. `cx.pointer` says where the pointer
  is. Keep what was pressed as an item, not a place.
- **`cx.drag_threshold`** is how far the pointer moves before a press is a drag. `Response::drag`
  starts one; `drag_over` and `dropped` take one. [drag.md](drag.md) has all of it.

## Painting

- **Paint takes `&self`.** Every call is clipped to `painter.exposed()`, so painting too much is slow
  but never wrong. The tests paint both ways and compare.
- **The focus look is the view's own.** Draw it when `cx.focus_visible`: the view has the keyboard, and
  the keyboard was used last and not the mouse.

## Time

Timers have a tag; setting one again replaces it. `run` keeps the clock. A test moves it with
`ui.advance(duration)`.

## Not here, on purpose

- **The output's scale.** `Context` can gain a field without breaking anyone. One that is always 1
  would only be code nobody has ever run.
- **A way to measure on another thread.** 100,000 names take about 8 ms (2026-12-22, a shared machine:
  `cargo run --release -p paranoid-ui-gallery --bin bench`), and some 25 ms more the first time, to
  open fonts.
- **Hovering, pointer shapes, two axes.** Nobody needs them yet.
