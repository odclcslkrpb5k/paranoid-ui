//! A tree, driven without a window.

use std::collections::BTreeMap;

use paranoid_ui::{
    Canvas, Color, Event, FontFiles, Fonts, Id, Key, Measure, Modifiers, MouseButton, Point, Rect,
    Response, Size, SortKey, TableColumn, TextSize, TextStyle, Tree, TreeNode, Ui,
};
use proptest::prelude::*;

const FILES: FontFiles<'static> = FontFiles {
    regular: include_bytes!("../../../fixtures/fonts/LiberationSans-Regular.ttf"),
    bold: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
    italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Italic.ttf"),
    bold_italic: include_bytes!("../../../fixtures/fonts/LiberationSans-Bold.ttf"),
};
const PLAIN: Modifiers = Modifiers { shift: false, ctrl: false, alt: false, logo: false };
const SHIFT: Modifiers = Modifiers { shift: true, ..PLAIN };
const CTRL: Modifiers = Modifiers { ctrl: true, ..PLAIN };
const SCREEN: Size = Size::new(300, 200);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Message {
    Selected(Option<u64>),
    Opened(u64),
    Want(u64),
    Turn(usize),
    Menu(u64, Rect),
    Arranged,
}
use Message::{Selected, Want};

struct Desk {
    ui: Ui<Message>,
    tree: Id<Tree<Message>>,
}

fn leaf(key: u64) -> TreeNode {
    TreeNode::new(key, format!("Row {key}"))
}

fn branch(key: u64) -> TreeNode {
    leaf(key).branch()
}

/// 1 with 11, 12 (which has 121 and 122) and 13, then 2, about which nothing is known, and 3.
fn small() -> Tree<Message> {
    Tree::new()
        .rows(None, vec![branch(1), branch(2), leaf(3)])
        .rows(Some(1), vec![leaf(11), branch(12), leaf(13)])
        .rows(Some(12), vec![leaf(121), leaf(122)])
        .on_select(Message::Selected)
        .on_want(Message::Want)
}

#[expect(
    clippy::unwrap_used,
    clippy::arithmetic_side_effects,
    reason = "test helpers: a panic is the failure"
)]
impl Desk {
    fn new(tree: Tree<Message>) -> Self {
        let mut ui = Ui::new(Fonts::from_files(FILES, TextSize::pixels(13)).unwrap()).unwrap();
        ui.set_margin(0);
        let tree = ui.add_view(ui.root(), tree, Size::new(100, 80)).unwrap();
        ui.focus(tree).unwrap();
        let mut desk = Self { ui, tree };
        desk.ui.layout(SCREEN);
        desk
    }

    fn view(&self) -> &Tree<Message> {
        self.ui.view(self.tree).unwrap()
    }

    fn change(
        &mut self,
        change: impl FnOnce(&mut Tree<Message>) -> Response<Message>,
    ) -> Vec<Message> {
        self.ui.update_view(self.tree, change).unwrap();
        self.ui.layout(SCREEN);
        self.ui.take_messages()
    }

    fn event(&mut self, event: Event) -> Vec<Message> {
        self.ui.event(event);
        self.ui.layout(SCREEN);
        self.ui.take_messages()
    }

    fn held(&mut self, key: Key, held: Modifiers) -> Vec<Message> {
        self.event(Event::KeyDown(None));
        self.event(Event::Key(key, held))
    }

    fn key(&mut self, key: Key) -> Vec<Message> {
        self.held(key, PLAIN)
    }

    /// The middle of a row, or of the sign of one that is so deep.
    fn at(row: i32, depth: Option<i32>) -> Point {
        let mut fonts = Fonts::from_files(FILES, TextSize::pixels(13)).unwrap();
        let mut measure = Measure::new(&mut fonts);
        let height =
            6 + measure.line_height(TextStyle::Regular).max(measure.line_height(TextStyle::Bold));
        Point::new(depth.map_or(150, |depth| 1 + 6 + 19 * depth + 6), 1 + row * height + height / 2)
    }

