//! Drag and drop, as widgets and applications see it. `docs/drag.md` says why it is as it is.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use paranoid_ui_base::{
    Action, Canvas, DragEnd, DragOver, Got, Image, Offer, Point, Rect, Size, TEXT, Want,
};

use crate::clipboard::Reader;
use crate::fonts::Fonts;
use crate::program::{Answer, Answers};
use crate::tabs::TAB;
use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::view::Response;
use crate::widget::Kind;

/// The widest label shown beside the pointer, and the largest side of the icon.
const MAX_LABEL: i32 = 240;
const MAX_ICON: i32 = 128;

type OnWanted<M> = Rc<dyn Fn(Wanted) -> M>;
type OnEnd<M> = Box<dyn FnOnce(DragEnd) -> Option<M>>;

/// Something to drag out of a view: `Response::drag`.
pub struct Drag<M> {
    /// Best first. Without a message, the offer has the bytes.
    formats: Vec<(String, Option<OnWanted<M>>)>,
    offer: Offer,
    actions: Vec<Action>,
    label: String,
    icon: Option<Image>,
    on_end: Option<OnEnd<M>>,
    is_fine_anywhere: bool,
}

impl<M> fmt::Debug for Drag<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let formats: Vec<_> = self.formats.iter().map(|(format, _)| format).collect();
        f.debug_struct("Drag").field("formats", &formats).finish_non_exhaustive()
    }
}

impl<M> Default for Drag<M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<M> Drag<M> {
    /// Nothing yet, to be copied.
    #[must_use]
    pub fn new() -> Self {
        Self {
            formats: Vec::new(),
            offer: Offer::new(),
            actions: vec![Action::Copy],
            label: String::new(),
            icon: None,
            on_end: None,
            is_fine_anywhere: false,
        }
    }

    fn add(&mut self, format: String, message: Option<OnWanted<M>>) -> bool {
        let is_new = !self.formats.iter().any(|(known, _)| *known == format);
        if is_new {
            self.formats.push((format, message));
        }
        is_new
    }

    /// Adds a format, best first, with bytes that are made when another program asks for them.
    /// Offering one again changes nothing.
    #[must_use]
    pub fn format(
        mut self,
        format: impl Into<String>,
        make: impl Fn() -> Vec<u8> + 'static,
    ) -> Self {
        let format = format.into();
        if self.add(format.clone(), None) {
            self.offer = std::mem::take(&mut self.offer).format(format, make);
        }
        self
    }

    /// Adds plain text.
    #[must_use]
    pub fn text(self, text: impl Into<String>) -> Self {
        let text = text.into();
        self.format(TEXT, move || text.clone().into_bytes())
    }

    /// Adds a format whose bytes are not there yet. When another program asks for them, the message
    /// brings a `Wanted` to answer later.
    #[must_use]
    pub fn later(
        mut self,
        format: impl Into<String>,
        message: impl Fn(Wanted) -> M + 'static,
    ) -> Self {
        self.add(format.into(), Some(Rc::new(message)));
        self
    }

    /// What may be done with it.
    #[must_use]
    pub fn actions(mut self, actions: &[Action]) -> Self {
        self.actions = actions.to_vec();
        self
    }

    /// A line of text beside the pointer.
    #[must_use]
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// A picture beside the pointer.
    #[must_use]
    pub fn icon(mut self, icon: Image) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Something comes of it where nobody takes it, too: a tab gets a window of its own, say. The pointer then does not say no there. What does come of it is for
    /// `on_end` to do, at `DragEnd::Nowhere` or `Refused`.
    #[must_use]
    pub const fn fine_anywhere(mut self) -> Self {
        self.is_fine_anywhere = true;
        self
    }

    /// The message when it is over. It comes exactly once, even if the window is gone, unless the
    /// program quits.
    #[must_use]
    pub fn on_end(mut self, message: impl FnOnce(DragEnd) -> M + 'static) -> Self {
        self.on_end = Some(Box::new(move |end| Some(message(end))));
        self
    }

    /// The same if it depends on the end whether there is one.
    pub(crate) fn on_some_ends(
        mut self,
        message: impl FnOnce(DragEnd) -> Option<M> + 'static,
    ) -> Self {
        self.on_end = Some(Box::new(message));
        self
    }

