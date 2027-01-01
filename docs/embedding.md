# Whole applications in another's window

**A draft of 2027-01-01, for the sessions of Quoin, Foresheet, Galley, Mainsheet, Capstan and Cartouche to read. Nothing of it is built or tried.** It answers
[Quoin's proposal](https://github.com/odclcslkrpb5k/quoin/blob/main/docs/embedding.md) and what the five applications said to it. *Their names* mark their points.

**Decided by the owner (2027-01-01):** what is embedded can do real work, so the read-only rule goes; the host implements no support code for what it shows; the toolkit is improved for
this first, and for all our applications; the first version embeds **local files only**; **Galley is embedded whole** and guards its dangerous page itself, so a host knows one kind and checks no lock. All else here is a proposal.

## The idea

- A **guest** is an application that shows one more window of its own in the window of another, the **host**. The guest owns the document and does with it what it always does.
- **What the window system ties to the window that has the focus goes through the host. All else is the guest's own.** That one rule says who does what:

| Through the host, as messages | The guest's own, as without a host |
|---|---|
| Pictures, mouse, keys, input methods | Files: opening, saving, watching, recovery |
| Menus, lists and tips: the guest draws them, the host opens their windows | Dialogs: real windows, which stay above the host's |
| Clipboard, primary selection, drags | Threads, helpers, sound, network, D-Bus, keeping the screen awake |
| Bringing the view forward, tokens for starting programs | Theme, fonts and settings, which it reads as it always does |

The left column is what a program without a window in front can't do on Wayland, and hardly on X11. An application with the toolkit notices nothing of it.

- **A host knows one kind, whole applications.** The [forme](forme.md), a page that is handed bytes and locked in, stays as it is, for what an application does *within itself*. See "What becomes of version 1".

## The line

- **A Unix socket that keeps messages apart** (`SOCK_SEQPACKET`). A message comes whole with its descriptors, or not at all, so there is no framing to get wrong (Eliminate). At most 64 KiB;
  what is larger goes as a sealed memory file, by descriptor.
- **Written down as bytes** (*Cartouche, Mainsheet, Capstan*, which have window code of their own), with the rules for fields that [forme.md](forme.md) has, in a crate without the toolkit.
- **The host asks, the guest answers, and then the host asks again.** One question at a time, as in version 1, for the same reasons: nothing comes late, and nothing queues up with the guest.
- **The guest may knock:** one empty message that means "ask me". It knocks once and waits until it was asked. The host asks it at most once for each refresh of the screen, and a hidden
  one ten times a second, however often it knocks (*Mainsheet*).
- **A film does not wait for that** (*Capstan* feared a round trip for each picture). A round trip between two processes is well under a millisecond (version 1: 0.26 ms, with the picture), and it runs beside the film:
  the guest says "buffer 2, due at T" a picture ahead.
- **What the guest says counts when its answer is complete,** and is then done in order.

**An answer comes within 5 s, or the host says that the guest doesn't answer.** No question waits for the user, a disk or a decoder: "I am at it" is an answer, and a knock follows. So a late picture is never taken for a hang (*Capstan*).

## The start

1. The host finds the application's entry, as version 1 finds formes: a fixed folder, owners and rights checked, an application's id, the types of files, the program and its arguments. **The entry also says whether the
   application reads files locked in** (*Mainsheet*). That is the application's statement and no proof; the host may show it.
2. It starts that program with the line as its standard input, and the host's environment without what belongs to the host alone: start-up tokens and `GIT_*`. This is never the same as `foresheet FILE`, which opens a window as always (*Foresheet*).
3. **That program serves the line, or hands it to the one that runs already, and ends** once that one has said that it has it. The host can't tell, and needn't. If the running one is older, silent, or another user's, the
   new one serves it itself (*Foresheet*). So a view hangs on its line, and never on a process that the host started.
4. Each side first sends 16 fixed bytes with its version. If they differ, the host says so in plain words, with a button for the application's own window (*Galley*). One version, and no bargaining, until two exist.
5. **Hello** from the host: its name, its window's name for dialogs (in the form that desktop portals use: `x11:…`, some day `wayland:…`), the largest side that a picture may have. Then **Open**.

**Open** has the path (bytes, absolute), the type as the host found it, a place in the file (a heading, or line and column), and the token of the user's click. The guest answers one of:

| | |
|---|---|
| `Here` | The view will be here. A file of 2 GB may take seconds (*Foresheet*), so this says nothing of a picture; progress can be told |
| `Elsewhere` | It is open already, and was brought forward there: the host opens no tab. Whether a document has one place is **the application's choice** (*Cartouche, Galley*) |
| `Refused` | With a reason in the application's words |

## Pictures

- **The guest makes the memory** and hands it over once, by descriptor; after that it is a number (*Capstan, Mainsheet*). Version 1 had it the other way, since a forme under its lock can make none. A helper's own sealed memory can be handed on
  as it is, without a copy.
- **The host checks the seals** (it can't shrink, can't grow, and no seal can be added), its size, and how many there are. It never maps that memory: it reads it into its own, or gives the descriptor to the X server. So a guest
  that writes at the wrong time spoils its own picture and nothing else.
- A picture says which memory, its size, the room that it was drawn for, and what changed. Another size than the room's is never stretched. The guest says where it is held meanwhile, at the top left or in the middle, and on which
  colour (*Cartouche, Galley*).
- **A memory is the guest's again when the host says so.** For a picture without a time that is the next question.
- **Until the first picture** the host keeps what it showed before, for 200 ms at most, and then shows the background and what is being opened (*Cartouche*).
- **Hidden** is told when it begins and ends. No pictures are wanted then. Sound, saving and the clock go on, and the first picture after it is of now (*Capstan*).
- **The view can't grow its window.** It tells its least size; the host may have less, and the view cuts off.

Left room for, and not in the first version: pictures with a time, and "seen at T" with whose clock that is; several layers, until when a film's guest puts its subtitles in the picture itself; full screen, as a window of the guest's own to which the view goes and from
which it returns to its tab.

## Input

- **As version 1 has it:** keys by meaning, text, mouse, wheel in 120ths of a step. Of waiting moves only the newest is sent, turns of the wheel are added up, and nothing overtakes a key or a press. A press or release is never dropped.
- **Input methods are the host's.** It tells the view what is being composed and what was written, as it tells a widget. The view says where its caret is, or that it takes no text or a secret one; for a secret no input method is asked.
- **Keys that are always the host's, one list, in the toolkit:** Ctrl with T, W, N, O, Q, L, Page Up and Page Down, the same with Shift, and everything with the Windows key. **All others go to the view first,** and come back if it has no use for them
  (*Foresheet, Quoin*). Escape is the view's first.
- **Back and forward** are Alt+Left and Alt+Right and the two buttons at the side of the mouse. They go to the view first too. At its first or last place it hands them back, and the host goes back to the folder. No state crosses the line (*Quoin*).
- **What comes back** is used by the host only if the same view still has the keyboard, and **never for something that is done to a file**: Delete in a view doesn't put the document in the trash.
- **Tab** that a view has no use for leaves it, as it leaves a widget.

## Menus, lists and tips

The guest says to which place they belong and how large they are, and gives their pictures. The host opens their windows, says how much room there was, and passes their input on, with the number of the popup. They are the strongest thing that a view gets (*Mainsheet*: one that opened unasked once took
the keys meant for the page). So:

- A menu or list opens only in a view that has the keyboard, and in answer to something the user did there. A tip opens only where the mouse rests.
- Each belongs to the view or to another popup, and closes with it, when the view is hidden or moved, and when the user goes elsewhere. At most 8.

**Dialogs** are windows of the guest's own, above the host's window by the name from Hello. A modal one blocks this view and no other tab. They say of themselves whose they are, with the application's name and the file's.

## Clipboard and drags

- **Copying:** the guest gives each format at once, as a sealed memory file, and the host offers them. So they outlive the view. An image may have 512 MiB (*Cartouche*). Only from a view with the keyboard.
- **Pasting:** the guest asks for formats it can use, in answer to something that the user did; what comes is a sealed memory file, or that there is none. Otherwise a view that nobody is using could read along with what is copied elsewhere.
- **Drags out of a view and into it** go the same way, with the rules of [drag.md](drag.md).

## What the view tells of itself

Title; a line for the status; progress; the shape of the pointer; **unsaved or not**; and **which file it shows**, which changes with "Save as" (*Foresheet*) and with the next picture of a folder (*Cartouche*), together with the picture.

It may ask the host for:

| | |
|---|---|
| **Close me** | `q` in Capstan and Cartouche |
| **Bring me forward,** with a token | The file was opened from elsewhere, and its one place is here |
| **Open this other file,** and where in it | The host does it, or says no; then the guest does what it does alone (*Galley*) |
| **A token** | For a browser, an editor or a dialog of its own to come to the front. Given only shortly after something the user did in this view |

## Closing

**In two steps,** for a window with many tabs: otherwise three are gone when the fourth says no.

1. **"May you close?"** goes to all views concerned. Each answers `Ready`, `Stays` or `Asking`. With `Asking` the host shows that view, and the guest asks its user in a dialog of its own. It says `Ready` only **once the save has ended** (*Foresheet*), and `Stays` if that failed.
2. A view that is ready gets no more input. When all are, the host sends **Close** to each. If one stays, it sends **Go on** to the others.

An application that only reads says `Ready` at once, so it needs no mark of its own (*Mainsheet, Cartouche* asked for one). If it hangs, the host can close it all the same, by the next section.

## When something ends

| | |
|---|---|
| The guest | The host lives and keeps the tab: it ended, and a button opens the file again. Never by itself, or a file that ends programs would do so for ever. One program with several views ends them all (*Foresheet*) |
| The guest doesn't answer | The host says so, and offers to wait or to close the view. **It never ends a process.** Closing is the next row, for when the guest comes to |
| The line, without a Close | A view with something unsaved becomes a window of the guest's own. All others close |
| Guest and host at once, or the session | The application's recovery, as always |

## Moving a view

**The document stays in its process. What is dragged is a ticket.** It has the application's id, the number of the process, and a random number of 128 bits for this drag. Never a path or a socket's name: a drag can come from any program, so
the receiver looks for the id among what is installed, and for the process among those of that id.

- **The door.** Each process with a view listens on a socket in the user's runtime folder, and answers only programs of the same user (*Galley, Cartouche, Mainsheet*: several processes for one application). Without such a folder, and for root, views can't be moved.
- **The receiver makes a line,** hands it in at the door with the ticket, and from then on all is as after an Open.

| Dropped on | |
|---|---|
| The same window, or Escape | It stays |
| A host's window, this one's or another's | The view goes there |
| A window of its own application | It becomes a tab there, if that window is of the same process. Otherwise the process that has it opens a window of its own (*Galley, Cartouche*) |
| Nothing that takes it | A new window of the host, which takes it in the same way |

And a tab of the application's own, dropped on a host, becomes a view by the same ticket.

**No widget moves.** The guest makes the new view and then removes the old, as Foresheet moves a tab between its windows today. Text, undo and what is unsaved are the document's; caret and place in it are for the application to carry. The steps:

1. The guest shows the document in the new room. The old place keeps its last picture and gets no input.
2. The receiver says that it has the first picture.
3. Only now does the guest tell the old host **Moved**, and that tab goes.

If anything ends before step 2, or nothing comes for 5 s, the view is where it was. After it, it is in the new place. **One place has the input at any time.**

**A ticket is a right to take over a document,** and on X11 any program can read what is dragged (*Mainsheet*). So it is for one use, and only for this drag. It counts only once the source has heard that the drop was taken; and if two come with the same one, neither gets it. What is left: a program that
reads the ticket and is there first, and alone, because the real receiver fell out. A program of the same user on X11 can also type into any window, so this opens nothing that was shut.

## What can go wrong, and for whom

| | |
|---|---|
| A guest with a bug | Can't crash or stop its host: every number, text and descriptor is checked, by limits that both sides read in one place. Nonsense ends the line |
| A guest that a hostile file took over | **Has all the rights of the application, as in a window of its own.** A view is as safe as that application is, and no safer. This is what the owner's decision costs: a program that saves files can't be under version 1's lock |
| A guest that lies | Can draw anything within its room. Only what is outside it is certain to be the host's |
| A hostile host | Any program of the user's can start an application and look at what it draws, with a view or without. It can open a file, and can't reach a view that is there already, but for the ticket above |

**When a view starts:** only when the user opens a file, never for passing over one.

## What becomes of version 1

**The forme is no longer something a host looks for,** but what an application uses for its own dangerous page. Galley embedded in Quoin is all of Galley, which shows its page in a forme, in a view as in a window of its own. Quoin has no links to judge and no files beside
the page to fetch: that was the support code.

- *Galley* would rather keep the locked page as a second kind, as it is the only one whose lock a host can see for itself, and its own window reads images without a lock today. The second point is met by the order: **Galley gets its entry as a guest only once its page is in a forme** (*Quoin*). The first is given up (owner): the host takes the application's
  word.
- It costs a second copy of each picture (0.2 ms at 900x650, measured for one), and the start of a whole Galley in the place of its page. Not measured.
- No entry of version 1 was ever installed, so its folder and its finder become those of the guests, and nothing has to be carried over.

## Not in the first version

- **Files of other machines.** They open as they do today. A name to show is not enough for them (*Foresheet, Quoin, Cartouche*): a guest that lost its host would save for ever to a copy that nobody takes back, and "saved" would be said before it is. They need "this stands in for X", word of when it is really saved, and the files beside it.
  The file as an open descriptor beside its path (*Mainsheet*) belongs here too.
- Films: the times, layers and full screen of "Pictures".
- The host's own list of neighbours (*Cartouche*, which lists the folder itself until then), finding from the host's box, printing, screen readers, views within views.

## What is built, in this order

1. **The bytes:** a crate without the toolkit, with its limits, fuzzed.
2. **The guest's side in `Program`, and a widget for the host:** pictures, mouse, keys, menus, tips, dialogs, what it tells. A view is a `WindowId` like any other, and `Ui` says what it can't do there. Tried with our own gallery in a small host.
3. Clipboard, drags, input methods, closing, and all rows of "When something ends".
4. The door and the ticket.
5. **Foresheet in a tab of Quoin,** by their sessions. Then the first version is done, and not before.

**Nobody builds on names of messages or functions before step 2 is pushed.**

**How it is judged** (*Quoin, Capstan, Foresheet*)

- Typing in a view costs at most 2 ms more than in a window of its own. Version 1 measured 1.5 to 2.
- An application's tests of its window pass in a view too. For that the small host of step 2 passes the title on, and can be used by all.
- Each row of the tables above is tried with real processes, and each side is ended within each step of closing and moving. Without a planted bug that it finds, a test doesn't count.
- Later: a film in a tab misses no more refreshes than in a window.

## Open

1. **For the owner:** does the host show that an application reads files in the open, as Foresheet does and must, and where? It opens them either way, as that follows from real work.
2. *Galley:* does a page in a forme within your own window work for all that you show today, images from the network included?
3. *Foresheet:* may your `instance` become the toolkit's door?
4. *All:* what here can't work with your program?
