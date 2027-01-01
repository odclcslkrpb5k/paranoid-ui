//! Several windows, driven without a window system: what `docs/windows.md` promises.

use std::sync::mpsc::channel;
use std::thread;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    App, Button, ClipboardAsk, Dialog, Ended, Entry, Event, FontFiles, Fonts, Got, Key, Label,
    List, ListRow, Modifiers, Moment, MouseButton, Offer, Opening, Order, Point, Program, Size,
    TEXT, TextSize, UiError, Want, Window, WindowId,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Note(&'static str),
    Closed,
    /// Copy something, and close the window it was copied from.
    CopyAndClose,
    CloseMe,
    Raise(WindowId),
    Paste,
    Pasted(Got),
    Quit,
    /// What `on_key` saw.
    Saw(Key, Modifiers),
}

/// Notes what it hears, from which window and with what the user did.
#[derive(Default)]
struct Log(Vec<(Option<WindowId>, Message, Option<Moment>)>);

impl App for Log {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        self.0.push((from, message.clone(), program.moment()));
        let Some(id) = from else {
            return Ok(());
        };
        match message {
            Message::CopyAndClose => {
                if let Some(ui) = program.window(id) {
                    ui.copy(Offer::new().text("kept"));
                }
                program.close(id);
            }
            Message::CloseMe => program.close(id),
            Message::Raise(other) => program.raise(other),
            Message::Paste => {
                if let Some(ui) = program.window(id) {
                    ui.paste(Want::text(), Message::Pasted);
                }
            }
            Message::Pasted(_) => {
                program.open(Window::new("Save Pasted"), |_| Ok(()))?;
            }
            Message::Quit => program.quit(),
            Message::Note(_) | Message::Closed | Message::Saw(..) => {}
        }
        Ok(())
    }
}

struct Desk {
    program: Program<Message>,
    log: Log,
}

#[expect(clippy::unwrap_used, reason = "test helpers: a panic is the failure")]
impl Desk {
    fn new() -> Self {
        let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        Self { program: Program::new(fonts, CLASSIC).unwrap(), log: Log::default() }
    }

    /// Opens a window with one button.
    fn open(&mut self, window: Window<Message>, message: Message) -> Option<WindowId> {
        let build = |ui: &mut paranoid_ui::Ui<Message>| {
            let button = ui.add(ui.root(), Button::new("Button", message))?;
            ui.focus(button)
        };
        self.program.open(window, build).unwrap().map(|(id, ())| id)
    }

    fn window(&mut self) -> WindowId {
        self.open(Window::new("File").on_closed(Message::Closed), Message::Note("file")).unwrap()
    }

    fn event(&mut self, id: WindowId, event: Event) {
        self.program.event(&mut self.log, id, event, None).unwrap();
    }

    fn key(&mut self, id: WindowId, key: Key) {
        self.event(id, Event::Key(key, PLAIN));
    }

    /// What the application heard since the last time, without the moments.
    fn heard(&mut self) -> Vec<(Option<WindowId>, Message)> {
        std::mem::take(&mut self.log.0).into_iter().map(|(from, what, _)| (from, what)).collect()
    }

    fn orders(&mut self) -> Vec<String> {
        let names = self.program.take_orders().into_iter().map(|order| match order {
            Order::Open(id, _) => format!("open {id:?}"),
            Order::Close(id) => format!("close {id:?}"),
            Order::Orphan(id) => format!("orphan {id:?}"),
            Order::Raise(id, _) => format!("raise {id:?}"),
            Order::Attention(id) => format!("attention {id:?}"),
            Order::Clipboard(id, ClipboardAsk::Offer(..)) => format!("offer {id:?}"),
            Order::Clipboard(id, ClipboardAsk::Read(..)) => format!("read {id:?}"),
            Order::Drag(id, ..) => format!("drag {id:?}"),
            Order::Give(request, _) => format!("give {request}"),
            Order::Launch(number, _) => format!("launch {number}"),
            Order::Serve(..) => String::from("serve"),
            Order::Refuse(..) => String::from("refuse"),
            Order::Tell(..) => String::from("tell"),
            Order::OpenOther(..) => String::from("open other"),
            Order::Tray(plan) => format!("tray {}", plan.is_some()),
            Order::NotLaunched(id) => format!("not launched {id}"),
            Order::Appeared(id) => format!("appeared {id}"),
        });
        names.collect()
    }

