# Whole applications in another's window

**2027-01-01, read by the sessions of Quoin, Foresheet and Mainsheet, and corrected. Built: the first two of the steps below.** What was tried says so. It answers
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

- **A Unix socket that keeps messages apart** (`SOCK_SEQPACKET`), with their descriptors, so there is no framing to get wrong (Eliminate). At most 64 KiB;
  what is larger goes as a sealed memory file, by descriptor.
- **What the kernel does not do for us** (*Mainsheet*, tried; tried again here): an empty message reads just like a closed line, so **every message has at least one byte, and nothing means the end**. What doesn't fit into the
  reader's room is cut off, and only a flag tells: the room is always for the largest message, and a message or its descriptors cut off are nonsense. If the other side ends while a question of ours is unread, the next read is an error, and
  *the one after it* gives its last word: read on until the end, or "Moved" is lost. Each kind of message says how many descriptors it may have, mostly none; they close on exec, and there is a limit for each answer. There is room for as many as the kernel lets one message have,
  or it would close the others then and there, and that may take as long as the sender likes. The same goes for what lies in the line unread when it is closed: that is done aside as well.
- **One crate does all this,** without the toolkit, for both sides: nobody reads the line by himself.
- **Written down as bytes** (*Cartouche, Mainsheet, Capstan*, which have window code of their own), with the rules for fields that [forme.md](forme.md) has, in a crate without the toolkit.
- **The host asks, the guest answers, and then the host asks again.** One question at a time, as in version 1, for the same reasons: nothing comes late, and nothing queues up with the guest.
- **The guest may knock:** a message that means "ask me". It knocks once and waits until it was asked; a second knock before that is nonsense. One that it wants to make
  while it answers comes right behind the answer. The host asks it at most once for each refresh of the screen, and a hidden
  one ten times a second, however often it knocks (*Mainsheet*).
- **A film does not wait for that** (*Capstan* feared a round trip for each picture). A round trip between two processes is well under a millisecond (version 1: 0.26 ms, with the picture), and it runs beside the film:
  the guest says "buffer 2, due at T" a picture ahead.
- **What the guest says counts when its answer is complete,** and is then done in order.

**An answer comes within 5 s, or the host says that the guest doesn't answer.** No question waits for the user, a disk or a decoder: "I am at it" is an answer, and a knock follows. So a late picture is never taken for a hang (*Capstan*).

## The start

1. The host finds the application's entry ("Finding applications"): a fixed folder, owners and rights checked, an application's id, the types of files, the program and its arguments. **The entry also says whether the
   application reads files locked in** (*Mainsheet*). That is the application's statement and no proof; the host may show it.
2. It starts that program with the line as its standard input, and the host's environment without what belongs to the host alone: start-up tokens and `GIT_*`. This is never the same as `foresheet FILE`, which opens a window as always (*Foresheet*).
   Standard output and error go nowhere: the guest outlives its host, and a pipe that nobody empties would stop it.
   **The guest takes the line first of all,** before it has a thread, by the one function there is for it: that moves the line to a number that closes on exec, and leaves an empty standard input. Otherwise the next browser that it
   starts has the line too: the host then hears of no end, and that browser could speak for the view (*Mainsheet*, tried).
3. **That program serves the line, or hands it, unread, to the one that runs already, and ends** once that one has said that it has it. It asks first, and **gives the line only after "I am here"**: one that lies unread with a program that stands still keeps the line alive, so the host would hear of no end, and a
   program that wakes up would serve a view that somebody else serves already (*Foresheet*, tried). The host can't tell, and needn't. If the running one is silent, another user's, or of another version *of this contract*, the
   new one serves it itself (*Foresheet*). An older application of the same version serves it, or each update would put one file into two programs (*Quoin*). Where that happens all the same, it is as with any two programs: each sees that the other wrote. So a view hangs on its line, and never on a process that the host started.
4. Each side first sends some fixed bytes with its version, and what it knows of later additions ("Programs of different age"). If the versions differ, the host says so in plain words, with a button for the application's own window (*Galley*).
5. **Hello** from the host: its name, its window's name for dialogs (in the form that desktop portals use: `x11:…`, some day `wayland:…`), the largest side that a picture may have. Then **Open**.