    /// The same with other messages.
    pub(crate) fn map<N: 'static>(self, translate: impl Fn(M) -> N + 'static) -> Drag<N>
    where
        M: 'static,
    {
        let translate = Rc::new(translate);
        let later = |later: OnWanted<M>| -> OnWanted<N> {
            let translate = Rc::clone(&translate);
            Rc::new(move |wanted| translate(later(wanted)))
        };
        let formats = self.formats.into_iter();
        let formats = formats.map(|(format, message)| (format, message.map(later))).collect();
        let on_end = self.on_end.map(|on_end| -> OnEnd<N> {
            Box::new(move |end| on_end(end).map(|message| translate(message)))
        });
        Drag {
            formats,
            offer: self.offer,
            actions: self.actions,
            label: self.label,
            icon: self.icon,
            on_end,
            is_fine_anywhere: self.is_fine_anywhere,
        }
    }

    /// The same with this label, if it has none.
    pub(crate) fn or_label(mut self, label: &str) -> Self {
        if self.label.is_empty() {
            label.clone_into(&mut self.label);
        }
        self
    }

    pub(crate) fn plan(&self, fonts: &mut Fonts, theme: &Theme) -> DragPlan {
        DragPlan {
            formats: self.formats.iter().map(|(format, _)| format.clone()).collect(),
            actions: self.actions.clone(),
            picture: self.picture(fonts, theme),
            is_fine_anywhere: self.is_fine_anywhere,
        }
    }

    /// A small raised panel with the icon and the label.
    fn picture(&self, fonts: &mut Fonts, theme: &Theme) -> Option<Canvas> {
        let label = fonts.regular.shorten(&self.label, MAX_LABEL).into_owned();
        let (width, line) = (fonts.regular.width(&label), fonts.regular.line_height());
        let icon = self.icon.as_ref().map_or_else(Size::default, Image::size);
        let icon = Size::new(icon.w().min(MAX_ICON), icon.h().min(MAX_ICON));
        let is_both = width > 0 && icon.w() > 0;
        let gap = if is_both { i32::from(theme.title_gap) } else { 0 };
        let edge = i32::from(theme.bevel).saturating_add(theme.padding.into());
        let inside = Size::new(
            icon.w().saturating_add(gap).saturating_add(width),
            icon.h().max(if width > 0 { line } else { 0 }),
        );
        let size = inside.grow(edge);
        let mut canvas = Canvas::new(size).ok()?;
        let all = Rect::of(size);
        canvas.fill(all, theme.face);
        canvas.thick_bevel(all, theme.raised(), theme.bevel);
        if let Some(image) = &self.icon {
            let place = Rect::new(edge, all.middle(icon.h()), icon.w(), icon.h());
            canvas.clipped(place, |canvas| canvas.image(place.x(), place.y(), image, u8::MAX));
        }
        let x = edge.saturating_add(icon.w()).saturating_add(gap);
        fonts.regular.draw(&mut canvas, x, all.middle(line), &label, theme.text);
        Some(canvas)
    }

    /// The bytes of a format, or the message that asks for them.
    pub(crate) fn want(&self, format: &str) -> Option<Source<M>> {
        let (_, later) = self.formats.iter().find(|(known, _)| known == format)?;
        Some(match later {
            Some(message) => Source::Later(Rc::clone(message)),
            None => Source::Now(self.offer.make(format)?),
        })
    }

    pub(crate) fn end(self, end: DragEnd) -> Option<M> {
        self.on_end.and_then(|message| message(end))
    }
}

pub(crate) enum Source<M> {
    Now(Vec<u8>),
    Later(OnWanted<M>),
}

/// What a window system needs to know of a drag.
#[derive(Debug)]
pub struct DragPlan {
    pub formats: Vec<String>,
    pub actions: Vec<Action>,
    /// What to show beside the pointer.
    pub picture: Option<Canvas>,
    /// The pointer does not say no where nobody takes it.
    pub is_fine_anywhere: bool,
}

struct Request {
    number: u64,
    format: String,
    dropped: bool,
    is_answered: AtomicBool,
    answers: Answers,
}

impl Request {
    fn answer(&self, bytes: Option<Vec<u8>>) {
        if !self.is_answered.swap(true, Ordering::Relaxed) {
            self.answers.send(Answer::Give(self.number, bytes));
        }
    }
}

impl Drop for Request {
    fn drop(&mut self) {
        self.answer(None);
    }
}

/// Another program waits for data of a drag. Any thread may answer. If nobody does and the last copy
/// of this is dropped, the answer is that there is none.
#[derive(Clone)]
pub struct Wanted(Arc<Request>);