    fn opening(&mut self) -> Opening {
        let mut openings = self.program.take_orders().into_iter().filter_map(|order| {
            if let Order::Open(_, opening) = order { Some(opening) } else { None }
        });
        openings.next_back().unwrap()
    }
}

#[test]
fn the_toolkit_says_which_window_a_message_is_from() {
    let mut desk = Desk::new();
    let (one, two) = (desk.window(), desk.window());
    desk.key(two, Key::Enter);
    desk.key(one, Key::Enter);
    let note = Message::Note("file");
    assert_eq!(desk.heard(), [(Some(two), note.clone()), (Some(one), note)]);
    assert_eq!(desk.program.windows(), [one, two]);
}

#[test]
fn a_handle_of_one_window_finds_nothing_in_another() {
    let mut desk = Desk::new();
    let label = |ui: &mut paranoid_ui::Ui<Message>| ui.add(ui.root(), Label::new("x"));
    let (one, in_one) = desk.program.open(Window::new("1"), label).unwrap().unwrap();
    let (two, in_two) = desk.program.open(Window::new("2"), label).unwrap().unwrap();
    assert_eq!(desk.program.window(one).unwrap().set_text(in_two, "y"), Err(UiError::Gone));
    assert_eq!(desk.program.window(two).unwrap().set_text(in_one, "y"), Err(UiError::Gone));
    assert_eq!(desk.program.window(two).unwrap().set_text(in_two, "y"), Ok(()));
}

#[test]
fn what_follows_closes_first_and_what_belongs_stays() {
    let mut desk = Desk::new();
    let file = desk.window();
    let closed = |title| Window::new(title).on_closed(Message::Closed);
    let note = Message::Note("");
    let properties = desk.open(closed("Properties").follows(file), note.clone()).unwrap();
    let progress = desk.open(closed("Progress").belongs_to(file), note.clone()).unwrap();
    let question = desk.open(closed("Exists").follows(progress).modal(), note.clone()).unwrap();
    let deeper = desk.open(closed("Deeper").follows(properties), note).unwrap();
    desk.orders();
    desk.event(file, Event::CloseRequested);
    let gone = [deeper, properties, file].map(|id| (Some(id), Message::Closed));
    assert_eq!(desk.heard(), gone, "each once, the innermost first");
    let orders = [
        format!("close {deeper:?}"),
        format!("close {properties:?}"),
        format!("orphan {progress:?}"),
        format!("close {file:?}"),
    ];
    assert_eq!(desk.orders(), orders);
    assert_eq!(desk.program.windows(), [progress, question]);
    assert!(desk.program.window(file).is_none());
    // A question that vanishes unanswered is heard of, and names are never used again.
    desk.program.close(progress);
    desk.program.settle(&mut desk.log, None).unwrap();
    assert_eq!(desk.heard(), [question, progress].map(|id| (Some(id), Message::Closed)));
    let next = desk.window();
    assert!(![file, properties, progress, question, deeper].contains(&next));
}

#[test]
fn a_window_that_comes_too_late_for_its_parent() {
    let mut desk = Desk::new();
    let file = desk.window();
    desk.program.close(file);
    let note = Message::Note("");
    assert_eq!(desk.open(Window::new("Properties").follows(file), note.clone()), None);
    let progress = desk.open(Window::new("Progress").belongs_to(file), note);
    assert!(progress.is_some());
    assert_eq!(desk.opening().parent, None);
}

#[test]
fn a_window_is_brought_forward_in_answer_to_what_the_user_did() {
    let mut desk = Desk::new();
    let settings = desk.window();
    let asking = desk.open(Window::new("Tray"), Message::Raise(settings)).unwrap();
    desk.orders();
    let raised = |desk: &mut Desk| {
        let mut orders = desk.program.take_orders().into_iter();
        orders.find_map(|order| {
            if let Order::Raise(id, moment) = order { Some((id, moment)) } else { None }
        })
    };
    let press = Event::Key(Key::Enter, PLAIN);
    desk.program.event(&mut desk.log, asking, press, Some(Moment::for_tests(77))).unwrap();
    assert_eq!(raised(&mut desk), Some((settings, Some(Moment::for_tests(77)))));
    // Another program asked.
    desk.program.raise(settings);
    assert_eq!(raised(&mut desk), Some((settings, None)));
    let window = Window::new("Sure?").follows(settings).modal();
    let question = desk.open(window, Message::Note("question")).unwrap();
    desk.orders();
    desk.program.raise(settings);
    assert_eq!(raised(&mut desk), Some((question, None)));
    desk.program.close(settings);
    desk.orders();
    desk.program.raise(settings);
    assert_eq!(raised(&mut desk), None);
}