**Open** has the path (bytes, absolute), the type as the host found it, a place in the file (a heading, or line and column), and the token of the user's click. The guest answers one of these, or that it is at it: to tell whether two names are one file takes the disk, and a first
start reads recovery copies before anything else (*Foresheet*).

| | |
|---|---|
| `Here` | The view will be here. A file of 2 GB may take seconds (*Foresheet*), so this says nothing of a picture; progress can be told |
| `Elsewhere` | It is open already, and was brought forward there: the host opens no tab. Whether a document has one place is **the application's choice** (*Cartouche, Galley*) |
| `Refused` | With a reason in the application's words. This can also come after `Here`, when the file has been read: it is no text, say, or too large |

## Memory that is handed over

| For | Seals | |
|---|---|---|
| Pictures | can't shrink, can't grow, no more seals | The guest goes on drawing into it |
| Everything else: copying, pasting, drags, long messages | those, and **can't be written** | Otherwise `ls` is copied, and `rm` is pasted ten minutes later (*Mainsheet*, tried) |

- **The seals are asked for before anything else.** What has none is no memory: a socket can hold up `close` for seconds, and a file of some file systems for as long as its owner likes. So what is refused is closed on a thread, never on the one that draws.
- **A limit for the whole view,** popups with it, and not for each picture alone. `Host` keeps count of all of it, and looks whether each picture is in a memory that is there and large enough (*Mainsheet*). An answer has one picture of each, or a guest with 250 of them stops the host for seconds (*Mainsheet*, tried: 17 s), and at most 8 requests wait for an answer. `Guest` keeps the same account, and leaves unsaid what makes no sense any more, such as a picture for a
  menu that the host has closed meanwhile: a mistake costs a picture, and not the view.
- **Whoever closes a memory last gives it back to the system,** which took 0.3 s for 3 GiB, and a guest can see to it that it is the host (*Mainsheet*, tried). So that is done aside too.

## Pictures

- **The guest makes the memory** and hands it over once, by descriptor; after that it is a number (*Capstan, Mainsheet*), until the guest takes it back. Both sides let go of a view's pictures once it has been hidden for some
  seconds: twenty tabs of 1920x1080 would hold 160 MB (*Quoin*). Version 1 had it the other way, since a forme under its lock can make none. A helper's own sealed memory can be handed on
  as it is, without a copy.
- **The host checks** the seals, the size, and how many there are. It never maps that memory: it reads it into its own, or gives the descriptor to the X server. So a guest
  that writes at the wrong time spoils its own picture and nothing else.
- A picture says which memory, its size, and what changed. It is at the beginning of its memory: rows without gaps, of blue, green, red and a byte that doesn't count. Another size than the room's is never stretched. The guest says where it is held meanwhile, at the top left or in the middle, and on which
  colour (*Cartouche, Galley*).
- **A memory is the guest's again when the host says so.** For a picture without a time that is the next question.
- **Until the first picture** the host keeps what it showed before, for 200 ms at most, and then shows the background and what is being opened (*Cartouche*).
- **Hidden** is told when it begins and ends. No pictures are wanted then. Sound, saving and the clock go on, and the first picture after it is of now (*Capstan*).
- **The view can't grow its window.** It tells its least size; the host may have less, and the view cuts off.

Left room for, and not in the first version: pictures with a time, and "seen at T" with whose clock that is; several layers, until when a film's guest puts its subtitles in the picture itself; full screen, as a window of the guest's own to which the view goes and from
which it returns to its tab.

## What the rules for input, menus and the clipboard are worth

**They stop mistakes, and not a guest that a hostile file took over** (*Mainsheet*). A guest has dialogs, so it has its own way to the X server, and by that it could read the clipboard, watch the keys and open windows over anything, as each application can today. So these rules are manners. What protects is
that an application reads dangerous files in something locked in. Nobody is to rely on them for more.

## Input

- **As version 1 has it:** keys by meaning, text, mouse, wheel in 120ths of a step. Of waiting moves only the newest is sent, turns of the wheel are added up, and nothing overtakes a key or a press. A press or release is never dropped.
- **Input methods are the host's.** It tells the view what is being composed and what was written, as it tells a widget. The view says where its caret is, or that it takes no text or a secret one; for a secret no input method is asked.
  After a key or a press the next key waits until the view has answered (`Ui::is_unsettled`): it may be the first of a password. If that takes 2 s, the keys type what they always do. Each place has a number, and what was made for one that
  the user has left is nothing. In a guest's window its own input method has no part.
