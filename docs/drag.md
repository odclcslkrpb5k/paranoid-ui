# Drag and drop: a design, not built

For Quoin's session to review before any of it is written. It follows section 4 of Quoin's
[list](https://github.com/odclcslkrpb5k/quoin/blob/main/docs/toolkit-needs.md). The protocol is XDND 5.

## Dragging out

A view starts a drag in its answer to `Moved`, once the pointer is past `cx.drag_threshold`:

```rust,ignore
let offer = Offer::new()
    .format("x-special/quoin-locations", move || own.clone())
    .later("text/uri-list", |wanted| Message::Wanted(wanted))
    .text(paths);
let drag = Drag::new(offer)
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
- **`program.give(wanted, Some(bytes))`** answers, from any later message; `None` refuses. A `Wanted`
  that is dropped refuses too, so one forgotten or lost with a thread cannot leave a program waiting.
- **What follows the pointer** is a small raised panel with the icon and the label. Its look is the
  theme's. The pointer's shape says copy, move, link, ask or no.
- **Ctrl, Shift and both** ask for copy, move and link, as in GTK 3, if the drag offers them. Escape
  cancels.
- **`on_end`** comes exactly once, unless the window closed: `Dropped(Action)`, `Refused` or
  `Cancelled`. `Dropped(Action::Move)` is what the other program says it did, and is no reason to
  delete anything. The toolkit refuses the old request to delete the original by itself, and has no
  way for an application to accept it.
- **After the drop** the offer lives until the other program says it is finished, its window is gone,
  or 60 seconds pass with nothing asked and nothing owed. The program does not end meanwhile, even
  without windows. A new drag may begin at once: the old offer lives on beside it.

## Dropping in

A view gets two more methods. Both have a default that refuses.

```rust,ignore
fn drag_over(&mut self, cx: &Context<'_>, over: Option<&DragOver<'_>>) -> (Verdict, Response<M>);
fn dropped(&mut self, cx: &Context<'_>, over: &DragOver<'_>) -> Taking<M>;
```

- **`DragOver`** has the point, the formats, the actions offered, and which of them the user asks for.
  `None` means that the drag has left, or was dropped: take the highlight away.
- **`Verdict`** is `No` or `Yes(action)`. An action that was not offered counts as `No`.
- **It is asked again** without any movement after a layout, a scroll or a timer of the view's, for the
  item under a still pointer changes then. Scrolling near an edge is the view's, with its timers.
- **At the drop it is asked once more,** and a `No` refuses the drop, whatever it said before.
- **`Taking::read(want, |got| message)`** reads one format, by the same `Want` and `Got` as pasting.
  `Taking::none()` refuses.
- **The transfer is finished as soon as the data is here,** before the message is handled, so the menu
  may stay open for as long as the user likes. What is reported is always `Copy`, or a failure when
  nothing came: a program that is told "moved" may delete its files.
- **The menu:** the drop counts as input in this window. It gets the keyboard, and `ui.open_menu`
  opens where the drop was.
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

## What another program can do to us

Any X program can send any of these messages, and X cannot say who did.

- Only the window that entered may move, leave or drop. Whatever else arrives is dropped.
- A drop with no accepted position before it is refused.
- Formats are bounded in number, and data at 64 MiB; a program silent for 5 seconds in the middle has
  failed. These are the clipboard's limits, and its code.
- The bytes are only bytes. The toolkit does not read paths, open files or fetch anything.
- A program we drag over that never answers counts as "no", and is sent one position at a time, so
  its queue does not grow.
- Its window may vanish at any moment. That ends the drag, never our program.
- A window blocked by a modal one refuses, as `docs/windows.md` promises.

## Not included

Drops on the root window by proxy (`XdndProxy`), saving straight into a folder (XDS), folders that
open under a waiting drag, dropping on tabs, and drags with any button but the left. Each can be
added without changing the above.

Wayland has copy, move and ask, and no link: there it will not be offered. Nothing above gives a
screen position, and the drag starts from a press, which Wayland demands.

## How it will be tested

- The protocol's two sides are state machines without a connection: property tests give them any
  messages in any order.
- On Xvfb: with ourselves, a second process, GTK 3, GTK 4, Qt and Chromium, both ways, driven by real
  X input. Which of these can run in the gate's image is still to be found out.
- On the owner's desktop: Firefox, and whatever else they use.

## Questions for Quoin

1. When does the C version start to fetch a file on another machine: when the drag starts, when some
   program first asks, or at the drop? Is `Wanted` saying "not dropped yet" enough?
2. Is a drag between two views of one process special anywhere, beyond the items refusing themselves?
3. Should Ctrl and Shift decide without a menu, or does Quoin ask even then?
4. Should a dropped-on window come to the front, or only get the keyboard for its menu?
5. Is one icon and a line of text enough for what follows the pointer?
6. Does anything use dropping on a tab, or a folder that opens while the drag waits on it?
