# The contract between a host and a forme

**Version 1, 2026-12-28. Mainsheet's, Quoin's and Galley's sessions have read the first and the second, and *their names* mark their points. Nothing is built on it before they have read this one.** What Chase is, and why, is in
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
| Both write to a picture, or one is overwritten that is still needed | The forme writes only while it is asked. When the answer is complete the host copies the picture, and then asks again |
| A frame for a size that the window no longer has | It answers a request that said the size |
| Something is done twice, as a forme ended half-way and a new one is asked again | The host does nothing of what it was told before the valid end of the answer (*Quoin*) |
| A forme floods the host | It may say so much for each request, and then waits |
| Nobody can tell whether it hangs | The request is not answered at its deadline |

**What follows is written for a forme that a hostile file has taken over completely.** It is locked in, so its ways out are the host's answers and what the user can be made to do. Each of these has a rule below.

**The lock is Mainsheet's filter, as it is** ([paranoid-sandbox](https://github.com/odclcslkrpb5k/paranoid-sandbox), f6bd989): `read` and `write` on descriptors 0 to 2, and exit. No file, no descriptor and no
memory has to reach a forme after its start, because:

- **the file comes as bytes** on the line, and so do a page's images;
- **the memory for pictures** is there before the lock, in one piece that never changes its length;
- **the fonts** are there before the lock too, in one sealed memory file;
- **the time** is in each request, and the host wakes a forme that wants it.

Tried on 2026-12-28 with an `Editor` of this toolkit in a process under that filter, without a display: see "Measured".

## The start

The host starts a program that it found in the fixed folder (chase.md, 4.4), with an empty environment, and gives it what `confined::start` asks for, and no other descriptor, or it refuses to start:

| Descriptor | What |
|---|---|
| 0 | The fonts: a memory file, sealed against any change |
| 1 | The line: a stream socket, for both ways |
| 2 | A pipe. The first 4 KiB go into the host's log, with control characters shown. The rest is read all the same and thrown away, or the forme would hang in it (*Mainsheet*) |
| 3 | The memory for pictures: a memory file, sealed at its length |

The arguments are `--parent PID --arena-mib N --cpu-seconds N`. The thread that starts a forme lives as long as the host, since the kernel ends a forme with that thread.