- **Keys that are always the host's, one list, in the toolkit:** Ctrl with T, W, N, Q, L, Page Up and Page Down; Ctrl and Shift with T, W, N, Page Up and Page Down; and everything with the Windows key. Ctrl+O and Ctrl+Shift+L are the view's (*Quoin, Foresheet*). **All others go to the view first,** and come back if it has no use for them
  (*Foresheet, Quoin*). Escape is the view's first.
- **Back and forward** are Alt+Left and Alt+Right and the two buttons at the side of the mouse. They go to the view first too. At its first or last place it hands them back, and the host goes back to the folder. No state crosses the line (*Quoin*).
- **What comes back** is used by the host only if the same view still has the keyboard, and **never for something that is done to a file**: Delete in a view doesn't put the document in the trash.
- **Tab** that a view has no use for leaves it, as it leaves a widget.

## Menus, lists and tips

The guest says to which place they belong and how large they are, and gives their pictures. The host opens their windows, says how much room there was, and passes their input on, with the number of the popup. One that opened unasked once took
the keys meant for the page (*Mainsheet*). So:

- A menu or list opens only in a view that has the keyboard, and for **a press or a key there: one for each.** It may come late, as completions do, if nothing else was pressed since. What belongs to an open menu opens where the mouse rests in that menu. A tip opens only where the
  mouse rests.
- Its place touches the part of the view that is seen, and it is no larger than the screen has room.
- Each belongs to the view or to another popup, and closes with it, when the view is hidden or moved, and when the user goes elsewhere. At most 8.

**Dialogs** are windows of the guest's own, above the host's window by the name from Hello. A modal one blocks this view and no other tab. They say of themselves whose they are, with the application's name and the file's.

## Clipboard and drags

**On X11 a guest copies and pastes by its own way to the X server,** as in a window of its own, and that works: a test copies and pastes in an embedded gallery (2027-01-02). By way of the host nothing would be gained there, so what follows is for Wayland, where a program without a window of its own can't
paste, and is built with that. Copies live as long as the guest's program, as they do without embedding. Drags need a window, so until they are built nothing can be dropped on a view or dragged out of one; nobody has missed it yet.

- **Copying:** the guest gives each format at once, as a sealed memory file, and the host offers them. So they outlive the view. An image may have 512 MiB (*Cartouche*). Only from a view with the keyboard.
- **The primary selection** is only announced, and asked for when somebody pastes it, while the view lives: otherwise each Shift+End in a large file would write out all that is selected (*Foresheet*).
- **Pasting:** the guest asks for formats it can use, in answer to something that the user did; what comes is a sealed memory file, or that there is none. Otherwise a view that nobody is using could read along with what is copied elsewhere.
- **Drags out of a view and into it** go the same way, with the rules of [drag.md](drag.md).

## What the view tells of itself

Title; a line for the status; progress; the shape of the pointer; **unsaved or not**; and **which file it shows**, which changes with "Save as" (*Foresheet*) and with the next picture of a folder (*Cartouche*), together with the picture. A view always has a file with a path: a text that was never saved is offered to no host.

**That file is only its word.** What a host does to a file, such as renaming it or putting it in the trash, it does to the path that it opened itself, or to one that the user has seen in the question (*Mainsheet*).

It may ask the host for:

| | |
|---|---|
| **Close me** | `q` in Capstan and Cartouche |
| **Bring me forward,** with a token | The file was opened from elsewhere, and its one place is here |
| **Open this other file,** and where in it | Once for each press or key. The host opens it as if the user had, and never runs it; or it says no, and the guest does what it does alone (*Galley*) |
| **A token** | For a browser, an editor or a dialog of its own to come to the front. Given only shortly after something the user did in this view |

## Closing

**In two steps,** for a window with many tabs: otherwise three are gone when the fourth says no.