impl fmt::Debug for Wanted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Wanted")
            .field("format", &self.0.format)
            .field("dropped", &self.0.dropped)
            .finish_non_exhaustive()
    }
}

/// The same question, and not only one like it.
impl PartialEq for Wanted {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Wanted {}

impl Wanted {
    pub(crate) fn new(number: u64, format: String, dropped: bool, answers: Answers) -> Self {
        let is_answered = AtomicBool::new(false);
        Self(Arc::new(Request { number, format, dropped, is_answered, answers }))
    }

    #[must_use]
    pub fn format(&self) -> &str {
        &self.0.format
    }

    /// Whether the drop has happened. Some programs look at the data before it.
    #[must_use]
    pub fn is_dropped(&self) -> bool {
        self.0.dropped
    }

    /// Answers, with `None` for data that cannot be had. Only the first answer counts.
    pub fn give(&self, bytes: Option<Vec<u8>>) {
        self.0.answer(bytes);
    }
}

/// Whether something may be dropped where it is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Verdict {
    #[default]
    No,
    /// And what would become of it. An action that is not offered counts as `No`.
    Yes(Action),
}

impl Verdict {
    fn checked(self, over: &DragOver) -> Option<Action> {
        match self {
            Self::Yes(action) if over.actions.contains(&action) => Some(action),
            Self::Yes(_) | Self::No => None,
        }
    }
}

pub(crate) type OnGot<M> = Box<dyn FnOnce(Got) -> M>;

/// What a view does with a drop.
#[must_use]
pub struct Taking<M>(Option<(Vec<String>, OnGot<M>)>);

impl<M> fmt::Debug for Taking<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Taking").field(&self.0.as_ref().map(|(formats, _)| formats)).finish()
    }
}

impl<M> Taking<M> {
    /// Refuses it.
    pub const fn none() -> Self {
        Self(None)
    }

    /// Reads it in the first of these formats that there is. The message may come much later: put
    /// what it was dropped on in it, and not where.
    pub fn read(formats: &[&str], message: impl FnOnce(Got) -> M + 'static) -> Self {
        Self(Some((owned(formats), Box::new(message))))
    }
}

fn owned(formats: &[&str]) -> Vec<String> {
    formats.iter().map(|&format| format.to_owned()).collect()
}

/// What may be dropped on a widget that is not a view: `Ui::accept_drops`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accept {
    formats: Vec<String>,
    actions: Vec<Action>,
}

impl Accept {
    /// Anything that comes in one of these formats, best first, to be copied.
    #[must_use]
    pub fn first_of(formats: &[&str]) -> Self {
        Self { formats: owned(formats), actions: vec![Action::Copy] }
    }

    /// What may become of it. The first that is offered is the answer.
    #[must_use]
    pub fn actions(mut self, actions: &[Action]) -> Self {
        self.actions = actions.to_vec();
        self
    }

    pub(crate) fn formats(&self) -> Vec<String> {
        self.formats.clone()
    }

    pub(crate) fn verdict(&self, over: &DragOver) -> Verdict {
        let is_known = self.formats.iter().any(|format| over.formats.contains(format));
        let action = self.actions.iter().find(|action| over.actions.contains(action));
        match action {
            Some(&action) if is_known => Verdict::Yes(action),
            Some(_) | None => Verdict::No,
        }
    }
}

/// A widget's rule, and the message for what is dropped on it.
pub(crate) struct Rule<M> {
    accept: Accept,
    message: Rc<dyn Fn(Got) -> M>,
}

/// Who is asked about what is dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asked {
    /// The rule for all of the window.
    Window,
    /// A bar's rule for what comes between its tabs.
    Between(Raw),
    Widget(Raw),
}

impl Asked {
    const fn raw(self) -> Option<Raw> {
        match self {
            Self::Window => None,
            Self::Between(raw) | Self::Widget(raw) => Some(raw),
        }
    }
}

/// Something dragged over the window.
#[derive(Debug)]
pub(crate) struct Guest {
    over: DragOver,
    /// Who was asked, if there is somebody.
    asked: Option<Asked>,
    verdict: Option<Action>,
    /// Something changed under the pointer: it has to be asked again.
    pub(crate) is_stale: bool,
}

impl Guest {
    /// The widget that would take it.
    pub(crate) fn highlight(&self) -> Option<Raw> {
        self.asked.filter(|_| self.verdict.is_some())?.raw()
    }

