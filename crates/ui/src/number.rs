//! Entries for whole numbers: `Entry::number`. The text may be anything on the way to a number; what
//! the application reads is always one within the range.

use std::ops::RangeInclusive;
use std::time::Duration;

use paranoid_ui_base::{Canvas, Key, Modifiers, Point, Rect};

use crate::scrollbar::arrow;
use crate::theme::Theme;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::view::Axis;
use crate::widget::{Entry, Kind};

/// Holding an arrow steps again after this long, and then this often.
const REPEAT_AFTER: Duration = Duration::from_millis(400);
const REPEAT_EVERY: Duration = Duration::from_millis(50);

/// Steps at a press of Page Up or Page Down.
const PAGE: i64 = 10;

pub(crate) type OnNumber<M> = Box<dyn Fn(i64) -> M>;

/// What an entry for numbers has besides its text.
pub(crate) struct Number<M> {
    least: i64,
    most: i64,
    step: i64,
    /// The last number the text was, for when it is none.
    pub(crate) value: i64,
    message: Option<OnNumber<M>>,
}

impl<M> Number<M> {
    fn new(range: &RangeInclusive<i64>) -> Self {
        let (least, most) = (*range.start(), (*range.end()).max(*range.start()));
        Self { least, most, step: 1, value: least, message: None }
    }

    /// Starts with what a text stands for.
    pub(crate) fn set(&mut self, text: &str) {
        self.value = self.read(text);
    }

    /// Whether a character can be in a number here.
    pub(crate) const fn takes(&self, c: char) -> bool {
        c.is_ascii_digit() || (c == '-' && self.least < 0)
    }

    /// The number that a text stands for: the nearest there is, or the last one if it is none.
    fn read(&self, text: &str) -> i64 {
        // Too long for an `i64` is still too large, or too small.
        let is_digits =
            |digits: &str| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit());
        let number = text.parse().ok().or_else(|| match text.strip_prefix('-') {
            Some(digits) => is_digits(digits).then_some(i64::MIN),
            None => is_digits(text).then_some(i64::MAX),
        });
        number.map_or(self.value, |number: i64| number.clamp(self.least, self.most))
    }
}

/// An arrow of an entry for numbers that is held down.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spin {
    raw: Raw,
    up: bool,
    pub(crate) due: Duration,
}

impl Spin {
    pub(crate) const fn raw(&self) -> Raw {
        self.raw
    }
}

impl<M> Entry<M> {
    /// For a whole number in a range. It has arrows, and the Up and Down keys step it. It begins with
    /// the least, unless `value` says otherwise afterwards.
    #[must_use]
    pub fn number(mut self, range: &RangeInclusive<i64>) -> Self {
        let number = Number::new(range);
        self.line.set(&number.value.to_string(), self.max);
        let widest = number.least.to_string().len().max(number.most.to_string().len());
        self.columns = u16::try_from(widest).unwrap_or(u16::MAX);
        self.number = Some(number);
        self
    }

    /// How far one step goes. Without this, 1.
    #[must_use]
    pub const fn step(mut self, step: i64) -> Self {
        if let Some(number) = &mut self.number {
            number.step = step;
        }
        self
    }

    /// The message when the user has changed the number.
    #[must_use]
    pub fn on_number(mut self, message: impl Fn(i64) -> M + 'static) -> Self {
        if let Some(number) = &mut self.number {
            number.message = Some(Box::new(message));
        }
        self
    }

    /// Where the two arrows are, in an entry of this size: up, then down.
    pub(crate) fn arrows(&self, theme: &Theme, rect: Rect) -> Option<[Rect; 2]> {
        // The eye is there for a secret number. The keys still step it.
        self.number.as_ref().filter(|_| !self.secret)?;
        let inside = rect.inset(theme.bevel.into());
        let width = i32::from(theme.scrollbar).min(inside.w());
        let all = inside.skip_left(inside.w().saturating_sub(width));
        let half = all.h() / 2;
        let up = Rect::new(all.x(), all.y(), all.w(), half);
        Some([up, all.skip_top(half)])
    }

    pub(crate) fn paint_arrows(
        &self,
        canvas: &mut Canvas,
        theme: &Theme,
        rect: Rect,
        held: Option<bool>,
        enabled: bool,
    ) {
        let ink = if enabled { theme.text } else { theme.text_disabled };
        for (place, up) in self.arrows(theme, rect).into_iter().flatten().zip([true, false]) {
            let is_held = held == Some(up);
            let edges = if is_held { theme.sunken() } else { theme.raised() };
            canvas.fill(place, if is_held { theme.active } else { theme.face });
            canvas.thick_bevel(place, edges, theme.bevel);
            arrow(canvas, place, Axis::Vertical, !up, ink);
        }
    }
}