    fn press(&mut self, at: Point, held: Modifiers) -> Vec<Message> {
        let mut told = self.event(Event::Pressed(at, MouseButton::Left, held, 0));
        told.extend(self.event(Event::Released(at, MouseButton::Left)));
        told
    }

    /// Clicks the sign of a row.
    fn sign(&mut self, row: i32, depth: i32) -> Vec<Message> {
        self.press(Self::at(row, Some(depth)), PLAIN)
    }

    /// Every row that is to be seen, by walking down through them.
    fn walk(&mut self) -> Vec<Option<u64>> {
        self.key(Key::Home);
        let mut rows = vec![self.view().selected()];
        for _ in 0..500 {
            if self.key(Key::Down).is_empty() {
                break;
            }
            rows.push(self.view().selected());
        }
        rows
    }

    fn picture(&mut self) -> Vec<Option<Color>> {
        let mut canvas = Canvas::new(SCREEN).unwrap();
        self.ui.event(Event::Exposed(Rect::of(SCREEN)));
        self.ui.paint(&mut canvas);
        pixels(&canvas)
    }
}

fn pixels(canvas: &Canvas) -> Vec<Option<Color>> {
    let size = canvas.size();
    let all = (0..size.h()).flat_map(|y| (0..size.w()).map(move |x| (x, y)));
    all.map(|(x, y)| canvas.pixel(x, y)).collect()
}

fn some(keys: &[u64]) -> Vec<Option<u64>> {
    keys.iter().copied().map(Some).collect()
}

#[test]
fn right_goes_in_and_left_goes_out() {
    let mut desk = Desk::new(small());
    assert_eq!(desk.view().selected(), Some(1));
    assert_eq!(desk.key(Key::Right), [], "it opens");
    assert!(desk.view().is_open(1));
    assert_eq!(desk.key(Key::Right), [Selected(Some(11))]);
    assert_eq!(desk.key(Key::Right), [], "nothing is below that");
    desk.key(Key::Down);
    desk.key(Key::Char('+'));
    assert_eq!(desk.key(Key::Char('+')), [], "it only opens");
    assert_eq!(desk.key(Key::Right), [Selected(Some(121))]);
    assert_eq!(desk.key(Key::Char('-')), [], "that is for the row itself");
    assert_eq!(desk.key(Key::Left), [Selected(Some(12))]);
    assert_eq!(desk.key(Key::Left), [], "it closes");
    assert!(!desk.view().is_open(12));
    assert_eq!(desk.key(Key::Left), [Selected(Some(1))]);
    desk.key(Key::Left);
    assert_eq!(desk.key(Key::Left), [], "nothing is above that");
    assert_eq!(desk.walk(), some(&[1, 2, 3]));
}

#[test]
fn a_sign_opens_and_closes_and_selects_nothing() {
    let mut desk = Desk::new(small());
    desk.press(Desk::at(2, None), PLAIN);
    assert_eq!(desk.sign(0, 0), []);
    assert_eq!(desk.sign(2, 1), []);
    assert_eq!(desk.view().selected(), Some(3), "though it is elsewhere now");
    assert_eq!(desk.walk(), some(&[1, 11, 12, 121, 122, 13, 2, 3]));
    // Where a sign would be if there were one, the row is selected.
    assert_eq!(desk.sign(1, 1), [Selected(Some(11))]);
    // Closing a branch takes the keyboard out of it, and that is told.
    desk.press(Desk::at(4, None), PLAIN);
    assert_eq!(desk.view().selected(), Some(122));
    assert_eq!(desk.sign(0, 0), [Selected(Some(1))]);
    assert_eq!(desk.walk(), some(&[1, 2, 3]));
    // One within stays as open as it was.
    desk.sign(0, 0);
    assert_eq!(desk.walk().len(), 8);
}

