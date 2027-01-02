# How a release build can still panic

`docs/panic-sites.txt` lists every way, and the gate refuses a new one until it is reviewed and
recorded (AD-2). This is the review of 2026-12-22.

## How it was read

The list names functions, and one line of source can be in it fifty times: a request to the X server
is inlined wherever one is sent, and the gallery holds the whole toolkit once more. So each entry
was traced, by the line numbers in the compiler's output, to where the panic is. There were 2,088
entries, and 163 pairs of a line of ours and a panic. Those were all read, with some 70 lines of
`x11rb` and `unicode-segmentation` that ours reach.

On 2026-12-24 the tool changed: it names the function whose source makes the call, whatever was inlined, and what
it calls there. The same code then had 5,772 entries. They were sorted by what panics and by what is called (35 and
125 of each in our crates), and compared with the kinds below; the lines were not all traced again. No new kind.

On 2026-12-26 drives came to the file dialog, and with them `paranoid-dbus`, which has a review of its own (its `docs/panics.md`). The
420 new entries were sorted in the same way. No new kind.

On 2026-12-27 drop-down lists came, whose popup is a `Ui` within a `Ui`. Of 390 more entries 365 are in the new code, which is there once
for each type of message and each build. They were sorted in the same way. No new kind, but one that was read again: both have the same
fonts in a `RefCell`, so the outer one must have let go of them before it calls the inner one. It has, in every place.

The same day the tree came, with 99 entries, sorted in the same way. No new kind.

Subtitles came the same day, with 341 entries, sorted in the same way. Two things are new. Their shape is worked out on up to four threads that
end before the call does: each is joined by hand, and what one does not bring back is done by the caller, so nothing of a thread's
panic gets out. What is asked of the X server for them are requests like all others
(`x11rb`, below).

When `paranoid-font` came in the place of `skrifa` (the same day), 158 entries came and 272 went. The new ones name two checks of the
standard library, `panic_bounds_check` and `slice_index_fail`, below `Face::parse`. Its source has no index and no slice. In
the list of its own release build neither is there: the compiler had found that they cannot fail, and left them out.

When lines of all scripts came (`line.rs`, `sides.rs`), 301 entries came and 293 went, of the kinds above: what splits a text into what a reader
sees as characters (`unicode-segmentation`), joining strings, and sorting pairs of numbers, whose order cannot contradict itself.

With the editor (2026-12-28) 344 entries came and 154 went, of the kinds above: splitting into characters and words, the standard library's
searching and replacing in a text, its maps, and the fonts that all windows share, borrowed for one call at a time.

Input methods (the same day) brought 613 entries, nearly all of `paranoid-dbus` and the standard library's channels, which the file dialog's drives have had since
2026-12-26. `Sheet` and `Chart` came after them, with entries of the kinds above. One names another check of the
standard library, a division by zero: that is in how it writes a decimal number, below `f64::to_string`. No new kind.

The crate for documents (the same day) brought 52 entries and took one: the standard library's sorting, sets, channels and threads, and reading
into a buffer. One was new and was read: opening a file ends in a check of the standard library's that the descriptor is not -1, and `rustix` has made an error of
every negative one before. Where the crate cuts a recovery file in two, it is just behind an empty line that was found there. A thread that panicked in what the
application gave it is joined, and `finish` says so.

The crate for the bytes of Chase (the same day), which reads what a forme says that may have been taken over, brought no entry at all.

The side of a forme that is shown (the same day) brought 111 entries and took 86, of the kinds above: the standard library's maps and lists checking themselves, and its
cells that are filled once. No new kind. A panic there ends the forme, which the lock's own code catches, and the host goes on.

The host's side (the same day) is generic over its program's messages, as the forme's is over its page: neither was in the list but for a few functions. So two programs came into it,
`plain` and `host`, with 6,231 entries, which are the toolkit once more in each. Those of the two crates themselves were read by kind: starting a process and its thread, channels, `rustix` finding
the kernel's clock, maps checking themselves, and a list from which is removed what was found in it just before. No new kind. No text or number of a forme's reaches one: all of them were checked or bounded
when they were read.

