//! The widgets of a window, in one vector. A handle is an index and a number no other widget of the
//! program ever has, so
//! one kept after its widget was removed finds nothing, never another widget.

use std::fmt;
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

use paranoid_ui_base::{Rect, Size};

use crate::widget::Kind;

/// Containers inside containers. It bounds the recursion of layout and drawing.
pub(crate) const MAX_DEPTH: u8 = 32;

/// The number of the next widget. Every window counts on from it, so that a handle of one window
/// finds nothing in another.
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Raw {
    index: usize,
    generation: u64,
}

/// A handle to a widget of type `W`.
pub struct Id<W> {
    pub(crate) raw: Raw,
    kind: PhantomData<fn() -> W>,
}

impl<W> Id<W> {
    pub(crate) const fn new(raw: Raw) -> Self {
        Self { raw, kind: PhantomData }
    }
}

// Derived, these would ask the same of `W`.
impl<W> Clone for Id<W> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<W> Copy for Id<W> {}

impl<W> PartialEq for Id<W> {
    fn eq(&self, other: &Self) -> bool {
        self.raw == other.raw
    }
}

impl<W> Eq for Id<W> {}

impl<W> fmt::Debug for Id<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Id({}.{})", self.raw.index, self.raw.generation)
    }
}

/// What can go wrong when an application changes its widgets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiError {
    /// The widget was removed.
    Gone,
    /// Containers are nested more than 32 deep.
    TooDeep,
    /// The outermost column cannot be removed.
    Root,
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Gone => "the widget was removed",
            Self::TooDeep => "the widgets are nested too deeply",
            Self::Root => "the outermost column cannot be removed",
        })
    }
}

impl std::error::Error for UiError {}

#[derive(Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub(crate) struct Node<M> {
    pub(crate) kind: Kind<M>,
    pub(crate) parent: Option<Raw>,
    pub(crate) children: Vec<Raw>,
    pub(crate) depth: u8,
    pub(crate) enabled: bool,
    pub(crate) visible: bool,
    /// Neither it nor what it holds takes the keyboard.
    pub(crate) has_no_keyboard: bool,
    /// Takes a share of the room its container has left.
    pub(crate) expand: bool,
    /// It is given no more width than this, unless it needs more.
    pub(crate) most: Option<i32>,
    pub(crate) natural: Size,
    pub(crate) rect: Rect,
    /// What to show when the pointer rests on it.
    pub(crate) tip: String,
}

#[derive(Debug)]
struct Slot<M> {
    generation: u64,
    node: Option<Node<M>>,
}

#[derive(Debug)]
pub(crate) struct Tree<M> {
    slots: Vec<Slot<M>>,
    free: Vec<usize>,
}

impl<M> Tree<M> {
    pub(crate) const fn new() -> Self {
        Self { slots: Vec::new(), free: Vec::new() }
    }

    pub(crate) fn get(&self, raw: Raw) -> Option<&Node<M>> {
        let slot = self.slots.get(raw.index)?;
        slot.node.as_ref().filter(|_| slot.generation == raw.generation)
    }

    pub(crate) fn get_mut(&mut self, raw: Raw) -> Option<&mut Node<M>> {
        let slot = self.slots.get_mut(raw.index)?;
        slot.node.as_mut().filter(|_| slot.generation == raw.generation)
    }

    /// Adds a node as the last child of `parent`, or the first node of all.
    pub(crate) fn add(
        &mut self,
        parent: Option<Raw>,
        kind: Kind<M>,
        expand: bool,
    ) -> Result<Raw, UiError> {
        let depth = match parent {
            Some(parent) => self.get(parent).ok_or(UiError::Gone)?.depth.saturating_add(1),
            None => 0,
        };
        if depth > MAX_DEPTH {
            return Err(UiError::TooDeep);
        }
        let node = Node {
            kind,
            parent,
            children: Vec::new(),
            depth,
            enabled: true,
            visible: true,
            has_no_keyboard: false,
            expand,
            most: None,
            natural: Size::default(),
            rect: Rect::default(),
            tip: String::new(),
        };
        let generation = NEXT.fetch_add(1, Ordering::Relaxed);
        let index = self.free.pop().unwrap_or(self.slots.len());
        let raw = if let Some(slot) = self.slots.get_mut(index) {
            slot.node = Some(node);
            slot.generation = generation;
            Raw { index, generation }
        } else {
            self.slots.push(Slot { generation, node: Some(node) });
            Raw { index, generation }
        };
        if let Some(parent) = parent.and_then(|parent| self.get_mut(parent)) {
            parent.children.push(raw);
        }
        Ok(raw)
    }

    /// Removes a node and everything in it.
    pub(crate) fn remove(&mut self, raw: Raw) -> Result<(), UiError> {
        let node = self.get(raw).ok_or(UiError::Gone)?;
        let parent = node.parent.ok_or(UiError::Root)?;
        if let Some(parent) = self.get_mut(parent) {
            parent.children.retain(|&child| child != raw);
        }
        let mut doomed = vec![raw];
        while let Some(raw) = doomed.pop() {
            let slot = self.slots.get_mut(raw.index).filter(|s| s.generation == raw.generation);
            if let Some(slot) = slot {
                doomed.extend(slot.node.take().into_iter().flat_map(|node| node.children));
                self.free.push(raw.index);
            }
        }
        Ok(())
    }

    /// The node and all its ancestors are shown and enabled.
    pub(crate) fn usable(&self, raw: Raw) -> bool {
        let mut at = Some(raw);
        while let Some(raw) = at {
            match self.get(raw) {
                Some(node) if node.enabled && node.visible => at = node.parent,
                _ => return false,
            }
        }
        true
    }

    /// It, or what holds it, is kept from the keyboard.
    pub(crate) fn has_no_keyboard(&self, raw: Raw) -> bool {
        let mut at = self.get(raw);
        while let Some(node) = at {
            if node.has_no_keyboard {
                return true;
            }
            at = node.parent.and_then(|parent| self.get(parent));
        }
        false
    }

    /// The nodes below and including `raw` in reading order, without what is hidden.
    pub(crate) fn walk(&self, raw: Raw) -> Vec<Raw> {
        self.below(raw, |node| node.visible)
    }

    /// The same with what is hidden.
    pub(crate) fn all(&self, raw: Raw) -> Vec<Raw> {
        self.below(raw, |_| true)
    }

    fn below(&self, raw: Raw, counts: impl Fn(&Node<M>) -> bool) -> Vec<Raw> {
        let (mut order, mut ahead) = (Vec::new(), vec![raw]);
        while let Some(raw) = ahead.pop() {
            if let Some(node) = self.get(raw).filter(|&node| counts(node)) {
                order.push(raw);
                ahead.extend(node.children.iter().rev());
            }
        }
        order
    }
}
