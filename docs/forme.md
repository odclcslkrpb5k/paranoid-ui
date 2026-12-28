# The contract between a host and a forme

**Draft 1, 2026-12-28, to be read by Quoin's, Mainsheet's and Galley's sessions. Nothing is built on it before they have.** What Chase is, and why, is in
[chase.md](chase.md); this is its step 6. Where the two differ, this one counts, and the last section says where that is.

The first version is what Galley's page needs in one of Quoin's tabs. It is for formes that read the file themselves and are locked in, such as Galley. What programs with confined helpers
need (Mainsheet, Cartouche, Capstan) comes with a second version, and the last section but one says what is kept free for them.

## The idea

A forme has one line to the host and memory for its pictures, and nothing else. **The host asks, the forme answers, and then the host asks again.** A forme never speaks first.

That one rule does away with most of what the plan had to guard against:

| What could go wrong | Why it cannot |
|---|---|
| An answer to an old request comes late | There is only one request at a time |
| Requests pile up while the forme is busy | They wait with the host, which puts moves of the mouse and changes of size together |
| Both write to a buffer, or a buffer comes back too soon | The host names a free one in each request |
| A frame for a size that the window no longer has | It answers a request that said the size |
| A forme floods the host | It may say so much for each request, and then waits |
| Nobody can tell whether it hangs | The request is not answered at its deadline |

**The lock is Mainsheet's filter, as it is** ([paranoid-sandbox](https://github.com/odclcslkrpb5k/paranoid-sandbox), bf86acc): `read` and `write` on descriptors 0 to 2, and exit. No file, no descriptor and no
memory has to reach a forme after its start, because:

- **the file comes as bytes** on the line, and so do a page's images;
- **the memory for pictures** is there before the lock, in one piece that never changes its length;
- **the fonts** are there before the lock too, in one sealed memory file;
- **the time** is in each request, and the host wakes a forme that wants it.

Tried on 2026-12-28 with an `Editor` of this toolkit in a process under that filter, without a display: see "Measured".

## The start

The host starts a program that it found in the fixed folder (chase.md, 4.4), with an empty environment, and gives it what `confined::run` asks for:

| Descriptor | What |
|---|---|
| 0 | The fonts: a memory file, sealed against any change |
| 1 | The line: a stream socket, for both ways |
| 2 | A pipe. What comes there goes into the host's log, at most 4 KiB, as text whose control characters are shown |
| 3 | The memory for pictures: a memory file, sealed at its length |

The arguments are `--parent PID --arena-mib N`. The thread that starts a forme lives as long as the host, since the kernel ends a forme with that thread.