#[test]
fn enter_and_a_double_click_open_or_do_what_the_application_says() {
    let mut desk = Desk::new(small());
    desk.key(Key::Enter);
    assert!(desk.view().is_open(1));
    desk.press(Desk::at(0, None), PLAIN);
    desk.press(Desk::at(0, None), PLAIN);
    assert!(!desk.view().is_open(1));
    let mut desk = Desk::new(small().on_activate(|key, _| Message::Opened(key)));
    assert_eq!(desk.key(Key::Enter), [Message::Opened(1)]);
    assert!(!desk.view().is_open(1));
}

#[test]
fn what_is_below_is_asked_for_once_and_may_come_late() {
    let mut desk = Desk::new(small());
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Right), [Want(2)]);
    assert_eq!(desk.walk(), [Some(1), Some(2), None, Some(3)], "it says that it is loading");
    // Closed and opened again it still is.
    desk.change(|tree| tree.close(2));
    assert_eq!(desk.change(|tree| tree.open(2)), []);
    // The row in its place is selected when the first of them takes that.
    desk.key(Key::Up);
    assert_eq!(desk.view().selected(), None);
    assert_eq!(desk.key(Key::Enter), [], "there is nothing to try again");
    desk.change(|tree| tree.set_below(Some(2), vec![leaf(21), leaf(22)]));
    assert_eq!(desk.view().selected(), Some(21));
    assert_eq!(desk.walk(), some(&[1, 2, 21, 22, 3]));
    // Known by now, whether there is anything or not.
    desk.change(|tree| tree.close(2));
    assert_eq!(desk.change(|tree| tree.open(2)), []);
    desk.change(|tree| tree.set_below(Some(2), vec![]));
    assert_eq!(desk.view().below(2), Some(vec![]));
    assert!(!desk.view().is_open(2));
    assert_eq!(desk.walk(), some(&[1, 2, 3]));
    // One that is gone meanwhile has no use for an answer.
    desk.change(|tree| tree.remove(2));
    desk.change(|tree| tree.set_below(Some(2), vec![leaf(21)]));
    desk.change(|tree| tree.refuse(2, "Gone"));
    assert_eq!(desk.walk(), some(&[1, 3]));
}

#[test]
fn what_failed_can_be_tried_again() {
    let mut desk = Desk::new(small());
    assert_eq!(desk.change(|tree| tree.open(2)), [Want(2)]);
    let loading = desk.picture();
    desk.change(|tree| tree.refuse(2, "No network"));
    assert_ne!(desk.picture(), loading);
    desk.key(Key::Down);
    desk.key(Key::Down);
    assert_eq!(desk.key(Key::Enter), [Want(2)]);
    desk.change(|tree| tree.refuse(2, "No network"));
    assert_eq!(desk.key(Key::Right), [Want(2)]);
    desk.change(|tree| tree.refuse(2, "No network"));
    // So does opening it again.
    assert_eq!(desk.key(Key::Left), [Selected(Some(2))]);
    desk.key(Key::Left);
    assert_eq!(desk.key(Key::Right), [Want(2)]);
}

#[test]
fn rows_that_stay_keep_what_they_are() {
    let mut desk = Desk::new(small().opened(&[1, 12]));
    desk.change(|tree| tree.select(121));
    // Read once more: one is new, one is gone, and they are in another order.
    let rows = vec![branch(12), leaf(14), leaf(11)];
    desk.change(|tree| tree.set_below(Some(1), rows));
    assert_eq!(desk.view().selected(), Some(121));
    assert_eq!(desk.walk(), some(&[1, 12, 121, 122, 14, 11, 2, 3]));
    // A key that another row has is passed over, wherever that is, and one that is given twice as well.
    desk.change(|tree| {
        tree.set_below(Some(2), vec![leaf(121), leaf(1), leaf(2), leaf(21), leaf(21)])
    });
    assert_eq!(desk.view().below(2), Some(vec![21]));
    // Unless that one goes at the same time.
    desk.change(|tree| tree.set_below(Some(1), vec![leaf(122)]));
    assert_eq!(desk.view().below(1), Some(vec![122]));
    assert_eq!(desk.view().above(122), Some(1));
    assert!(!desk.view().has(121));
    // One that is no branch any more has nothing below it.
    desk.change(|tree| tree.set_row(TreeNode::new(1, "Other")));
    assert_eq!((desk.view().text(1), desk.view().has(122)), (Some("Other"), false));
    assert_eq!(desk.walk(), some(&[1, 2, 3]));
}