**The fonts** are a number of files, one after the other. At the start of the memory file are their count (`u32`), and for each its length in bytes and its number within the file (`u32` each), its family
(0 the desktop's, 1 sans-serif, 2 one width), whether it is bold, whether it is italic, and a 0 (one byte each). The first four are always the desktop's four styles.

**The memory for the picture** has room for one as large as all monitors together, which is the largest room there can be, and at least 1920x1080. Memory that nobody writes to costs nothing. If the monitors become larger, the host starts the forme anew. A picture is there from
the start: rows from the top without gaps, of four bytes a pixel, which are blue, green, red and one that does not count, in sRGB. The first three drafts had four places, as for films, with a number for each and a rule for when one was emptied. All of that went on the day the host's side was
begun: the host copies what changed as soon as the answer is complete, which takes 0.2 ms for 900x650 and 1.3 for 2560x1440 (measured), and then a forme is an ordinary widget for it, with a menu, tips and the keyboard, and several fit into a window.

Then:

1. The forme maps both, reserves its heap, and is locked in. It has not heard of a file yet, not even of its name.
2. It says **ready**: the 8 bytes `forme 1\n`. These bytes have the version in them and are the only thing it says without being asked. Another version is another line, and the host says in
   plain words that the two programs do not fit together.
3. The host checks that the forme is locked in, as `lockdown::is_confined` does. If not, it ends it.
4. The host asks, first with `Look`, then `Room`, then `File`.

A forme may wait after step 3, or after `Room`, for as long as the host likes: it has seen nothing of any file, so it can be kept for whichever comes. **Once it has had a `File` it never gets another file's,** nor another file's state (*Mainsheet*).

## How things are written

- **Numbers** are little-endian: `u8`, `u16`, `u32`, `u64`, and `i32` for places. A **bool** is a `u8`, 0 or 1. A **time** is a `u64`: nanoseconds of the
  monotonic clock, and 0 for none.
- **A text** is its length in bytes, `u32`, and UTF-8. Where a limit is in characters, those are Unicode scalar values. **Bytes** are the same without having to be UTF-8. **A list** is its count, `u32`, and its parts.
- **A colour** is 4 bytes: red, green, blue, opacity.
- **Each message** starts with 8 bytes: the length of what follows them (`u32`), its kind (`u8`), and 3 that are 0.
- Whoever reads a message reads all of it, or refuses it. Too long, a kind that does not exist, a bool of 2, text that is no UTF-8, a byte after the last field: all of these are **nonsense**, and the
  other side is done. The forme exits, and the host ends the forme.

## What the host asks

Each request starts with the same 16 bytes after its head:

| Field | |
|---|---|
| `now`: time | The forme has no other clock. It goes neither back nor on by itself |
| `refresh`: `u32` | Microseconds from one refresh of the screen to the next; 0 if not known |
| `took`: `u32` | Microseconds from the last request to the end of its answer, by the host's clock; 0 before there was one |

| Kind | Fields | |
|---|---|---|
| 1 `Look` | list of (name: text, colour); size of text in 64ths of a pixel: `u32`; scale in 120ths: `u32`; language: text | The theme's colours by the names of `Theme`. A name that a forme does not know it leaves alone; one that it misses is as in the theme "classic". Comes again when any of it changes |
| 2 `Room` | width, height: `u32` | In pixels, each from 1 up, and never more than a place has room for |
| 3 `File` | name: text; type: text; place: text; state: bytes; contents: bytes | The place is a heading to go to, such as `install` for a link to `other.md#install`, and empty for none. With a state it is always empty, or starting anew would jump back to the heading (*Quoin*). Another text of the same file comes in the same way. State is empty, or what the forme said at an earlier time, in an earlier process too |
| 4 `Key` | which: `u8`; character: `u32`; modifiers: `u8`; repeats: bool | |
| 5 `Press` | place: 2 `i32`; button: `u8`; modifiers: `u8`; count: `u8` | The count is 2 for a double click |
| 6 `Release` | place, button | Comes for every press, also outside the room |
| 7 `Move` | place | While no button is held, only from within the room |
| 8 `Leave` | | The mouse is elsewhere |
| 9 `Wheel` | place; across, down: `i32` in 120ths of a step; modifiers; fingers: bool | |
| 10 `Focus` | has the keyboard: bool; window is active: bool | |
| 11 | | Kept for pasting. This version has none: Ctrl+V comes as a key (*Quoin*) |
| 12 `Action` | number: `u32` | The user chose one from what the forme offered |
| 13 `Return` | state: bytes | Back or forward, to a place in this file, as this file's forme said it |
| 14 `Wake` | | The time that the forme named has come |
| 15 `Answer` | ask: `u32`; what came of it: `u8`; bytes | To something that this very process asked for, never to what one before it did (*Quoin*). 0 here it is, 1 there is none. The reason goes into the host's log and not to the forme: a name that is refused and one that does not exist must look the same (*Mainsheet*) |

- **Keys** are numbered as in the enum `Key` of `paranoid-ui-base`: 0 a character, 1 Tab, 2 Enter, 3 Escape, 4 Backspace, 5 Delete, 6 to 9 left, right, up, down, 10 Home, 11 End, 12 and 13 page up and down, 14 the
  menu key, 15 a function key, whose number is then the character. **Modifiers** are bits: 1 Shift, 2 Ctrl, 4 Alt, 8 the Windows key. **Buttons:** 0 left, 1 middle, 2 right. The two at the side are the host's.
- **What waits with the host is put together:** of `Move`, `Room`, `Look` and `File` only the newest is sent, `Wheel` is added up, and nothing overtakes a key or a press that the user made before it.
- **The file** is with the host as a whole before it says a word of it, so a slow disk or a line over ssh is never the forme's trouble. The widget takes the bytes from the application, later than it is made, and not a path: the application can show "N of M" and
  let the user cancel. Of more than 64 MiB the user is told, with a button that opens the file in its own program (*Quoin*). From a disk: opened without waiting, only a plain file, at most one byte more than the limit, and its size and times compared before and after.
- **The host writes without blocking,** and within the request's deadline: 64 MiB for somebody who does not read would hold it for ever. What the forme says before it has been sent all of the request is nonsense, or each could wait for the other
  (*Mainsheet*).
- **A hidden forme** is asked nothing, and its wakes wait. That costs no processor time. **The host may end it whenever it likes** and start it again from its last `State`, which a forme therefore sends each time it changes (*Quoin*).

## What the forme answers

Any number of these, in any order, and then exactly one `Done`. **The host keeps all of it and acts only when a valid `Done` is there.** If the forme ends before, everything is dropped. Only `Working` counts at once (*Quoin*).

| Kind | Fields | |
|---|---|---|
| 1 `Title` | text | Empty: the file's name |
| 2 `Status` | text | For the status line |
| 3 `Notice` | text | Something the user should know, shown above the page until it is closed. Empty: no longer |
| 4 `Problem` | which: `u8` | 1 not a file of mine, 2 damaged. The host shows it in its own words |
| 5 `Actions` | list of (number: `u32`; label: text; shortcut: text; bits: `u8`) | All that it offers now. Bits: 1 can be used, 2 can be checked, 4 is checked, 8 is copying: the host then writes "Copy" itself, and behind it the label, which says what: nothing for what is selected, or "paragraph", "link address" (*Quoin, Galley*). Otherwise an empty label is a line between groups |
| 6 `Menu` | place; list of action numbers | Only in answer to a right press or release, the menu key, Shift+F10 or an action, and once: it takes the keyboard. Over a link the host adds "Open in a new tab" and "Copy the address" itself, with the address above them, and it is the link that was seen when the button went down (*Quoin, Mainsheet*) |
| 7 `Tip` | rectangle: 4 `i32`; text | Shown when the mouse rests there. Empty: none |
| 8 `Pointer` | shape: `u8` | 0 arrow, 1 text, 2 link |
| 9 `State` | bytes; jumped: bool | Where the user is in the file. With `jumped` it is a new entry for Back, and otherwise it replaces the last |
| 10 `Copy` | to: `u8`; text | 0 clipboard, 1 primary selection. See "Who decides" |
| 11 `Follow` | address: text; where: `u8` | The user clicked a link. Once in an answer, and only to a release, or to Enter that is not held. The address is only there to be compared with the one that the host shows. 0 here, 1 in a new tab |
| 12 `Want` | ask: `u32`; what: `u8`; name: text | 0 a file beside this one, by the name as written; 1 an image from the network, by its address; 2 a font that has these characters |
| 13 `Background` | colour | What the host fills the room with where there is no picture yet |
| 16 `Link` | whose: `u8`; address: text | The link under the mouse (0), or the one that the keyboard is on (1). Empty: none. The host shows the one of the two that changed last |
| 14 `Working` | done, of: `u32` | A long step goes on. Moves the deadline, up to a limit. `of` is 0 if not known |

`Done` is kind 15 and has these fields:

| Field | |
|---|---|
| `frame`: bool | There is a picture in the memory for it |
| width, height: `u32` | Of the picture; 0 without one. Not larger than the last room. It may be another size if the forme is not that far yet, and is then shown at the top left, not stretched |
| changed: 4 `i32` | Where it differs from the last picture that this forme sent. Only a help: if it is wrong, something old stays on the screen |
| `used`: bool | Whether it had a use for the key, press or wheel. See "Who decides" for what the host does with the rest. Tab at the last link is not used, so that the keyboard leaves the page (*Quoin*) |
| `wake`: time | Wake me then. 0 is never, and a time that has passed is at once, but after everything that waits, and not before the next refresh |

- **Each picture is shown at once.** A time to show it at, and word of when it was shown, are for films and come with them (*Galley* needs neither).
- **A long piece of work is done in slices.** A forme that needs 200 ms for a page answers after some 10 with what it has, and with a `wake` that has passed. What the user does meanwhile comes first. There are no threads
  under this lock, so this takes their place. What cannot be cut into slices is done as one step, and nothing the user does is answered meanwhile: parsing, an image, the colours of a code block (*Galley*).
- **A forme has no clock, and asks for none** (*Mainsheet*). `now` stands still during a request, and the kernel's own call for the time is not allowed: it can also tell how much processor time another program has used, by which keystrokes could be timed. `Instant::now` often makes no
  call, and on some machines it does, which ends the forme. So **a slice is cut by the amount of work.** The forme counts what it has done, is told at the next request how long that took, and so knows how much to do in 10 ms; it begins with little. The time from one request to the next would not do: wakes come once a refresh, so it
  would be 16 ms whatever was done, and the slices would get ever smaller. All four readers had missed that. Our crate for the forme's side does this, and has one question for whoever writes a forme: is this slice over? It is told the kind of each unit, and learns for each kind by itself: a coloured line costs a hundred times what a row of an image does (*Galley*).
- **One unit of work that takes for ever** is not caught by that, such as a line that a grammar for colours chokes on. The deadline ends the forme then, and the next one must not try the same again. So a forme says **before** a doubtful step what it is about
  to do, in a `State` of the answer before it, and takes that back in the answer after (*Galley*). Two promises make this work, and each gets a test: the host keeps the last `State` of an answer that ended with `Done`, and a `State` without `jumped` is no entry for Back.
- **Wakes come at most once a refresh.** After 20 seconds in which the user did nothing here, a forme gets ten a second at most, and after a minute one, whether it sends pictures or not: nothing in this version moves by itself. `Working` keeps
  them up, within its limit. Otherwise a forme could keep a processor busy for ever, and no deadline would see it (*Mainsheet*).
- **Moving about in a page** is the forme's: it draws its own scrollbars, for only it knows how long the page is. So is finding: Ctrl+F is a key like others, and the bar is in the forme's room. A forme is therefore a whole `Ui` with widgets, and not one `View` (*Galley*).

## Limits

| | At most |
|---|---|
| A request, but `File` and `Answer` | 64 KiB |
| Contents of a file, or of an answer | 64 MiB |
| A message of the forme's | 64 KiB |
| All that it says to one request, but for `Copy` | 256 messages, 1 MiB |
| `Actions` | 64, a label of 100 characters, a shortcut of 30 |
| `Title`, `Status`, `Tip`, `Notice` | 200, 200, 1,000, 1,000 characters |
| `State` | 4 KiB |
| Address of a link | 2,048 bytes |
| `Want` files beside this one | 1,000 for each `File`, 64 under way. The numbers go on rising (*Galley*) |
| `Want` images from the network | 100 for a file over all its formes, 512 bytes each, 8 KiB together |
| `Want` fonts | 32 for a process |
| `Copy`, whose message may be longer than the others | 8 MiB. What is longer is not copied, and the host says so |
| All answers to `Want`, for each `File` | 256 MiB. One thread reads them, one after the other, and never more than is left: otherwise a forme could fill the host's memory (*Mainsheet*) |

**To the host, a list or text that is too long is nonsense. But a document must not be able to end a forme by being long** (*Quoin*): the crate for the forme's side shortens texts, and leaves out addresses that are too long, before they are sent. So
  nobody who writes a forme has to think of it. It also keeps only the last of what is said twice, such as the status, and leaves out what would be over the limits, which both sides read in one place, `paranoid_ui_forme::limits`
  (*Mainsheet*). **To more than it may `Want`** a forme gets "there is none", and is not ended. **Signs that nobody sees, or that turn the direction of writing,** are shown as a sign for that.

| Until it answers | |
|---|---|
| Ready, after its start | 5 s |
| `File` | 20 s |
| Everything else | 5 s |
| With `Working`, as long as it says so at least every 5 s | 60 s |

A deadline is a point in time and not a time for each read.

## Who decides

- **What the user may cause is settled when they act,** not when the request is sent: it waits in the queue beside the request. What a forme says in between changes nothing. The first widget worked it out at sending, and Mainsheet's session showed five ways past the rules, each with a test (2026-12-28).
- **The host believes nothing.** It checks every number, and takes a frame's size only against the room as it was at this very request. It decides nothing by what is in the pictures, which can change while it looks.
  In Rust it makes no slice of that memory, for that alone is undefined while another process can write to it: the X server reads it from the file, or the host reads it into memory of its own (*Mainsheet*).
- **`Follow` opens what the user has seen, or nothing** (*Mainsheet*). After a release that is the link under the mouse as the host showed it before the press, and after Enter the keyboard's as shown before the key. If the address in `Follow` is another, nothing opens: a forme may have forgotten to say that
  the page moved under a resting mouse (*Quoin*). Our crate for the forme's side looks again at what is under the mouse with each new picture. And only one that was shown **unchanged for 0.3 s**; otherwise the click only shows it, or a harmless address could turn into another just before. The server's name is always in sight, however
  long the address, and without what stands before an `@`: `server` of `paranoid-ui-chase` has it, and cuts the front of a long one, as its end tells whose it is. It has a place of its own, which no text of a forme can look like: a tip that says `https://bank.example` is not where addresses are shown. The host judges the address too, and one function in our crate takes the address apart for everybody: `%20`, and the heading after `#`: `http`, `https` and
  `mailto` go to the user's programs; a name goes through the same rules as a file beside this one, and opens as a file in the host. Everything else is refused.
- **`Copy` to the clipboard** is only taken in answer to Ctrl+C, Ctrl+X or an action with the bit for copying that the user chose, and once in an answer; to the primary selection only at the release after a drag, or at a double or triple click. Control characters but tab and line
  ends are left out, and line ends at the end are cut off, so that a paste into a terminal waits for Enter. Otherwise one letter typed would be enough to have a command ready for the next terminal (*Mainsheet*). **What is left:** after Ctrl+C the clipboard has what the forme says, and not what the user saw marked. The host
  cannot tell.
- **`Want` a file beside this one:** the rules of chase.md, 4.3, which `Beside` of `paranoid-ui-chase` has for every host. Below the document's folder, or the repository's, no link is followed. And the host gives it only if it sees by its first bytes that it is a PNG, JPEG, GIF or SVG, and if no part of its name begins with a dot. `.` and `..` are resolved first, and `.github` is allowed, as many projects have their pictures there (*Galley*). An SVG is a text whose first element is `svg`; it can name
  other files, which our codec never reads.
- **`Want` an image from the network** is a way out for what the forme has read, as the address can say anything. So: only addresses that were wanted **before the first answer about a file beside this one** count together, and none of them if the file was opened with a state from another time, which may hold what was read then, or if the host goes to such a state later, and the host asks the user once for these,
  with the servers' names. Each that comes later is asked for by itself, with all of its address (*Mainsheet*). Before the answer and not before the file, for "there is none" tells something as well. The limits above are for the same reason. **All this counts for the file, over all formes that it has had** (*Quoin*): otherwise a forme could write what it read into its state, end itself, and the next would ask as if it had read nothing. Each address counts once. A yes holds until the file is closed: for the next forme too, and when another text of the file comes after a save. Only what is new is asked for then (*Galley*). **What is left:** a file that the user says yes for can tell those servers up to 8 KiB of what is in the file itself.
  Until the answer the forme draws a placeholder.
- **`Want` a font:** the host asks fontconfig and answers with the file. The characters are the document's, but fontconfig is only given their numbers.
- **`Menu`, `Tip`, `Actions`, `Notice`** are drawn by the host, outside or above the forme's room, and marked with the forme's name.
- **Always the host's,** and never heard by the forme (*Quoin*'s list): Ctrl+T, Ctrl+W, Ctrl+N, Ctrl+Q, Ctrl+Shift+T, Ctrl with Page Up and Page Down, Alt with Left, Right, Up and Home, Ctrl+L, everything with the Windows key, and the two buttons at the side of the mouse.
- **A key that the forme did not use** is the host's only if the same forme still has the keyboard: it may come back 5 s late, when the user is elsewhere (*Quoin*). It never becomes a command on files. The host has a short list of what such a key may do.