#[test]
fn a_modal_window_blocks_only_the_one_it_follows() {
    let mut desk = Desk::new();
    let (file, other) = (desk.window(), desk.window());
    let note = Message::Note("dialog");
    let press = Event::Pressed(Point::new(20, 20), MouseButton::Left, PLAIN, 0);
    let release = Event::Released(Point::new(20, 20), MouseButton::Left);
    // Held down when the dialog comes: it is let go of.
    desk.program.window(file).unwrap().layout(Size::new(200, 60));
    desk.event(file, press);
    let rename = desk.open(Window::new("Rename").follows(file).modal(), note.clone()).unwrap();
    let asked = desk.open(Window::new("Question").follows(file).modal(), note.clone()).unwrap();
    desk.orders();
    desk.event(file, release);
    desk.key(file, Key::Enter);
    desk.event(file, Event::Wheel(Point::new(20, 20), 120, PLAIN));
    assert_eq!((desk.heard(), desk.orders()), (vec![], vec![]));
    desk.event(file, press);
    assert_eq!(desk.orders(), [format!("raise {asked:?}")], "the newest");
    let inner = desk.open(Window::new("Sure?").follows(asked).modal(), note.clone()).unwrap();
    desk.orders();
    desk.event(file, press);
    assert_eq!(desk.orders(), [format!("raise {inner:?}")], "and what is over that");
    desk.key(other, Key::Enter);
    desk.key(rename, Key::Enter);
    let heard = [(Some(other), Message::Note("file")), (Some(rename), note)];
    assert_eq!(desk.heard(), heard);
    // The window manager's button is no input to the window: it closes them all.
    desk.event(file, Event::CloseRequested);
    assert_eq!(desk.program.windows(), [other]);
}

/// A worker waits for the answer to such a question.
#[test]
fn a_question_is_heard_of_when_the_window_it_blocks_is_closed() {
    let mut desk = Desk::new();
    let file = desk.window();
    let closed = |title| Window::new(title).modal().on_closed(Message::Closed);
    let asked = desk.open(closed("Exists").follows(file), Message::Note("")).unwrap();
    let inner = desk.open(closed("Sure?").follows(asked), Message::Note("")).unwrap();
    desk.event(file, Event::CloseRequested);
    assert_eq!(desk.heard(), [inner, asked, file].map(|id| (Some(id), Message::Closed)));
    assert_eq!(desk.program.windows(), []);
}

#[test]
fn copying_and_closing_at_once_copies() {
    let mut desk = Desk::new();
    let id = desk.open(Window::new("File"), Message::CopyAndClose).unwrap();
    desk.orders();
    desk.key(id, Key::Enter);
    assert_eq!(desk.orders(), [format!("offer {id:?}"), format!("close {id:?}")]);
}

#[test]
fn a_closed_window_sends_nothing_more() {
    let mut desk = Desk::new();
    let id = desk.open(Window::new("File"), Message::CloseMe).unwrap();
    // Two clicks before the application hears of either.
    let ui = desk.program.window(id).unwrap();
    ui.event(Event::Key(Key::Enter, PLAIN));
    ui.event(Event::Key(Key::Enter, PLAIN));
    desk.program.settle(&mut desk.log, None).unwrap();
    assert_eq!(desk.heard(), [(Some(id), Message::CloseMe)]);
    // Nor does an answer from the clipboard that comes later.
    let id = desk.open(Window::new("File"), Message::Paste).unwrap();
    desk.key(id, Key::Enter);
    desk.program.close(id);
    desk.program.clipboard_answer(&mut desk.log, id, 1, Got::Nothing).unwrap();
    assert_eq!(desk.heard(), [(Some(id), Message::Paste)]);
}

#[test]
fn the_first_window_may_come_late_and_is_still_what_the_user_started() {
    let mut desk = Desk::new();
    // A helper has to say first how large it is to be.
    desk.program.settle(&mut desk.log, None).unwrap();
    desk.open(Window::new("Film"), Message::Note("")).unwrap();
    assert!(desk.opening().at_start);
    desk.open(Window::new("Other"), Message::Note("")).unwrap();
    assert!(!desk.opening().at_start, "that one nobody waits for");
}