#[test]
fn a_row_is_brought_in_sight_from_wherever_it_is() {
    let mut desk = Desk::new(small());
    assert_eq!(desk.change(|tree| tree.select(122)), []);
    assert_eq!(desk.view().selected(), Some(122));
    assert!(desk.view().is_open(1) && desk.view().is_open(12));
    // Closed by the application, nothing hidden stays selected.
    assert_eq!(desk.change(|tree| tree.close(1)), []);
    assert_eq!(desk.view().selected(), Some(1));
}

#[test]
fn nothing_that_is_hidden_stays_selected() {
    let mut desk = Desk::new(small().several().opened(&[1, 12]));
    desk.change(|tree| tree.select(121));
    desk.held(Key::Down, SHIFT);
    // With Ctrl one that is elsewhere, where the keyboard is then.
    desk.press(Desk::at(7, None), CTRL);
    assert_eq!(desk.view().chosen(), [121, 122, 3]);
    assert_eq!(desk.sign(2, 1), [Selected(Some(3))]);
    assert_eq!(desk.view().chosen(), [3]);
    desk.held(Key::Char('a'), CTRL);
    assert_eq!(desk.view().chosen(), [1, 11, 12, 13, 2, 3]);
}

#[test]
fn a_click_counts_for_what_the_user_saw() {
    let mut desk = Desk::new(small());
    desk.picture();
    // Not laid out nor drawn yet, there is another branch in the place of the first.
    desk.ui
        .update_view(desk.tree, |tree| tree.set_below(None, vec![branch(9), branch(1)]))
        .unwrap();
    let at = Desk::at(0, Some(0));
    desk.ui.event(Event::Pressed(at, MouseButton::Left, PLAIN, 0));
    assert_eq!(desk.ui.take_messages(), []);
    assert!(!desk.view().is_open(9));
}

/// Three with a size, and a branch with three more.
fn sizes() -> Tree<Message> {
    let row = |key, name: &str, size: i64| {
        TreeNode::new(key, name).cell_by(format!("{size} B"), SortKey::Integer(size))
    };
    let columns = vec![
        TableColumn::new("Name").width(150).sorts(),
        TableColumn::new("Size").width(80).sorts(),
    ];
    Tree::with_columns(columns)
        .rows(None, vec![row(1, "File 10", 5), row(2, "file 9", 700), row(3, "all", 40).branch()])
        .rows(Some(3), vec![row(31, "b", 9), row(32, "a", 10), TreeNode::new(33, "c")])
        .opened(&[3])
        .on_arrange(|| Message::Arranged)
        .on_turn_column(Message::Turn)
}

#[test]
fn rows_are_sorted_below_the_row_they_belong_to() {
    let mut desk = Desk::new(sizes());
    assert_eq!(desk.view().sorted(), None);
    assert_eq!(desk.press(Point::new(60, 10), PLAIN), [Message::Arranged]);
    assert_eq!(desk.view().sorted(), Some((0, false)));
    let order = |desk: &mut Desk| {
        desk.change(|tree| tree.select(1));
        for _ in 0..9 {
            // Up from the first row leads to the headings, and Down from there back.
            desk.key(Key::PageUp);
        }
        let mut keys = Vec::new();
        while desk.view().selected() != keys.last().copied() {
            keys.extend(desk.view().selected());
            desk.key(Key::Down);
        }
        keys
    };
    assert_eq!(order(&mut desk), [3, 32, 31, 33, 2, 1], "9 before 10");
    assert_eq!(desk.press(Point::new(190, 10), PLAIN), [Message::Arranged]);
    assert_eq!(order(&mut desk), [1, 3, 31, 32, 33, 2], "by the numbers");
    desk.press(Point::new(190, 10), PLAIN);
    assert_eq!(desk.view().sorted(), Some((1, true)));
    assert_eq!(order(&mut desk), [2, 3, 32, 31, 33, 1], "what has none comes last");
    // What comes later is sorted too, and without a column they are as they were given.
    desk.change(|tree| tree.set_below(Some(1), vec![leaf(5)]));
    desk.change(|tree| tree.sort_by(None));
    assert_eq!(order(&mut desk), [1, 2, 3, 31, 32, 33]);
}