1. **"May you close?"** has a number, another each time, which the answers repeat: what the user said to an earlier question is no answer to this one, or somebody's text is lost by it (*Mainsheet*). It goes to the views concerned, **to the next one only once the last one is ready,** so that the user never has five dialogs at once (*Quoin*). Each answers `Ready`, `Stays` or `Asking`. With `Asking` the host shows that view, and the guest asks its user in a dialog of its own. It says `Ready` only **once the save has ended** (*Foresheet*), and `Stays` if that failed.
   **After "don't save" it is ready, and has thrown nothing away yet:** a later view may still say `Stays`, and then this one goes on with its text. Only **Close** throws away (*Mainsheet*), **and only what the user has said so of.** If something else has become unsaved since `Ready`, as its file was deleted, it gets a window, as when the line ends (*Foresheet*). Both get a test with a planted bug.
2. A view that is ready gets no more input, and its menus close. Keys that were typed before its word wait: for **Go on,** or for nothing. And if something reaches it all the same, its word is void, and its user is asked again (*Mainsheet*). When all are, the host sends **Close** to each. If one stays, it sends **Go on** to those before it, and asks no more.

**The toolkit runs this,** for a tab, a window, or every view on a stick that is to be unmounted (*Quoin*): the host names the views, and hears once that all are closed, or which one stays.

An application that only reads says `Ready` at once, so it needs no mark of its own (*Mainsheet, Cartouche* asked for one). If it hangs, the host can close it all the same, by the next section.

## When something ends

| | |
|---|---|
| The guest | The host lives and keeps the tab: it ended, and a button opens the file again. Never by itself, or a file that ends programs would do so for ever. One program with several views ends them all (*Foresheet*) |
| The guest doesn't answer | The host says so, and offers to wait, to close the view, or to **end the program** (*Mainsheet*: one that computes for ever would otherwise stay, and the next try starts another). With the last it says how many other views and windows that program has, and how many of them are unsaved, as the guest last told. **By itself it ends no process.** Closing is the next row, for when the guest comes to |
| The line, without a Close, **whatever ended it:** nonsense from the host and a fault of the system too; or with a Close that the guest was not ready for | A view with something unsaved becomes a window of the guest's own. All others close |
| The program never says that it is there | After 5 s the host says that it hangs. After 20 s it gives up. It ends the program only when the user says so: it may be one that ignores the line, and somebody types in its window (*Mainsheet*) |
| Guest and host at once, or the session | The application's recovery, as always |

**Which process it is** the host may not take from the guest's word, nor from `SO_PEERCRED`, which names whoever made the line, so the host itself (tried). The kernel puts the sender's number on each message (`SCM_CREDENTIALS`), if the host asked for that before it gave the line away. So (*Mainsheet*):

1. The host opens the process by the number on the answer to Hello.
2. Then it asks a question with a random number of 128 bits, which the answer repeats. Nothing else confirms: a knock or an answer may have been sent before step 1, by a process that has ended since.
3. Once that answer is read, and it carries the same process number, the host looks whether the process it opened has ended. If not, that is the one.

Until then, and if a message ever carries another number, there is no button. Tried with a guest that answers ahead, and with two processes on one line.

A gap: in a container that doesn't see the guest's process the kernel gives its number as 0, which `rustix` has no room for. Nobody runs a host so today.

## Moving a view

**The document stays in its process, and the line changes.** Whoever is to have the view makes a new line. The host that has it gives the guest's end of that to the guest, by the line that they have (`MoveTo`). The guest shows its window there from then on, says so here (`Moved`), and this line ends.
An application of the toolkit does nothing for it: its window goes with all that is in it, the caret, what can be undone and what is unsaved, and the new host hears the title, the file and whether something is unsaved. It is the way by which a window comes home when its host ends.

- **The guest may stay** (`NotMoved`): while it reads its file (*Foresheet*), while it is asked about closing, or if no host of its version speaks at the other end of the new line (*Mainsheet*). Then the old view goes on, with what the user did meanwhile, and the new one says that nothing came.
- **One place has the input at any time,** as there is one window and it changes its line at once. If the new host ends just then, the window comes home as from any host.
- A button that is down in the old place is let go without a click, and its menus close.

**Within a program:** `Program::move_embed(from, to)`, for a tab that goes to another window or to a new one.