## The end

- **The host is done:** it closes the line, and the forme exits. Nothing can be unsaved in this version.
- **The forme exits, says nonsense or misses its deadline:** the host ends it, waits for that on a thread, and says which of the three it was. It starts a new one with `Look`, `Room`, `File` with the last state, and `Focus`.
  If that one ends before its first `Done` after `File`, the next gets no state: it is the forme's own bytes, and may be what ended it. **No request is repeated** (*Quoin*): a click would count twice, and an `Answer` or `Wake` belonged to the old one. If it was `Return`, its state is the one that goes into `File`. A release whose press went to the old forme is not sent. Four ends in a row without a picture of the file, six within a minute whatever came between, or twelve while the user does nothing, and the host leaves it at a notice with a button to try again.
- **A forme that has used up its processor time** (signal 24), or whose heap is full, is started anew too. That is not one of the four **only if** it had lived for a minute and sent a picture, and never more than three times without something that the user did in between.
  Otherwise a file that fills the heap at once would have the host start formes without end (*Mainsheet*).
- **The last picture stays** until the new forme has one.

## What is to be built

| Crate | What | Needs |
|---|---|---|
| `paranoid-ui-forme` (built, `crates/forme`) | The bytes: messages to and from them, limits, the checks. For both sides, and for programs without this toolkit | nothing |
| `paranoid-ui-chase` (`crates/chase`) | `Chase`, a widget: starts a forme, asks, shows, menus and tips, deadlines, starting again, and the rules of "Who decides". A crate of its own, so that only programs that show formes have the lock's crate, whose safe functions start one and see whether it is locked in | `paranoid-ui`, `paranoid-ui-forme`, the lock's crate |
| `paranoid-ui-forme-program` (`crates/forme-program`) | For the forme's side: a `Ui` as a forme, the slices, and what shortens texts. The only one that needs `paranoid-sandbox` and draws into one canvas made once | both, and the lock |