#[test]
fn the_menu_of_the_headings_is_the_applications() {
    let mut desk = Desk::new(sizes());
    desk.event(Event::Pressed(Point::new(60, 10), MouseButton::Right, PLAIN, 0));
    desk.event(Event::Key(Key::Down, PLAIN));
    desk.event(Event::Key(Key::Down, PLAIN));
    assert_eq!(desk.event(Event::Key(Key::Enter, PLAIN)), [Message::Turn(1)]);
    desk.change(|tree| tree.turn_column(1));
    assert_eq!(desk.view().arrangement().iter().filter(|column| column.is_shown).count(), 1);
}

#[test]
fn it_may_be_as_deep_as_a_stranger_likes() {
    const DEEP: u64 = 200_000;
    let mut tree = small().rows(None, vec![branch(1)]);
    drop(tree.set_below(Some(1), vec![]));
    for key in 1..DEEP {
        drop(tree.set_below(Some(key), vec![branch(key + 1)]));
    }
    let mut desk = Desk::new(tree);
    desk.change(|tree| tree.select(DEEP));
    assert_eq!(desk.view().selected(), Some(DEEP));
    desk.picture();
    desk.change(|tree| tree.sort_by(Some((0, true))));
    desk.change(|tree| tree.close(1));
    assert_eq!(desk.walk(), some(&[1]));
    desk.change(|tree| tree.remove(1));
    assert!(!desk.view().has(DEEP));
}

/// A tree as anyone would write it, to compare with.
#[derive(Clone, Debug, Default)]
struct Model {
    below: BTreeMap<Option<u64>, Vec<u64>>,
    open: BTreeMap<u64, bool>,
}

impl Model {
    fn forget(&mut self, key: u64) {
        self.open.remove(&key);
        for key in self.below.remove(&Some(key)).unwrap_or_default() {
            self.forget(key);
        }
    }

    fn has(&self, key: u64) -> bool {
        self.below.values().any(|keys| keys.contains(&key))
    }

    fn set(&mut self, above: Option<u64>, keys: &[u64]) {
        if above.is_some_and(|key| !self.has(key)) {
            return;
        }
        let old = self.below.get(&above).cloned().unwrap_or_default();
        for key in old.iter().filter(|key| !keys.contains(key)) {
            self.forget(*key);
        }
        self.below.insert(above, Vec::new());
        for &key in keys {
            let is_twice = self.has(key);
            let is_old = old.contains(&key);
            if !is_twice && (is_old || !self.open.contains_key(&key)) {
                self.below.entry(above).or_default().push(key);
                self.open.entry(key).or_default();
            }
        }
    }

    fn seen(&self, above: Option<u64>, into: &mut Vec<Option<u64>>) {
        for &key in self.below.get(&above).into_iter().flatten() {
            into.push(Some(key));
            if self.open.get(&key) == Some(&true) {
                if self.below.contains_key(&Some(key)) {
                    self.seen(Some(key), into);
                } else {
                    into.push(None);
                }
            }
        }
    }
}

#[derive(Clone, Debug)]
enum Step {
    Set(Option<u64>, Vec<u64>),
    Open(u64),
    Close(u64),
    Remove(u64),
    Key(Key),
    Click(i32, i32),
    Wheel(i32),
}

