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
- **`program.raise(id)`** brings a window that is open to the front.
- **`fixed()`:** the user cannot change the size, which grows and shrinks with what the widgets need.
- **`popup()`:** no frame, at the pointer, and inside what panels leave free. It has the mouse and
  keyboard until it closes, whichever window had them before. If another program holds the keyboard,
  as the owner of a hotkey does for a moment, it tries for a second. Then it closes, or with `on_no_hold` the application
  is told and it stays, without the keyboard.
  A press outside it, Escape, and any other window that this program opens close it too. With
  `on_close` the application decides. Wayland has nothing like it for a key pressed elsewhere.
- **`ui.set_fullscreen(true)`** asks the window manager for all of the monitor that the window is on. It may refuse, and the
  user may do and undo it there: `on_fullscreen` and `is_fullscreen` say what is so.
- **`ui.hide_pointer(after, message)`** hides the pointer once it has rested, over the window or outside, for so long, until the mouse is
  used. Not while a button is held or a menu is open. The message is for hiding with it what is there for it.
- **A window grows** when its widgets need more room than it has.
- **`Dialog`** makes the common kind: a heading, a text, buttons that close it. Enter presses the
  default button, unless the widget with the keyboard uses it. Escape does what closing does, in
  windows that have a parent.

## In another program's window

A window can be shown in that of another program, such as a file manager's: [embedding.md](embedding.md). To the application it is a window like any other. What only a window of its own can do, such as having all of the
monitor, does nothing there.

**Closing** is the same for both. `on_close` asks; then `program.allow_close(id)` or `program.keep_open(id)`. A window of its own closes with `allow_close`, and one in another program's when that says so. So throw nothing away before
`on_closed`.

## An icon in the tray

```rust,ignore
let tray = Tray::new("Jackstay", icon_48).icon(icon_22).on_click(Message::Show).menu(menu);
program.set_tray(Some(tray))?;
```

- **Its messages** have no window as their source.
- **To change it,** its menu or its tip, set it again. `None` takes it away.
- **It keeps nothing running:** hold a `KeepAlive`, for the panel may start later, or never.
- **In the panel's own colour:** `.symbolic(shape_48).symbolic(shape_22)` gives the picture as a shape too. Only its opacity
  counts, and the panel says the colour (`_NET_SYSTEM_TRAY_COLORS`), also when that changes. With a panel that says none, the
  others are shown as they are.
  Xfce's panel (4.18 and 4.20, by its source) says it when it starts and when it is turned, and not at a change of theme: the
  icon has the new colour once the panel was restarted.
- **The panel** decides on the size. Give the picture in a few sizes: one is scaled down if it must
  be, and never up. If the panel ends, the icon is back when another starts.

Tried with Xfce's panel 4.20.7 on a real desktop ([jackstay.md](jackstay.md)), and with 4.18.4 on Xvfb, with and
without a compositor (2026-12-22): the picture, its
clear corners, the tip, the menu, a popup window at a click, and the panel started again. The picture
was also right in stalonetray, which has no opacity.

## Asking for a file