The thread that reads for formes (the same day) brought 183 marked lines. 76 are old ones whose names end in a number of the compiler's, which had changed. The others are the start of a thread,
its channel, and reading into a buffer. `server` and `after` look at a stranger's text: what is listed for them is the standard library's searching for fixed patterns, none of them empty, in valid text. No new kind.

The finding of installed formes (2026-12-29) brought 76: starting a program, reading files and folders, sorting names, taking paths apart, and counting lines of a text of at most 4 MiB. No new kind.

Subtitles that are pictures (the same day) brought 169: the threads that the outline of text has as well, and rows of a picture that are looked through and put together. All sizes are bounded first. No new kind.

Several carets and a block between two lines (2026-12-31) brought 179: `unicode-segmentation` where a layout looks for a word and a place, the standard library's sorting and its hash maps, and room for texts in memory. That review
found one that mattered, though it is no panic but the end of the program: a long text pasted at thousands of carets, or one long line copied for each of them, was put together before it was found to be too much. Now it
stops as soon as it is over what the editor takes, which a test does.

What Tab does in code (2026-12-31) brought 22: room for a text in memory, spaces of which there are 255 at most, and the text's `RefCell`, which is borrowed in a call that calls nothing of the application's. No new kind.

Saving in pieces and recovery of changes (2026-12-31) brought 25 and took as many: the standard library's reading, copying and buffered writing of files, which check numbers of bytes that the system gave, and the system's clock. The lines before a
recovered text are cut off after a line end that was just found there. No new kind. What a file of changes says is counted with checks, and is refused if it is not of the text.

Tabs that go to another process (2026-12-31) brought 55, most of them old ones in functions with other names now. A tab is moved in its list from the index that was just found there. No new kind.

Marks beside an editor's lines (2026-12-30) brought 44: the counting of characters by `unicode-segmentation`, which goes over the same text at each step of the caret, a count of marks in memory, and room for a message in a
queue. No new kind.

Tabs that leave, a window for another process, and one watcher for all documents (2026-12-30) brought 449. Most are `x11rb` once more, in the short connection that asks for the
server's clock, and in what now lies elsewhere as the compiler put it. The others are the standard library's channel, lock, thread and random keys. A tab is taken out of its list at the index that
was just found there. The thread that all documents share can end only by a failure in what belongs to the application, when that is dropped: the next watch then begins a new one, which a test does.

The line to an application in another's window (`crates/guest`, 2027-01-01), which reads what that application says: some forty lines, of which four
are old ones whose parts moved to `crates/bytes`. None is a line of ours. The standard library's maps and queues check themselves. `rustix` checks itself: that a buffer has room (ours has), that no descriptor is -1 (the kernel gives none after a success),
and that the name of the sender's socket has a length that can be. That last one the other side has a say in, as it may give its socket any name: the kernel keeps to 3 to 110 bytes, and a test tries the longest. Starting a thread may end the
process where the standard library says so. Offsets into lists are those of `read_exact_at` and `write_all_at`.

A view of another application, and a window in another program's (`embed.rs` and `served.rs` in `crates/ui`, the same day), brought 501, as each is generic over its program's messages and counted for every program. No new kind: the standard
library's maps, queues, clocks and threads checking themselves, the fonts' `RefCell` as in every view, and x11rb as in every window. A picture is as large as the memory that it is in, which has a limit before anything is asked for.
Closing (the same day) brought 160 more of the same kinds.
Starting installed applications and the row above a view in trouble (2027-01-02) brought some 460, most of them names that changed: the standard library's, as it starts a program, checks itself and its child in many places.
Moving a view (the same day) brought 106: the thread on which a stranger's descriptors are closed, and `rustix`, which asserts that the kernel gives a whole answer to who is at the other end of a socket, as it always does for one of this kind.
Sending a view home (the same day) brought 109 of the same kinds: x11rb as it sets a property, the thread for descriptors, and `time_of`, which looks for a number in a token with the standard library's search, as it did under another name.

