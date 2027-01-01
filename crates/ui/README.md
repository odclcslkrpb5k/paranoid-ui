# paranoid-ui

A small X11 toolkit with hard bevels and no `unsafe` code.

```toml
[dependencies]
paranoid-ui = { git = "https://github.com/odclcslkrpb5k/paranoid-ui", rev = "<full commit>" }
```

## A whole program

```rust,no_run
use paranoid_ui::{
    App, Button, Entry, Id, Label, Options, Program, Row, RunError, UiError, Window, WindowId, run,
};

/// Everything that can happen.
#[derive(Clone)]
enum Message {
    Greet,
}

/// The application's state, with a handle to each widget it needs again.
struct Hello {
    name: Id<Entry<Message>>,
    status: Id<Label>,
}

impl App for Hello {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        // The window may have closed by the time an answer comes: that is no error.
        let Some(ui) = from.and_then(|id| program.window(id)) else {
            return Ok(());
        };
        match message {
            Message::Greet => {
                let greeting = format!("Hello, {}.", ui.get(self.name)?.text());
                ui.set_text(self.status, &greeting)
            }
        }
    }
}

fn main() -> Result<(), RunError> {
    run(Options::new("hello"), |program| {
        let opened = program.open(Window::new("Hello"), |ui| {
            let root = ui.root();
            let row = ui.add(root, Row::new())?;
            ui.add(row, Label::new("Name"))?;
            let name = ui.add_expanding(row, Entry::new().on_submit(Message::Greet))?;
            let status = ui.add(root, Label::new("Type a name."))?;
            let row = ui.add(root, Row::new())?;
            ui.add_expanding(row, Label::default())?; // Pushes the buttons to the right.
            ui.add(row, Button::new("Greet", Message::Greet))?;
            ui.add(row, Button::new("Close", Message::Greet).closes())?;
            ui.focus(name)?;
            Ok(Hello { name, status })
        })?;
        // Only a window that follows a closed one does not open.
        opened.map(|(_, hello)| hello).ok_or(UiError::Gone)
    })
}
```

## What to know

- **Coming from GTK:** there are no signals, no `Rc<RefCell<...>>` and no `clone!`. A widget is
  given the message it sends; `update` is the only place that handles one.
- **Handles** are `Copy`. One whose widget was removed gives `UiError::Gone`.
- **Never block in `update`.** Start a thread, give it a `program.proxy()`, and `send` the result back
  as a message. `send` fails once the program has ended: end the thread.
- **Windows:** `program.open` at any time, from any message. `Window::follows` closes with another,
  `belongs_to` outlives it, `modal` blocks it. `Dialog` makes the common kind.
- **The program ends** with its last window. A `program.keep_alive()` guard held by a job keeps it
  running without one. `program.quit()` ends it at once.
- **A window takes the keyboard** when it answers what the user did. If a thread was in between, give
  it `program.moment()` and hand that back to `Window::answers`.
- **The program's own changes send no messages.** `set_text` on an entry does not cause its
  `on_change`, so there are no loops to guard against.
- **Menus:** build a `Menu` and hand it to `ui.open_menu` or `ui.open_menu_by`. Each item sends a
  message. Entries have a menu, shortcuts and the middle button already.
- **The clipboard:** `ui.copy(Offer::new().text(...))`, with as many formats as you like, each made
  only when asked for. `ui.paste(Want::text(), Message::Pasted)` answers later, with a message. What
  comes is from another program: believe nothing about it.
- **Radio toggles** directly inside one container are one group.
- **`on_close`** asks before closing; without it the window closes. `Window::on_closed` tells that it has. **`on_key`** sees the keys no
  widget used.
- **`on_frame`** hears of each frame: `FrameNews::Sent` with the time spent on it, then `Read` once the
  server has read it. For measurements, and to start later what need not be there at first. Return
  `None` for what you do not need: a message for each frame that changes something never ends.
- **Files:** `FileRequest::open()`, `open_several()`, `save(name)` and `choose_folder()`. Each `start`s a
  `FileDialog`, whose documentation shows how to pass it its events. It shares bookmarks, recent files and
  the standard folders with GTK's dialog, starts where this program's last answer was, mounts drives, and shows pictures
  before they are opened. With `private()` it leaves no trace: for what others should not see.
- **Hotkeys:** `Button::hotkey(now, Message::Hotkey)` shows one and records another after a click, Tab and
  Escape with others included. `Hotkey` is written and read as GTK and Xfce do (`to_string`, `parse`), and
  `label()` is for people. Which are allowed is yours to say: `held()`, `is_function_key()`, then
  `ui.set_hotkey` for the old one and `ui.record_hotkey` to wait again. To have the desktop act on it is
  yours too.
