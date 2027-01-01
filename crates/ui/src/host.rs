//! The toolkit's side of an application-drawn view: which events reach it, and what is done with its
//! answers.

use std::any::Any;
use std::fmt;
use std::time::Duration;

use paranoid_ui_base::{Button, Canvas, Modifiers, Point, Pointer, Rect, Size};

use crate::clipboard::{ClipboardAsk, Reader};
use crate::fonts::Fonts;
use crate::menu::{Open, text_menu};
use crate::rest::Rest;
use crate::scrollbar::{Bar, Part};
use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::view::{
    Axis, Buttons, Clip, Context, Measure, Painter, Redraw, Response, Scroll, View, ViewEvent,
};
use crate::widget::{Container, Kind};
use crate::writing::Composed;

/// Holding an arrow or the trough scrolls again after this long, and then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

/// A view in the tree.
pub struct Host<M> {
    view: Box<dyn View<M>>,
    /// What is shown in it has one of its own, if any.
    pub(crate) has_no_edge: bool,
    /// The least room it asks for.
    min: Size,
    /// The least that it said it needs.
    needs: Size,
    /// What the view has, without its edge and scrollbar.
    pub(crate) inside: Rect,
    bars: Bars,
    /// Asked for a layout.
    stale: bool,
    /// The rectangle and look it was last laid out for.
    laid: Option<(Rect, u64)>,
}

/// A view's scrollbars.
#[derive(Clone, Copy, Debug, Default)]
struct Bars {
    main: Option<Bar>,
    /// Across the other.
    aside: Option<Bar>,
    /// Where the two meet.
    corner: Rect,
}

impl Bars {
    /// Beside or below what they leave of a view's room, which is returned too.
    fn new(all: Rect, thickness: i32, axis: Axis, has: (bool, bool)) -> (Rect, Self) {
        let (is_beside, is_below) = match axis {
            Axis::Vertical => has,
            Axis::Horizontal => (has.1, has.0),
        };
        let w = all.w().saturating_sub(if is_beside { thickness } else { 0 }).max(0);
        let h = all.h().saturating_sub(if is_below { thickness } else { 0 }).max(0);
        let inside = Rect::new(all.x(), all.y(), w, h);
        let (right, bottom) = (all.skip_left(w), all.skip_top(h));
        let beside = Rect::new(right.x(), all.y(), right.w(), h);
        let below = Rect::new(all.x(), bottom.y(), w, bottom.h());
        let bar = |axis, rect, is_there: bool| {
            is_there.then(|| Bar { rect, scroll: Scroll { axis, ..Scroll::default() } })
        };
        let vertical = bar(Axis::Vertical, beside, is_beside);
        let horizontal = bar(Axis::Horizontal, below, is_below);
        let corner = Rect::new(right.x(), bottom.y(), right.w(), bottom.h());
        let (main, aside) = match axis {
            Axis::Vertical => (vertical, horizontal),
            Axis::Horizontal => (horizontal, vertical),
        };
        (inside, Self { main, aside, corner })
    }

    fn part(&self, at: Point) -> Option<Held> {
        let part = |bar: Option<Bar>, is_aside| {
            bar.and_then(|bar| bar.part(at)).map(|part| Held { is_aside, part })
        };
        part(self.main, false).or_else(|| part(self.aside, true))
    }

    const fn of(&self, held: Held) -> Option<Bar> {
        if held.is_aside { self.aside } else { self.main }
    }
}

/// A part of one of the two scrollbars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Held {
    is_aside: bool,
    part: Part,
}

