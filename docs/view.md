# The application-drawn view

**Status: proposed 2026-12-22, under review by Quoin's session. Not built.**

A widget whose content the application keeps and draws: a file view, a document. The toolkit gives it
events and a place to paint, and draws the scrollbar beside it.

```rust
pub trait View<M>: Any {
    /// The room, the fonts or the content changed: work out where everything is. The only place
    /// that is given a way to measure text in bulk.
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>);

    /// What the scrollbar shows. Asked after each call to `layout` and `event`.
    fn scroll(&self) -> Scroll;

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M>;

    /// Paints what meets `painter.exposed()`. It cannot change the view.
    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>);
}

pub struct Context<'a> {
    pub size: Size,              // the view's, without the scrollbar
    pub theme: &'a Theme,
    pub focused: bool,           // it has the keyboard and its window is active
    pub pointer: Option<Point>,  // over the view, or anywhere while a button is held from it
}

pub struct Scroll { pub axis: Axis, pub length: i64, pub page: i64, pub position: i64, pub step: i64 }

#[non_exhaustive]                // dragging adds Entered, Over, Left and Dropped in M3
pub enum ViewEvent {
    Pressed { at: Point, button: Button, held: Modifiers, count: u8 },
    Released { at: Point, button: Button },
    Moved { at: Point, down: Buttons, held: Modifiers },
    Cancelled,
    Wheel { steps: i32 },
    ScrollTo(i64),
    Key(Key, Modifiers),
    Focus(bool),
    Timer(u32),
}

impl<M> Response<M> {
    pub fn none() -> Self;                              // used, and nothing to show for it
    pub fn unused() -> Self;                            // a key for the application's shortcuts
    pub fn redraw(self) -> Self;                        // all of the view
    pub fn redraw_only(self, part: Rect) -> Self;       // adds up over several calls
    pub fn message(self, message: M) -> Self;
    pub fn timer(self, tag: u32, after: Duration) -> Self; // replaces the timer with this tag
    pub fn stop_timer(self, tag: u32) -> Self;
}
```

The application changes its view with `ui.update_view(id, |view, ...| ...)`, which lays it out and
draws it again, and reads it with `ui.get(id)`.

## Decisions

- **`&mut self`, not a new state returned.** With 100,000 items a copy each event costs too much. It
  is as pure in what matters: a view is given everything it may use, so a test needs no display.
- **The view owns the scroll position.** Only it knows which item must stay in sight when the room or
  the content changes. The scrollbar is a picture of `scroll()`, and moving it sends `ScrollTo`. The
  position is clamped by the view. Lengths are `i64`: 100,000 rows of 256 pixels pass 25 million, and
  nothing here should have to think about the limit.
- **Points are the view's own**, from its top left corner, whatever its scroll position. They fall
  outside it while a button is held.
- **Several buttons may be down.** From the first press in the view until the last release, every
  press, move and release goes to it. `Moved` says which are down. A press made elsewhere never
  shows here, not even its release.
- **`Cancelled` ends all presses at once,** and no release follows: the window lost the pointer, the
  view was disabled or hidden, or a drag took over.
- **A relayout while a button is down** calls `layout` and nothing else. No `Moved` is made up. A view
  that must know what is under the pointer now has `cx.pointer` in `layout`. What was pressed should
  be kept as an item, not a place.
- **Paint takes `&self`** and every call is clipped to the exposed rectangle, so painting too much is
  slow but never wrong. Painting too little shows: the test helper paints both ways and compares.
- **The wheel has no direction.** Either wheel gives steps, positive for further on.
- **Time is given.** Timers fire by the clock `run` keeps, and in a test by `ui.advance(duration)`.
- **The focus look is the view's own,** from `cx.focused`, since the outline goes on an item.