- **The window** is never smaller than what its widgets need.
- **Numbers:** `Entry::number(&(1..=99))` has arrows and keys to step. `ui.number(id)` is always in the
  range, whatever is typed there.
- **Lists:** `List` is a ready `View`: rows with a text, something short at the right and room for a
  picture. Steer it from a search field with `ui.update_view(list, |list| list.step(1))`.
- **Tables:** `Table` shows rows and columns of data that you keep, however many: headings to sort by, columns to drag wider,
  move and hide, and pages if you want them. `Pager` turns those, or pages of anything else.
- **Two panes:** `ui.add_split(parent, Split::side_by_side().first(200))` gives you two columns with a bar between them that the user
  drags. `stacked` is one above the other, and `second(200)` has the second keep its size. `on_move` says where the bar was left.
- **Hints and notes:** `Entry::hint` shows in an empty field, and `Label::dim` steps back.
- **Pictures in buttons:** `.icon(image)` and `ui.set_icon`, before the text or alone. `.icon(Icon::Play)` is one that the toolkit
  draws, in the colour and size of the text: for play, pause, sound and the like. Give a button without text a tip.
- **Menus on widgets:** `ui.on_menu(id, message)` tells of a right press or the Menu key on a widget,
  or on anything in a container. Then `ui.open_menu`.
- **The desktop's settings:** `program.desktop()`, the names of the theme and the icon theme among them, and
  `program.on_desktop(message)` when the user changes any.
- **Text to select:** `Label::selectable`. The mouse selects, Ctrl+C and a menu copy. Entries and
  these select a word at two clicks, and all at three.
- **Letters:** `.letter('c')` on a button or toggle, and in a `Dialog`, clicks it at Alt+C and is
  underlined. On a label, with `ui.set_label_for`, it goes to the widget the label names. The letter
  is not marked in the text, so a file name can never make one.
- **Tips:** `ui.set_tip(id, text)` and `ui.set_tab_tip` show a line when the pointer rests there.
  `Label::shortened` and tabs show the whole of a text they had to cut by themselves. Views have none.
- **Starting other programs:** `program.launch` brings a token, and `token.give_to(&mut command)` has
  the program come up in front. See [windows.md](../../docs/windows.md).
- **Drag and drop:** a view answers `Moved` with `Response::drag`, and takes drops with `drag_over`
  and `dropped`. Other widgets take them by `ui.accept_drops`. See
  [drag.md](../../docs/drag.md).
- **In another program's window,** or with another program in yours: `Program::serve` and
  `Ui::add_embed`. See [embedding.md](../../docs/embedding.md).
- **The font** is the desktop's, and changes with it, unless `Options::font` names another.
- **Themes** are values: `Options::theme` at the start, `Ui::set_theme` while running. The default,
  and the only official one, is `theme::CLASSIC`; `Theme`'s documentation shows how to derive one.

| Widget | Is |
| --- | --- |
| `Label` | text, over several lines if it has line ends |
| `Picture` | an image: from `from_png`, or `ImageFile` for PNG, JPEG, GIF, WebP and SVG of any size |
| `Button` | sends its message on a click, Space or Enter |
| `Toggle` | `check`, `radio`, or `button`: one that stays down |
| `Entry` | one line to type in; `secret` for passwords, with an eye that shows them while the user is there |
| `Progress` | how far something has got: `ui.set_progress(id, done, all)`, or `ui.set_busy(id)` |
| `TabBar` | tabs: `ui.add_tab` or `ui.insert_tab`, then `ui.set_tab_page` with a `Column` the bar shows and hides; `on_leave` and `on_arrive` for tabs dragged to another window or out |
| `Grid` | columns that line up: labels, and what they name |
| `Row`, `Column` | children side by side, or stacked |
| `Panel` | a column with an edge: `titled`, `raised`, `sunken`, or `notice` for an information bar |
| `List` | rows to choose one or, with `several`, more of: `ui.add_view` |
| a `View` of your own | whatever you draw, with a scrollbar: lists, files, documents |

`docs/view.md` in the repository says what a `View` may count on, and `crates/gallery/src/rows.rs` is a
small one to start from.

## Testing an application without a display

`Ui` needs no window. Build the widgets into `Ui::new(Fonts::from_files(...)?)`, call `layout`, feed
it `event`s at the middle of `rect(id)`, and read `take_messages`. `paint` draws into a `Canvas`,
and `Canvas::to_ppm` is a screenshot.