impl<M: 'static> Host<M> {
    pub(crate) fn view_mut(&mut self) -> &mut dyn View<M> {
        &mut *self.view
    }

    pub(crate) fn takes_tab(&self) -> bool {
        self.view.takes_tab()
    }

    /// Whether there is more to the side than has room.
    pub(crate) const fn has_aside(&self) -> bool {
        self.bars.aside.is_some()
    }

    /// The least room it takes.
    pub(crate) fn measure(&mut self, fonts: &mut Fonts, theme: &Theme) -> Size {
        let height = self.view.height(theme, &mut Measure { fonts });
        self.needs = Size::new(self.view.width(theme, &mut Measure { fonts }), height);
        Size::new(self.min.w().max(self.needs.w()), self.min.h().max(height))
    }

    /// Where text is typed into the view, in the window.
    pub(crate) fn writes_at(&self) -> Option<Rect> {
        let caret = self.view.writes_at()?.moved(self.inside.x(), self.inside.y());
        Some(caret.intersect(self.inside))
    }

    pub(crate) fn composed(&self) -> Option<Composed> {
        self.view.composed()
    }

    /// Where the pointer is in a view that wants to know.
    fn hover(&self, at: Point) -> Option<Point> {
        (self.inside.contains(at) && self.view.hovers()).then(|| self.local(at))
    }

    /// What the view has to say about a point of the window, and which part of the window it means.
    pub(crate) fn tip(&self, at: Point, fonts: &mut Fonts) -> Option<(Rect, String)> {
        if !self.inside.contains(at) {
            return None;
        }
        let (part, text) = self.view.tip_measured(self.local(at), &mut Measure { fonts })?;
        let part = part.moved(self.inside.x(), self.inside.y()).intersect(self.inside);
        (!text.is_empty()).then_some((part, text))
    }

    /// What the mouse looks like at a point of the window.
    pub(crate) fn pointer(&self, at: Point) -> Pointer {
        if self.inside.contains(at) { self.view.pointer(self.local(at)) } else { Pointer::Arrow }
    }
}

impl<M> fmt::Debug for Host<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Host").field("inside", &self.inside).finish_non_exhaustive()
    }
}

/// Which view has what of the user's attention.
#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub(crate) struct Attention {
    pub(crate) focused: bool,
    pub(crate) focus_visible: bool,
    /// A button is held from it.
    pub(crate) captured: bool,
    /// In the window.
    pub(crate) pointer: Point,
    /// The part of a scrollbar that is held down.
    pub(crate) bar: Option<Held>,
    pub(crate) drag_threshold: i32,
    pub(crate) is_repeat: bool,
    pub(crate) enabled: bool,
}

impl Attention {
    fn context<'a>(&self, theme: &'a Theme, inside: Rect) -> Context<'a> {
        let at = local(inside, self.pointer);
        Context {
            size: inside.size(),
            theme,
            focused: self.focused,
            focus_visible: self.focused && self.focus_visible,
            pointer: (self.captured || inside.contains(self.pointer)).then_some(at),
            drag_threshold: self.drag_threshold,
            is_repeat: self.is_repeat,
            enabled: self.enabled,
        }
    }
}

const fn local(inside: Rect, at: Point) -> Point {
    Point::new(at.x.saturating_sub(inside.x()), at.y.saturating_sub(inside.y()))
}

impl<M: 'static> Host<M> {
    pub(crate) const fn local(&self, at: Point) -> Point {
        local(self.inside, at)
    }

    /// Draws the edge, the content and the scrollbar.
    pub(crate) fn paint(
        &self,
        canvas: &mut Canvas,
        fonts: &mut Fonts,
        theme: &Theme,
        rect: Rect,
        attention: Attention,
        enabled: bool,
    ) {
        if !self.has_no_edge {
            canvas.thick_bevel(rect, theme.sunken(), theme.bevel);
        }
        canvas.clipped(self.inside, |canvas| {
            canvas.fill(self.inside, theme.view);
            let cx = attention.context(theme, self.inside);
            let origin = Point::new(self.inside.x(), self.inside.y());
            self.view.paint(&cx, &mut Painter { canvas, fonts, origin });
        });
        for (bar, is_aside) in [(&self.bars.main, false), (&self.bars.aside, true)] {
            if let Some(bar) = bar {
                let held = attention.bar.filter(|held| held.is_aside == is_aside);
                let held = held.map(|held| held.part);
                canvas.clipped(bar.rect, |canvas| bar.paint(canvas, theme, held, enabled));
            }
        }
        canvas.fill(self.bars.corner, theme.face);
    }
}

