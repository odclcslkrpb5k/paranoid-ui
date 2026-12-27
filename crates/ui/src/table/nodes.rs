//! What a tree holds: every row there is, and in one list those that are to be seen, for that is what the table shows.
//!
//! Nothing here calls itself: how deep a tree goes may be a stranger's choice, and the stack is not endless.

use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, BTreeSet};

use super::order::sorted;
use super::{Branch, SortKey, TableCell, TableData, TreeNode};

/// What is below a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Below {
    /// Nothing, ever: it cannot be opened.
    Leaf,
    /// Something that is to be asked for.
    Unknown,
    Waiting,
    /// It could not be had, and why.
    Failed(String),
    /// These, in the order in which they were given.
    Known(Vec<u64>),
}

#[derive(Debug)]
struct Entry {
    node: TreeNode,
    above: Option<u64>,
    below: Below,
    is_open: bool,
}

/// One row that is to be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) id: u64,
    pub(super) depth: usize,
    /// It says what becomes of the rows below `id`, which are not here.
    pub(super) is_note: bool,
}

impl Shown {
    /// What the table knows it by.
    const fn table_key(self) -> u64 {
        self.id.saturating_mul(2).saturating_add(if self.is_note { 1 } else { 0 })
    }
}

/// All rows by a number of our own, which is never used again. The application's keys lead to that.
#[derive(Debug, Default)]
pub(crate) struct Nodes {
    entries: BTreeMap<u64, Entry>,
    ids: BTreeMap<u64, u64>,
    last: u64,
    top: Vec<u64>,
    shown: Vec<Shown>,
    /// Where each of those is, by what the table knows it by: worked out when many are looked for, and how many were.
    places: OnceCell<Vec<(u64, usize)>>,
    looks: Cell<u8>,
    /// By which column, and whether from the largest down.
    sorted: Option<(usize, bool)>,
}

impl Nodes {
    pub(super) fn id(&self, key: u64) -> Option<u64> {
        self.ids.get(&key).copied()
    }

    fn entry(&self, id: u64) -> Option<&Entry> {
        self.entries.get(&id)
    }

    pub(super) fn key_of(&self, id: u64) -> Option<u64> {
        self.entry(id).map(|entry| entry.node.key)
    }

    pub(super) fn above(&self, id: u64) -> Option<u64> {
        self.entry(id)?.above
    }

    pub(super) fn below(&self, id: u64) -> Option<&Below> {
        self.entry(id).map(|entry| &entry.below)
    }

    pub(super) fn text(&self, id: u64) -> Option<&str> {
        self.entry(id).map(|entry| &*entry.node.text)
    }

    pub(super) fn shown(&self, place: usize) -> Option<Shown> {
        self.shown.get(place).copied()
    }

    pub(super) fn place_of(&self, id: u64) -> Option<usize> {
        self.find(Shown { id, depth: 0, is_note: false }.table_key())
    }

    /// The rows below this one that are to be seen.
    pub(super) fn under(&self, place: usize) -> std::ops::Range<usize> {
        let from = place.saturating_add(1);
        let depth = self.shown(place).map_or(0, |shown| shown.depth);
        let below = self.shown.iter().skip(from).take_while(|shown| shown.depth > depth);
        from..from.saturating_add(below.count())
    }

    /// Whether it is open, if there is anything to open.
    pub(super) fn is_open(&self, id: u64) -> Option<bool> {
        let entry = self.entry(id)?;
        let is_branch = match &entry.below {
            Below::Leaf => false,
            Below::Unknown | Below::Waiting | Below::Failed(_) => true,
            Below::Known(below) => !below.is_empty(),
        };
        is_branch.then_some(entry.is_open)
    }

    /// Opens a row or closes it.
    pub(super) fn turn(&mut self, id: u64, is_open: bool) {
        if let Some(entry) = self.entries.get_mut(&id)
            && entry.is_open != is_open
        {
            entry.is_open = is_open;
            self.fold(Some(id));
        }
    }

    /// Opens many, and works out only once what is to be seen then.
    pub(super) fn open_all(&mut self, ids: impl IntoIterator<Item = u64>) {
        let mut is_other = false;
        for id in ids {
            if let Some(entry) = self.entries.get_mut(&id) {
                is_other |= !std::mem::replace(&mut entry.is_open, true);
            }
        }
        if is_other {
            self.fold(None);
        }
    }