In the toolkit itself: `Fonts` from given files with families, and with a font added later (built); the host's part of finding fonts, reading them once for all formes.

**No `unsafe` is needed:** `confined::start` is a safe function (*Mainsheet*, f6bd989).

**For whoever writes a forme:** `panic = "unwind"` in the root manifest, and the list of what may not be used from the sandbox's `clippy.toml`: `Instant`, files, the environment. One trial does not reach every path. The toolkit's drawing side has
none of it (looked through on 2026-12-28), but for the search for fonts, which a forme does not do. **`HashMap`** is in crates that Galley needs. It asks the system for random keys once for each thread, and then keeps them, so our crate for the forme's side makes one before the lock (*Galley* tried it with
Mainsheet's proof). That leans on how the standard library is made: a test makes many maps after the lock, with each C library that is used. If it changes, the forme is ended, which is the safe side (*Mainsheet*).

**To try it:** `cargo run --bin host -- target/debug/plain FILE` in this repository, after `cargo build --bins`. `crates/gallery/src/bin/host.rs` is what an application has to write.

**What the application decides,** with `Told`: whether an address is opened and how, which files beside the shown one it reads (`Told::WantFile`), and what the user is asked for images from the network (`Told::WantImage`; answer `None` for a program without that). `Chase` has seen to all other rules.

