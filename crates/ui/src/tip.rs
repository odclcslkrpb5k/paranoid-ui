//! Tips: a line of text by the widget the pointer rests on. A tip takes no input and stands in
//! nobody's way: a press, a key or the wheel takes it away until the pointer comes to another widget.

use std::time::Duration;

use paranoid_ui_base::{Canvas, Point, Rect, Size};

use crate::menu::{PopupId, PopupPlan};
use crate::tabs::TabId;
use crate::tree::{Id, Raw, UiError};
use crate::ui::Ui;
use crate::widget::Kind;

/// The pointer rests this long before a tip comes. GTK 3's.
const REST: Duration = Duration::from_millis(500);

/// And this long on the next widget, once one was there. GTK 3's.
const NEXT: Duration = Duration::from_millis(60);

/// What a tip is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Subject {
    raw: Raw,
    tab: Option<TabId>,
    /// The part of a view or an entry.
    part: Option<Rect>,
}

/// A tip on the screen.
#[derive(Clone, Debug)]
struct Shown {
    plan: PopupPlan,
    /// All of it, and as much as is drawn.
    text: String,
    line: String,
    damage: Rect,
}

#[derive(Debug, Default)]
pub(crate) struct Tip {
    /// What the pointer is on.
    subject: Option<Subject>,
    due: Option<Duration>,
    shown: Option<Shown>,
}

/// Tips.
impl<M: Clone + 'static> Ui<M> {
    /// Shows a line of text when the pointer rests on a widget. An empty one shows nothing. It may be
    /// changed at any time. A line that is very long is shortened in the middle.
    ///
    /// Shortened labels and tabs show the whole of their text by themselves, unless they are given
    /// something else to show here.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_tip<W>(&mut self, id: Id<W>, text: impl Into<String>) -> Result<(), UiError> {
        self.tree.get_mut(id.raw).ok_or(UiError::Gone)?.tip = text.into();
        Ok(())
    }

    /// What there is to say about the place under the pointer, with the rectangle it is about.
    fn tip_here(&self) -> Option<(Subject, Rect, String)> {
        let at = self.pointer;
        self.tree.walk(self.root).into_iter().rev().find_map(|raw| {
            let node = self.tree.get(raw).filter(|node| node.rect.contains(at))?;
            let subject = Subject { raw, tab: None, part: None };
            if let Kind::Tabs(bar) = &node.kind
                && let Some((tab, place, text)) = bar.tip(at, node.rect, &self.theme)
            {
                return Some((Subject { tab: Some(tab), ..subject }, place, text.to_owned()));
            }
            if let Kind::Entry(entry) = &node.kind
                && let Some(eye) = entry.eye(&self.theme, node.rect).filter(|eye| eye.contains(at))
                && self.tree.usable(raw)
            {
                let text = String::from(entry.eye_tip());
                return Some((Subject { part: Some(eye), ..subject }, eye, text));
            }
            if let Kind::View(host) = &node.kind
                && let Some((part, text)) = host.tip(at, &mut self.fonts.get())
            {
                return Some((Subject { part: Some(part), ..subject }, part, text));
            }
            if !node.tip.is_empty() {
                return Some((subject, node.rect, node.tip.clone()));
            }
            let Kind::Label(label) = &node.kind else {
                return None;
            };
            let is_cut = label.is_cut(&mut self.fonts.get(), node.rect.w());
            is_cut.then(|| (subject, node.rect, label.text.clone()))
        })
    }

    /// The pointer moved, with nothing held down.
    pub(crate) fn tip_pointer(&mut self) {
        let subject = self.tip_here().map(|(subject, ..)| subject);
        let was_shown = self.tip.shown.is_some();
        if subject == self.tip.subject {
            // Still not at rest.
            if self.tip.due.is_some() {
                self.tip.due = Some(self.clock.saturating_add(REST));
            }
            return;
        }
        let wait = if was_shown { NEXT } else { REST };
        let due = subject.map(|_| self.clock.saturating_add(wait));
        self.tip = Tip { subject, due, shown: None };
    }

    /// Takes the tip away, and brings none for the same widget.
    pub(crate) fn hide_tip(&mut self) {
        (self.tip.due, self.tip.shown) = (None, None);
    }

    /// The pointer is somewhere else.
    pub(crate) fn tip_left(&mut self) {
        self.tip = Tip::default();
    }

    pub(crate) const fn tip_due(&self) -> Option<Duration> {
        self.tip.due
    }

    pub(crate) fn tip_advance(&mut self) {
        if self.tip.due.is_some_and(|due| due <= self.clock) {
            self.tip.due = None;
            self.show_tip();
        }
    }

    /// Something changed under a tip: it is taken away, or says what is true now.
    pub(crate) fn check_tip(&mut self) {
        let Some(shown) = &self.tip.shown else {
            return;
        };
        let is_same = self.tip_here().is_some_and(|(subject, _, text)| {
            Some(subject) == self.tip.subject && text == shown.text
        });
        if !is_same {
            self.show_tip();
        }
    }

    fn show_tip(&mut self) {
        self.tip.shown = None;
        let Some((subject, rect, text)) = self.tip_here() else {
            return;
        };
        self.tip.subject = Some(subject);
        let mut fonts = self.fonts.get();
        let line = fonts.regular.shorten(&text, self.theme.tip_width.into()).into_owned();
        let inside = Size::new(fonts.regular.width(&line), fonts.regular.line_height());
        drop(fonts);
        let edge = i32::from(self.theme.bevel).saturating_add(self.theme.padding.into());
        self.last_popup = self.last_popup.saturating_add(1);
        let size = inside.grow(edge);
        let plan = PopupPlan {
            id: PopupId::new(self.last_popup),
            parent: None,
            // Below the widget, where the pointer is along it.
            anchor: Rect::new(self.pointer.x, rect.y(), 1, rect.h()),
            beside: false,
            is_tip: true,
            size,
        };
        self.tip.shown = Some(Shown { plan, text, line, damage: Rect::of(size) });
    }

    pub(crate) fn tip_plan(&self) -> Option<PopupPlan> {
        self.tip.shown.as_ref().map(|shown| shown.plan)
    }

    /// Notes that a part of the tip has to be drawn. False when this popup is no tip.
    pub(crate) fn tip_exposed(&mut self, id: PopupId, part: Rect) -> bool {
        let shown = self.tip.shown.as_mut().filter(|shown| shown.plan.id == id);
        shown.is_some_and(|shown| {
            shown.damage = shown.damage.union(part);
            true
        })
    }

    pub(crate) fn paint_tip(&mut self, id: PopupId, canvas: &mut Canvas) -> Option<Rect> {
        let shown = self.tip.shown.as_mut().filter(|shown| shown.plan.id == id)?;
        let whole = Rect::of(canvas.size());
        let damage = shown.damage.intersect(whole);
        shown.damage = Rect::default();
        let theme = &self.theme;
        let edge = i32::from(theme.bevel).saturating_add(theme.padding.into());
        let font = &mut self.fonts.get().regular;
        canvas.clipped(damage, |canvas| {
            canvas.fill(whole, theme.tip);
            canvas.thick_bevel(whole, theme.raised(), theme.bevel);
            let at = Point::new(edge, whole.middle(font.line_height()));
            font.draw(canvas, at.x, at.y, &shown.line, theme.text_on_tip);
        });
        Some(damage)
    }
}