    /// Notes that what is below is asked for. False if it need not be.
    pub(super) fn ask(&mut self, id: u64) -> bool {
        let Some(entry) = self.entries.get_mut(&id) else {
            return false;
        };
        let is_to_ask = matches!(entry.below, Below::Unknown | Below::Failed(_));
        if is_to_ask {
            entry.below = Below::Waiting;
            self.fold(Some(id));
        }
        is_to_ask
    }

    pub(super) fn refuse(&mut self, id: u64, why: &str) {
        if let Some(entry) = self.entries.get_mut(&id)
            && entry.below == Below::Waiting
        {
            entry.below = Below::Failed(why.to_owned());
            self.fold(Some(id));
        }
    }

    pub(super) const fn sorted(&self) -> Option<(usize, bool)> {
        self.sorted
    }

    pub(super) fn sort_by(&mut self, column: Option<(usize, bool)>) {
        self.sorted = column;
        self.fold(None);
    }

    /// Replaces what is below a row, or the outermost ones. A row that was there before stays what it was, with what is below
    /// it. One whose key is that of a row elsewhere is passed over.
    pub(super) fn set_below(&mut self, above: Option<u64>, nodes: Vec<TreeNode>) {
        let old = match above {
            None => std::mem::take(&mut self.top),
            Some(id) => match self.below(id) {
                Some(Below::Known(below)) => below.clone(),
                Some(_) => Vec::new(),
                None => return,
            },
        };
        let keys: BTreeSet<u64> = nodes.iter().map(|node| node.key).collect();
        // Those that go have to go first: one of the new may have been below them.
        let is_gone = |id: &u64| self.key_of(*id).is_none_or(|key| !keys.contains(&key));
        let gone = old.into_iter().filter(is_gone).collect();
        self.drop_all(gone);
        let mut here = BTreeSet::new();
        let mut below = Vec::with_capacity(nodes.len());
        for node in nodes {
            let id = match self.id(node.key) {
                Some(id) if self.above(id) == above && here.insert(id) => {
                    self.replace(id, node);
                    id
                }
                Some(_) => continue,
                None => self.insert(node, above),
            };
            here.insert(id);
            below.push(id);
        }
        match above.map(|id| self.entries.get_mut(&id)) {
            None => self.top = below,
            Some(entry) => entry.into_iter().for_each(|entry| {
                entry.below = Below::Known(std::mem::take(&mut below));
            }),
        }
        self.fold(above);
    }

    fn insert(&mut self, node: TreeNode, above: Option<u64>) -> u64 {
        self.last = self.last.saturating_add(1);
        let below = if node.is_branch { Below::Unknown } else { Below::Leaf };
        self.ids.insert(node.key, self.last);
        self.entries.insert(self.last, Entry { node, above, below, is_open: false });
        self.last
    }

    /// Has a row say something else. One that is no branch any more loses what was below it.
    fn replace(&mut self, id: u64, node: TreeNode) {
        let Some(entry) = self.entries.get_mut(&id) else {
            return;
        };
        let is_leaf = entry.below == Below::Leaf;
        let is_branch = node.is_branch;
        entry.node = node;
        if is_leaf && is_branch {
            entry.below = Below::Unknown;
        } else if !is_leaf && !is_branch {
            entry.is_open = false;
            if let Below::Known(below) = std::mem::replace(&mut entry.below, Below::Leaf) {
                self.drop_all(below);
            }
        }
    }

    /// The same for a row that is somewhere.
    pub(super) fn set_node(&mut self, node: TreeNode) {
        if let Some(id) = self.id(node.key) {
            self.replace(id, node);
            let above = self.above(id);
            self.fold(above);
        }
    }

    pub(super) fn remove(&mut self, id: u64) {
        let above = self.above(id);
        match above.and_then(|above| self.entries.get_mut(&above)) {
            Some(Entry { below: Below::Known(below), .. }) => below.retain(|&other| other != id),
            Some(_) => {}
            None => self.top.retain(|&other| other != id),
        }
        self.drop_all(vec![id]);
        self.fold(above);
    }

    /// Forgets these and all that is below them.
    fn drop_all(&mut self, mut gone: Vec<u64>) {
        while let Some(id) = gone.pop() {
            if let Some(entry) = self.entries.remove(&id) {
                self.ids.remove(&entry.node.key);
                if let Below::Known(below) = entry.below {
                    gone.extend(below);
                }
            }
        }
    }

