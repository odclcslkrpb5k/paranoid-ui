//! Tokens for starting programs, without a window system: what `docs/windows.md` promises.

use std::process::Command;
use std::thread;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    App, Button, Event, FontFiles, Fonts, Key, Launch, LaunchToken, Modifiers, Moment, Order,
    Program, TextSize, UiError, Window, WindowId, without_token,
};

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};

#[derive(Clone, Debug, PartialEq)]
enum Message {
    Launch,
    Token(LaunchToken),
}

#[derive(Default)]
struct Log(Vec<(Option<WindowId>, LaunchToken)>);

impl App for Log {
    type Message = Message;

    fn update(
        &mut self,
        program: &mut Program<Message>,
        from: Option<WindowId>,
        message: Message,
    ) -> Result<(), UiError> {
        match message {
            Message::Launch => program.launch(Launch::new("Viewer").announced(), Message::Token),
            Message::Token(token) => self.0.push((from, token)),
        }
        Ok(())
    }
}

#[expect(clippy::unwrap_used, reason = "a test helper: a panic is the failure")]
fn program() -> Program<Message> {
    Program::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap(), CLASSIC).unwrap()
}

/// What the window system is to launch: the number, when the user asked, and whether to say so.
fn launches(program: &mut Program<Message>) -> Vec<(u64, Option<Moment>, bool)> {
    let orders = program.take_orders().into_iter().filter_map(|order| {
        if let Order::Launch(number, launch) = order {
            let shown = format!("{launch:?}");
            let moment = [7, 9].into_iter().map(Moment::for_tests);
            let moment = moment.into_iter().find(|m| shown.contains(&format!("{m:?}")));
            Some((number, moment, shown.contains("announced: true")))
        } else {
            None
        }
    });
    orders.collect()
}

fn failures(program: &mut Program<Message>) -> Vec<String> {
    let orders = program
        .take_orders()
        .into_iter()
        .filter_map(|order| if let Order::NotLaunched(id) = order { Some(id) } else { None });
    orders.collect()
}

#[test]
fn a_launch_answers_what_the_user_did_even_if_the_window_closes() {
    let (mut program, mut log) = (program(), Log::default());
    let build = |ui: &mut paranoid_ui::Ui<Message>| {
        let button = ui.add(ui.root(), Button::new("Open", Message::Launch))?;
        ui.focus(button)
    };
    let (id, ()) = program.open(Window::new("File"), build).unwrap().unwrap();
    let plain = Modifiers::default();
    let moment = Some(Moment::for_tests(7));
    program.event(&mut log, id, Event::Key(Key::Enter, plain), moment).unwrap();
    program.close(id);
    let (number, at, announced) = launches(&mut program).pop().unwrap();
    assert_eq!((at, announced), (moment, true));
    assert!(program.is_held(), "the token is still to come");
    for _ in 0..2 {
        program.launched(&mut log, number, "one".into()).unwrap();
    }
    assert!(!program.is_held());
    assert_eq!(log.0.len(), 1);
    assert_eq!(log.0[0].0, None);
}

#[test]
fn work_on_another_thread_says_what_it_answers() {
    let mut program = program();
    let later = Launch::new("Viewer").answers(Some(Moment::for_tests(9)));
    program.launch(later, Message::Token);
    program.launch(Launch::new("Viewer"), Message::Token);
    let launches = launches(&mut program);
    let asked: Vec<_> = launches.into_iter().map(|(_, at, announced)| (at, announced)).collect();
    assert_eq!(asked, [(Some(Moment::for_tests(9)), false), (None, false)]);
}

#[test]
fn a_token_unused_or_failed_is_taken_back_and_a_used_one_is_not() {
    let (mut program, mut log) = (program(), Log::default());
    for (number, id) in [(1, "used"), (2, "unused"), (3, "failed")] {
        program.launch(Launch::new("Viewer"), Message::Token);
        program.launched(&mut log, number, id.into()).unwrap();
    }
    let mut tokens = log.0.drain(..).map(|(_, token)| token);
    let (used, unused, failed) =
        (tokens.next().unwrap(), tokens.next().unwrap(), tokens.next().unwrap());
    drop(program.take_orders());

    let mut command = Command::new("viewer");
    used.give_to(&mut command);
    let id = Some("used".as_ref());
    let given: Vec<_> = command.get_envs().collect();
    let both = ["DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"];
    assert_eq!(given, both.map(|name| (name.as_ref(), id)));
    without_token(&mut command);
    assert_eq!(command.get_envs().collect::<Vec<_>>(), both.map(|name| (name.as_ref(), None)));
    drop(used);
    assert_eq!(failures(&mut program), Vec::<String>::new());

    let copy = unused.clone();
    drop(unused);
    assert!(failures(&mut program).is_empty(), "there is another");
    thread::spawn(move || drop(copy)).join().unwrap();
    assert_eq!(failures(&mut program), ["unused"]);

    failed.give_to(&mut command);
    failed.failed();
    drop(failed);
    assert_eq!(failures(&mut program), ["failed"]);
}