#[test]
fn a_window_gets_the_keyboard_when_it_answers_the_user() {
    let mut desk = Desk::new();
    let id = desk.open(Window::new("File"), Message::Paste).unwrap();
    let first = desk.opening();
    assert!(first.moment.is_none() && first.at_start, "the window manager decides");
    desk.program.settle(&mut desk.log, None).unwrap();
    desk.open(Window::new("Late"), Message::Note(""));
    let late = desk.opening();
    assert!(late.moment.is_none() && !late.at_start, "nobody asked for it");
    // A moment can only come from the window system; borrow one through `answers`.
    let moments = |desk: &mut Desk| {
        std::mem::take(&mut desk.log.0).into_iter().map(|(_, _, moment)| moment).collect::<Vec<_>>()
    };
    let moment = Some(Moment::for_tests(77));
    desk.program.event(&mut desk.log, id, Event::Key(Key::Enter, PLAIN), moment).unwrap();
    assert_eq!(moments(&mut desk), [moment]);
    assert_eq!(desk.program.moment(), None, "it is over");
    // The answer from the clipboard comes later, and still answers the key.
    let mut reads = desk.program.take_orders().into_iter().filter_map(|order| {
        if let Order::Clipboard(id, ClipboardAsk::Read(number, ..)) = order {
            Some((id, number))
        } else {
            None
        }
    });
    let (from, number) = reads.next().unwrap();
    let got = Got::Data { format: TEXT.into(), bytes: b"x".to_vec() };
    desk.program.clipboard_answer(&mut desk.log, from, number, got).unwrap();
    assert_eq!(moments(&mut desk), [moment]);
    assert_eq!(desk.opening().moment, moment);
    // A worker hands it back.
    desk.open(Window::new("Open With").answers(moment), Message::Note(""));
    assert_eq!(desk.opening().moment, moment);
}

#[test]
fn the_program_knows_which_window_is_in_front() {
    let mut desk = Desk::new();
    assert_eq!((desk.program.focused(), desk.program.last_used()), (None, None));
    let (one, two) = (desk.window(), desk.window());
    assert_eq!((desk.program.focused(), desk.program.last_used()), (None, Some(one)));
    desk.event(two, Event::Active(true));
    assert_eq!(desk.program.focused(), Some(two));
    // Some window managers tell of the new one first.
    desk.event(one, Event::Active(true));
    desk.event(two, Event::Active(false));
    assert_eq!(desk.program.focused(), Some(one));
    desk.event(one, Event::Active(false));
    assert_eq!((desk.program.focused(), desk.program.last_used()), (None, Some(one)));
    desk.program.close(one);
    assert_eq!(desk.program.last_used(), Some(two));
}

#[test]
fn a_window_says_each_time_that_it_gets_the_keyboard() {
    let mut desk = Desk::new();
    let looks =
        desk.open(Window::new("x").on_focused(Message::Note("again")), Message::Quit).unwrap();
    let other = desk.window();
    assert_eq!(desk.heard(), []);
    desk.event(looks, Event::Active(true));
    assert_eq!(desk.heard(), [(Some(looks), Message::Note("again"))]);
    // Told twice, it is still the same time.
    desk.event(looks, Event::Active(true));
    desk.event(looks, Event::Active(false));
    desk.event(other, Event::Active(true));
    assert_eq!(desk.heard(), []);
    desk.event(looks, Event::Active(true));
    assert_eq!(desk.heard().len(), 1);
}

#[test]
fn a_guard_keeps_the_program_and_what_was_sent_before_it_went_is_heard() {
    let mut desk = Desk::new();
    assert!(!desk.program.is_held());
    let id = desk.window();
    let (guard, proxy) = (desk.program.keep_alive(), desk.program.proxy());
    let second = guard.clone();
    desk.program.close(id);
    assert!(desk.program.is_held());
    drop(second);
    assert!(desk.program.is_held());
    thread::spawn(move || {
        proxy.send(Message::Note("last words")).unwrap();
        drop(guard);
    })
    .join()
    .unwrap();
    assert!(!desk.program.is_held());
    assert!(!desk.program.take_inbox(&mut desk.log).unwrap());
    assert!(desk.heard().contains(&(None, Message::Note("last words"))));
}

