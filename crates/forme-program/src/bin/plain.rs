//! The smallest useful forme: it shows a text file, says how many words it has, and keeps the line that is at the top.
//! It is an example, and what the tests start.

use std::collections::HashMap;

use paranoid_ui::{Editor, Family, Id, Key, LinePoint, Modifiers, Response, Size, Ui, UiError};
use paranoid_ui_forme_program::{Arena, Ask, Desk, Opened, Page, Slice, start};

#[global_allocator]
static ARENA: Arena = Arena::new();

/// The kind of work that is done in slices: a line whose words are counted.
const LINE: u8 = 1;

#[derive(Clone)]
enum Message {
    Moved,
}

struct Plain {
    editor: Id<Editor<Message>>,
    text: String,
    /// Where counting has come to.
    counted: usize,
    words: HashMap<String, u32>,
}

impl Page for Plain {
    type Message = Message;

    fn new(ui: &mut Ui<Message>) -> Result<Self, UiError> {
        let editor = Editor::new().read_only().family(Family::Mono).on_sight(|| Message::Moved);
        let editor = ui.add_view(ui.root(), editor, Size::new(1, 1))?;
        ui.focus(editor)?;
        Ok(Self { editor, text: String::new(), counted: 0, words: HashMap::new() })
    }

    fn open(&mut self, desk: &mut Desk<'_, Message>, file: Opened) -> Result<(), UiError> {
        self.text = String::from_utf8_lossy(&file.contents).into_owned();
        (self.counted, self.words) = (0, HashMap::new());
        desk.ui.update_view(self.editor, |editor| editor.set_text(&self.text))?;
        desk.title(&file.name);
        desk.begin_work();
        self.go(desk, &file.state)
    }

    fn update(&mut self, desk: &mut Desk<'_, Message>, message: Message) -> Result<(), UiError> {
        let Message::Moved = message;
        let top = desk.ui.view(self.editor)?.in_sight().0.line;
        desk.state(top.to_string().as_bytes(), false);
        Ok(())
    }

    fn go(&mut self, desk: &mut Desk<'_, Message>, state: &[u8]) -> Result<(), UiError> {
        // What is no number is from somebody else.
        let line = str::from_utf8(state).ok().and_then(|state| state.parse().ok());
        desk.ui.update_view(self.editor, |editor| {
            line.map_or_else(Response::none, |line| {
                editor.scroll_to_line(LinePoint { line, fraction: 0.0 })
            })
        })
    }

    fn key(
        &mut self,
        desk: &mut Desk<'_, Message>,
        key: Key,
        held: Modifiers,
    ) -> Result<bool, UiError> {
        // As an example of asking the host: the licence, if there is one beside the file.
        let is_mine = held.ctrl && key == Key::Char('l');
        if is_mine {
            desk.want_file("LICENSE");
        }
        Ok(is_mine)
    }

    fn answer(
        &mut self,
        desk: &mut Desk<'_, Message>,
        _ask: Ask,
        bytes: Option<Vec<u8>>,
    ) -> Result<(), UiError> {
        desk.notice(&bytes.map_or_else(
            || String::from("There is no licence."),
            |bytes| format!("The licence has {} bytes.", bytes.len()),
        ));
        Ok(())
    }

    fn work(&mut self, desk: &mut Desk<'_, Message>, slice: &mut Slice) -> Result<bool, UiError> {
        let rest = self.text.get(self.counted..).unwrap_or_default();
        for line in rest.split_inclusive('\n') {
            for word in line.split_whitespace() {
                let count = self.words.entry(word.to_owned()).or_default();
                *count = count.saturating_add(1);
            }
            self.counted = self.counted.saturating_add(line.len());
            if !slice.go_on(LINE, 1) {
                break;
            }
        }
        let all = self.words.values().fold(0_u32, |sum, count| sum.saturating_add(*count));
        desk.status(&format!("{all} words, {} different", self.words.len()));
        Ok(self.counted < self.text.len())
    }
}

fn main() {
    start::<Plain>(&ARENA)
}