**To a window of its own** (2027-01-02, for *Quoin*, whose tab can be dropped where no window takes it): `Program::send_home(window, view)`. The host says `GoHome`, the guest answers as above, and the line ends. Nothing is closed, so nobody is asked about what is unsaved.

- The application does nothing for it. It has the same window as before, with the same `WindowId`, and the message of `Window::on_moved` says so, as when its host has ended. The window outlives the host.
- It opens with its title bar at the pointer, as large as the view was, or smaller if the monitor is. It comes to the front by a token for what the user did, which the toolkit gets by itself. Where a window system lets no program choose the place, as Wayland does, the place is its.
- Its dialogs stay above it, and no longer above the host's window.
- **`EmbedNews::Moved` or `EmbedNews::Stays` comes, and always one of them,** unless the view ends meanwhile, which `Ended` says. `Stays { is_too_old }` is true for an application that was built before this, and then it comes at once, as nothing is asked. Otherwise it reads its file or is asked about closing.

**To another program** the line goes by a door, which the host that has the view opens when its tab was dropped, for that one view and one minute:

1. Somebody asks for what was dropped. The host puts a **ticket** into that, in its own format and beside what it says of the tab: `Program::embed_ticket`. Quoin's folder and history travel the same way (*Quoin*).
2. The receiver makes its tab, and calls `Ui::take_embed` with the ticket, and with the application and the file that came with it.
3. `EmbedNews::Moved` tells the first host that its tab can go. Until then it stays. **Ended** in the new tab says that nothing came, and that goes again.

- **What was dropped may come from any program** (*Quoin*). So it names the application by its id, and the receiver looks that up in its own `AllInstalled`: never a program to start.
- **A ticket that is wrong, used or too old starts nothing.** The receiver hears `Ended`, and may not open the file instead: it is open elsewhere, maybe with changes.
- **If the old window or its program ends before `Moved`,** the view arrives if its application has been told already. Otherwise the new tab hears `Ended`, and the application asks about what is unsaved in a window of its own. Nothing is lost in between: what the host said last is read even when it is gone.
- **Another user of the same computer can hinder a move,** by coming to the door again and again until there is no place for the receiver (*Mainsheet*, not tried). Then the new tab says that nothing came, and the view stays. They read nothing, and the user can drag it again.

**A ticket is a right to take over a document.** The door is a socket with a name of the kernel's, so nothing stays behind in a folder. All programs of a computer can list such names, so a second number opens it, and only programs of the same user are heard, on both sides. It is good once.
What is left: on X11 any program can read what is dragged, and one that is quicker than the receiver could take the document. But such a program can read every key too, and draw over anything: *Mainsheet* looked for one that can do the first and not the others, and found none that matters.

**Otherwise than planned** (2027-01-02): each application was to have a door of its own, in a folder with a lock beside it. With the host's door none needs one, and a program that the host has never seen can't ask an application for anything. What this leaves out, until somebody misses it: a tab of an application's own window dropped on a host, and a view dropped on a
window of its own application, which so far gets another window beside that one. The first can use the same door.

## Programs of different age

**Each application is updated when its user likes, so an old one and a new one get along, in either order** (*Quoin*, who found with released programs that they did not, 2027-01-02). What only one of them knows is missing, and the rest works.

- The first words of both sides say what each knows of what was added: `KNOWS`, a number that goes up. Neither side says to the other what that one doesn't know. To a host of before, an application says nothing of where its caret is, and an application of before stays where it is when its tab is dragged. `EmbedNews::Stays` says that its age is the reason when it was to get a window of its own.
- The first programs said no such number, and take no longer words than theirs. Their hosts speak before a guest is there, so a host of now is silent until the guest has spoken. That tells each side the age of the other. For a line to which a view moves the host speaks first, as only guests go there that know it.
- **No message that was released may change or go.** `crates/guest/src/messages.txt` has them all, and a test holds them to it. What is added gets the next number of `KNOWS`.
- `VERSION` goes up only for what an older program would take wrongly. Then the two refuse each other with a sentence.

## What can go wrong, and for whom

