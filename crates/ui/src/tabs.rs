//! A bar of tabs. It holds the titles and which is selected, and shows the page of that one.

use std::collections::hash_map::RandomState;
use std::fmt;
use std::hash::BuildHasher as _;
use std::rc::Rc;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};

use paranoid_ui_base::{
    Action, Button as MouseButton, Canvas, Color, DragEnd, DragOver, Edges, Got, Key, Point, Rect,
    Size,
};

use crate::drag::{Accept, Drag, OnGot, Verdict};
use crate::fonts::Fonts;
use crate::scrollbar::arrow;
use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::view::Axis;
use crate::widget::{Container, Kind};

/// How much higher the selected tab stands, and how far it reaches over its neighbours.
const RAISE: i32 = 2;

/// What a tab is offered as while it is dragged out of its bar. The name is another for each program that runs, so that no other knows what to do with
/// it, nor can offer us one.
pub(crate) static TAB: LazyLock<String> = LazyLock::new(|| {
    let [one, two] = [1_u8, 2].map(|n| RandomState::new().hash_one(n));
    format!("application/x-paranoid-tab-{one:016x}{two:016x}")
});

/// The tab that is dragged out of its bar now and that none of our bars has taken, by one more than its number, or 0.
static DRAGGED: AtomicU64 = AtomicU64::new(0);

type OnTab<M> = Box<dyn Fn(TabId) -> M>;
type OnMove<M> = Box<dyn Fn(TabId, usize) -> M>;
type OnDrop<M> = Rc<dyn Fn(Got, usize) -> M>;

/// Names a tab. No two tabs of a program ever have the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TabId(u64);

impl TabId {
    fn dragged() -> Option<Self> {
        DRAGGED.load(Ordering::Relaxed).checked_sub(1).map(Self)
    }
}

struct Tab {
    id: TabId,
    title: String,
    page: Option<Raw>,
    width: i32,
    /// Its title does not fit.
    is_cut: bool,
    tip: String,
}

/// What of the bar is under the pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Tab(TabId),
    Close(TabId),
    /// The arrows that scroll, when the tabs do not fit.
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug)]
struct Held {
    part: Part,
    /// Where it went down.
    start: Point,
    /// It has moved far enough to drag the tab.
    dragging: bool,
    /// Where the tab was.
    from: usize,
}

/// A row of tabs, each with a title. Give each a page, a container of its own, and the bar shows
/// that of the selected tab and hides the others.
pub struct TabBar<M> {
    tabs: Vec<Tab>,
    selected: Option<TabId>,
    scroll: i32,
    held: Option<Held>,
    /// Where the pointer is while something is held.
    pointer: Point,
    hides_single: bool,
    on_select: Option<OnTab<M>>,
    on_close: Option<OnTab<M>>,
    on_move: Option<OnMove<M>>,
    on_leave: Option<Rc<dyn Fn(TabId) -> M>>,
    on_arrive: Option<Rc<dyn Fn(TabId, usize) -> M>>,
    on_pull: Option<Rc<dyn Fn(TabId) -> Drag<M>>>,
    on_drop: Option<(Accept, OnDrop<M>)>,
    /// Before which tab one that is dragged over the bar would come.
    mark: Option<usize>,
}

impl<M> fmt::Debug for TabBar<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.tabs.iter().map(|tab| &tab.title)).finish()
    }
}

impl<M> Default for TabBar<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> TabBar<M> {
    #[must_use]
    pub fn new() -> Self {
        Self {
            tabs: Vec::new(),
            selected: None,
            scroll: 0,
            held: None,
            pointer: Point::default(),
            hides_single: false,
            on_select: None,
            on_close: None,
            on_move: None,
            on_leave: None,
            on_arrive: None,
            on_pull: None,
            on_drop: None,
            mark: None,
        }
    }

    /// Hides the bar while there are fewer than two tabs.
    #[must_use]
    pub const fn hides_single(mut self) -> Self {
        self.hides_single = true;
        self
    }

    /// The message when the user selects a tab.
    #[must_use]
    pub fn on_select(mut self, message: impl Fn(TabId) -> M + 'static) -> Self {
        self.on_select = Some(Box::new(message));
        self
    }