**The fonts** are a number of files, one after the other. At the start of the memory file are their count, and for each its length in bytes, its face within the file, its family
(0 the desktop's, 1 sans-serif, 2 one width) and its style (0 regular, 1 bold, 2 italic, 3 both), each 4 bytes. The first four are always the desktop's four styles.

**The memory for pictures** is four places of the same length, one after the other. A place has room for a picture as large as all monitors together, which is the largest room there can be, and at least
1920x1080. Memory that nobody writes to costs nothing. If the monitors become larger, the host starts the forme anew. A picture is in its place from the start: rows from the top without gaps, of four bytes a
pixel, which are blue, green, red and one that does not count, in sRGB.

Then:

1. The forme maps both, reserves its heap, and is locked in. It has not heard of a file yet, not even of its name.
2. It says **ready**: the 8 bytes `forme 1\n`. These bytes have the version in them and are the only thing it says without being asked. Another version is another line, and the host says in
   plain words that the two programs do not fit together.
3. The host checks that the forme is locked in, as `lockdown::is_confined` does. If not, it ends it.
4. The host asks, first with `Look`, then `Room`, then `File`.

A forme may wait after step 3, or after `Room`, for as long as the host likes: it has seen nothing of any file, so it can be kept for whichever comes.

## How things are written

- **Numbers** are little-endian: `u8`, `u16`, `u32`, `u64`, and `i32` for places. A **bool** is a `u8`, 0 or 1. A **time** is a `u64`: nanoseconds of the
  monotonic clock, and 0 for none.
- **A text** is its length in bytes, `u32`, and UTF-8. **Bytes** are the same without having to be UTF-8. **A list** is its count, `u32`, and its parts.
- **A colour** is 4 bytes: red, green, blue, opacity.
- **Each message** starts with 8 bytes: the length of what follows them (`u32`), its kind (`u8`), and 3 that are 0.
- Whoever reads a message reads all of it, or refuses it. Too long, a kind that does not exist, a bool of 2, text that is no UTF-8, a byte after the last field: all of these are **nonsense**, and the
  other side is done. The forme exits, and the host ends the forme.

## What the host asks

Each request starts with the same 24 bytes after its head:

| Field | |
|---|---|
| `now`: time | The forme has no other clock. It goes neither back nor on by itself |
| `shown`: time | When the last picture of this forme came on the screen; 0 if not known |
| `slot`: `u8`, 3 zeros | The place that the next picture may be written to, 0 to 3. No other place may be written to: another is on the screen |
| `refresh`: `u32` | Microseconds from one refresh of the screen to the next; 0 if not known |

| Kind | Fields | |
|---|---|---|
| 1 `Look` | list of (name: text, colour); size of text in 64ths of a pixel: `u32`; scale in 120ths: `u32`; language: text | The theme's colours by the names of `Theme`. A name that a forme does not know it leaves alone; one that it misses is as in the theme "classic". Comes again when any of it changes |
| 2 `Room` | width, height: `u32` | In pixels, each from 1 up, and never more than a place has room for |
| 3 `File` | name: text; type: text; state: bytes; contents: bytes | Another text of the same file comes in the same way. State is empty, or what the forme said at an earlier time, in an earlier process too |
| 4 `Key` | which: `u8`; character: `u32`; modifiers: `u8`; repeats: bool | |
| 5 `Press` | place: 2 `i32`; button: `u8`; modifiers: `u8`; count: `u8` | The count is 2 for a double click |
| 6 `Release` | place, button | Comes for every press, also outside the room |
| 7 `Move` | place | While no button is held, only from within the room |
| 8 `Leave` | | The mouse is elsewhere |
| 9 `Wheel` | place; across, down: `i32` in 120ths of a step; modifiers; fingers: bool | |
| 10 `Focus` | has the keyboard: bool; window is active: bool | |
| 11 `Paste` | text | Only as an answer to a key or menu of the user's |
| 12 `Action` | number: `u32` | The user chose one from what the forme offered |
| 13 `Return` | state: bytes | Back or forward, to a place in this file |
| 14 `Wake` | | The time that the forme named has come |
| 15 `Answer` | ask: `u32`; what came of it: `u8`; bytes | To something it asked for. 0 here it is, 1 no such thing, 2 not allowed, 3 too large, 4 the user said no, 5 failed |

- **Keys** are numbered as in the enum `Key` of `paranoid-ui-base`: 0 a character, 1 Tab, 2 Enter, 3 Escape, 4 Backspace, 5 Delete, 6 to 9 left, right, up, down, 10 Home, 11 End, 12 and 13 page up and down, 14 the
  menu key, 15 a function key, whose number is then the character. **Modifiers** are bits: 1 Shift, 2 Ctrl, 4 Alt, 8 the Windows key. **Buttons:** 0 left, 1 middle, 2 right. The two at the side are the host's.
- **What waits with the host is put together:** of `Move`, `Room`, `Look` and `File` only the newest is sent, `Wheel` is added up, and nothing overtakes a key or a press that the user made before it.
- **The file** is read by the host once, on a thread, before it says a word of it, so a slow disk or a line over ssh is never the forme's trouble. More than 64 MiB the host does not send; it says so itself.
- **A hidden forme** is asked nothing, and its wakes wait. That costs no processor time.

## What the forme answers

Any number of these, in any order, and then exactly one `Done`:

| Kind | Fields | |
|---|---|---|
| 1 `Title` | text | Empty: the file's name |
| 2 `Status` | text | For the status line |
| 3 `Notice` | text | Something the user should know, shown above the page until it is closed. Empty: no longer |
| 4 `Problem` | which: `u8` | 1 not a file of mine, 2 damaged. The host shows it in its own words |
| 5 `Actions` | list of (number: `u32`; label: text; shortcut: text; bits: `u8`) | All that it offers now. Bits: 1 can be used, 2 can be checked, 4 is checked. An empty label is a line between groups |
| 6 `Menu` | place; list of action numbers | Opens at a right click or the menu key |
| 7 `Tip` | rectangle: 4 `i32`; text | Shown when the mouse rests there. Empty: none |
| 8 `Pointer` | `u8` | 0 arrow, 1 text, 2 link |
| 9 `State` | bytes; jumped: bool | Where the user is in the file. With `jumped` it is a new entry for Back, and otherwise it replaces the last |
| 10 `Copy` | to: `u8`; text | 0 clipboard, 1 primary selection. Only in answer to a key, a press or release, or an action |
| 11 `Follow` | address: text; where: `u8` | The user clicked a link. Only in answer to a press, release, key or action. 0 here, 1 in a new tab |
| 12 `Want` | ask: `u32`; what: `u8`; name: text | 0 a file beside this one, by the name as written; 1 an image from the network, by its address; 2 a font that has these characters |
| 13 `Background` | colour | What the host fills the room with where there is no picture yet |
| 14 `Working` | done, of: `u32` | A long step goes on. Moves the deadline, up to a limit. `of` is 0 if not known |

`Done` is kind 15 and has these fields:

| Field | |
|---|---|
| `frame`: bool | There is a picture in the place that the request named |
| width, height: `u32` | Of the picture; 0 without one. Not larger than the last room. It may be another size if the forme is not that far yet, and is then shown at the top left, not stretched |
| changed: 4 `i32` | Where it differs from the last picture that this forme sent. Only a help: if it is wrong, something old stays on the screen |
| `at`: time | Not to be shown before; 0 at once |
| `used`: bool | Whether it had a use for the key, press or wheel. What it did not use is the host's, such as a shortcut |
| `wake`: time | Wake me then. 0 is never, and a time that has passed is at once, but after everything that waits |

- **At once and at a time** is one way of showing for each picture, as `Surface` has it.
- **A long piece of work is done in slices.** A forme that needs 200 ms for a page answers after some 10 with what it has, and with a `wake` that has passed. What the user does meanwhile comes first. There are no threads
  under this lock, so this takes their place.
- **A forme keeps count of what is in each place.** It draws what has changed since that place was last written. No other forme ever wrote there.
- **Moving about in a page** is the forme's: it draws its own scrollbars, for only it knows how long the page is.

## Limits

| | At most |
|---|---|
| A request, but `File` and `Answer` | 64 KiB |
| Contents of a file, or of an answer | 64 MiB |
| A message of the forme's | 64 KiB |
| All that it says to one request | 256 messages, 1 MiB |
| `Actions` | 64, a label of 100 characters, a shortcut of 30 |
| `Title`, `Status`, `Tip`, `Notice` | 200, 200, 1,000, 1,000 characters |
| `State` | 4 KiB |
| Address | 2,048 bytes |
| `Want` | 1,000 for a file, 64 under way |
| `Copy` | 64 KiB. More comes with a later version |

A list or text that is too long is nonsense, and not cut: a forme of ours that sends one has a mistake that we want to see. **Signs that nobody sees, or that turn the direction of writing,** are shown as a sign for that.

| Until it answers | |
|---|---|
| Ready, after its start | 5 s |
| `File` | 20 s |
| Everything else | 5 s |
| With `Working`, as long as it says so at least every 5 s | 60 s |

A deadline is a point in time and not a time for each read.

## Who decides

- **The host believes nothing.** It checks every number, and takes a frame's size only against the room it gave. It decides nothing by what is in the pictures, which can change while it looks.
- **`Follow`:** the host judges the address, and shows it. `http`, `https` and `mailto` go to the user's programs; a name goes through the same rules as a file beside this one, and opens as a file in the host. Everything else is refused.
- **`Want` a file beside this one:** the rules of chase.md, 4.3. Below the document's folder, or the repository's, no link is followed.
- **`Want` an image from the network:** the host asks the user, once for the file and with the servers' names, and starts the program that fetches. Until then the answer waits, and the forme draws a placeholder.
- **`Want` a font:** the host asks fontconfig and answers with the file. The characters are the document's, but fontconfig is only given their numbers.
- **`Menu`, `Tip`, `Actions`, `Notice`** are drawn by the host, outside or above the forme's room, and marked with the forme's name.
- **Always the host's:** closing, tabs, Alt with the arrows, Ctrl+L, and next and previous file. The forme does not hear of them. While a forme has the keyboard, no key acts on the file itself (Delete, F2, Ctrl+X).

## The end

- **The host is done:** it closes the line, and the forme exits. Nothing can be unsaved in this version.
- **The forme exits, says nonsense or misses its deadline:** the host ends it, waits for that on a thread, and says which of the three it was. It starts a new one with `Look`, `Room` and `File` with the last state, and then the request that failed.
  If that fails again, the request is dropped. Four ends in a row without a frame in between, and the host leaves it at a notice with a button to try again.
- **The last picture stays** until the new forme has one.

## What is to be built

| Crate | What | Needs |
|---|---|---|
| `paranoid-ui-forme` | The bytes: messages to and from them, limits, the checks. For both sides, and for programs without this toolkit | nothing |
| in `paranoid-ui` | `Chase`, a widget: starts a forme, asks, shows, menus and tips, deadlines, starting again | `paranoid-ui-forme` |
| `paranoid-ui-forme-program` | For the forme's side: a `View` as a forme. The only one that needs `paranoid-sandbox` and has the one `unsafe` call that it asks for | both, and the lock |

In the toolkit itself: `Buffers` in one memory file of a fixed length; `Fonts` from given files with families, and with a font added later; the host's part of finding fonts, reading them once for all formes.

**The rule against `unsafe`:** `confined::run` is an `unsafe fn`, to be called as the first thing in `main`. This repository forbids `unsafe`, so that one call is made in the forme's own `main`, or by a macro of the sandbox's. *For Mainsheet's
session to say:* could the crate offer a safe way in?

## Measured (2026-12-28)

A scratch program outside the repositories: an `Editor` in a process started by `confined::run`, unchanged, and a program that asks it things as above. In this session's container, without a display; so the
times are those until the picture is in the shared memory. A room of 900x650, a text of 1 MB in four scripts.

| | Median | 95 of 100 | Most |
|---|---|---|---|
| Start until it is ready and locked in (once) | 4.2 ms | | |
| 1 MB of text sent as bytes, laid out and drawn (once) | 5.5 ms | | |
| A key, 3,000 of them | 0.8 ms | 1.4 | 2.0 |
| A step of the wheel, 3,000 | 0.7 ms | 1.0 | 2.7 |
| Another size, 600x400 to 1900x1400, 300 | 3.9 ms | 5.7 | 15.5 |

- **It was locked in all the time,** by the host's own check, and the kernel ended it when it was told to open a file.
- **Reading the four fonts took the host 2 ms,** together with making the memory for pictures. A forme that finds its own fonts took 38 ms to show a file on the virtual screen and 167 on the laptop
  (chase.md, section 7). How much of that this saves has not been measured: those were other programs, and those times go to the screen.
- **Memory:** 116 MB for the process at the end, after 300 sizes; its heap had given out 164 MB. **That is much.** That heap never joins pieces again. To be looked at before this is built.
- **Not tried:** images, a font that is added later, Galley's page. Its heights are worked out by four threads today, and there are none here. If slices are not enough, a second filter with `futex` is the way, and
  that is for Galley to measure.

## Kept free for the second version

For formes with confined helpers, which may start processes and are not under this lock: the file as an open descriptor, a password, films with sound that go on while hidden, a second layer over a picture, unsaved changes and "may you close?", dragging, input methods,
screen readers, printing, finding from the host's box. Each is a new kind of message, and the line `forme 2` at the start.

## Where this differs from the plan

| chase.md | Here |
|---|---|
| The host passes the file open, not to be written | It sends the bytes. Nothing can be cut short under a reader, ssh is the same as a disk, and the lock needs no hole. It costs a copy, which is within the 5.5 ms for 1 MB below. For files that are read here and there, such as PDFs, version 2 passes them open |
| New buffers for each size | One piece of memory for the largest room there can be |
| Requests have numbers, and answers repeat them; late ones are dropped | One request at a time |
| Input flows as it comes, and frames too | The host asks, the forme answers |
| "Buffer B is yours again" | The host names a free one |
| A second filter, with waiting and the clock | The one that there is |
| A forme starts its threads before the lock | It has none |
| Hello both ways, with actions, before the lock | A fixed line after it. Everything else is a request |

## Questions

1. *Quoin:* is a file of 64 MiB at most, read whole, right for a tab? Where is the fixed folder for programs that are installed for one user, which `install.sh` does? Do your keys need more to be always the host's?
2. *Galley:* can the page be laid out in slices, what is in sight first? What does `State` need beyond 4 KiB? Do links to a heading in another file need more than `Follow`?
3. *Mainsheet:* is something in the lock overlooked, when it is fonts that are on descriptor 0 and the memory for pictures is some hundred MB of addresses? The limits on processor time (an hour) and memory: are they yours or ours to set?
   And the heap, see above.
4. *All:* what is missing for the first version, and what could be left out of it?
