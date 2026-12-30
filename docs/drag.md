# Drag and drop

The code is `crates/ui/src/drag.rs`, and for X11 `crates/x11/src/drag.rs` and `drags.rs`. Quoin's
session reviewed the design on 2026-12-22, and changed how a drag ends. It follows section 4 of Quoin's
[list](https://github.com/odclcslkrpb5k/quoin/blob/main/docs/toolkit-needs.md). The protocol is XDND 5.

## Dragging out

A view starts a drag in its answer to `Moved`, once the pointer is past `cx.drag_threshold`:

```rust,ignore
let drag = Drag::new()
    .format("x-special/quoin-locations", move || own.clone())
    .later("text/uri-list", Message::Wanted)
    .text(paths)
    .actions(&[Action::Copy, Action::Move, Action::Link, Action::Ask])
    .label("3 items")
    .icon(icon)
    .on_end(Message::DragEnded);
Response::none().message(Message::Dragging(items)).drag(drag)
```

- **Only from a press.** An answer to anything but `Moved` with a button down starts nothing. The view
  gets `Cancelled`: the press now belongs to the drag, and no release follows.
- **Messages in the same response** are handled before the drag moves, so the application can note
  what is being dragged. That is how it says "no" over the items themselves.
- **`later`** is for bytes that are not there yet. When another program asks for them, the message
  brings a `Wanted`, which says whether the drop has happened yet: some programs look at the data
  during the drag, and a download may not be worth starting for that.
- **`wanted.give(Some(bytes))`** answers, from any thread; `None` refuses. If the last copy of a
  `Wanted` is dropped unanswered, that refuses too, so one forgotten or lost with a thread cannot
  leave a program waiting.
- **What follows the pointer** is a small raised panel with the icon and the label. Its look is the
  theme's. The pointer's shape says copy, move, link, ask or no.
- **Ctrl, Shift and both** ask for copy, move and link, as in GTK 3, if the drag offers them. With no
  key held it is copy if that is offered, and otherwise the first action of the list. Escape cancels.
- **`on_end`** comes exactly once, whatever becomes of the window, and like `on_closed` it names the
  window even if that is gone:
  - `Cancelled`: the user gave up with Escape, or the window went. `Nowhere`: it was let go where nobody takes it. `Refused`: the other
    program took nothing after all. Only after these three is it safe to delete files that were made for the drag.
  - `Dropped(Action)`: it has the data. Many programs say so before they begin to copy what the data
    names. `Move` is what it says it did, and no reason to delete anything.
  - `Lost { given }`: dropped, and never heard of again. If data was given, that program may still be
    using what it names. `Cancelled` and `Refused` never come in that case.
- **Deleting the original** is the application's own affair. The toolkit refuses the old request for
  it by itself, and has no way for an application to accept it.
- **After the drop** the offer lives until the other program says it is finished, its window is gone,
  or 60 seconds pass with nothing asked and nothing owed. The program does not end meanwhile, even
  without windows. A new drag may begin at once: the old offer lives on beside it.

## Dropping in

A view gets two more methods. Both have a default that refuses.

```rust,ignore
fn drag_over(&mut self, cx: &Context<'_>, over: Option<&DragOver>) -> (Verdict, Response<M>);
fn dropped(&mut self, cx: &Context<'_>, over: &DragOver) -> Taking<M>;
```

- **`DragOver`** has the point, the formats, the actions offered, and which of them the user asks for.
  `None` means that the drag has left, or was dropped: take the highlight away.
- **`Verdict`** is `No` or `Yes(action)`. An action that was not offered counts as `No`.
- **It is asked again** without any movement after an event or timer of the view's, `update_view`, or
  a change of its room, for the item under a still pointer may be another then. Scrolling near an edge is the view's, with its timers.
- **At the drop it is asked once more,** and a `No` refuses the drop, whatever it said before.
- **`Taking::read(&formats, |got| message)`** reads the first of these formats that there is.
  `Taking::none()` refuses.
- **The transfer is finished as soon as the data is here,** before the message is handled, so the menu
  may stay open for as long as the user likes. What is reported is always `Copy`, or a failure when
  nothing came: a program that is told "moved" may delete its files.
- **The menu:** `ui.open_menu` opens where the drop was. The menu holds the keyboard while it is open,
  as every menu does. The window neither comes forward nor gets the focus, so afterwards the
  keyboard is where it was, in another program perhaps.
- **If the window closes** or is blocked by a modal one before the data is here, there is no message.
- **Data that comes late** may find the view changed. The message must carry the folder that was under
  the pointer, not its place.

Other widgets, such as the path bar's buttons, take a rule instead of code, which the application
changes when it likes:

```rust,ignore
ui.accept_drops(button, Accept::first_of(&FORMATS).actions(&[Action::Ask, Action::Copy, Action::Move]),
    move |got| Message::DroppedOn(folder.clone(), got))?;
ui.refuse_drops(button)?;
```

The first action in that list that is offered is the answer. The widget is drawn with
`Theme::drop_target` around it.

## Tabs that leave their window

```rust,ignore
let bar = TabBar::new()
    .on_move(Message::TabMoved)          // Within the bar.
    .on_leave(Message::TabOut)           // Out of all bars: make a window for it.
    .on_arrive(Message::TabCame);        // From another window, or another bar of this one, and before which tab.
```

- **A tab that is pulled out of its bar,** by more than the bar is high, becomes a drag. It goes back to the place that it had, and stays there: the toolkit moves nothing between
  windows, as only the application knows what belongs to a tab. At `on_arrive` add a tab with its page to the new bar first, and then remove the old one.
- **`on_leave`** comes when it is let go anywhere else: over another program, the desktop, or another part of a window. There is no place on the screen with it, as Wayland has none to
  give: a new window goes where the window manager puts it.
- **Escape gives up,** and there is no message.
- **Other programs get nothing.** They are offered a format with a random name that only the running program knows, and with nothing in it. So no other program's tab can come in either.
- A bar with `hides_single` is not there with one tab, and then nothing can be dropped on it.

## What another program can do to us

Any X program can send any of these messages, and X cannot say who did.

- Only the window that entered may move, leave or drop. Whatever else arrives is dropped.
- A drop with no accepted position before it is refused.
- Formats are bounded in number, and data at 64 MiB; a program silent for 5 seconds in the middle has
  failed. These are the clipboard's limits, and its code. The first byte may take 30 seconds, since
  the data may have to be fetched.
- The bytes are only bytes. The toolkit does not read paths, open files or fetch anything.
- A program we drag over that never answers counts as "no", and is sent one position at a time, so
  its queue does not grow.
- Its window may vanish at any moment. That ends the drag, never our program.
- A window blocked by a modal one refuses, as `docs/windows.md` promises.

## Not included

Drops on the root window by proxy (`XdndProxy`), saving straight into a folder (XDS), folders that
open under a waiting drag, dropping files on tabs, and drags with any button but the left. Each can be
added without changing the above.

Wayland has copy, move and ask, and no link: there it will not be offered. Nothing above gives a
screen position, and the drag starts from a press, which Wayland demands.

## What has been tried

- The source's side is a state machine without a connection. A property test gives it any messages in
  any order: each window it enters hears a whole story, and the drag ends once.
- On Xvfb, with real X input, in the gate: between two of our programs, within one, and with GTK 3
  both ways; and programs that hang, vanish, lie about who they are, or drop what they never entered
  with.
- By hand on 2026-12-22: GTK 4.14, Qt 6.4 and Chromium, both ways. The first two are ignored tests in
  `crates/x11/tests/drag.rs`, for a machine that has them. That each takes "ask" for an answer is
  tested with both versions of GTK; Qt and Chromium do not offer it.
- **Not tried:** Firefox, a window manager, a compositor, several monitors. Chromium's page heard that
  its drag ended with nothing, though we took it and said so. It heard the same when it dragged onto
  itself, so this X server may be the cause: look again on a desktop.