## Measured (2026-12-28)

A scratch program outside the repositories: an `Editor` in a process started by `confined::start`, under the filter as it is, and a program that asks it things as above. In this session's container, without a display; so the
times are those until the picture is in the shared memory. A room of 900x650, a text of 1 MB in four scripts.

| | Median | 95 of 100 | Most |
|---|---|---|---|
| Start until it is ready and locked in (once) | 4.2 ms | | |
| 1 MB of text sent as bytes, laid out and drawn (once) | 5.5 ms | | |
| A key, 3,000 of them | 0.8 ms | 1.4 | 2.0 |
| A step of the wheel, 3,000 | 0.7 ms | 1.0 | 2.7 |
| Another size, 600x400 to 1900x1400, 300 | 3.9 ms | 5.7 | 15.5 |
| A photo of 4000x3000, JPEG of 2.9 MB, made fit for 900 pixels, 3 | 53 ms | | 57 |
| The same as a progressive JPEG, 3 | 143 ms | | 147 |
| A PNG of 2000x1500, 4.2 MB, 3 | 68 ms | | 75 |

- **It was locked in all the time,** by the host's own check, and the kernel ended it when it was told to open a file.
- **Reading the four fonts took the host 2 ms,** together with making the memory for pictures. A forme that finds its own fonts took 38 ms to show a file on the virtual screen and 167 on the laptop
  (chase.md, section 7). How much of that this saves has not been measured: those were other programs, and those times go to the screen.
