//! A pointer that goes away while it rests: over a film, say.

use std::fmt;
use std::time::Duration;

use paranoid_ui_base::Event;

use crate::ui::Ui;

type OnRest<M> = Box<dyn Fn(bool) -> Option<M>>;

/// What an application asked for, and how it stands.
pub(crate) struct Rest<M> {
    after: Duration,
    message: OnRest<M>,
    /// When it goes away, by the clock of the window.
    due: Option<Duration>,
    is_hidden: bool,
}

impl<M> fmt::Debug for Rest<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rest").field("is_hidden", &self.is_hidden).finish_non_exhaustive()
    }
}

impl<M> Rest<M> {
    pub(crate) const fn due(&self) -> Option<Duration> {
        self.due
    }
}

/// The resting pointer.
impl<M: Clone + 'static> Ui<M> {
    /// Hides the pointer once it has rested for so long, until it moves over the window, a button goes down or a
    /// wheel turns. Not while a button is held or a menu is open. `message` hears of both, so that
    /// whatever is only there for the pointer can go and come with it.
    ///
    /// Outside the window it rests as well, wherever it is: controls over a film go when the user has the mouse on
    /// another monitor, and when the window opens elsewhere.
    pub fn hide_pointer(&mut self, after: Duration, message: impl Fn(bool) -> Option<M> + 'static) {
        self.show_pointer();
        let due = Some(self.clock.saturating_add(after));
        self.rest = Some(Rest { after, message: Box::new(message), due, is_hidden: false });
    }

    /// Lets the pointer stay from now on.
    pub fn show_pointer(&mut self) {
        self.set_hidden(false);
        self.rest = None;
    }

    pub(crate) fn is_pointer_hidden(&self) -> bool {
        self.rest.as_ref().is_some_and(|rest| rest.is_hidden)
    }

    fn set_hidden(&mut self, is_hidden: bool) {
        if let Some(rest) = self.rest.as_mut().filter(|rest| rest.is_hidden != is_hidden) {
            rest.is_hidden = is_hidden;
            self.messages.extend((rest.message)(is_hidden));
        }
    }

    /// Before an event is dealt with: whether the user has the mouse in hand.
    pub(crate) fn rest_event(&mut self, event: Event) {
        let is_used = match event {
            // A window that opens or goes under it has the server tell where it is, too.
            Event::PointerMoved(at) => at != self.pointer || !self.pointer_inside,
            Event::Pressed(..) | Event::Released(..) | Event::Wheel(..) | Event::WheelAside(..) => {
                true
            }
            Event::PointerLeft
            | Event::Resized(_)
            | Event::Exposed(_)
            | Event::Key(..)
            | Event::KeyDown(_)
            | Event::KeyRepeats
            | Event::Fingers(_)
            | Event::NoHold
            | Event::Active(_)
            | Event::Fullscreen(_)
            | Event::CloseRequested => false,
        };
        if is_used {
            self.set_hidden(false);
            if let Some(rest) = &mut self.rest {
                rest.due = Some(self.clock.saturating_add(rest.after));
            }
        }
    }

    pub(crate) fn rest_advance(&mut self) {
        let is_needed = self.is_held() || self.has_popup();
        let Some(rest) = &mut self.rest else {
            return;
        };
        if rest.due.is_none_or(|due| due > self.clock) {
            return;
        }
        rest.due = is_needed.then(|| self.clock.saturating_add(rest.after));
        self.set_hidden(!is_needed);
    }

    const fn is_held(&self) -> bool {
        self.pressed.is_some() || self.capture.is_some() || self.hold.is_some()
    }
}
