# Several windows, and a program that outlives them

**Status: proposed 2026-12-22, for review by Quoin's session. Not built.** Today `run` opens one
window and ends with it.

What it has to allow, from
[Quoin's list](https://github.com/odclcslkrpb5k/quoin/blob/main/docs/toolkit-needs.md): a process that
lives for hours with no window, then opens one from a worker's message; a progress window that
belongs to a file window and stays when that closes; dialogs that close with theirs; several
windows of the same kind.

```rust,ignore
pub trait App {
    type Message: Clone + 'static;

    /// `from` is the window whose widget sent the message: `None` for a worker's, and for what the
    /// program itself is told.
    fn update(
        &mut self,
        program: &mut Program<Self::Message>,
        from: Option<WindowId>,
        message: Self::Message,
    ) -> Result<(), UiError>;
}

impl<M> Program<M> {
    /// Opens a window that `build` fills. It works at any time, with no other window open.
    pub fn open<T>(
        &mut self,
        window: Window<M>,
        build: impl FnOnce(&mut Ui<M>) -> Result<T, UiError>,
    ) -> Result<(WindowId, T), UiError>;

    /// The widgets of a window, or `None` once it is closed.
    pub fn window(&mut self, id: WindowId) -> Option<&mut Ui<M>>;

    pub fn close(&mut self, id: WindowId);
    pub fn windows(&self) -> impl Iterator<Item = WindowId>;
    pub fn proxy(&self) -> Proxy<M>;
    pub fn quit(&mut self);
}

Window::new("Properties")
    .follows(file_window)       // closes with it
    .belongs_to(file_window)    // or: stays above it, and stays open without it
    .modal()                    // the window it follows takes no input meanwhile
    .on_close(message)          // the user asked to close it; without this it closes
    .on_closed(message)         // it is gone, whoever closed it

pub fn run<A: App>(
    options: Options,           // class, icon, font, theme, and whether to end with the last window
    start: impl FnOnce(&mut Program<A::Message>) -> Result<A, UiError>,
) -> Result<(), RunError>;
```

## Decisions

- **The toolkit says which window a message is from.** Two file windows build the same widgets with
  the same messages, and neither has to know its own number.
- **`window` gives an `Option`, not an error.** A window may close while a worker is busy for it. With an
  error, `?` in `update` would end the whole program over a late answer.
- **A closed window sends nothing more.** Its widgets' messages still waiting, and the answers to its
  requests of the clipboard, are dropped. Only `on_closed` comes, with `from` as `None`.
- **A handle knows its window.** `Id` gets the number of its `Ui`, so that a handle used with another
  window finds nothing. Today it would find whatever has the same place there.
- **`Proxy` belongs to the program.** `send` fails only after `run` has returned.
- **When it ends:** at `quit`, or when the last window closes, if `Options::ends_with_last_window` is
  on, as it is unless turned off. With it off and no window, `run` waits for workers.
- **Following is a tree.** Closing a window closes what follows it first, innermost first, each with its
  `on_closed`. What only belongs to it stays, and has no parent from then on.
- **Modal is between two windows.** The one that is followed still draws and follows its size. A press
  on it brings the dialog forward, and does nothing else.
- **A window that no input asked for does not take the keyboard.** The desktop is told so, and
  `ui.demand_attention()` lets it say that something waits.
- **Dialogs are windows.** `ui.set_default(button)` is what Enter presses, unless the widget with the
  keyboard uses Enter itself. Escape does what closing the window does. `Dialog::new(title, text)` with
  `.button(label, message)` builds the common kind.
- **Every window has the program's theme and fonts.** The bytes of font files are shared between
  windows, a fallback font's too.

## Asked of the review

1. Is `from` enough, or do two parts of one window need telling apart by the toolkit too?
2. `follows` with `modal`, and `belongs_to`: do these cover every row of the table of windows?
3. Dropping what a closed window still had waiting: is there any message that must arrive all the same?
4. If the X server is lost, `run` returns an error, and there is no way to go on without a window. Is
   that enough time to keep edited files that were never uploaded?