    /// Puts a cross on each tab, and lets the middle button close one too. The message asks: the
    /// application removes the tab, or does not.
    #[must_use]
    pub fn on_close(mut self, message: impl Fn(TabId) -> M + 'static) -> Self {
        self.on_close = Some(Box::new(message));
        self
    }

    /// Lets the user drag tabs into another order. The message says where one went, once it is let
    /// go.
    #[must_use]
    pub fn on_move(mut self, message: impl Fn(TabId, usize) -> M + 'static) -> Self {
        self.on_move = Some(Box::new(message));
        self
    }

    /// Lets the user pull a tab out of the bar. The message comes when it is let go where no bar of this program takes it: make a window for it.
    /// The tab stays here until it is removed.
    #[must_use]
    pub fn on_leave(mut self, message: impl Fn(TabId) -> M + 'static) -> Self {
        self.on_leave = Some(Rc::new(message));
        self
    }

    /// Takes tabs that are pulled out of other bars of this program, of other windows too. The message says which, and before which one of
    /// this bar it belongs, counted from 0. Nothing has moved then: add a tab with its page, and remove the old one.
    #[must_use]
    pub fn on_arrive(mut self, message: impl Fn(TabId, usize) -> M + 'static) -> Self {
        self.on_arrive = Some(Rc::new(message));
        self
    }

    /// Lets the user pull a tab out of the bar as a drag of the application's own, in place of `on_leave`: for a tab that may go to another program, which has to be told what is in
    /// it. Without a label it has the tab's title. The tab stays here until it is removed. What becomes of the drag is for its `on_end`.
    #[must_use]
    pub fn on_pull(mut self, drag: impl Fn(TabId) -> Drag<M> + 'static) -> Self {
        self.on_pull = Some(Rc::new(drag));
        self
    }

    /// Takes what is dropped between its tabs in one of these formats, and shows where that is. The message has before which tab it belongs, counted from 0. It may also be a tab
    /// of this bar that was pulled out with `on_pull`: `Ui::move_tab` then.
    #[must_use]
    pub fn on_drop(mut self, accept: Accept, message: impl Fn(Got, usize) -> M + 'static) -> Self {
        self.on_drop = Some((accept, Rc::new(message)));
        self
    }

    pub(crate) fn accepts(&self) -> Option<&Accept> {
        self.on_drop.as_ref().map(|(accept, _)| accept)
    }

    pub(crate) const fn takes_tabs(&self) -> bool {
        self.on_arrive.is_some() || self.on_move.is_some() && self.on_leave.is_some()
    }

    /// Before which tab one belongs that is let go at a point, if it may come here at all.
    fn gap(&self, id: TabId, at: Point, rect: Rect) -> Option<usize> {
        let is_own = self.index(id).is_some();
        let is_welcome = if is_own { self.on_move.is_some() } else { self.on_arrive.is_some() };
        is_welcome.then(|| self.gap_at(at, rect))
    }

    /// Before which tab a point is.
    fn gap_at(&self, at: Point, rect: Rect) -> usize {
        let is_before = |&tab: &usize| {
            let place = self.place(tab, rect);
            at.x < place.x().saturating_add(place.w() / 2)
        };
        (0..self.tabs.len()).find(is_before).unwrap_or(self.tabs.len())
    }

    /// Moves a tab before the one with this number, and says which number it has then.
    fn put_before(&mut self, id: TabId, gap: usize) -> Option<usize> {
        let from = self.index(id)?;
        let tab = self.tabs.remove(from);
        let to = if from < gap { gap.saturating_sub(1) } else { gap }.min(self.tabs.len());
        self.tabs.insert(to, tab);
        Some(to)
    }

