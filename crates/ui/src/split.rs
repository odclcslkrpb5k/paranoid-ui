//! Two panes with a bar between them that is dragged: a list and what it shows, folders and files. The bar is a small
//! widget of its own, so that it is found, drawn and reached by Tab as others are.

use std::fmt;

use paranoid_ui_base::{Canvas, Key, Modifiers, Point, Pointer, Rect, Size};

use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, Tree, UiError};
use crate::ui::Ui;
use crate::view::Axis;
use crate::widget::{Column, Container, Kind};

/// How far an arrow key moves the bar.
const STEP: i32 = 10;

/// Two panes side by side, or one above the other. One of them keeps its size when the window gets another, and the other
/// takes the rest. Neither gets smaller than what is in it needs.
///
/// ```ignore
/// let split = Split::side_by_side().first(200).on_move(Message::Moved);
/// let panes = ui.add_split(root, split)?;
/// ui.add_view(panes.first, folders, Size::new(80, 100))?;
/// ui.add_view(panes.second, files, Size::new(200, 100))?;
/// ```
///
/// The user drags the bar between them, or goes to it with Tab and moves it with the arrows, Home and End. A double click
/// puts it back where it was at the start. Hide a pane with `Ui::set_visible`, and the other has all of the room.
pub struct Split<M> {
    /// The way from the first pane to the second.
    axis: Axis,
    /// How large the pane is that keeps its size, as the user or the application wants it.
    size: i32,
    start: i32,
    keeps_second: bool,
    on_move: Option<Box<dyn Fn(i32) -> M>>,
    /// The first pane, the bar and the second.
    parts: Option<[Raw; 3]>,
    /// While the bar is held: how far from its edge, and the size before that.
    held: Option<(i32, i32)>,
}

impl<M> fmt::Debug for Split<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Split").field("size", &self.size).finish_non_exhaustive()
    }
}

/// What `Ui::add_split` has added. Put into the panes what you like.
pub struct Panes<M> {
    pub split: Id<Split<M>>,
    /// At the left, or above.
    pub first: Id<Column>,
    pub second: Id<Column>,
}

impl<M> Clone for Panes<M> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M> Copy for Panes<M> {}

impl<M> fmt::Debug for Panes<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Panes").finish_non_exhaustive()
    }
}

impl<M> Split<M> {
    const fn new(axis: Axis) -> Self {
        let (size, start) = (0, 0);
        Self { axis, size, start, keeps_second: false, on_move: None, parts: None, held: None }
    }

    /// The first pane at the left, and the second at the right.
    #[must_use]
    pub const fn side_by_side() -> Self {
        Self::new(Axis::Horizontal)
    }

    /// The first pane above the second.
    #[must_use]
    pub const fn stacked() -> Self {
        Self::new(Axis::Vertical)
    }

    /// The first pane is this wide or high, and keeps that. Without this it is as small as it can be.
    #[must_use]
    pub const fn first(mut self, size: i32) -> Self {
        (self.size, self.start, self.keeps_second) = (size, size, false);
        self
    }

    /// The second pane is this wide or high, and keeps that: details at the right, or below.
    #[must_use]
    pub const fn second(mut self, size: i32) -> Self {
        (self.size, self.start, self.keeps_second) = (size, size, true);
        self
    }

    /// The message when the user has moved the bar, once it is let go: with the size now of the pane that keeps it, to be
    /// kept for the next time.
    #[must_use]
    pub fn on_move(mut self, message: impl Fn(i32) -> M + 'static) -> Self {
        self.on_move = Some(Box::new(message));
        self
    }

    const fn length(&self, size: Size) -> i32 {
        match self.axis {
            Axis::Horizontal => size.w(),
            Axis::Vertical => size.h(),
        }
    }

    const fn along(&self, at: Point) -> i32 {
        match self.axis {
            Axis::Horizontal => at.x,
            Axis::Vertical => at.y,
        }
    }

    const fn start_of(&self, rect: Rect) -> i32 {
        match self.axis {
            Axis::Horizontal => rect.x(),
            Axis::Vertical => rect.y(),
        }
    }
}

/// How thick the bar is.
fn thickness(theme: &Theme) -> i32 {
    /// Between its bevels: enough to take hold of.
    const FACE: i32 = 4;
    i32::from(theme.bevel).saturating_mul(2).saturating_add(FACE)
}

/// What one of the parts needs. Nothing, if it is hidden or gone.
fn need<M>(tree: &Tree<M>, part: Raw) -> Option<Size> {
    tree.get(part).filter(|node| node.visible).map(|node| node.natural)
}

/// The size that all of it needs, once the panes are measured.
pub(crate) fn natural<M>(tree: &Tree<M>, split: &Split<M>, theme: &Theme) -> Size {
    let Some([first, _, second]) = split.parts else {
        return Size::default();
    };
    let (first, second) = match (need(tree, first), need(tree, second)) {
        (Some(first), Some(second)) => (first, second),
        (one, other) => return one.or(other).unwrap_or_default(),
    };
    let bar = thickness(theme);
    match split.axis {
        Axis::Horizontal => {
            let w = first.w().saturating_add(bar).saturating_add(second.w());
            Size::new(w, first.h().max(second.h()))
        }
        Axis::Vertical => {
            let h = first.h().saturating_add(bar).saturating_add(second.h());
            Size::new(first.w().max(second.w()), h)
        }
    }
}