- **Images** are one step each, and that will do for a first version. A large progressive photo is felt, as nothing is answered for a seventh of a second.
- **Memory** (the example forme, `plain`, built later the same day, with one canvas made once): 6 MB when it is ready, 20 with the text of 1 MB shown in 900x650, and 60 after 300 sizes up to 1900x1400. Of that 11 and 18 MB are its own, and the rest is the memory
  for pictures. The trial had 72 and 192, because our `Canvas` asks for 36 MiB at once, which this heap cleared by writing.
- **Exact heights on one thread** (*Galley*, known, on a busy machine): 79 to 144 ms for documents of 200 KB to 2 MB, against 30 to 113 ms with four. One leaf is under 5 ms in 99 of 100 cases. So slices do, and no filter with threads is needed.
- **Not tried:** Galley's page. Colouring code is what will be felt (*Galley*, from its notes): some 3 ms for each KiB, more when a language is first used, and hundreds of ms for a line that a grammar chokes on. Galley colours after a pause, and fewer languages.

## Kept free for the second version

For formes with confined helpers, which may start processes and are not under this lock: the file as an open descriptor, a password, films with sound that go on while hidden, a time to show a picture at and word of when it was, a second layer over a picture, unsaved changes and "may you close?", dragging, input methods,
screen readers, printing, finding from the host's box. Each is a new kind of message, and the line `forme 2` at the start.