#[test]
fn a_thread_that_panics_lets_go_of_its_guard() {
    let desk = Desk::new();
    let guard = desk.program.keep_alive();
    let (ready, wait) = channel();
    let worker = thread::spawn(move || {
        let _guard = guard;
        ready.send(()).unwrap();
        std::panic::resume_unwind(Box::new("on purpose"));
    });
    wait.recv().unwrap();
    assert!(worker.join().is_err());
    assert!(!desk.program.is_held());
}

#[test]
fn quitting_is_at_once_and_ends_the_proxies() {
    let mut desk = Desk::new();
    let id = desk.open(Window::new("x").on_closed(Message::Closed), Message::Quit).unwrap();
    let proxy = desk.program.proxy();
    proxy.send(Message::Note("too late")).unwrap();
    desk.key(id, Key::Enter);
    desk.program.close(id);
    desk.program.settle(&mut desk.log, None).unwrap();
    desk.program.take_inbox(&mut desk.log).unwrap();
    assert!(desk.program.quitting());
    assert_eq!(desk.heard(), [(Some(id), Message::Quit)]);
    drop(desk);
    assert_eq!(proxy.send(Message::Closed), Err(Ended(Message::Closed)));
}

#[test]
fn a_dialog_is_answered_by_a_button_enter_or_escape() {
    let mut desk = Desk::new();
    let file = desk.window();
    let ask = |desk: &mut Desk| {
        let window = Window::new("Delete").follows(file).modal().on_closed(Message::Closed);
        let dialog = Dialog::new(window, "Delete?", "word ".repeat(60))
            .default_button("Cancel", Message::Note("cancel"))
            .button("Delete", Message::Note("delete"));
        dialog.open(&mut desk.program).unwrap().unwrap()
    };
    let id = ask(&mut desk);
    let opening = desk.opening();
    assert!(!opening.resizable && opening.modal && opening.parent == Some(file));
    assert!((400..460).contains(&opening.min_size.w()), "the text is wrapped");
    desk.key(id, Key::Enter);
    let heard = |id, note| vec![(Some(id), Message::Note(note)), (Some(id), Message::Closed)];
    assert_eq!(desk.heard(), heard(id, "cancel"));
    let id = ask(&mut desk);
    desk.key(id, Key::Tab);
    desk.key(id, Key::Enter);
    assert_eq!(desk.heard(), heard(id, "delete"));
    let id = ask(&mut desk);
    desk.key(id, Key::Escape);
    assert_eq!(desk.heard(), [(Some(id), Message::Closed)]);
    desk.key(file, Key::Escape);
    assert_eq!(desk.program.windows(), [file], "Escape closes dialogs only");
}

#[test]
fn enter_presses_the_default_button_from_a_field_that_has_no_use_for_it() {
    let mut desk = Desk::new();
    let field = |entry: Entry<Message>| {
        move |ui: &mut paranoid_ui::Ui<Message>| {
            let entry = ui.add(ui.root(), entry)?;
            let button = ui.add(ui.root(), Button::new("OK", Message::Note("ok")))?;
            ui.set_default(button)?;
            ui.focus(entry)?;
            Ok(button)
        }
    };
    let (id, button) = desk.program.open(Window::new("x"), field(Entry::new())).unwrap().unwrap();
    desk.key(id, Key::Enter);
    assert_eq!(desk.heard(), [(Some(id), Message::Note("ok"))]);
    desk.program.window(id).unwrap().set_enabled(button, false).unwrap();
    desk.key(id, Key::Enter);
    assert_eq!(desk.heard(), []);
    let entry = Entry::new().on_submit(Message::Note("entry"));
    let (id, _) = desk.program.open(Window::new("x"), field(entry)).unwrap().unwrap();
    desk.key(id, Key::Enter);
    assert_eq!(desk.heard(), [(Some(id), Message::Note("entry"))]);
}