/// Numbers.
impl<M: Clone + 'static> Ui<M> {
    fn number_in(&mut self, raw: Raw) -> Option<&mut Entry<M>> {
        match self.tree.get_mut(raw) {
            Some(Node { kind: Kind::Entry(entry), .. }) if entry.number.is_some() => Some(entry),
            _ => None,
        }
    }

    /// The number in an entry made with `Entry::number`: always one in its range, whatever is typed
    /// there just now. 0 for any other entry.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn number(&self, id: Id<Entry<M>>) -> Result<i64, UiError> {
        let entry = self.get(id)?;
        Ok(entry.number.as_ref().map_or(0, |number| number.read(entry.text())))
    }

    /// Changes the number in an entry, to the nearest there is. Sends no message.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_number(&mut self, id: Id<Entry<M>>, to: i64) -> Result<(), UiError> {
        self.get(id)?;
        self.write_number(id.raw, to);
        Ok(())
    }

    /// True when it changed.
    fn write_number(&mut self, raw: Raw, to: i64) -> bool {
        let Some(entry) = self.number_in(raw) else {
            return false;
        };
        let Some(number) = &mut entry.number else {
            return false;
        };
        let before = number.value;
        number.value = to.clamp(number.least, number.most);
        let (text, is_new) = (number.value.to_string(), number.value != before);
        if entry.line.text() != text {
            entry.line.set(&text, entry.max);
        }
        self.redraw(raw);
        is_new
    }

    /// The text changed: tells the application if it is another number now.
    pub(crate) fn number_typed(&mut self, raw: Raw) {
        if let Some(entry) = self.number_in(raw)
            && let Some(number) = &mut entry.number
        {
            let now = number.read(entry.line.text());
            if number.value != now {
                number.value = now;
                let message = number.message.as_ref().map(|message| message(now));
                self.messages.extend(message);
            }
        }
    }

    /// Writes out the number that the text of an entry stands for, once the user is done with it.
    pub(crate) fn number_done(&mut self, raw: Raw) {
        if let Some(entry) = self.number_in(raw)
            && let Some(to) = entry.number.as_ref().map(|number| number.read(entry.line.text()))
        {
            self.write_number(raw, to);
        }
    }

    pub(crate) fn step_number(&mut self, raw: Raw, steps: i64) {
        let Some(entry) = self.number_in(raw) else {
            return;
        };
        let Some(number) = &entry.number else {
            return;
        };
        let to = number.read(entry.line.text()).saturating_add(number.step.saturating_mul(steps));
        if self.write_number(raw, to)
            && let Some(Entry { number: Some(number), .. }) = self.number_in(raw)
        {
            let message = number.message.as_ref().map(|message| message(number.value));
            self.messages.extend(message);
        }
    }

    /// False when this is no entry for numbers, or has no use for the key.
    pub(crate) fn key_to_number(&mut self, raw: Raw, key: Key, held: Modifiers) -> bool {
        if self.number_in(raw).is_none() || !held.types() {
            return false;
        }
        let steps = if key == Key::Up {
            1
        } else if key == Key::Down {
            -1
        } else if key == Key::PageUp {
            PAGE
        } else if key == Key::PageDown {
            PAGE.saturating_neg()
        } else {
            return false;
        };
        self.step_number(raw, steps);
        true
    }

    /// A press on one of the arrows. False when it is on none.
    pub(crate) fn press_number(&mut self, raw: Raw, at: Point) -> bool {
        let Some(Node { kind: Kind::Entry(entry), rect, .. }) = self.tree.get(raw) else {
            return false;
        };
        let arrows = entry.arrows(&self.theme, *rect);
        let Some(which) = arrows.and_then(|both| both.iter().position(|a| a.contains(at))) else {
            return false;
        };
        let up = which == 0;
        self.spin = Some(Spin { raw, up, due: self.clock.saturating_add(REPEAT_AFTER) });
        self.step_number(raw, if up { 1 } else { -1 });
        true
    }

    /// The arrow that is held down, with the pointer still on it.
    pub(crate) fn held_arrow(&self) -> Option<(Raw, bool)> {
        let Spin { raw, up, .. } = self.spin?;
        let Some(Node { kind: Kind::Entry(entry), rect, .. }) = self.tree.get(raw) else {
            return None;
        };
        let [above, below] = entry.arrows(&self.theme, *rect)?;
        (if up { above } else { below }).contains(self.pointer).then_some((raw, up))
    }

    pub(crate) fn spin_advance(&mut self) {
        let Some(spin) = self.spin.filter(|spin| spin.due <= self.clock) else {
            return;
        };
        self.spin = Some(Spin { due: self.clock.saturating_add(REPEAT_EVERY), ..spin });
        if self.held_arrow().is_some() && self.tree.usable(spin.raw) {
            self.step_number(spin.raw, if spin.up { 1 } else { -1 });
        }
    }

    pub(crate) fn end_spin(&mut self) -> bool {
        let spin = self.spin.take();
        if let Some(spin) = spin {
            self.redraw(spin.raw);
        }
        spin.is_some()
    }
}