    fn index(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|tab| tab.id == id)
    }

    fn total(&self) -> i32 {
        self.tabs.iter().fold(0_i32, |sum, tab| sum.saturating_add(tab.width))
    }

    pub(crate) fn measure(&mut self, fonts: &mut Fonts, theme: &Theme) -> Size {
        let inside = i32::from(theme.padding).saturating_add(theme.bevel.into());
        let mut around = inside.saturating_mul(2);
        if self.on_close.is_some() {
            around = around.saturating_add(cross_room(theme));
        }
        let widest = i32::from(theme.tab_width);
        for tab in &mut self.tabs {
            let whole = fonts.regular.width(&tab.title).saturating_add(around);
            (tab.width, tab.is_cut) = (whole.min(widest), whole > widest);
        }
        let height = fonts.regular.line_height().saturating_add(inside.saturating_mul(2));
        // Room for one tab and the arrows is all it needs: it scrolls.
        let least = self.total().min(widest.saturating_add(arrows(theme)));
        Size::new(least.saturating_add(RAISE.saturating_mul(2)), height.saturating_add(RAISE))
    }

    /// The part the tabs are in, and the two arrows if they are needed.
    fn areas(&self, rect: Rect, theme: &Theme) -> (Rect, Option<[Rect; 2]>) {
        let inside = rect.w().saturating_sub(RAISE.saturating_mul(2));
        if self.total() <= inside {
            return (rect, None);
        }
        let arrow = i32::from(theme.scrollbar);
        let tabs = rect.w().saturating_sub(arrows(theme)).max(0);
        let (left, h) = (rect.x().saturating_add(tabs), rect.h().saturating_sub(RAISE));
        let back = Rect::new(left, rect.y().saturating_add(RAISE), arrow, h);
        (Rect::new(rect.x(), rect.y(), tabs, rect.h()), Some([back, back.moved(arrow, 0)]))
    }

    /// The nearest scroll position there is.
    fn clamp_scroll(&mut self, rect: Rect, theme: &Theme) {
        let room = self.areas(rect, theme).0.w().saturating_sub(RAISE.saturating_mul(2));
        self.scroll = self.scroll.clamp(0, self.total().saturating_sub(room).max(0));
    }

    /// Scrolls so that the selected tab is in sight.
    pub(crate) fn reveal(&mut self, rect: Rect, theme: &Theme) {
        let room = self.areas(rect, theme).0.w().saturating_sub(RAISE.saturating_mul(2));
        if let Some(at) = self.selected.and_then(|id| self.index(id)) {
            let before = self.before(at);
            let width = self.tabs.get(at).map_or(0, |tab| tab.width);
            let end = before.saturating_add(width).saturating_sub(room);
            self.scroll = self.scroll.max(end).min(before);
        }
        self.clamp_scroll(rect, theme);
    }

    /// The widths of the tabs before one.
    fn before(&self, at: usize) -> i32 {
        self.tabs.iter().take(at).fold(0_i32, |sum, tab| sum.saturating_add(tab.width))
    }

    fn place(&self, at: usize, rect: Rect) -> Rect {
        let x = rect.x().saturating_add(RAISE).saturating_add(self.before(at));
        let width = self.tabs.get(at).map_or(0, |tab| tab.width);
        let h = rect.h().saturating_sub(RAISE);
        Rect::new(x.saturating_sub(self.scroll), rect.y().saturating_add(RAISE), width, h)
    }

    fn cross(&self, place: Rect, theme: &Theme) -> Option<Rect> {
        self.on_close.as_ref()?;
        let side = i32::from(theme.indicator);
        let edge = i32::from(theme.padding).saturating_add(theme.bevel.into());
        let x = place.right().saturating_sub(edge).saturating_sub(side);
        Some(Rect::new(x, place.middle(side), side, side))
    }

    fn part(&self, at: Point, rect: Rect, theme: &Theme) -> Option<Part> {
        let (area, arrows) = self.areas(rect, theme);
        if let Some([back, forward]) = arrows {
            if back.contains(at) {
                return Some(Part::Back);
            }
            if forward.contains(at) {
                return Some(Part::Forward);
            }
        }
        if !area.contains(at) {
            return None;
        }
        let under = (0..self.tabs.len()).find(|&tab| self.place(tab, rect).contains(at))?;
        let id = self.tabs.get(under)?.id;
        let cross = self.cross(self.place(under, rect), theme);
        Some(if cross.is_some_and(|cross| cross.contains(at)) {
            Part::Close(id)
        } else {
            Part::Tab(id)
        })
    }

    /// What there is to say about the tab under a point, and where it is.
    pub(crate) fn tip(&self, at: Point, rect: Rect, theme: &Theme) -> Option<(TabId, Rect, &str)> {
        let (Part::Tab(id) | Part::Close(id)) = self.part(at, rect, theme)? else {
            return None;
        };
        let index = self.index(id)?;
        let tab = self.tabs.get(index)?;
        let text = if tab.tip.is_empty() && tab.is_cut { &tab.title } else { &tab.tip };
        (!text.is_empty()).then(|| (id, self.place(index, rect), &**text))
    }

    /// Moves the dragged tab past each neighbour whose middle the pointer has passed.
    fn drag(&mut self, id: TabId, x: i32, rect: Rect) {
        while let Some(at) = self.index(id) {
            let left = at.checked_sub(1).map(|left| (left, self.place(left, rect)));
            let right = at.saturating_add(1);
            let next = (right < self.tabs.len()).then(|| self.place(right, rect));
            // Past the middle of where the neighbour would then be, or it would jump to and fro.
            let width = self.tabs.get(at).map_or(0, |tab| tab.width);
            if let Some((left, place)) = left
                && x < place.x().saturating_add(place.w().min(width) / 2)
            {
                self.tabs.swap(at, left);
            } else if let Some(place) = next
                && x > place.right().saturating_sub(place.w().min(width) / 2)
            {
                self.tabs.swap(at, right);
            } else {
                return;
            }
        }
    }

    pub(crate) fn paint(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        theme: &Theme,
        rect: Rect,
        enabled: bool,
        outlined: bool,
    ) {
        let bevel = i32::from(theme.bevel);
        // The edge of the page below, which the selected tab opens into.
        let line = Rect::new(rect.x(), rect.bottom().saturating_sub(bevel), rect.w(), bevel);
        canvas.fill(line, theme.light);
        let (area, arrows) = self.areas(rect, theme);
        let selected = self.selected.and_then(|id| self.index(id));
        canvas.clipped(area, |canvas| {
            // The selected one last, over its neighbours.
            let others = (0..self.tabs.len()).filter(|&at| Some(at) != selected);
            for at in others.chain(selected) {
                let is_selected = Some(at) == selected;
                let look = Look { enabled, is_selected, outlined: outlined && is_selected };
                self.paint_tab(canvas, fonts, theme, at, rect, look);
            }
        });
        if let Some(gap) = self.mark {
            let x = rect.x().saturating_add(RAISE).saturating_add(self.before(gap));
            let x = x.saturating_sub(self.scroll).saturating_sub(bevel);
            let mark = Rect::new(x, rect.y(), bevel.saturating_mul(2), rect.h());
            canvas.clipped(area, |canvas| canvas.fill(mark, theme.drop_target));
        }
        let ink = if enabled { theme.text } else { theme.text_disabled };
        for (at, place) in arrows.into_iter().flatten().enumerate() {
            let is_forward = at == 1;
            let part = if is_forward { Part::Forward } else { Part::Back };
            let (fill, edges) = self.colors(part, rect, theme);
            canvas.fill(place, fill);
            canvas.thick_bevel(place, edges, theme.bevel);
            arrow(canvas, place, Axis::Horizontal, is_forward, ink);
        }
    }

    /// Amber and pushed in while held, with the pointer still on it.
    fn colors(&self, part: Part, rect: Rect, theme: &Theme) -> (Color, Edges) {
        let is_held = self.held.is_some_and(|held| held.part == part)
            && self.part(self.pointer, rect, theme) == Some(part);
        if is_held { (theme.active, theme.sunken()) } else { (theme.face, theme.raised()) }
    }

    fn paint_tab(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        theme: &Theme,
        at: usize,
        rect: Rect,
        look: Look,
    ) {
        let Some(tab) = self.tabs.get(at) else {
            return;
        };
        let bevel = i32::from(theme.bevel);
        let place = self.place(at, rect);
        // Its lower edge lies outside: a tab has none.
        let shape = if look.is_selected {
            let w = place.w().saturating_add(RAISE.saturating_mul(2));
            let h = rect.h().saturating_add(bevel);
            Rect::new(place.x().saturating_sub(RAISE), rect.y(), w, h)
        } else {
            place
        };
        let end =
            if look.is_selected { rect.bottom() } else { rect.bottom().saturating_sub(bevel) };
        let seen = Rect::new(shape.x(), shape.y(), shape.w(), end.saturating_sub(shape.y()));
        canvas.clipped(seen, |canvas| {
            canvas.fill(shape, theme.face);
            let open = Rect::new(shape.x(), shape.y(), shape.w(), rect.h().saturating_add(bevel));
            canvas.thick_bevel(open, theme.raised(), theme.bevel);
        });
        let cross = self.cross(place, theme);
        let start = place.x().saturating_add(bevel).saturating_add(theme.padding.into());
        let edge = bevel.saturating_add(theme.padding.into());
        let end = cross.map_or_else(
            || place.right().saturating_sub(edge),
            |cross| cross.x().saturating_sub(theme.title_gap.into()),
        );
        let ink = if look.enabled { theme.text } else { theme.text_disabled };
        let font = if look.enabled { &mut fonts.regular } else { &mut fonts.italic };
        let title = font.shorten(&tab.title, end.saturating_sub(start));
        let y = place.middle(font.line_height());
        font.draw(canvas, start, y, &title, ink);
        if look.outlined {
            let width = font.width(&title);
            let around = Rect::new(start, y, width, font.line_height());
            canvas.dotted(around.inset(-1), ink);
        }
        if let Some(cross) = cross {
            let part = Part::Close(tab.id);
            let (fill, edges) = self.colors(part, rect, theme);
            canvas.fill(cross, fill);
            canvas.thick_bevel(cross, edges, theme.bevel);
            let side = cross.w().min(cross.h()).saturating_sub(bevel.saturating_mul(2)).max(0) / 2;
            let (x, y) = (cross.center(side), cross.middle(side));
            for step in 0..side {
                let back = side.saturating_sub(step).saturating_sub(1);
                for across in [step, back] {
                    let dot = Rect::new(x.saturating_add(across), y.saturating_add(step), 1, 1);
                    canvas.fill(dot, ink);
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct Look {
    enabled: bool,
    is_selected: bool,
    outlined: bool,
}

fn cross_room(theme: &Theme) -> i32 {
    i32::from(theme.indicator).saturating_add(theme.title_gap.into())
}

fn arrows(theme: &Theme) -> i32 {
    i32::from(theme.scrollbar).saturating_mul(2)
}

/// Tabs.
impl<M: Clone + 'static> Ui<M> {
    fn bar(&mut self, raw: Raw) -> Option<(&mut TabBar<M>, Rect)> {
        match self.tree.get_mut(raw) {
            Some(Node { kind: Kind::Tabs(bar), rect, .. }) => Some((bar, *rect)),
            _ => None,
        }
    }

    /// Adds a tab at the end. The first one is selected.
    ///
    /// # Errors
    /// When the bar was removed.
    pub fn add_tab(
        &mut self,
        bar: Id<TabBar<M>>,
        title: impl Into<String>,
    ) -> Result<TabId, UiError> {
        self.insert_tab(bar, usize::MAX, title)
    }

    /// Adds a tab before the one that is number `at` from the left, counted from 0, or at the end if
    /// there are not so many. The selected tab stays selected; the first one is.
    ///
    /// # Errors
    /// When the bar was removed.
    pub fn insert_tab(
        &mut self,
        bar: Id<TabBar<M>>,
        at: usize,
        title: impl Into<String>,
    ) -> Result<TabId, UiError> {
        /// The number of the next tab.
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        let id = TabId(NEXT.fetch_add(1, Ordering::Relaxed));
        let title = title.into();
        let tab = Tab { id, title, page: None, width: 0, is_cut: false, tip: String::new() };
        tabs.tabs.insert(at.min(tabs.tabs.len()), tab);
        tabs.selected = tabs.selected.or(Some(id));
        self.tabs_changed(bar.raw);
        Ok(id)
    }

    /// Gives a tab its page: a container that is shown while the tab is selected, and hidden
    /// otherwise.
    ///
    /// # Errors
    /// When the bar, the tab or the page was removed.
    pub fn set_tab_page(
        &mut self,
        bar: Id<TabBar<M>>,
        tab: TabId,
        page: Id<impl Container>,
    ) -> Result<(), UiError> {
        self.tree.get(page.raw).ok_or(UiError::Gone)?;
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        let at = tabs.index(tab).ok_or(UiError::Gone)?;
        if let Some(tab) = tabs.tabs.get_mut(at) {
            tab.page = Some(page.raw);
        }
        self.tabs_changed(bar.raw);
        Ok(())
    }

    /// Moves a tab before the one that is number `before` now, counted from 0, or to the end if there are not so many. No message comes of it.
    ///
    /// # Errors
    /// When the bar or the tab was removed.
    pub fn move_tab(
        &mut self,
        bar: Id<TabBar<M>>,
        tab: TabId,
        before: usize,
    ) -> Result<(), UiError> {
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        tabs.put_before(tab, before).ok_or(UiError::Gone)?;
        self.tabs_changed(bar.raw);
        Ok(())
    }

    /// # Errors
    /// When the bar or the tab was removed.
    pub fn set_tab_title(
        &mut self,
        bar: Id<TabBar<M>>,
        tab: TabId,
        title: impl Into<String>,
    ) -> Result<(), UiError> {
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        let at = tabs.index(tab).ok_or(UiError::Gone)?;
        if let Some(tab) = tabs.tabs.get_mut(at) {
            tab.title = title.into();
        }
        self.tabs_changed(bar.raw);
        Ok(())
    }

    /// Shows a line of text when the pointer rests on a tab, as `set_tip` does for a widget.
    ///
    /// # Errors
    /// When the bar or the tab was removed.
    pub fn set_tab_tip(
        &mut self,
        bar: Id<TabBar<M>>,
        tab: TabId,
        text: impl Into<String>,
    ) -> Result<(), UiError> {
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        let at = tabs.index(tab).ok_or(UiError::Gone)?;
        if let Some(tab) = tabs.tabs.get_mut(at) {
            tab.tip = text.into();
        }
        Ok(())
    }

    /// Removes a tab, but not its page. If it was selected, the next one is, or else the one before:
    /// `selected_tab` says which.
    ///
    /// # Errors
    /// When the bar or the tab was removed.
    pub fn remove_tab(&mut self, bar: Id<TabBar<M>>, tab: TabId) -> Result<(), UiError> {
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        let at = tabs.index(tab).ok_or(UiError::Gone)?;
        tabs.tabs.remove(at);
        if tabs.selected == Some(tab) {
            tabs.selected = tabs.tabs.get(at).or(tabs.tabs.last()).map(|tab| tab.id);
        }
        // Whatever was held may have been on it.
        tabs.held = None;
        self.tabs_changed(bar.raw);
        Ok(())
    }

    /// Selects a tab. Sends no message.
    ///
    /// # Errors
    /// When the bar or the tab was removed.
    pub fn select_tab(&mut self, bar: Id<TabBar<M>>, tab: TabId) -> Result<(), UiError> {
        let (tabs, _) = self.bar(bar.raw).ok_or(UiError::Gone)?;
        tabs.index(tab).ok_or(UiError::Gone)?;
        tabs.selected = Some(tab);
        self.tabs_changed(bar.raw);
        Ok(())
    }

    /// # Errors
    /// When the bar was removed.
    pub fn selected_tab(&self, bar: Id<TabBar<M>>) -> Result<Option<TabId>, UiError> {
        self.get(bar).map(|bar| bar.selected)
    }

    /// The tabs, from left to right.
    ///
    /// # Errors
    /// When the bar was removed.
    pub fn tabs(&self, bar: Id<TabBar<M>>) -> Result<Vec<TabId>, UiError> {
        self.get(bar).map(|bar| bar.tabs.iter().map(|tab| tab.id).collect())
    }

    /// Shows the page of the selected tab, and lays the bar out again.
    fn tabs_changed(&mut self, raw: Raw) {
        let Some((tabs, _)) = self.bar(raw) else {
            return;
        };
        let is_shown = !tabs.hides_single || tabs.tabs.len() > 1;
        let selected = tabs.selected;
        let pages: Vec<_> = tabs
            .tabs
            .iter()
            .filter_map(|tab| Some((tab.page?, Some(tab.id) == selected)))
            .collect();
        self.redraw(raw);
        for (node, visible) in pages.into_iter().chain([(raw, is_shown)]) {
            self.redraw(node);
            if let Some(node) = self.tree.get_mut(node) {
                node.visible = visible;
            }
            self.redraw(node);
        }
        self.touch();
        self.settle();
        // Known only once the widths are: the next layout scrolls to it.
        self.reveal = Some(raw);
    }

    /// The user selected a tab.
    fn choose_tab(&mut self, raw: Raw, id: TabId) {
        let Some((tabs, _)) = self.bar(raw) else {
            return;
        };
        if tabs.selected == Some(id) {
            return;
        }
        tabs.selected = Some(id);
        let message = tabs.on_select.as_ref().map(|message| message(id));
        self.messages.extend(message);
        self.tabs_changed(raw);
    }

    fn ask_close_tab(&mut self, raw: Raw, id: TabId) {
        let message = self.bar(raw).and_then(|(tabs, _)| tabs.on_close.as_ref().map(|m| m(id)));
        self.messages.extend(message);
    }

    pub(crate) fn press_tabs(&mut self, raw: Raw, at: Point, button: MouseButton) {
        let theme = self.theme;
        let Some((tabs, rect)) = self.bar(raw) else {
            return;
        };
        let Some(part) = tabs.part(at, rect, &theme) else {
            return;
        };
        match (button, part) {
            (MouseButton::Middle, Part::Tab(id) | Part::Close(id)) => self.ask_close_tab(raw, id),
            (MouseButton::Left, _) => {
                let from = match part {
                    Part::Tab(id) => tabs.index(id).unwrap_or(0),
                    Part::Close(_) | Part::Back | Part::Forward => 0,
                };
                tabs.held = Some(Held { part, start: at, dragging: false, from });
                tabs.pointer = at;
                match part {
                    Part::Tab(id) => self.choose_tab(raw, id),
                    Part::Back => self.scroll_tabs(raw, -1),
                    Part::Forward => self.scroll_tabs(raw, 1),
                    Part::Close(_) => {}
                }
                self.redraw(raw);
            }
            _ => {}
        }
    }

    pub(crate) fn move_in_tabs(&mut self, raw: Raw, at: Point) {
        let threshold = self.habits.drag_threshold;
        let Some((tabs, rect)) = self.bar(raw) else {
            return;
        };
        tabs.pointer = at;
        let Some(mut held) = tabs.held else {
            return;
        };
        if let Part::Tab(id) = held.part
            && (tabs.on_leave.is_some() || tabs.on_pull.is_some())
            && !rect.inset(rect.h().saturating_neg()).contains(at)
        {
            self.pull_tab(raw, id, held.from);
            return;
        }
        if let Part::Tab(id) = held.part
            && tabs.on_move.is_some()
        {
            held.dragging |= held.start.x.abs_diff(at.x) > threshold;
            tabs.held = Some(held);
            if held.dragging {
                tabs.drag(id, at.x, rect);
            }
        }
        self.redraw(raw);
    }

    /// A tab was pulled out of its bar: it goes back to where it was, and a drag begins.
    fn pull_tab(&mut self, raw: Raw, id: TabId, from: usize) {
        let Some((tabs, _)) = self.bar(raw) else {
            return;
        };
        let Some(at) = tabs.index(id) else {
            return;
        };
        let (own, message) = (tabs.on_pull.clone(), tabs.on_leave.clone());
        let tab = tabs.tabs.remove(at);
        let title = tab.title.clone();
        tabs.tabs.insert(from.min(tabs.tabs.len()), tab);
        // The press belongs to the drag now.
        self.end_presses();
        self.redraw(raw);
        if let Some(own) = own {
            self.drag = Some(own(id).or_label(&title));
            return;
        }
        let Some(message) = message else { return };
        let drag = Drag::new().format(TAB.clone(), Vec::new).actions(&[Action::Move]);
        let drag = drag.label(title).fine_anywhere().on_some_ends(move |end| {
            // One of our bars may have taken it. If another program says that it did, it has nothing all the same.
            let mine = id.0.saturating_add(1);
            let ended = DRAGGED.compare_exchange(mine, 0, Ordering::Relaxed, Ordering::Relaxed);
            (ended.is_ok() && end != DragEnd::Cancelled).then(|| message(id))
        });
        DRAGGED.store(id.0.saturating_add(1), Ordering::Relaxed);
        self.drag = Some(drag);
    }

    /// Something is dragged over a bar of tabs, or has left it. `None` if that is no bar which takes tabs.
    pub(crate) fn tab_over(&mut self, raw: Raw, over: Option<&DragOver>) -> Option<Verdict> {
        let (tabs, rect) = self.bar(raw).filter(|(tabs, _)| tabs.takes_tabs())?;
        let over = over.filter(|over| over.formats.contains(&*TAB));
        let gap = over.and_then(|over| tabs.gap(TabId::dragged()?, over.at, rect));
        if std::mem::replace(&mut tabs.mark, gap) != gap {
            self.redraw(raw);
        }
        Some(if gap.is_some() { Verdict::Yes(Action::Move) } else { Verdict::No })
    }

    /// A tab was let go over a bar that takes it: what to tell once the drag is over.
    pub(crate) fn drop_tab(&mut self, raw: Raw, at: Point) -> Option<OnGot<M>> {
        let id = TabId::dragged()?;
        let (tabs, rect) = self.bar(raw)?;
        let gap = tabs.gap(id, at, rect)?;
        let message = if let Some(to) = tabs.put_before(id, gap) {
            tabs.on_move.as_ref()?(id, to)
        } else {
            tabs.on_arrive.as_ref()?(id, gap)
        };
        DRAGGED.store(0, Ordering::Relaxed);
        self.tabs_changed(raw);
        Some(Box::new(move |_nothing| message))
    }

    /// Something that the bar's own rule takes is over it, or has left it.
    pub(crate) fn between_tabs(&mut self, raw: Raw, over: Option<&DragOver>) -> Verdict {
        let Some((tabs, rect)) = self.bar(raw) else {
            return Verdict::No;
        };
        let gap = over.map(|over| tabs.gap_at(over.at, rect));
        let verdict = tabs.accepts().zip(over).map(|(accept, over)| accept.verdict(over));
        if std::mem::replace(&mut tabs.mark, gap) != gap {
            self.redraw(raw);
        }
        verdict.unwrap_or_default()
    }

    /// It was let go there.
    pub(crate) fn drop_between_tabs(
        &mut self,
        raw: Raw,
        at: Point,
    ) -> Option<(Vec<String>, OnGot<M>)> {
        let (tabs, rect) = self.bar(raw)?;
        let gap = tabs.gap_at(at, rect);
        let (accept, message) = tabs.on_drop.as_ref()?;
        let message = Rc::clone(message);
        Some((accept.formats(), Box::new(move |got| message(got, gap))))
    }

    pub(crate) fn release_tabs(&mut self, raw: Raw, at: Point) {
        let theme = self.theme;
        let Some((tabs, rect)) = self.bar(raw) else {
            return;
        };
        let Some(held) = tabs.held.take() else {
            return;
        };
        match held.part {
            Part::Tab(id) if held.dragging => {
                let place = tabs.index(id);
                let message = place.and_then(|place| Some(tabs.on_move.as_ref()?(id, place)));
                self.messages.extend(message);
            }
            Part::Close(id) if tabs.part(at, rect, &theme) == Some(held.part) => {
                self.ask_close_tab(raw, id);
            }
            Part::Tab(_) | Part::Close(_) | Part::Back | Part::Forward => {}
        }
        self.redraw(raw);
    }

    /// Lets go of what is held, and does nothing with it.
    pub(crate) fn cancel_tabs(&mut self, raw: Raw) {
        if let Some((tabs, _)) = self.bar(raw) {
            tabs.held = None;
            self.redraw(raw);
        }
    }

    /// Scrolls by this many of the widest tabs.
    pub(crate) fn scroll_tabs(&mut self, raw: Raw, by: i32) {
        let theme = self.theme;
        if let Some((tabs, rect)) = self.bar(raw) {
            let step = i32::from(theme.tab_width).saturating_mul(by);
            tabs.scroll = tabs.scroll.saturating_add(step);
            tabs.clamp_scroll(rect, &theme);
            self.redraw(raw);
        }
    }

    /// False when the bar has no use for the key.
    pub(crate) fn key_to_tabs(&mut self, raw: Raw, key: Key) -> bool {
        let Some((tabs, _)) = self.bar(raw) else {
            return false;
        };
        let last = tabs.tabs.len().saturating_sub(1);
        let at = tabs.selected.and_then(|id| tabs.index(id)).unwrap_or(0);
        let to = if key == Key::Left {
            at.saturating_sub(1)
        } else if key == Key::Right {
            at.saturating_add(1).min(last)
        } else if key == Key::Home {
            0
        } else if key == Key::End {
            last
        } else {
            return false;
        };
        if let Some(id) = tabs.tabs.get(to).map(|tab| tab.id) {
            self.choose_tab(raw, id);
        }
        true
    }
}