## Where this differs from the plan

| chase.md | Here |
|---|---|
| The host passes the file open, not to be written | It sends the bytes. Nothing can be cut short under a reader, ssh is the same as a disk, and the lock needs no hole. It costs a copy, which is within the 5.5 ms for 1 MB below. For files that are read here and there, such as PDFs, version 2 passes them open |
| New buffers for each size | One piece of memory for the largest room there can be, and for one picture |
| Requests have numbers, and answers repeat them; late ones are dropped | One request at a time |
| Input flows as it comes, and frames too | The host asks, the forme answers |
| "Buffer B is yours again" | One picture, which the host copies before it asks again |
| A second filter, with waiting and the clock | The one that there is |
| A forme starts its threads before the lock | It has none |
| Hello both ways, with actions, before the lock | A fixed line after it. Everything else is a request |

## For whoever writes a forme

What the first real page met, Galley's (2026-12-29), under the lock:

- **A library may open a file long after the lock,** and the kernel ends the forme for it. `regex` and `fancy-regex` count the processors when the first pattern is made, and the
  standard library reads a file for that: make one pattern before `start`. The kernel's log names the call. Who made it is found without the lock, by a library for `LD_PRELOAD` around `open64`
  that prints from where it was called.
- **Some work has no measure:** an image of 600 KB with 40 million pixels, a drawing of 1 KB that takes 1.6 s, the first line in a language. Do it as the last of a slice, and say so with
  `Slice::end`: several of them in one slice would add up.