The editor's text in shared pieces (2026-12-30) brought 109. The new ones by kind are the text's `RefCell`: it is borrowed only within the methods of `EditorText`, none of which calls anything of the
application's, so no borrow meets another. `Heights::follow` takes parts out of a list at places that it has bounded by its length. The rest is searching for `\r\n`, and what was there under other names.

## What was found

No line of ours was found that outside data can make panic. By kind:

- **Overflow** in `x..` and `enumerate`: counters over a row of pixels or a list in memory. Places
  are within ±2^29, and a list cannot be longer than memory.
- **A slice, an index or `remove` out of range:** each index was found in the same list just before,
  with nothing changed in between. Splitting into chunks: the size is at least 1.
- **`clamp`** with its ends the wrong way round, or not a number: the lower end is 0, the upper a
  size or a distance already found to be larger. Outlines with a point that is not finite are refused
  first, and larger ones than 1,024 pixels not drawn.
- **`RefCell` borrowed twice:** the text of an editor, which is borrowed only inside a call of its own that calls nothing of the application's, and the fonts. A view is called while they are borrowed,
  and cannot borrow them again: it is given no `Ui`, and the compiler lets it keep none.
  The list of a drop-down control is called by its window, which does not borrow them then.
- **Inside the standard library's maps and channels:** its own checks of itself.
- **`x11rb`:** a lock left by a thread that panicked, of which there is none, since one thread has the
  connection; a request that contradicts itself, which `x11rb` writes; and sizes the X server sends.
  We trust the server: it draws our windows and sees every key.
- **`unicode-segmentation`:** its cursor asks for text it was not given. It is given all of it.
- **The gallery** prints why it ends, which panics if its standard error is gone. It is an example.

## What the list leaves out

- **Out of memory** (`tools/panic-crates.txt` says so). It ends the process, whatever we do. What
  strangers send is bounded: 64 MiB for a paste, a drop or a font, 1 MiB for settings, 2,048 pixels a
  side for an image. A window's canvas is asked for in a way that can be refused.
- **`llvm.trap`**, the standard library's stop when it finds itself half changed by another panic.

## What the list cannot see

**A panic inside a dependency's ordinary function.** `x11rb-protocol` has over five hundred places for one. Instead of reading those:

- **The font parser has none of its own** (`paranoid-font`, by its own gate), and each question to it has a limit on its work. Until
  2026-12-27 it was another's, with a thousand places, and every call was contained.
- **Damaged fonts at full speed:** 65514 whole ones and as many read in parts, damaged where their tables are, from the fonts of a
  machine and our fixtures, with checks for overflow (2026-12-27). No panic. Repeat it with the ignored test `damaged_fonts_never_panic`.
- **Damaged fonts of Arabic, Hebrew and Hindi with texts of all scripts,** found by a fuzzer that sees which code each one reaches: 90,000 of
  them (2026-12-27), and 30 seconds more in each run of the gate (`tools/fuzz`). No panic, and no text that is wider than it says.
- **60,000 damaged variants of an emoji font**, tables and pictures: no panic (2026-12-23, with the parser there was before).
- **Image files:** 20,000 damaged ones of all four formats, and 13,467 found on a machine: no panic. The
  codecs have none of their own and are fuzzed where they are made.
- **`unicode-linebreak`** looks up tables with numbers it worked out itself: tried with every character,
  and with every sequence of four of its 42 kinds of character. No panic.
- **200,000 random texts with random styles** laid out, drawn and asked about: no panic.
- **48 million made-up X events**, as another program may send us: no panic. The parser refused only
  kinds that the server lets nobody send, which matters because a refusal ends the program.
- **2.1 million strings** of joined, combining and unassigned characters, shortened and wrapped: no
  panic.

That is evidence and no proof. If something panics all the same, `docs/windows.md` says what becomes
of the program, and how work can outlive it.

## Reviewing a new entry

The entry says in which function of ours it is, and through what. Remove the panic if it can be removed. Otherwise it belongs to a kind above,
or this page needs another.