fn step() -> impl Strategy<Value = Step> {
    let keys = vec![Key::Down, Key::Up, Key::Left, Key::Right, Key::Enter, Key::End, Key::PageUp];
    let rows = || prop::collection::vec(1..14_u64, 0..7);
    prop_oneof![
        3 => (prop::option::of(1..14_u64), rows()).prop_map(|(above, rows)| Step::Set(above, rows)),
        4 => (1..14_u64).prop_map(Step::Open),
        1 => (1..14_u64).prop_map(Step::Close),
        1 => (1..14_u64).prop_map(Step::Remove),
        3 => prop::sample::select(keys).prop_map(Step::Key),
        3 => (0..120_i32, 0..200_i32).prop_map(|(x, y)| Step::Click(x, y)),
        1 => (-300..300_i32).prop_map(Step::Wheel),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 60, ..ProptestConfig::default() })]

    /// Whatever happens: the rows are those of a plain model, something that can be seen is selected, and what is drawn again
    /// is enough.
    #[test]
    fn it_does_what_a_plain_tree_does(steps in prop::collection::vec(step(), 1..30)) {
        let first: Vec<u64> = vec![1, 2, 3];
        let mut model = Model::default();
        model.set(None, &first);
        let rows = first.into_iter().map(branch).collect();
        let tree = Tree::new().rows(None, rows).on_want(Message::Want);
        let mut desk = Desk::new(tree.on_select(Message::Selected));
        let mut canvas = Canvas::new(SCREEN).unwrap();
        desk.ui.paint(&mut canvas);
        for step in steps {
            match &step {
                Step::Set(above, keys) => {
                    model.set(*above, keys);
                    let rows = keys.iter().copied().map(branch).collect();
                    desk.change(|tree| tree.set_below(*above, rows));
                }
                Step::Open(key) => drop(desk.change(|tree| tree.open(*key))),
                Step::Close(key) => drop(desk.change(|tree| tree.close(*key))),
                Step::Remove(key) => {
                    for keys in model.below.values_mut() {
                        keys.retain(|other| other != key);
                    }
                    model.forget(*key);
                    desk.change(|tree| tree.remove(*key));
                }
                Step::Key(key) => drop(desk.key(*key)),
                Step::Click(x, y) => drop(desk.press(Point::new(*x, *y), PLAIN)),
                Step::Wheel(by) => drop(desk.event(Event::Wheel(Point::new(9, 9), *by, PLAIN))),
            }
            // Which are open is the user's to say. An empty one is closed to whoever asks.
            for (key, is_open) in &mut model.open {
                let is_empty = model.below.get(&Some(*key)).is_some_and(Vec::is_empty);
                let now = desk.view().is_open(*key);
                *is_open = if is_empty { *is_open } else { now };
            }
            desk.ui.paint(&mut canvas);
            prop_assert!(pixels(&canvas) == desk.picture(), "drawing after {step:?}");
            let mut seen = Vec::new();
            model.seen(None, &mut seen);
            let selected = desk.view().selected();
            prop_assert!(seen.is_empty() || seen.contains(&selected), "{selected:?} after {step:?}");
            // A look at all of them moves the selection, so on a copy of the steps: only the last.
            let keys: Vec<u64> = seen.iter().copied().flatten().collect();
            prop_assert!(keys.iter().all(|key| desk.view().has(*key)));
        }
        let mut seen = Vec::new();
        model.seen(None, &mut seen);
        if !seen.is_empty() {
            prop_assert_eq!(desk.walk(), seen);
        }
    }
}

#[test]
fn a_row_of_a_tree_asks_for_its_menu() {
    let mut desk = Desk::new(small().opened(&[1]).on_menu(Message::Menu));
    let at = Desk::at(2, None);
    let told = desk.event(Event::Pressed(at, MouseButton::Right, PLAIN, 0));
    let place = Rect::new(at.x - 1, at.y - 1, 1, 1);
    assert_eq!(told, [Selected(Some(12)), Message::Menu(12, place)]);
    desk.event(Event::Released(at, MouseButton::Right));
    assert!(matches!(desk.key(Key::Menu)[..], [Message::Menu(12, _)]));
    // What says that something is on its way has none.
    desk.change(|tree| tree.open(2));
    let at = Desk::at(5, None);
    let told = desk.event(Event::Pressed(at, MouseButton::Right, PLAIN, 9000));
    assert!(!told.iter().any(|told| matches!(told, Message::Menu(..))), "{told:?}");
}
