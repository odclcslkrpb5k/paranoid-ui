# Several windows, and a program that outlives them

The code is `crates/ui/src/program.rs`; its tests are `crates/ui/tests/program.rs`. Quoin's session
reviewed the shape on 2026-12-22, and closed six gaps in it before it was built.

`update` is given the `Program`, the window the message is from, and the message. The program opens,
closes and finds windows; each window's widgets are a `Ui`, as before.

## Windows

- **`program.open(Window::new(title), |ui| ...)`** works at any time, with or without other windows.
  It returns the window's name and whatever the closure returned.
- **A name is never used again.** `program.window(id)` is `None` once the window is closed. That is no
  error: a worker may answer too late, and `?` would end the whole program over it.
- **A handle belongs to its window,** and finds nothing in another.
- **`follows(parent)`** closes with its parent. If the parent is gone already, nothing opens and `open`
  returns `None`.
- **`belongs_to(parent)`** stays above its parent, and stays open without it. If the parent is gone
  already, it opens without one.
- **`modal()`,** with `follows`: the parent takes no presses, keys, wheel or drops meanwhile. It still
  draws and changes size. A press on it brings the newest modal window forward. The window
  manager's close button still works, and closes both.
- **`fixed()`:** the user cannot change the size, which grows and shrinks with what the widgets need.
- **`Dialog`** makes the common kind: a heading, a text, buttons that close it. Enter presses the
  default button, unless the widget with the keyboard uses it. Escape does what closing does, in
  windows that have a parent.

## Messages

- **`from`** is the window whose widget sent it, and `None` for what a `Proxy` sent.
- **A closed window sends nothing more,** what waited included. What it had asked of the clipboard is
  still done: "copy, then close" copies. What it copied belongs to the program.
- **`on_closed`** comes exactly once, whoever closed the window and why, with `from` as the window that
  is gone. Windows that follow come before the one they followed. Only `quit` stops it.
- **`on_close`** is asked instead of closing, when the user wants to close it.

## The end

- The program ends when there is **no window and no `KeepAlive`**. A job, an open question or a
  watched file holds a guard from `program.keep_alive()`. A thread that panics drops its own.
- Everything sent before the last guard went is handled first.
- `quit` ends it at once, and nothing more is handled.
- **If the X server is lost,** with or without windows, `run` returns an error.
- However it ends, the application is dropped before `run` returns, so its `Drop` can stop its jobs.

## The keyboard

- A window that answers what the user did gets the keyboard: one opened for a message from a widget or
  a menu, or for what `paste` brought.
- When a thread was in between, `program.moment()` goes with the work and comes back to
  `Window::answers`.
- The first windows of a program are left to the window manager, which knows how it was started.
- Any other window opens without the keyboard. `program.demand_attention(id)` says that it waits.
- `program.focused()` is the window with the keyboard, and `program.last_used()` the one that had it
  last.

Checked by hand with xfwm4 on Xvfb (2026-12-22): the first window and dialogs get the keyboard, a window
nobody asked for stays behind, and a press on a blocked window leaves its dialog in front.