/// A history opened by a hotkey, as docs/jackstay.md promises it: the search field has the keyboard, and
/// everything that steers the list still reaches the application.
#[test]
fn a_popup_with_a_search_field_leaves_the_application_its_keys() {
    const LIST: Size = Size::new(500, 420);
    let (mut desk, ctrl) = (Desk::new(), Modifiers { ctrl: true, ..PLAIN });
    let alt = Modifiers { alt: true, ..PLAIN };
    let build = |rows: usize| {
        move |ui: &mut paranoid_ui::Ui<Message>| {
            let search = ui.add(ui.root(), Entry::new().hint("Search"))?;
            let list = ui.add_view(ui.root(), List::new().driven(), LIST)?;
            let row = |number| ListRow::new(format!("Entry {number}")).detail("12 B");
            ui.update_view(list, |list| list.set_rows((0..rows).map(row).collect()))?;
            ui.add(ui.root(), Button::new("Clear", Message::Note("clear")).letter('c'))?;
            ui.on_key(|key, held| Some(Message::Saw(key, held)));
            ui.focus(search)?;
            Ok(search)
        }
    };
    let popup = || Window::new("History").popup();
    let (empty, _) = desk.program.open(popup(), build(0)).unwrap().unwrap();
    let small = desk.program.window(empty).unwrap().natural_size();
    let (id, search) = desk.program.open(popup(), build(100)).unwrap().unwrap();
    assert_eq!(desk.program.window(id).unwrap().natural_size(), small, "however many rows");
    desk.log.0.clear();
    let mut press = |key, held| {
        desk.program.event(&mut desk.log, id, Event::Key(key, held), None).unwrap();
        desk.log.0.pop().map(|(_, message, _)| message)
    };
    for key in [Key::Up, Key::Down, Key::PageUp, Key::PageDown, Key::Enter, Key::Escape] {
        assert_eq!(press(key, PLAIN), Some(Message::Saw(key, PLAIN)));
    }
    for letter in ['p', 'd'] {
        assert_eq!(press(Key::Char(letter), ctrl), Some(Message::Saw(Key::Char(letter), ctrl)));
    }
    assert_eq!(press(Key::Char('x'), PLAIN), None, "that is for the field");
    assert_eq!(press(Key::Char('c'), alt), Some(Message::Note("clear")));
    let saw = Message::Saw(Key::Char('y'), PLAIN);
    assert_eq!(press(Key::Char('y'), PLAIN), Some(saw), "the button has the keyboard now");
    assert_eq!(desk.program.window(id).unwrap().get(search).unwrap().text(), "x");
}

/// Raises its window for another process: with this token, or without one.
struct Commanded(WindowId, Vec<Option<Moment>>);

impl App for Commanded {
    type Message = Option<&'static str>;

    fn update(
        &mut self,
        program: &mut Program<Self::Message>,
        _from: Option<WindowId>,
        token: Self::Message,
    ) -> Result<(), UiError> {
        // The one before it asked for its own time only.
        self.1.push(program.moment());
        program.asked_by(token);
        self.1.push(program.moment());
        program.raise(self.0);
        Ok(())
    }
}

#[test]
fn a_window_comes_forward_for_what_the_user_did_elsewhere() {
    let fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
    let mut program = Program::new(fonts, CLASSIC).unwrap();
    let (id, ()) = program.open(Window::new("x"), |_| Ok(())).unwrap().unwrap();
    drop(program.take_orders());
    let mut app = Commanded(id, Vec::new());
    let proxy = program.proxy();
    for token in [Some("shell-1-host_TIME77"), None, Some("no time in it")] {
        proxy.send(token).unwrap();
    }
    program.take_inbox(&mut app).unwrap();
    let (from_token, just_now) = (app.1[1], app.1[3]);
    assert_eq!(app.1, [None, from_token, None, just_now, None, just_now]);
    assert!(from_token == Some(Moment::for_tests(77)) && just_now.is_some());
    let mut raised = Vec::new();
    let mut appeared = Vec::new();
    for order in program.take_orders() {
        if let Order::Raise(window, moment) = order {
            assert_eq!(window, id);
            raised.push(moment);
        } else if let Order::Appeared(token) = order {
            appeared.push(token);
        }
    }
    assert_eq!(raised, [from_token, just_now, just_now]);
    assert_eq!(
        appeared,
        ["shell-1-host_TIME77", "no time in it"],
        "nobody waits for them any more"
    );
    // Nor does it count for the next message of the same round.
    let gone = [Some("shell-1-host_TIME77"), None].map(|token| {
        let window = Window::new("gone").on_closed(token);
        program.open(window, |_| Ok(())).unwrap().unwrap().0
    });
    for window in gone {
        program.close(window);
    }
    app.1.clear();
    program.settle(&mut app, None).unwrap();
    assert_eq!(app.1, [None, from_token, None, just_now]);
}