| | |
|---|---|
| A guest with a bug | Can't crash or stop its host: every number, text and descriptor is checked, by limits that both sides read in one place. Nonsense ends the line |
| A guest that a hostile file took over | **Has all the rights of the application, as in a window of its own.** A view is as safe as that application is, and no safer. This is what the owner's decision costs: a program that saves files can't be under version 1's lock |
| A guest that lies | The same. What it draws into its view stays in its room, but it can open windows of its own over anything |
| A hostile host | Any program of the user's can start an application and look at what it draws, with a view or without. It can open a file, and can't reach a view that is there already |

**When a view starts:** only when the user opens a file, never for passing over one.

## How it is used

**An application that can be embedded** takes the line before all else, and answers what comes with a window. The rest of it stays as it is.

```rust,ignore
fn main() {
    let line = take_line().ok().flatten();                       // Before there is a thread.
    run(Options::new("viewer"), |program| {
        match line {
            Some(line) => program.serve(line, Message::Show),    // Message::Show(ViewAsked): which file, and where in it.
            None => open_my_own_window(program)?,
        }
        ...
    });
}
// And when that message comes, in the place of a window of one's own:
program.open(Window::new(title).in_host(&asked), |ui| ...)?;     // Or program.refuse(&asked, "It is no text"), or program.shown_elsewhere(&asked).
program.tell_host(id, HostNews::Unsaved(true));                  // At each change. For a window of its own this does nothing.

// Closing is the same for both kinds of window. The message of `Window::on_close` comes, and when the user has been asked:
program.allow_close(id);                                         // It is saved, or is to be thrown away. Or program.keep_open(id).
// Throw nothing away before the message of `Window::on_closed`: in a host's window another view may yet say no.
```

**To open another file from there,** as for a link or "Open Recent": `program.open_in_host(id, file, Message::Opened)`. With `Opened(false)` the application opens it in a window of its own. **When a view has become a window of its own,** the message
of `Window::on_moved` says so, for what only such a window has, such as a bar of tabs (*Foresheet*).

**If the host is gone without a goodbye,** it is as if the user had pressed the button that closes the window: the message of `on_close` comes. If nothing is unsaved the application closes, and nothing was seen. Otherwise the same window, with the same `WindowId` and the same widgets, is one of its own, with
its question over it. So what the application knows decides, and not what it has told of `Unsaved`, which is only for the host to show (*Mainsheet*).

**A host** has a widget, and what it hears there is the list below.

```rust,ignore
let embed = ui.add_embed(root, Size::new(200, 100), Message::Embed)?;      // Message::Embed(EmbedNews)
ui.show_in(embed, &Application::new("Viewer", "/usr/bin/viewer").argument("--embedded"), file)?;     // EmbedFile::new(path, "text/plain")

// A tab, all of a window, or every view of a file on a stick. One message at the end: EmbedsClosed::All, or Stays and which one.
program.close_embeds(&[(window, embed), ...], Message::Closed);
```

## What becomes of version 1

**The forme is no longer something a host looks for,** but what an application uses for its own dangerous page. Galley embedded in Quoin is all of Galley, which shows its page in a forme, in a view as in a window of its own. Quoin has no links to judge and no files beside
the page to fetch: that was the support code.

- *Galley* would rather keep the locked page as a second kind, as it is the only one whose lock a host can see for itself, and its own window reads images without a lock today. The second point is met by the order: **Galley gets its entry as a guest only once its page is in a forme** (*Quoin*). The first is given up (owner): the host takes the application's
  word.
- It costs a second copy of each picture (0.2 ms at 900x650, measured for one), and the start of a whole Galley in the place of its page. Not measured.
- No entry of version 1 was ever installed, so its folder and its finder become those of the guests, and nothing has to be carried over.

## Finding applications

