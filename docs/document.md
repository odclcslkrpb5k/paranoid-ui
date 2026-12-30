# Documents

`paranoid-ui-document` is for programs that edit text files: reading in several encodings, saving in one step, noticing what other programs
write, and a recovery file for accidents. It is a crate of its own in `crates/document`, needs only `rustix`, and knows nothing of windows or of
the toolkit. `crates/gallery/src/bin/notes.rs` is a small editor made with it and `Editor`; start there.

```rust,ignore
let (document, text) = Document::open(path, 64 << 20)?;
// text.text, text.encoding, text.is_guess, text.version
let saved = document.save(&new, text.encoding, Over::Version(text.version))?;
// The next save replaces saved.version.
```

**All of it may wait for a disk or a network,** so call it on a thread. `Recovery`'s `changed`, `keep` and `clear` do that themselves.

## Reading

- **What is not edited stays the same to the byte.** The text, saved with the encoding that it came with, gives the same file. Line ends are left alone:
  `Editor` keeps them.
- **Encodings:** UTF-8, UTF-8 and UTF-16 with a byte order mark, and Windows-1252. The last one is what is left when a file is not UTF-8 and
  does not say what it is. Then `is_guess` is true: tell the user. `read(Some(encoding))` reads it as the user says.
- **Refused:** more bytes than allowed, a folder, a pipe, a device, and what has bytes that no text has.
- **Not there:** Shift JIS, Big5, KOI8 and other old encodings. Such a file opens as Windows-1252, looks wrong, and is still saved as it was where nobody
  edits it. Ask if you need one.

## Saving

- **All or nothing.** The new text goes into a file without a name beside the old one, is written to the disk, and then takes its place. If the program is killed or
  the disk is full, the old file is there, and no scraps (killed 80 times while saving, by hand).
- **Over what,** says each save: the version that the text was made from. If the file holds something else by now, `SaveError::Changed` comes back and
  nothing is written. A version goes by contents, so a file that was only touched, or changed back, is no conflict. Somebody who saves at the very
  same moment is noticed too, where the file system can swap two files (ext4, Btrfs, XFS, tmpfs). Elsewhere there is a moment left.
- **So one save at a time:** the next one needs the version that this one returns. See `is_saving` in `notes.rs`.
- **What stays:** permissions, owner, attributes and lists of who may do what (ACLs), and a link that leads to the file.
- **When one of these could not stay, the file itself is written into,** and `Saved::in_place` says why: it has a second name, it is somebody else's,
  or nothing may be made in its folder. Room for all of it is asked for first. If the machine stops at that moment the file may be half of each, and the
  recovery file is what is left. **`document.in_place()` says so before,** and why: then have a recovery copy on the disk first (below), and save after that. If there can be none, save all the same: the user asked for it.
- **A character that the encoding lacks** is an error that names it and its place. Nothing is ever written as a question mark. Offer UTF-8.

## What others write

`document.watch(tell)` calls `tell` on a thread with `News::Changed(text)`, `Gone` or `Unreadable`.

- **The program's own saves are not told,** and nor is a save of the same text.
- **`Changed` brings the text with its version.** To take it, show it. To keep one's own, only take its version for the next save.
- **It is told once it is quiet:** 0.2 s after a save, and a second at most if somebody goes on writing.
- **Links** are followed, also when they lead elsewhere later. A folder that goes away and comes back, as at a checkout, is heard again.
- **Any number of documents** has one thread and one of the 128 waiters that Linux lets a user have. So `tell` should only pass the news on.
- **Not heard** is what another computer does on a network drive. Call `document.look()` when the window gets the keyboard; saving notices in any case.

## The recovery file

`Recovery` keeps a copy of what is not saved yet, in `~/.local/state/PROGRAM/recovery`, for this user's eyes only.

1. At each change: `recovery.changed()`, which costs nothing.
2. 2 seconds after the last change, or 10 after the first, comes `RecoveryNews::Wanted`: answer with `keep(move || Kept { .. })`. That is what may be lost.
   The text is put together on the recovery's thread: give it an `EditorText`'s `copy()`.
3. When all is saved: `clear()`. When the document is closed: `finish()`, which removes everything.
4. At the start of the program: `Found::look(folder, most)`. Offer what is `left`, then `resume` or `discard` it. Dropping it leaves it for the
   next time.

- **When a copy is on the disk** comes `RecoveryNews::Written`, with the number that `keep` returned. `keep_now` waits for that: before the program ends for a signal, say.
- **If one cannot be written,** as the disk is full, `Failed` says so once, and the copy is tried again by itself: after 5 seconds, then less often, once a minute at least. `Written`
  says that all is well again. A newer copy takes its place meanwhile, and `clear` ends it.
- **What is not this user's** in the folder, such as a file of root's after `sudo`, is passed over.
- **Dropping a `Recovery` leaves the copy,** as a program that fails drops everything. Only `clear` and `finish` remove it.
- **No program is offered what another still has open,** and of two that start at once only one is. The system itself releases a program's lock when it stops.
- **What it was made from** is in there too, so saving a recovered text over a file that was changed since asks first.
- **It has all of the text in it.** A program for secrets should not use it.
- **It can be opened in any editor:** a few lines, an empty one, and the text.

## Tried by hand (2026-12-28)

As root and as another user, on ext4, on ext2, which cannot swap files, and on a full tmpfs. A program that was killed 80 times while saving 3 MB, and 25 times while
writing a recovery file, always left a whole one. Saving 11 MB took 27 and 49 ms on this machine, both measured once. The example was driven on a virtual screen: killed,
started again, and the file changed by another program.

Not tried: NFS, SMB, FAT and a machine that loses its power.