/// What both scrollbars of a view show.
fn scrolls<M: 'static>(view: &dyn View<M>) -> (Scroll, Scroll) {
    let scroll = view.scroll();
    (scroll, Scroll { axis: scroll.axis.other(), ..view.scroll_aside() })
}

/// A timer a view set.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Timer {
    pub(crate) raw: Raw,
    tag: u32,
    due: Duration,
}

/// A press on a scrollbar, until the button comes up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Hold {
    pub(crate) raw: Raw,
    pub(crate) part: Held,
    /// When it scrolls again.
    due: Duration,
}

/// Views.
impl<M: Clone + 'static> Ui<M> {
    /// Adds a view the application draws. It takes a share of the room its container has left, and
    /// at least `min`.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add_view<V: View<M>>(
        &mut self,
        parent: Id<impl Container>,
        view: V,
        min: Size,
    ) -> Result<Id<V>, UiError> {
        self.touch();
        let host = Host {
            view: Box::new(view),
            has_no_edge: false,
            min,
            needs: Size::new(0, 0),
            inside: Rect::default(),
            bars: Bars::default(),
            stale: true,
            laid: None,
        };
        self.tree.add(Some(parent.raw), Kind::View(host), true).map(Id::new)
    }

    /// Reads a view.
    ///
    /// # Errors
    /// When it was removed.
    pub fn view<V: View<M>>(&self, id: Id<V>) -> Result<&V, UiError> {
        let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(id.raw) else {
            return Err(UiError::Gone);
        };
        let view: &dyn Any = &*host.view;
        view.downcast_ref().ok_or(UiError::Gone)
    }

    /// Changes a view. Only what the response says is done about it: nothing is laid out or drawn
    /// again unless it asks.
    ///
    /// # Errors
    /// When it was removed.
    pub fn update_view<V: View<M>>(
        &mut self,
        id: Id<V>,
        change: impl FnOnce(&mut V) -> Response<M>,
    ) -> Result<(), UiError> {
        self.view(id)?;
        self.guest_is_stale();
        self.with_view(id.raw, |view, _, _| {
            let view: &mut dyn Any = view;
            view.downcast_mut().map_or_else(Response::none, change)
        });
        Ok(())
    }

    /// What a view has, without its edge and scrollbars, in the window.
    pub(crate) fn view_room(&self, raw: Raw) -> Option<Rect> {
        match self.tree.get(raw).map(|node| &node.kind) {
            Some(Kind::View(host)) => Some(host.inside),
            _ => None,
        }
    }

    pub(crate) fn attention(&self, raw: Raw) -> Attention {
        Attention {
            focused: self.active && self.focus == Some(raw),
            focus_visible: self.keyboard_used,
            captured: self.capture == Some(raw),
            pointer: self.pointer,
            bar: self.hold.filter(|hold| hold.raw == raw).map(|hold| hold.part),
            drag_threshold: i32::try_from(self.habits.drag_threshold).unwrap_or(i32::MAX),
            is_repeat: self.is_repeat,
            enabled: true,
        }
    }

    /// Calls a view and does what it answers. False when it had no use for the event, or is gone.
    pub(crate) fn with_view(
        &mut self,
        raw: Raw,
        call: impl FnOnce(&mut dyn View<M>, &Context<'_>, &mut Fonts) -> Response<M>,
    ) -> bool {
        let attention = self.attention(raw);
        let Some(Node { kind: Kind::View(host), rect, .. }) = self.tree.get_mut(raw) else {
            return false;
        };
        let (rect, inside) = (*rect, host.inside);
        let response =
            call(&mut *host.view, &attention.context(&self.theme, inside), &mut self.fonts.get());
        let (scroll, aside) = scrolls(&*host.view);
        for (bar, scroll) in [(&mut host.bars.main, scroll), (&mut host.bars.aside, aside)] {
            if let Some(bar) = bar
                && bar.scroll != scroll
            {
                bar.scroll = scroll;
                self.damage = self.damage.union(bar.rect);
                self.hover_stale = true;
            }
        }
        let mut is_resized = false;
        if response.layout {
            host.stale = true;
            let needs = host.needs;
            host.measure(&mut self.fonts.get(), &self.theme);
            is_resized = host.needs != needs;
        }
        let part = match response.redraw {
            Redraw::All => rect,
            Redraw::Part(part) => part.moved(inside.x(), inside.y()).intersect(inside),
        };
        self.damage = self.damage.union(part);
        self.messages.extend(response.messages);
        self.bell |= response.bell;
        if self.may_drag {
            self.drag = response.drag;
        }
        for (tag, after) in response.timers {
            self.timers.retain(|timer| (timer.raw, timer.tag) != (raw, tag));
            if let Some(after) = after {
                // Never due at once, or a view that sets it again each time would never return.
                let due = self.clock.saturating_add(after.max(Duration::from_millis(1)));
                self.timers.push(Timer { raw, tag, due });
            }
        }
        if is_resized {
            // What is around it has to move.
            self.touch();
        }
        let used = response.used;
        let list = response.list;
        for clip in response.clips {
            match clip {
                Clip::Offer(selection, offer) => {
                    self.asks.push(ClipboardAsk::Offer(selection, offer));
                }
                Clip::Read(selection, want) => self.read(selection, want, Reader::View(raw)),
            }
        }
        if let Some((by, editing)) = response.edit_menu {
            let by = by.moved(inside.x(), inside.y()).intersect(inside);
            self.show_menu(text_menu(raw, editing), by);
        }
        if let Some((by, menu)) = response.menu {
            self.show_menu(menu, by.moved(inside.x(), inside.y()).intersect(inside));
        }
        if let Some(ask) = list {
            self.ask_list(raw, ask);
        }
        used
    }

    pub(crate) fn tell(&mut self, raw: Raw, event: ViewEvent) -> bool {
        self.guest_is_stale();
        self.with_view(raw, |view, cx, fonts| {
            view.event_measured(cx, event, &mut Measure { fonts })
        })
    }

    /// Tells the views where the pointer is, if that is news to them.
    pub(crate) fn hover(&mut self) {
        // A press belongs to its widget, and what a menu is about stays as it looks.
        let is_held = self.pressed.is_some() || self.capture.is_some() || self.hold.is_some();
        if is_held || self.has_popup() {
            self.hover_stale = true;
            return;
        }
        let is_stale = std::mem::take(&mut self.hover_stale);
        let under = self.under(self.pointer).filter(|_| self.pointer_inside);
        let now = under.and_then(|raw| match self.tree.get(raw).map(|node| &node.kind) {
            Some(Kind::View(host)) => Some((raw, host.hover(self.pointer)?)),
            _ => None,
        });
        if now == self.hovered && !is_stale {
            return;
        }
        let before = std::mem::replace(&mut self.hovered, now);
        if let Some((raw, _)) = before.filter(|before| now.map(|now| now.0) != Some(before.0)) {
            self.tell(raw, ViewEvent::Hover(None));
        }
        if let Some((raw, at)) = now {
            self.tell(raw, ViewEvent::Hover(Some(at)));
        }
    }

    /// Lays out each view in sight whose room or look changed, or that asked for it.
    pub(crate) fn lay_out_views(&mut self) {
        for raw in self.tree.walk(self.root) {
            let Some(Node { kind: Kind::View(host), rect, .. }) = self.tree.get(raw) else {
                continue;
            };
            let wanted = (*rect, self.look);
            let is_moved = host.laid != Some(wanted);
            if host.stale || is_moved || host.view.is_behind() {
                if is_moved {
                    self.guest_is_stale();
                }
                self.lay_out_view(raw, wanted);
            }
        }
    }

    fn lay_out_view(&mut self, raw: Raw, wanted: (Rect, u64)) {
        let has_no_edge = match self.tree.get(raw).map(|node| &node.kind) {
            Some(Kind::View(host)) => host.has_no_edge,
            _ => return,
        };
        let all = if has_no_edge { wanted.0 } else { wanted.0.inset(self.theme.bevel.into()) };
        let bars_now = match self.tree.get(raw) {
            Some(Node { kind: Kind::View(host), .. }) => {
                (host.bars.main.is_some(), host.bars.aside.is_some())
            }
            _ => return,
        };
        // Those that are there are mostly right still. To take them away and put them back would lay out all of a long text twice.
        if bars_now == (false, false) || self.try_bars(raw, all, bars_now) != Some(bars_now) {
            // Each bar takes room, and may make the other one needed. None goes again, even if everything now fits: that
            // could go on for ever.
            let mut has = (false, false);
            while let Some(needs) = self.try_bars(raw, all, has) {
                let before = has;
                has = (has.0 || needs.0, has.1 || needs.1);
                if has == before {
                    break;
                }
            }
        }
        if let Some(Node { kind: Kind::View(host), .. }) = self.tree.get_mut(raw) {
            host.stale = false;
            host.laid = Some(wanted);
        }
        self.hover_stale = true;
        self.damage = self.damage.union(wanted.0);
    }

    /// Lays a view out with these bars, along and across. Says which of them it needs in the room they leave.
    fn try_bars(&mut self, raw: Raw, all: Rect, has: (bool, bool)) -> Option<(bool, bool)> {
        let axis = match self.tree.get(raw) {
            Some(Node { kind: Kind::View(host), .. }) => host.view.scroll().axis,
            _ => return None,
        };
        let (inside, bars) = Bars::new(all, self.theme.scrollbar.into(), axis, has);
        self.give_room(raw, inside, bars);
        let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(raw) else {
            return None;
        };
        let (scroll, aside) = scrolls(&*host.view);
        Some((scroll.length > scroll.page, aside.length > aside.page))
    }

    fn give_room(&mut self, raw: Raw, inside: Rect, bars: Bars) {
        if let Some(Node { kind: Kind::View(host), .. }) = self.tree.get_mut(raw) {
            host.inside = inside;
            host.bars = bars;
        }
        self.with_view(raw, |view, cx, fonts| view.layout(cx, &mut Measure { fonts }));
    }

    /// A press on a view that is under the pointer or has a button held already.
    pub(crate) fn press_view(
        &mut self,
        raw: Raw,
        at: Point,
        button: Button,
        held: Modifiers,
        count: u8,
    ) {
        let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(raw) else {
            return;
        };
        let (inside, part) = (host.inside, host.bars.part(at));
        if self.capture.is_none()
            && let Some(part) = part
        {
            if button == Button::Left {
                let due = self.clock.saturating_add(REPEAT_AFTER);
                self.hold = Some(Hold { raw, part, due });
                self.redraw(raw);
                self.scroll_by_hold();
            }
        } else if self.capture == Some(raw) || inside.contains(at) {
            self.capture = Some(raw);
            self.down.set(button, true);
            self.tell(raw, ViewEvent::Pressed { at: local(inside, at), button, held, count });
        }
    }

    /// The pointer moved with a button held from a view or on its scrollbar.
    pub(crate) fn move_in_view(&mut self, at: Point) {
        if matches!(self.hold, Some(Hold { part: Held { part: Part::Shuttle { .. }, .. }, .. })) {
            self.scroll_by_hold();
        }
        if let Some(raw) = self.capture
            && let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(raw)
        {
            let at = local(host.inside, at);
            self.may_drag = self.down.left;
            self.tell(raw, ViewEvent::Moved { at, down: self.down });
            self.may_drag = false;
            if let Some(drag) = self.drag.take() {
                // The press belongs to the drag now.
                self.end_presses();
                self.drag = Some(drag);
            }
        }
    }

    /// False when the button was not held from a view.
    pub(crate) fn release_view(&mut self, at: Point, button: Button) -> bool {
        if button == Button::Left
            && let Some(hold) = self.hold.take()
        {
            self.redraw(hold.raw);
            return true;
        }
        let before = self.down;
        self.down.set(button, false);
        let Some(raw) = self.capture.filter(|_| self.down != before) else {
            return false;
        };
        if let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(raw) {
            let at = local(host.inside, at);
            self.tell(raw, ViewEvent::Released { at, button });
        }
        if !self.down.any() {
            self.capture = None;
        }
        true
    }

    /// Ends every press on a view or its scrollbar.
    pub(crate) fn cancel_presses(&mut self) {
        if let Some(hold) = self.hold.take() {
            self.redraw(hold.raw);
        }
        self.down = Buttons::default();
        if let Some(raw) = self.capture.take() {
            self.tell(raw, ViewEvent::Cancelled);
        }
    }

    /// Does once what the held part of a scrollbar does.
    fn scroll_by_hold(&mut self) {
        let Some(Hold { raw, part, .. }) = self.hold else {
            return;
        };
        let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(raw) else {
            return;
        };
        let Some(bar) = host.bars.of(part) else {
            return;
        };
        // An arrow or the trough works only while the pointer is on it, so paging ends under it.
        let is_shuttle = matches!(part.part, Part::Shuttle { .. });
        if !is_shuttle && bar.part(self.pointer) != Some(part.part) {
            return;
        }
        let to = bar.target(part.part, self.pointer);
        if to != bar.scroll.position {
            let event = ViewEvent::ScrollTo(to);
            self.tell(raw, if part.is_aside { ViewEvent::ScrollAsideTo(to) } else { event });
        }
    }

    /// Moves the clock on, and fires what came due.
    pub fn advance(&mut self, time: Duration) {
        self.clock = self.clock.saturating_add(time);
        self.animate();
        while let Some((at, timer)) = self
            .timers
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, timer)| timer.due <= self.clock)
            .min_by_key(|(_, timer)| timer.due)
        {
            self.timers.swap_remove(at);
            self.tell(timer.raw, ViewEvent::Timer(timer.tag));
        }
        self.menu_advance();
        self.list_advance(time);
        self.tip_advance();
        self.rest_advance();
        self.spin_advance();
        if let Some(hold) = &mut self.hold
            && hold.due <= self.clock
        {
            hold.due = self.clock.saturating_add(REPEAT_EVERY);
            self.scroll_by_hold();
        }
    }

    /// How long until `advance` has something to do. `None` for never.
    #[must_use]
    pub fn next_due(&self) -> Option<Duration> {
        // The shuttle follows the pointer and repeats nothing.
        let hold = self.hold.filter(|hold| !matches!(hold.part.part, Part::Shuttle { .. }));
        let dues = self.timers.iter().map(|timer| timer.due).chain(hold.map(|hold| hold.due));
        let dues = dues.chain(self.menu.as_ref().and_then(Open::due)).chain(self.tip_due());
        let dues = dues.chain(self.list.as_ref().and_then(|open| open.due(self.clock)));
        let dues = dues.chain(self.spin.map(|spin| spin.due));
        let dues = dues.chain(self.rest.as_ref().and_then(Rest::due));
        let due = dues.min().map(|due| due.saturating_sub(self.clock));
        due.into_iter().chain(self.next_frame()).min()
    }
}