- **A step that never ends costs the whole document:** no answer in time, a new process, the same drawing again, until the host gives up. So name in one answer's `State` what is
  about to be read, and read it in the next. If a new process is given that state, it leaves the thing out, and shows in its place something to be clicked. The host drops a state only if a
  forme ends before it has opened its file. The application keeps states too: a file that is closed in that moment is opened without the image another day, which is why it can be clicked.
- **A forme is laid out before its file comes,** and empty. "Is this page laid out" is another question than "is this document laid out", and a state that is applied to the empty page is lost.

## Finding formes

An installer leaves one small file for each program, in `~/.local/share/paranoid/formes/`, or for packages in `/usr/share/paranoid/formes/` (*Quoin's* proposal). Its name is the
application's id with `.forme`, such as `org.example.Viewer.forme`:

```text
paranoid-forme 1
name=Viewer
program=/home/me/.local/bin/viewer-forme
type=text/markdown
type=text/plain
```

- `name` and `program` stand there once, `type` once or more. The path is absolute, and there are never arguments. An empty line and one that begins with `#` say nothing. Anything
  else, and a name with signs that nobody sees, refuses the entry.
- The two folders are fixed, and no variable of the environment changes them. Not even `HOME`: the home folder is the one that `/etc/passwd` has. A user who is not in that file, but in
  one on a network, has only the formes of packages.
- An entry, its program, every folder above them and every link on the way must belong to the user or root, and nobody else may write to them, or it could be exchanged (*Mainsheet*).
  The one exception: the user's own group may write, if it has the user's name, nobody else is in it, and the file has no list of further people. Ubuntu makes all new files so. All that is judged by
  `/etc/passwd` and `/etc/group`: somebody whom only a directory on a network puts in that group is not seen. Whoever has such a directory installs to `/usr/share`. A line that
  begins with `+` tells of one, and then there is no exception.
- An entry whose program is gone is passed over without a word. What else does not count is told to the host with its reason, and with the folder, link or file that is at fault. A host shows that where the user sees it, and an installer looks for
  its own entry there when it has written it. An ordinary desktop can fail: the set-up of virtual machines may put its own user into the user's group, and then `~/.local` with 775 is
  refused, rightly. `chmod go-w` is the remedy, and `Refused` says so (*Mainsheet*).
- A program is checked again before each start, as much may have changed since the host began. It is started by the descriptor that was checked, so it can be no script.
- The user's own come first, and replace those of packages with the same id. One of the user's that does not count hides nothing: then the package's is used (*Quoin*). If several show one type, the host takes the one whose id the desktop has as the usual program for it, or else
  the first.
- An installer writes an entry only for the usual place. A build for trying out writes none, or two programs would claim one type. It writes to a name with a dot in front, and renames that.

`AllInstalled::read` of `paranoid-ui-chase` does all this. The host finds a file's type itself.

## Questions

None is open. **Images from the network come later** (owner, 2026-12-28): this version has all rules for them, a host answers `None`, and a page shows a placeholder. The program that fetches them is not built.

Answered: 64 MiB, read whole, is right for a tab (*Quoin*). In the lock nothing is overlooked, by reading (*Mainsheet*). Slices will do, and 4 KiB of state (*Galley*). `Want` a font stays, or scripts
outside the fonts of the start would be boxes.