/// How small and how large the pane that keeps its size can be, in all of this room.
fn limits<M>(tree: &Tree<M>, split: &Split<M>, theme: &Theme, room: i32) -> (i32, i32) {
    let needs = |part: Option<Raw>| {
        part.and_then(|part| need(tree, part)).map_or(0, |size| split.length(size))
    };
    let [first, _, second] = split.parts.map_or([None; 3], |parts| parts.map(Some));
    let (kept, other) = if split.keeps_second {
        (needs(second), needs(first))
    } else {
        (needs(first), needs(second))
    };
    let most = room.saturating_sub(thickness(theme)).saturating_sub(other);
    (kept, most.max(kept))
}

/// Where the parts go.
pub(crate) fn places<M>(
    tree: &Tree<M>,
    split: &Split<M>,
    theme: &Theme,
    rect: Rect,
) -> Vec<(Raw, Rect)> {
    let Some([first, bar, second]) = split.parts else {
        return Vec::new();
    };
    let is_there = |part| need(tree, part).is_some();
    match (is_there(first), is_there(second)) {
        (true, true) => {}
        (true, false) => return vec![(first, rect)],
        (false, true) => return vec![(second, rect)],
        (false, false) => return Vec::new(),
    }
    let room = split.length(rect.size());
    let (least, most) = limits(tree, split, theme, room);
    let (kept, thick) = (split.size.clamp(least, most), thickness(theme));
    let free = room.saturating_sub(thick).saturating_sub(kept).max(0);
    let before = if split.keeps_second { free } else { kept };
    let (one, others) = cut(split.axis, rect, before);
    let (middle, other) = cut(split.axis, others, thick);
    vec![(first, one), (bar, middle), (second, other)]
}

/// The first so many pixels of a rectangle, and the rest.
fn cut(axis: Axis, rect: Rect, at: i32) -> (Rect, Rect) {
    let (w, h) = (rect.w(), rect.h());
    match axis {
        Axis::Horizontal => {
            (Rect::new(rect.x(), rect.y(), at.min(w), h), rect.skip_left(at.min(w)))
        }
        Axis::Vertical => (Rect::new(rect.x(), rect.y(), w, at.min(h)), rect.skip_top(at.min(h))),
    }
}

/// Draws the bar, with a grip in its middle.
pub(crate) fn paint_bar(canvas: &mut Canvas, theme: &Theme, rect: Rect, is_outlined: bool) {
    /// The length of the grip, for a bar that is longer, and how thick it is.
    const GRIP: i32 = 24;
    const THICK: i32 = 2;
    canvas.fill(rect, theme.face);
    canvas.thick_bevel(rect, theme.raised(), theme.bevel);
    let is_upright = rect.h() > rect.w();
    let (w, h) = if is_upright { (THICK, GRIP.min(rect.h())) } else { (GRIP.min(rect.w()), THICK) };
    canvas.bevel(Rect::new(rect.center(w), rect.middle(h), w, h), theme.sunken());
    if is_outlined {
        canvas.dotted(rect.inset(theme.bevel.into()), theme.text);
    }
}