    /// Works out anew which rows are to be seen below one, or all of them.
    fn fold(&mut self, above: Option<u64>) {
        let Some(id) = above else {
            self.shown = self.unfolded(self.top.clone(), 0);
            self.moved();
            return;
        };
        // One in a closed branch is not seen, and neither is what is below it.
        let Some(place) = self.place_of(id) else {
            return;
        };
        let depth = self.shown(place).map_or(0, |shown| shown.depth);
        let under = self.under(place);
        let new = match self.entry(id) {
            Some(entry) if entry.is_open => match &entry.below {
                Below::Known(below) => self.unfolded(below.clone(), depth.saturating_add(1)),
                Below::Waiting | Below::Failed(_) => vec![note(id, depth)],
                Below::Leaf | Below::Unknown => Vec::new(),
            },
            Some(_) | None => Vec::new(),
        };
        self.shown.splice(under, new);
        self.moved();
    }

    fn moved(&mut self) {
        self.places.take();
        self.looks.set(0);
    }

    /// These rows, each with what is to be seen below it.
    fn unfolded(&self, ids: Vec<u64>, depth: usize) -> Vec<Shown> {
        let mut shown = Vec::with_capacity(ids.len());
        let mut levels = vec![self.in_order(ids).into_iter()];
        while let Some(level) = levels.last_mut() {
            let Some(id) = level.next() else {
                levels.pop();
                continue;
            };
            let depth = depth.saturating_add(levels.len()).saturating_sub(1);
            shown.push(Shown { id, depth, is_note: false });
            match self.entry(id) {
                Some(Entry { is_open: true, below: Below::Known(below), .. }) => {
                    levels.push(self.in_order(below.clone()).into_iter());
                }
                Some(Entry { is_open: true, below: Below::Waiting | Below::Failed(_), .. }) => {
                    shown.push(note(id, depth));
                }
                Some(_) | None => {}
            }
        }
        shown
    }

    fn in_order(&self, ids: Vec<u64>) -> Vec<u64> {
        let Some((column, is_down)) = self.sorted else {
            return ids;
        };
        let key =
            |id: u64| self.entry(id).map_or(SortKey::Nothing, |entry| entry.node.sort_key(column));
        sorted(ids.into_iter().map(|id| (id, key(id))), is_down)
    }
}

/// The row in place of those below another.
const fn note(id: u64, depth: usize) -> Shown {
    Shown { id, depth: depth.saturating_add(1), is_note: true }
}

impl TableData for Nodes {
    fn rows(&self) -> usize {
        self.shown.len()
    }

    fn cell(&self, row: usize, column: usize) -> TableCell<'_> {
        let Some((shown, entry)) =
            self.shown(row).and_then(|shown| Some((shown, self.entry(shown.id)?)))
        else {
            return TableCell::default();
        };
        let mut cell = if !shown.is_note {
            entry.node.cell_in(column)
        } else if column > 0 {
            TableCell::default()
        } else if let Below::Failed(why) = &entry.below {
            TableCell::new(format!("{why} - try again")).dim()
        } else {
            TableCell::new("Loading ...").dim()
        };
        if column == 0 {
            let is_open = if shown.is_note { None } else { self.is_open(shown.id) };
            cell.branch = Some(Branch { depth: shown.depth, is_open });
        }
        cell
    }

    fn key(&self, row: usize) -> Option<u64> {
        self.shown(row).map(Shown::table_key)
    }

    fn find(&self, key: u64) -> Option<usize> {
        /// To look through all of them this often costs less than to sort them.
        const LOOKS: u8 = 8;
        if self.places.get().is_none() && self.looks.get() < LOOKS {
            self.looks.set(self.looks.get().saturating_add(1));
            return self.shown.iter().position(|shown| shown.table_key() == key);
        }
        let places = self.places.get_or_init(|| {
            let keys = self.shown.iter().map(|shown| shown.table_key());
            let mut places: Vec<(u64, usize)> = keys.zip(0..).collect();
            places.sort_unstable();
            places
        });
        let at = places.binary_search_by_key(&key, |&(key, _)| key).ok()?;
        places.get(at).map(|&(_, place)| place)
    }
}