`FileRequest::open()`, `open_several()`, `save("name.md")` or `choose_folder()` says what for, `folder`
where to start (otherwise where this program's last answer was), and
`only("Markdown files", &["md"])` what to list first. `start` opens the dialog; the documentation of
`FileDialog` shows the few lines an application needs. It gives paths, and touches none of these files
itself. `private()` keeps them out of the desktop's list of recent files, where every program can see them.

- **The file system is asked on threads,** so a network folder that does not answer stops nothing. The
  user can go elsewhere meanwhile.
- **Only folders and regular files are offered,** also by a typed path. Opening a pipe or a device can
  stop a program for good.
- **What is there may change** between the look and the use: `replaces` says what the user agreed to. If
  it is false, create the file with `create_new`.
- **Names that are no text** are opened as they are. Signs in them that would not show, or would turn
  the rest around, are shown as a sign for that.
- **Drives** that are not mounted are among the places, and one click mounts them and goes there. They are those of GTK's
  dialog, with its names: gvfs says which there are, on the session's bus. One that is encrypted asks for its password,
  and only gvfs itself can have it asked. Closing the dialog gives up what is on its way. Without gvfs there is what is
  mounted.
- **The path** is a row of buttons as in Quoin, from home or the root down. After a step up it still leads to
  where the user was. What has no room is in a menu behind "…".
- **One button sorts:** by name, by date with the newest first, or by size with the largest first. A click goes to
  the next of these.
- **Each place is listed once.** Bookmarks to the standard folders, which many desktops write, are left alone in
  the file and not shown again.
- **A name typed** selects the first that starts so. `~`, `..` and whole paths work too.

## Keys that are held

The window system says when a key repeats. What is meant once is not done again then: Enter, Escape, a letter with Alt, and Space
on a button. So the Enter that opened a dialog does not answer it as well. All other keys go on. A view is told by
`cx.is_repeat`.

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
- **A panic in `update`** goes through `run`, which drops the application and closes every window. The
  toolkit does not catch it and carry on: nobody knows what state it left (ER-9). Work that must
  outlive it belongs to `main`, not to the application: keep the handles of its threads there, call
  `run` within `catch_unwind`, wait for the threads afterwards, and end with a failure. `run` may be
  called again, with a window that says what happened. Tried on 2026-12-22. A process of its own
  protects the work from more than panics.

## The keyboard

- A window that answers what the user did gets the keyboard: one opened for a message from a widget or
  a menu, or for what `paste` brought.
- When a thread was in between, `program.moment()` goes with the work and comes back to
  `Window::answers`.
- The first windows of a program are left to the window manager, which knows how it was started: those opened at once, or else the
  first one, if it comes within a minute. Later the user is at something else.
- Any other window opens without the keyboard. `program.demand_attention(id)` says that it waits.
- `Window::on_focused(message)` tells each time that a window gets the keyboard: to look at a file again, say (`Document::look`).
- `program.focused()` is the window with the keyboard, and `program.last_used()` the one that had it
  last.

Checked by hand with xfwm4 on Xvfb (2026-12-22): the first window and dialogs get the keyboard, a window
nobody asked for stays behind, and a press on a blocked window leaves its dialog in front.

- **Dead keys and the Compose key** type what they do in every X11 program, by the same files: the user's
  `~/.XCompose`, or else the one of the language. The application gets the character that comes of it.
  Escape and Backspace take back what was begun, and so does going to another window. An accent that
  does not go on a letter is typed before it. Compared with libxkbcommon for every rule of six languages
  (2026-12-23).
- **Layouts for Greek, Russian and others** that send X11's old names for letters work too.

## Starting other programs

```rust,ignore
let launch = Launch::new("GIMP").desktop_file("gimp.desktop").announced();
program.launch(launch, move |token| Message::Start(token, files.clone()));
// And with the token:
token.give_to(&mut command);
if command.spawn().is_err() {
    token.failed();
}
```

- **A token** says when the user asked, so that the window manager can put the new window in front, or
  leave it behind if they have since turned to something else. It serves one program: ask for one for
  each.
- **It comes by message,** since Wayland will take a moment to make one. The message has no window as
  its source, and comes even if the one that asked has closed.
- **It answers what the user did just now.** After a download, say `Launch::answers(moment)`, as with
  windows.
- **`announced()`** is for programs whose desktop file has `StartupNotify=true`. The desktop then shows
  that something is starting, until the program says it has appeared, or for 30 seconds.
- **`failed()`** ends that at once. So does dropping the last copy of a token nobody used.
- **D-Bus activation** has a place for `token.as_str()`.
- **`without_token(&mut command)`** is for every other program: a helper, a shell. They inherit the
  token this program was started with, and could take it for theirs. We cannot take it out of our own
  environment: that is `unsafe`.
- **Being started** needs nothing from the application. The first window carries the token, and the
  desktop is told when it is shown, or that the program runs without one.

### A command that hands over to a program that runs

`foresheet FILE` asks the Foresheet that runs to open the file, and ends. The user looks at the command, and the window belongs to the other process:

```rust,ignore
// In the command, which needs no display. Send it along with the file:
let token = given_token();
// In the program that runs, for the message that brings both:
program.asked_by(token.as_deref());
program.raise(window);              // or `program.open(..)`
```

- **Until that message is dealt with,** what is raised or opened answers what the user did there: it gets the keyboard, and the desktop stops showing that something starts.
- **Without a token** the command came from a terminal, say, and counts as just now. Only believe that of a command of the same user that asked a moment ago.
- On Wayland the token will be needed.

Checked by hand with xfwm4 on Xvfb (2026-12-30), focus stealing prevention on and off: a window opened so gets the keyboard, and one opened without `asked_by` stays behind the window in use.

Checked by hand with xfwm4 on Xvfb (2026-12-22): a program started from a menu comes up in front. With
focus stealing prevention on, which is not xfwm4's default, one started for a click long past opens
behind the window in use.