/// Splits.
impl<M: Clone + 'static> Ui<M> {
    /// Adds two panes with a bar between them. All of it takes a share of the room its container has left.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add_split(
        &mut self,
        parent: Id<impl Container>,
        split: Split<M>,
    ) -> Result<Panes<M>, UiError> {
        self.touch();
        let raw = self.tree.add(Some(parent.raw), Kind::Split(split), true)?;
        let mut part = |kind| self.tree.add(Some(raw), kind, true);
        let first = part(Kind::Column(Column::new()))?;
        let bar = part(Kind::Bar)?;
        let second = part(Kind::Column(Column::new()))?;
        if let Some(split) = self.split_mut(raw) {
            split.parts = Some([first, bar, second]);
        }
        Ok(Panes { split: Id::new(raw), first: Id::new(first), second: Id::new(second) })
    }

    /// How large the pane is that keeps its size, as it was last wanted: a window that is too small may show less.
    ///
    /// # Errors
    /// When the split was removed.
    pub fn split_size(&self, id: Id<Split<M>>) -> Result<i32, UiError> {
        self.split(id.raw).map(|split| split.size).ok_or(UiError::Gone)
    }

    /// Gives that pane another size. Sends no message.
    ///
    /// # Errors
    /// When the split was removed.
    pub fn set_split_size(&mut self, id: Id<Split<M>>, size: i32) -> Result<(), UiError> {
        self.split_mut(id.raw).ok_or(UiError::Gone)?.size = size;
        self.touch();
        Ok(())
    }

    fn split(&self, raw: Raw) -> Option<&Split<M>> {
        let Kind::Split(split) = &self.tree.get(raw)?.kind else {
            return None;
        };
        Some(split)
    }

    fn split_mut(&mut self, raw: Raw) -> Option<&mut Split<M>> {
        let Kind::Split(split) = &mut self.tree.get_mut(raw)?.kind else {
            return None;
        };
        Some(split)
    }

    /// The split that a bar belongs to.
    fn of_bar(&self, bar: Raw) -> Option<Raw> {
        let node = self.tree.get(bar).filter(|node| matches!(node.kind, Kind::Bar))?;
        node.parent
    }

    /// A pane was shown, hidden or removed: the bar is only there between two.
    pub(crate) fn follow_panes(&mut self, parent: Option<Raw>) {
        let Some([first, bar, second]) =
            parent.and_then(|raw| self.split(raw)).and_then(|split| split.parts)
        else {
            return;
        };
        let is_there = |raw| self.tree.get(raw).is_some_and(|node| node.visible);
        let is_between = is_there(first) && is_there(second);
        if let Some(bar) = self.tree.get_mut(bar) {
            bar.visible = is_between;
        }
    }

    /// What the mouse looks like on a bar.
    pub(crate) fn bar_pointer(&self, bar: Raw) -> Pointer {
        match self.of_bar(bar).and_then(|raw| self.split(raw)).map(|split| split.axis) {
            Some(Axis::Horizontal) => Pointer::Sideways,
            Some(Axis::Vertical) => Pointer::UpAndDown,
            None => Pointer::Arrow,
        }
    }

    /// Takes hold of a bar, or puts it back at a double click.
    pub(crate) fn press_bar(&mut self, bar: Raw, at: Point, count: u8) {
        let Some(raw) = self.of_bar(bar) else {
            return;
        };
        let place = self.tree.get(bar).map_or_else(Rect::default, |node| node.rect);
        let Some(split) = self.split_mut(raw) else {
            return;
        };
        if count == 2 {
            let start = split.start;
            self.size_split(raw, start);
            self.tell_split(raw);
        } else {
            let grab = split.along(at).saturating_sub(split.start_of(place));
            split.held = Some((grab, split.size));
            self.pressed = Some(bar);
        }
    }

    /// Moves the bar that is held.
    pub(crate) fn move_bar(&mut self, bar: Raw, at: Point) {
        let Some(raw) = self.of_bar(bar) else {
            return;
        };
        let Some(Node { kind: Kind::Split(split), rect, .. }) = self.tree.get(raw) else {
            return;
        };
        let Some((grab, _)) = split.held else {
            return;
        };
        let before = split.along(at).saturating_sub(grab).saturating_sub(split.start_of(*rect));
        let room = split.length(rect.size()).saturating_sub(thickness(&self.theme));
        let size = if split.keeps_second { room.saturating_sub(before) } else { before };
        self.size_split(raw, size);
    }

    /// The bar is let go, there or where it was before.
    pub(crate) fn release_bar(&mut self, bar: Raw, stays: bool) {
        let Some(raw) = self.of_bar(bar) else {
            return;
        };
        let Some(split) = self.split_mut(raw) else {
            return;
        };
        let Some((_, before)) = split.held.take() else {
            return;
        };
        if !stays {
            split.size = before;
            self.touch();
        } else if split.size != before {
            self.tell_split(raw);
        }
    }

    /// Moves the bar that has the keyboard. False for a key that means nothing to it.
    pub(crate) fn key_to_bar(&mut self, bar: Raw, key: Key, held: Modifiers) -> bool {
        let Some(raw) = self.of_bar(bar) else {
            return false;
        };
        let Some(split) = self.split(raw).filter(|_| held == Modifiers::default()) else {
            return false;
        };
        let (back, on) = match split.axis {
            Axis::Horizontal => (Key::Left, Key::Right),
            Axis::Vertical => (Key::Up, Key::Down),
        };
        // Which way the bar goes. The second pane gets smaller when it goes on.
        let by = if key == back {
            STEP.saturating_neg()
        } else if key == on {
            STEP
        } else if key == Key::Home {
            i32::MIN
        } else if key == Key::End {
            i32::MAX
        } else {
            return false;
        };
        let by = if split.keeps_second { by.saturating_neg() } else { by };
        let before = split.size;
        // From what is seen, which may be less than was wanted.
        let now = self.clamped(raw, before);
        self.size_split(raw, now.saturating_add(by));
        if self.split(raw).is_some_and(|split| split.size != before) {
            self.tell_split(raw);
        }
        true
    }

    /// The nearest size that there is room for now.
    fn clamped(&self, raw: Raw, size: i32) -> i32 {
        let Some(Node { kind: Kind::Split(split), rect, .. }) = self.tree.get(raw) else {
            return size;
        };
        let (least, most) = limits(&self.tree, split, &self.theme, split.length(rect.size()));
        size.clamp(least, most)
    }

    fn size_split(&mut self, raw: Raw, size: i32) {
        let size = self.clamped(raw, size);
        if let Some(split) = self.split_mut(raw).filter(|split| split.size != size) {
            split.size = size;
            self.touch();
        }
    }

    fn tell_split(&mut self, raw: Raw) {
        let message = self.split(raw).and_then(|split| Some(split.on_move.as_ref()?(split.size)));
        self.messages.extend(message);
    }
}
