//! A tree, of which some is fetched when it is opened.

use paranoid_ui::{Column, Id, Size, TabBar, Tree, TreeNode, Ui, UiError};

use crate::{LIST_HEIGHT, Message};

/// The branches that are fetched: one is large, and the other cannot be had.
const MANY: u64 = 4;
const BROKEN: u64 = 5;

/// How many are below the large one, and the key before that of the first.
const FILES: u64 = 100_000;
const BEFORE: u64 = 1000;

pub(crate) type GalleryTree = Tree<Message>;

pub(crate) fn add_tree(
    ui: &mut Ui<Message>,
    tabs: Id<TabBar<Message>>,
) -> Result<Id<GalleryTree>, UiError> {
    let tab = ui.add_tab(tabs, "A tree")?;
    let page = ui.add(ui.root(), Column::new())?;
    ui.set_tab_page(tabs, tab, page)?;
    let leaf = |key, text: &str| TreeNode::new(key, text);
    let branch = |key, text: &str| TreeNode::new(key, text).branch();
    let outermost = vec![
        branch(1, "Strings").bold(),
        branch(2, "Woodwinds").bold(),
        branch(MANY, "A hundred thousand files"),
        branch(BROKEN, "A server that is not there"),
    ];
    let tree = Tree::new()
        .rows(None, outermost)
        .rows(Some(1), vec![branch(11, "Bowed"), branch(12, "Plucked")])
        .rows(Some(11), vec![leaf(111, "Violin"), leaf(112, "Viola"), leaf(113, "Cello")])
        .rows(Some(12), vec![leaf(121, "Harp"), leaf(122, "Lute")])
        .rows(Some(2), vec![leaf(21, "Flute"), leaf(22, "Oboe"), leaf(23, "Bassoon")])
        .opened(&[1, 11])
        .on_select(|key| Message::Chosen(format!("Row {key:?}")))
        .on_want(Message::Below);
    ui.add_view(page, tree, Size::new(0, LIST_HEIGHT))
}

/// Plays the disk and the server. A real one is asked on a thread.
pub(crate) fn answer(
    ui: &mut Ui<Message>,
    tree: Id<GalleryTree>,
    above: u64,
) -> Result<(), UiError> {
    ui.update_view(tree, |tree| {
        if above == BROKEN {
            return tree.refuse(above, "No route to host");
        }
        let files =
            (1..=FILES).map(|n| TreeNode::new(n.saturating_add(BEFORE), format!("File {n}")));
        tree.set_below(Some(above), files.collect())
    })
}