    /// Whether all of the window would.
    pub(crate) fn is_for_window(&self) -> bool {
        self.verdict.is_some() && self.asked == Some(Asked::Window)
    }
}

/// Drag and drop.
impl<M: Clone + 'static> Ui<M> {
    /// Lets things be dropped on a widget, in place of any rule it had. A view decides for itself:
    /// `View::drag_over`.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn accept_drops<W>(
        &mut self,
        id: Id<W>,
        accept: Accept,
        message: impl Fn(Got) -> M + 'static,
    ) -> Result<(), UiError> {
        self.tree.get(id.raw).ok_or(UiError::Gone)?;
        // Those of widgets that are gone.
        self.rules.retain(|&raw, _| self.tree.get(raw).is_some());
        self.rules.insert(id.raw, Rule { accept, message: Rc::new(message) });
        self.guest_is_stale();
        Ok(())
    }

    /// Nothing may be dropped on a widget any more.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn refuse_drops<W>(&mut self, id: Id<W>) -> Result<(), UiError> {
        self.tree.get(id.raw).ok_or(UiError::Gone)?;
        self.rules.remove(&id.raw);
        self.guest_is_stale();
        Ok(())
    }

    /// Lets things be dropped anywhere in the window, in place of any such rule before: a tab of another window, say. It goes before what the widgets take, but only for
    /// its own formats: files still go to the view under them. Only a bar of tabs with a rule for the same (`TabBar::on_drop`) goes before it.
    ///
    /// All of the window is outlined, unless the drag began in it. That one is taken as well: whoever gets it back need not do anything.
    pub fn accept_drops_anywhere(&mut self, accept: Accept, message: impl Fn(Got) -> M + 'static) {
        self.anywhere = Some(Rule { accept, message: Rc::new(message) });
        self.guest_is_stale();
    }

    /// Only the widgets take something any more.
    pub fn refuse_drops_anywhere(&mut self) {
        self.anywhere = None;
        self.guest_is_stale();
    }

    pub(crate) const fn guest_is_stale(&mut self) {
        if let Some(guest) = &mut self.guest {
            guest.is_stale = true;
        }
    }

    /// The widget a drop at a point would be for.
    fn host_at(&self, at: Point) -> Option<Raw> {
        let is_host = |raw: &Raw| match self.tree.get(*raw) {
            Some(Node { kind: Kind::View(host), .. }) => host.inside.contains(at),
            Some(Node { kind: Kind::Tabs(bar), rect, .. }) if bar.takes_tabs() => rect.contains(at),
            Some(node) => node.rect.contains(at) && self.rules.contains_key(raw),
            None => false,
        };
        let hit = self.tree.walk(self.root).into_iter().rfind(is_host);
        hit.filter(|&raw| self.tree.usable(raw))
    }

    /// Whose affair something is that is dragged over the window.
    fn asked_at(&self, over: &DragOver) -> Option<Asked> {
        let takes = |accept: &Accept| accept.verdict(over).checked(over).is_some();
        let is_bar = |raw: &Raw| match self.tree.get(*raw) {
            Some(Node { kind: Kind::Tabs(bar), rect, .. }) => {
                rect.contains(over.at) && bar.accepts().is_some_and(takes)
            }
            _ => false,
        };
        let bar = self.tree.walk(self.root).into_iter().rfind(is_bar);
        if let Some(raw) = bar.filter(|&raw| self.tree.usable(raw)) {
            return Some(Asked::Between(raw));
        }
        if self.anywhere.as_ref().is_some_and(|rule| takes(&rule.accept)) {
            return Some(Asked::Window);
        }
        self.host_at(over.at).map(Asked::Widget)
    }

    /// The drag as a view sees it, from its own corner.
    fn seen_by(&self, raw: Raw, over: &DragOver) -> Option<DragOver> {
        let Some(Node { kind: Kind::View(host), .. }) = self.tree.get(raw) else {
            return None;
        };
        Some(DragOver { at: host.local(over.at), ..over.clone() })
    }

    /// Something is dragged over the window. Returns what would become of it if it were dropped.
    pub fn drag_over(&mut self, over: DragOver) -> Option<Action> {
        // Whatever is dragged stands there now.
        self.tip_left();
        let asked = self.asked_at(&over);
        if self.guest.as_ref().is_some_and(|guest| guest.asked != asked) {
            self.drag_left();
        }
        let verdict = asked.map_or(Verdict::No, |asked| {
            let raw = match asked {
                Asked::Window => {
                    let rule = self.anywhere.as_ref();
                    return rule.map_or(Verdict::No, |rule| rule.accept.verdict(&over));
                }
                Asked::Between(raw) => return self.between_tabs(raw, Some(&over)),
                Asked::Widget(raw) => raw,
            };
            if let Some(seen) = self.seen_by(raw, &over) {
                let mut verdict = Verdict::No;
                self.with_view(raw, |view, cx, _| {
                    let (said, response) = view.drag_over(cx, Some(&seen));
                    verdict = said;
                    response
                });
                verdict
            } else if let Some(verdict) = self.tab_over(raw, Some(&over)) {
                verdict
            } else {
                self.rules.get(&raw).map_or(Verdict::No, |rule| rule.accept.verdict(&over))
            }
        });
        let verdict = verdict.checked(&over);
        let before = self.guest.as_ref().and_then(|guest| guest.verdict);
        if before != verdict {
            self.redraw_asked(asked);
        }
        self.guest = Some(Guest { over, asked, verdict, is_stale: false });
        verdict
    }

    /// Asks again, if something changed under a drag. `None` when nothing did.
    pub fn drag_again(&mut self) -> Option<Option<Action>> {
        let guest = self.guest.as_ref().filter(|guest| guest.is_stale)?;
        let over = guest.over.clone();
        Some(self.drag_over(over))
    }

    /// What was dragged has left the window, or was dropped.
    pub fn drag_left(&mut self) {
        let asked = self.guest.take().and_then(|guest| guest.asked);
        self.redraw_asked(asked);
        let raw = match asked {
            Some(Asked::Widget(raw)) => raw,
            Some(Asked::Between(raw)) => {
                self.between_tabs(raw, None);
                return;
            }
            Some(Asked::Window) | None => return,
        };
        self.tab_over(raw, None);
        if self.is_view(raw) {
            self.with_view(raw, |view, cx, _| view.drag_over(cx, None).1);
        }
    }

    fn redraw_asked(&mut self, asked: Option<Asked>) {
        match asked {
            Some(Asked::Window) => self.redraw_all(),
            Some(Asked::Between(raw) | Asked::Widget(raw)) => self.redraw(raw),
            None => {}
        }
    }

    /// Something is dropped. Returns the number to answer under, by `clipboard_answer`, and what to
    /// read; `None` refuses it.
    pub fn dropped(&mut self, over: &DragOver) -> Option<(u64, Want)> {
        let at = over.at;
        // What it said last may be long ago.
        let is_yes = self.drag_over(over.clone()).is_some();
        let asked = self.guest.as_ref().and_then(|guest| guest.asked).filter(|_| is_yes);
        let by_rule = |rule: &Rule<M>| {
            let message = Rc::clone(&rule.message);
            let message: OnGot<M> = Box::new(move |got| message(got));
            Some((rule.accept.formats.clone(), message))
        };
        let taking = asked.and_then(|asked| {
            let raw = match asked {
                Asked::Window => return by_rule(self.anywhere.as_ref()?),
                Asked::Between(raw) => return self.drop_between_tabs(raw, at),
                Asked::Widget(raw) => raw,
            };
            if let Some(seen) = self.seen_by(raw, over) {
                let mut taking = Taking::none();
                self.with_view(raw, |view, cx, _| {
                    taking = view.dropped(cx, &seen);
                    Response::none()
                });
                return taking.0;
            }
            if let Some(message) = self.drop_tab(raw, at) {
                return Some((vec![TAB.clone()], message));
            }
            by_rule(self.rules.get(&raw)?)
        });
        self.drag_left();
        let (formats, message) = taking?;
        self.last_read = self.last_read.saturating_add(1);
        self.readers.insert(self.last_read, Reader::Drop(message, at));
        Some((self.last_read, Want::FirstOf(formats)))
    }

    /// Whether this number is that of a drop, and not of a paste.
    pub(crate) fn is_drop(&self, number: u64) -> bool {
        matches!(self.readers.get(&number), Some(Reader::Drop(..)))
    }

    pub(crate) fn forget_read(&mut self, number: u64) {
        self.readers.remove(&number);
    }

    /// What a view wants to drag.
    pub(crate) const fn take_drag(&mut self) -> Option<Drag<M>> {
        self.drag.take()
    }
}