An installer leaves one small file for each application, in `~/.local/share/paranoid/embedded/`, or for packages in `/usr/share/paranoid/embedded/` (*Quoin's* proposal). Its name is the
application's id with `.embedded`, such as `org.example.Viewer.embedded`:

```text
paranoid-embedded 1
name=Viewer
program=/home/me/.local/bin/viewer
argument=--embedded
reads=locked-in
type=text/markdown
type=text/plain
```

- `name`, `program` and `reads` stand there once, `type` once or more, `argument` up to 16 times. The path is absolute. `reads` is `locked-in` if the application reads files only in something locked in, and otherwise `openly`, as an editor must: its own word,
  which the host may show. An empty line and one that begins with `#` say nothing. Anything
  else, and a name with signs that nobody sees, refuses the entry.
- The two folders are fixed, and no variable of the environment changes them. Not even `HOME`: the home folder is the one that `/etc/passwd` has. A user who is not in that file, but in
  one on a network, has only the applications of packages.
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

`AllInstalled::read` does all this, and `for_media` gives those for a type. It reads files, so do it on a thread. The host finds a file's type itself, and looks for the kinds of that type too: `subclasses` of shared-mime-info has them, and every
`text/…` is a `text/plain`. Otherwise an editor would have to name a hundred types (*Quoin*).

## What a host still writes itself

The list that this is judged by (*Quoin*): its tabs and their titles; the status line; bringing a tab and its window forward; opening another file; what a key does that comes back; and when to close. **Whatever else turns up when Quoin shows Foresheet belongs in the toolkit.** The first to turn up (*Quoin*, 2027-01-01): the row above a view in trouble,
with "End Program", "Open Again" and the question before. It is in the widget since (2027-01-02), given the application's name.

**When a view has ended, or hangs, keys are the host's again.** Delete must not do there what it does to files.

## Not in the first version

- **Files of other machines.** They open as they do today. A name to show is not enough for them (*Foresheet, Quoin, Cartouche*): a guest that lost its host would save for ever to a copy that nobody takes back, and "saved" would be said before it is. They need "this stands in for X", word of when it is really saved, and the files beside it.
  The file as an open descriptor beside its path (*Mainsheet*) belongs here too.
- Films: the times, layers and full screen of "Pictures".
- The host's own list of neighbours (*Cartouche*, which lists the folder itself until then), finding from the host's box, printing, screen readers, views within views.

## What is built, in this order

1. **The bytes and the line:** built (2027-01-01), `crates/guest`, without the toolkit: `Host` and `Guest`, the limits, taking the line, reading and sending, memory that is handed over, and which process a guest is. Fuzzed, and attacked by Mainsheet's session, whose findings are in.
   What belongs to the steps 3 and 4, such as copying, dragging and composing, has no messages yet. The numbers of messages are in `question.rs` and `answer.rs`; what both contracts are made of is in `crates/bytes`.
2. **The guest's side in `Program`, and a widget for the host:** built (2027-01-01): pictures, mouse, keys, menus, tips, dialogs, what it tells, and what comes of it when either side ends or hangs. See "How it is used". A view is a `WindowId` like any other. Tried with our own gallery in a small host,
   `crates/gallery/src/bin/embed.rs`: fourteen of the gallery's tests of its own window run in a view as well, and both look the same, pixel by pixel. A key takes 1.4 ms more there (medians of 200 in turns on a busy machine, not built for release: 1.7 and 3.1).
   Not yet: tokens are refused.
3. **Closing, and all rows of "When something ends":** built (2027-01-01), after Mainsheet's session had shown six faults in step 2, each by a test that failed. Input methods: built (2027-01-02). The clipboard needs nothing on X11. Drags wait until somebody misses them.
4. **Moving a view:** built (2027-01-02), within a program and to another one. Foresheet's crate `instance`, one program for all files of a display, isn't needed for it, and stays Foresheet's until a second application wants the same.
5. **Foresheet in a tab of Quoin,** by their sessions. Then the first version is done, and not before.

**What may change yet:** everything that the steps 3 and 4 touch. What step 2 has is there to be built on.

**How it is judged** (*Quoin, Capstan, Foresheet*)

- Typing in a view costs at most 2 ms more than in a window of its own. Version 1 measured 1.5 to 2.
- An application's tests of its window pass in a view too. For that the small host of step 2 passes the title on, and can be used by all.
- Each row of the tables above is tried with real processes, and each side is ended within each step of closing and moving. Without a planted bug that it finds, a test doesn't count.
- Later: a film in a tab misses no more refreshes than in a window.

## Open

1. **For the owner:** does the host show that an application reads files in the open, as Foresheet does and must, and where? It opens them either way, as that follows from real work.
2. *Galley:* does a page in a forme within your own window work for all that you show today, images from the network included?
3. *Capstan, Cartouche, Galley:* what here can't work with your program?
