# paranoid-ui

A small X11 toolkit with hard bevels and no `unsafe` code.

```toml
[dependencies]
paranoid-ui = { git = "https://github.com/odclcslkrpb5k/paranoid-ui", rev = "<full commit>" }
```

## A whole program

```rust,no_run
use paranoid_ui::{App, Button, Entry, Id, Label, Options, Row, RunError, Ui, UiError, run};

/// Everything that can happen.
#[derive(Clone)]
enum Message {
    Greet,
    Quit,
}

/// The application's state, with a handle to each widget it needs again.
struct Hello {
    name: Id<Entry<Message>>,
    status: Id<Label>,
}

impl App for Hello {
    type Message = Message;

    fn update(&mut self, ui: &mut Ui<Message>, message: Message) -> Result<(), UiError> {
        match message {
            Message::Greet => {
                let greeting = format!("Hello, {}.", ui.get(self.name)?.text());
                ui.set_text(self.status, &greeting)
            }
            Message::Quit => {
                ui.quit();
                Ok(())
            }
        }
    }
}

fn main() -> Result<(), RunError> {
    run(Options::new("Hello", "hello"), |ui, _proxy| {
        let root = ui.root();
        let row = ui.add(root, Row::new())?;
        ui.add(row, Label::new("Name"))?;
        let name = ui.add_expanding(row, Entry::new().on_submit(Message::Greet))?;
        let status = ui.add(root, Label::new("Type a name."))?;
        let row = ui.add(root, Row::new())?;
        ui.add_expanding(row, Label::default())?; // Pushes the buttons to the right.
        ui.add(row, Button::new("Greet", Message::Greet))?;
        ui.add(row, Button::new("Quit", Message::Quit))?;
        ui.focus(name)?;
        Ok(Hello { name, status })
    })
}
```

## What to know

- **Coming from GTK:** there are no signals, no `Rc<RefCell<...>>` and no `clone!`. A widget is
  given the message it sends; `update` is the only place that handles one.
- **Handles** are `Copy`. One whose widget was removed gives `UiError::Gone`.
- **Never block in `update`.** Start a thread, give it a clone of the `Proxy` that `build` receives,
  and `send` the result back as a message. `send` fails once the window has closed: end the thread.
- **The program's own changes send no messages.** `set_text` on an entry does not cause its
  `on_change`, so there are no loops to guard against.
- **Menus:** build a `Menu` and hand it to `ui.open_menu` or `ui.open_menu_by`. Each item sends a
  message. Entries have a menu, shortcuts and the middle button already.
- **The clipboard:** `ui.copy(Offer::new().text(...))`, with as many formats as you like, each made
  only when asked for. `ui.paste(Want::text(), Message::Pasted)` answers later, with a message. What
  comes is from another program: believe nothing about it.
- **Radio toggles** directly inside one container are one group.
- **`on_close`** asks before closing; without it the program ends. **`on_key`** sees the keys no
  widget used.
- **The window** is never smaller than what its widgets need.
- **Themes** are values: `Options::theme` at the start, `Ui::set_theme` while running. The default,
  and the only official one, is `theme::CLASSIC`; `Theme`'s documentation shows how to derive one.

| Widget | Is |
| --- | --- |
| `Label` | text, over several lines if it has line ends |
| `Picture` | an image, from `from_png` for one; PNG is the only format so far |
| `Button` | sends its message on a click, Space or Enter |
| `Toggle` | `check`, `radio`, or `button`: one that stays down |
| `Entry` | one line to type in; `secret` for passwords |
| `Row`, `Column` | children side by side, or stacked |
| `Panel` | a column with an edge: `titled`, `raised` or `sunken` |
| a `View` of your own | whatever you draw, with a scrollbar: lists, files, documents |

`docs/view.md` in the repository says what a `View` may count on, and `crates/gallery/src/list.rs` is a
small one to start from.

## Testing an application without a display

`Ui` needs no window. Build the widgets into `Ui::new(Fonts::from_files(...)?)`, call `layout`, feed
it `event`s at the middle of `rect(id)`, and read `take_messages`. `paint` draws into a `Canvas`,
and `Canvas::to_ppm` is a screenshot.
