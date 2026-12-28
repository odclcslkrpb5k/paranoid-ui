//! The control: what is chosen, and an arrow that says there is more.

use std::collections::BTreeSet;
use std::fmt;

use paranoid_ui_base::{Button, Color, Key, Modifiers, Point, Rect, Size};

use super::popup::ListAsk;
use super::{Choice, ChoiceQuery, Source};
use crate::icons::Icon;
use crate::scrollbar::arrow;
use crate::theme::Theme;
use crate::view::{Axis, Context, Measure, Painter, Response, TextStyle, View, ViewEvent};

/// Around the text, and between a chip's text and its cross.
const PADDING: i32 = 5;
const GAP: i32 = 4;

/// Between chips, and around them.
const APART: i32 = 2;

/// The side of the cross on a chip.
const CROSS: i32 = 10;

type OnChange<M> = Box<dyn Fn(&[u64]) -> M>;

/// One of the chosen, as a small plate with a cross to take it away.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Chip {
    at: usize,
    place: Rect,
    text: String,
}

impl Chip {
    fn cross(&self) -> Rect {
        let side = self.place.h();
        self.place.skip_left(self.place.w().saturating_sub(side))
    }
}

/// Lets the user choose one of many, or with `several` some of them. It is a `View`: add it with `Ui::add_view`, whose size is
/// the least width, and change it with `Ui::update_view`. What is in the list follows the user's typing with `searchable`, and
/// may be fetched when it is wanted: `on_want`. For a text that may be something else as well, see `Entry::choices`.
///
/// ```
/// use paranoid_ui::{Choice, Dropdown};
///
/// #[derive(Clone)]
/// enum Message {
///     Colours(Vec<u64>),
/// }
///
/// let colours = Choice::numbered(["Amber", "Blue", "Green"]);
/// let one = Dropdown::new(colours.clone()).choose(&[1]).on_change(|keys| Message::Colours(keys.to_vec()));
/// let some = Dropdown::new(colours).several().searchable().hint("Any colour").on_change(|keys| Message::Colours(keys.to_vec()));
/// ```
pub struct Dropdown<M> {
    pub(super) source: Source<M>,
    /// Whole, for one may not be among those that are here now.
    chosen: Vec<Choice>,
    is_several: bool,
    is_searchable: bool,
    lines: usize,
    hint: String,
    on_change: Option<OnChange<M>>,
    /// Its list is open. It keeps its height until that is closed, or the list would lie over it.
    pub(super) is_open: bool,
    room: Size,
    line: i32,
    arrow: i32,
    chips: Vec<Chip>,
    /// How many of the chosen have no room, and where that is said.
    more: Option<(usize, Rect)>,
    /// The height that all of it needs.
    height: i32,
    /// The most that it takes to show the widest text whole.
    fitting: Option<i32>,
    /// What that text takes with what is around it, and with which fonts it was measured.
    widest: Option<(u64, i32)>,
    /// The chip that the keyboard is at.
    lit: Option<usize>,
    /// The cross that the button went down on, and whether the pointer is still there.
    held: Option<(usize, bool)>,
}

impl<M> fmt::Debug for Dropdown<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dropdown").field("chosen", &self.chosen.len()).finish_non_exhaustive()
    }
}

impl<M: 'static> Dropdown<M> {
    #[must_use]
    pub const fn new(choices: Vec<Choice>) -> Self {
        Self {
            source: Source::new(choices),
            chosen: Vec::new(),
            is_several: false,
            is_searchable: false,
            lines: 3,
            hint: String::new(),
            on_change: None,
            is_open: false,
            room: Size::new(0, 0),
            line: 0,
            arrow: 0,
            chips: Vec::new(),
            more: None,
            height: 0,
            fitting: None,
            widest: None,
            lit: None,
            held: None,
        }
    }

    /// Lets the user choose any number of them. Each is shown as a chip with a cross, and the list stays open.
    #[must_use]
    pub const fn several(mut self) -> Self {
        self.is_several = true;
        self
    }

    /// Puts a field above the list to search in.
    #[must_use]
    pub const fn searchable(mut self) -> Self {
        self.is_searchable = true;
        self
    }

    /// Has the choices fetched when they are wanted: when the list opens, when something else is searched for, and when the
    /// user comes to the end of those that are here. Answer with `supply`, or with `refuse`.
    #[must_use]
    pub fn on_want(mut self, message: impl Fn(ChoiceQuery) -> M + 'static) -> Self {
        self.source.fetch(message);
        self
    }

    /// What it shows, dimmed, while nothing is chosen.
    #[must_use]
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }

    /// With `several`, how many lines of chips are shown at most, and then how many more there are. Without this, 3.
    #[must_use]
    pub fn lines(mut self, lines: usize) -> Self {
        self.lines = lines.max(1);
        self
    }

    /// Makes it as wide as its widest choice needs, in whatever font the user has, but no wider than `most` pixels: a text may come from
    /// a stranger, and must not push the rest out of the window. What `add_view` was told is the least all the same. Choices that are
    /// fetched do not count until they are chosen, as it would change its width while the user reads them.
    #[must_use]
    pub const fn fitting(mut self, most: i32) -> Self {
        self.fitting = Some(most);
        self
    }

    /// Chooses those with these keys at the start. Of choices that are fetched, use `chosen`.
    #[must_use]
    pub fn choose(mut self, keys: &[u64]) -> Self {
        let found = keys.iter().filter_map(|&key| self.source.find(key).cloned()).collect();
        self.set(found);
        self
    }

    /// Has these chosen at the start, whether they are in the list or not.
    #[must_use]
    pub fn chosen(mut self, choices: Vec<Choice>) -> Self {
        self.set(choices);
        self
    }

    /// The message when the user has chosen: the keys of all that are chosen now, in the order in which they were.
    #[must_use]
    pub fn on_change(mut self, message: impl Fn(&[u64]) -> M + 'static) -> Self {
        self.on_change = Some(Box::new(message));
        self
    }

    /// Everything that is chosen now.
    #[must_use]
    pub fn all_chosen(&self) -> &[Choice] {
        &self.chosen
    }

    /// The first that is chosen: the only one without `several`.
    #[must_use]
    pub fn chosen_key(&self) -> Option<u64> {
        self.chosen.first().map(Choice::key)
    }

    /// Chooses something else. Sends no message.
    pub fn set_chosen(&mut self, choices: Vec<Choice>) -> Response<M> {
        self.set(choices);
        Response::none().layout().list(ListAsk::Refresh)
    }

    /// Gives other choices to choose from. What is chosen stays so.
    pub fn set_choices(&mut self, choices: Vec<Choice>) -> Response<M> {
        self.source.replace(choices);
        self.widest = None;
        let response = Response::none().list(ListAsk::Refresh);
        if self.fitting.is_some() { response.layout() } else { response }
    }

    /// Answers the message of `on_want`, and says whether there are more than these. An answer to an older question is dropped.
    pub fn supply(
        &mut self,
        query: &ChoiceQuery,
        choices: Vec<Choice>,
        has_more: bool,
    ) -> Response<M> {
        if self.source.supply(query, choices, has_more) {
            Response::none().list(ListAsk::Refresh)
        } else {
            Response::none()
        }
    }

    /// Says in the list why there is nothing. The user can try again there.
    pub fn refuse(&mut self, query: &ChoiceQuery, why: &str) -> Response<M> {
        if self.source.refuse(query, why) {
            Response::none().list(ListAsk::Refresh)
        } else {
            Response::none()
        }
    }

    fn set(&mut self, choices: Vec<Choice>) {
        let mut here = BTreeSet::new();
        self.chosen = choices.into_iter().filter(|choice| here.insert(choice.key)).collect();
        if !self.is_several {
            self.chosen.truncate(1);
        }
        (self.lit, self.held, self.widest) = (None, None, None);
    }

    /// Its list is gone, so it may take another size.
    pub(super) const fn closed(&mut self) {
        (self.is_open, self.widest) = (false, None);
    }

    pub(super) const fn is_several(&self) -> bool {
        self.is_several
    }

    pub(super) const fn is_searchable(&self) -> bool {
        self.is_searchable
    }

    pub(super) fn keys(&self) -> BTreeSet<u64> {
        self.chosen.iter().map(Choice::key).collect()
    }

    fn has(&self, key: u64) -> bool {
        self.chosen.iter().any(|choice| choice.key == key)
    }

    /// The user has chosen this in the list, or no longer.
    pub(super) fn pick(&mut self, at: usize) -> Response<M> {
        let Some(choice) = self.source.get(at).cloned() else {
            return Response::none();
        };
        if !self.is_several {
            if self.has(choice.key) {
                return Response::none();
            }
            self.set(vec![choice]);
        } else if self.has(choice.key) {
            self.chosen.retain(|other| other.key != choice.key);
        } else {
            self.chosen.push(choice);
        }
        self.changed()
    }

    fn remove(&mut self, at: usize) -> Response<M> {
        if at >= self.chosen.len() {
            return Response::none();
        }
        self.chosen.remove(at);
        if !self.is_open {
            self.widest = None;
        }
        self.lit = self.lit.and_then(|_| self.chosen.len().checked_sub(1)).map(|last| at.min(last));
        self.changed().list(ListAsk::Refresh)
    }

    fn changed(&mut self) -> Response<M> {
        self.held = None;
        let response = Response::none().layout();
        match &self.on_change {
            Some(message) => {
                let keys: Vec<u64> = self.chosen.iter().map(Choice::key).collect();
                response.message(message(&keys))
            }
            None => response,
        }
    }

    /// The width of the widest text with what is around it, or `most` as soon as that is reached.
    fn measure_widest(&self, text: &mut Measure<'_>, most: i32) -> i32 {
        let regular = TextStyle::Regular;
        let around = PADDING.saturating_mul(2);
        // A chip has its cross, and room around it.
        let chip = text.line_height(regular).saturating_add(2 + PADDING + APART * 2);
        let around_choice = if self.is_several { chip } else { around };
        let mut widest = text.width(regular, &self.hint).saturating_add(around);
        let here: &[Choice] = if self.source.is_fetched() { &[] } else { &self.source.all };
        for choice in here.iter().chain(&self.chosen) {
            if widest >= most {
                return most;
            }
            let picture = choice.picture.as_ref().filter(|_| !self.is_several);
            let picture = picture.map_or(0, |picture| picture.size().w().saturating_add(GAP));
            let w = text.width(regular, &choice.text).saturating_add(picture);
            widest = widest.max(w.saturating_add(around_choice));
        }
        widest.min(most)
    }

    /// The room for what is chosen, beside the arrow.
    fn inside(&self) -> Rect {
        let w = self.room.w().saturating_sub(self.arrow).max(0);
        Rect::new(0, 0, w, self.room.h())
    }

    const fn chip_height(&self) -> i32 {
        self.line.saturating_add(2)
    }

    /// The height of so many lines of chips.
    fn height_of(&self, lines: usize) -> i32 {
        let line = self.chip_height().saturating_add(APART);
        let lines = i32::try_from(lines).unwrap_or(i32::MAX);
        line.saturating_mul(lines).saturating_add(APART)
    }

    /// Puts the chips into lines. Those that have no room are counted: while the list is open there are no more lines than
    /// before, and the chips that are there stay where they are.
    fn place_chips(&mut self, text: &mut Measure<'_>) {
        let (all, height) = (self.inside(), self.chip_height());
        let widest = all.w().saturating_sub(APART.saturating_mul(2)).max(0);
        let mut chips: Vec<(usize, Chip)> = Vec::new();
        let (mut line, mut x) = (0_usize, APART);
        for (at, choice) in self.chosen.iter().enumerate() {
            let around = PADDING.saturating_add(height);
            let shown =
                text.cut(TextStyle::Regular, &choice.text, widest.saturating_sub(around).max(0));
            let w = text.width(TextStyle::Regular, &shown).saturating_add(around).min(widest);
            if x > APART && x.saturating_add(w).saturating_add(APART) > all.w() {
                (line, x) = (line.saturating_add(1), APART);
            }
            chips.push((line, Chip { at, place: Rect::new(x, 0, w, height), text: shown }));
            x = x.saturating_add(w).saturating_add(APART);
        }
        let count = if chips.is_empty() { 1 } else { line.saturating_add(1) };
        if !self.is_open {
            self.height = self.height_of(count.min(self.lines));
        }
        // How many lines have room now, whatever they need.
        let step = height.saturating_add(APART).max(1);
        let fit = self.room.h().saturating_sub(APART).checked_div(step).unwrap_or(1).max(1);
        let fit = usize::try_from(fit).unwrap_or(1).min(count);
        let used = self.height_of(fit);
        let top = all.middle(used).max(0).saturating_add(APART);
        self.more = None;
        self.chips = chips
            .into_iter()
            .filter(|(line, _)| *line < fit)
            .map(|(line, chip)| {
                let down = i32::try_from(line).unwrap_or(i32::MAX);
                let y = top.saturating_add(down.saturating_mul(step));
                Chip { place: chip.place.moved(0, y), ..chip }
            })
            .collect();
        if count > fit {
            self.say_more(text);
        }
    }

    /// Says at the end of the last line how many of the chosen are not shown.
    fn say_more(&mut self, text: &mut Measure<'_>) {
        let all = self.inside();
        loop {
            let left = self.chosen.len().saturating_sub(self.chips.len());
            let w = text.width(TextStyle::Regular, &more_text(left));
            let Some(last) = self.chips.last().map(|chip| chip.place) else {
                return;
            };
            let x = last.right().saturating_add(GAP);
            let is_first = self.chips.len() == 1;
            if is_first || x.saturating_add(w) <= all.w() {
                self.more = Some((left, Rect::new(x, last.y(), w, last.h())));
                return;
            }
            self.chips.pop();
        }
    }

    fn cross_at(&self, at: Point) -> Option<usize> {
        self.chips.iter().find(|chip| chip.cross().contains(at)).map(|chip| chip.at)
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        let is_plain = held == Modifiers::default();
        let last = self.chosen.len().checked_sub(1).filter(|_| self.is_several);
        if key == Key::F(4) && is_plain
            || matches!(key, Key::Up | Key::Down) && !held.ctrl && !held.logo && !held.shift
        {
            return Response::none().list(ListAsk::Open(None));
        }
        if !held.types() {
            return Response::unused();
        }
        if matches!(key, Key::Left | Key::Right) && last.is_some() {
            let last = last.unwrap_or(0);
            self.lit = match self.lit {
                // From the end, as from behind a text.
                None if key == Key::Left => Some(last),
                Some(lit) if key == Key::Left => Some(lit.saturating_sub(1)),
                Some(lit) if lit < last => Some(lit.saturating_add(1)),
                None | Some(_) => None,
            };
            return Response::none().redraw();
        }
        if matches!(key, Key::Backspace | Key::Delete) && last.is_some() {
            return match self.lit {
                Some(lit) => self.remove(lit),
                // The first press shows what the second takes away.
                None if key == Key::Backspace => {
                    self.lit = last;
                    Response::none().redraw()
                }
                None => Response::none(),
            };
        }
        let Key::Char(typed) = key else {
            return Response::unused();
        };
        Response::none().list(ListAsk::Open((typed != ' ').then_some(typed)))
    }

    fn paint_chip(&self, theme: &Theme, painter: &mut Painter<'_>, chip: &Chip, is_shown: bool) {
        let is_lit = is_shown && self.lit == Some(chip.at);
        let (fill, ink) = if is_lit {
            (theme.selected, theme.text_on_selected)
        } else {
            (theme.face, theme.text)
        };
        painter.fill(chip.place, fill);
        painter.edge(chip.place, theme.raised(), theme.bevel);
        let at = Point::new(chip.place.x().saturating_add(PADDING), chip.place.middle(self.line));
        painter.text(at, TextStyle::Regular, &chip.text, ink);
        let cross = chip.cross();
        if self.held == Some((chip.at, true)) {
            painter.fill(cross.inset(theme.bevel.into()), theme.active);
        }
        let at = Point::new(cross.center(CROSS), cross.middle(CROSS));
        painter.icon(at, Icon::Cross, CROSS, ink);
    }
}

fn more_text(count: usize) -> String {
    format!("and {count} more")
}

impl<M: 'static> View<M> for Dropdown<M> {
    fn height(&self, theme: &Theme, text: &mut Measure<'_>) -> i32 {
        let edges = i32::from(theme.bevel).saturating_mul(2);
        // As high as an entry beside it.
        let padding = i32::from(theme.padding).saturating_mul(2);
        let line = text.line_height(TextStyle::Regular).max(text.line_height(TextStyle::Bold));
        self.height.max(line.saturating_add(padding)).saturating_add(edges)
    }

    fn width(&mut self, theme: &Theme, text: &mut Measure<'_>) -> i32 {
        let Some(most) = self.fitting else {
            return 0;
        };
        let generation = text.generation();
        let widest = match self.widest {
            Some((of, widest)) if of == generation => widest,
            Some(_) | None => self.measure_widest(text, most),
        };
        self.widest = Some((generation, widest));
        let edges = i32::from(theme.bevel).saturating_mul(2);
        widest.saturating_add(theme.scrollbar.into()).saturating_add(edges).min(most)
    }

    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        (self.room, self.arrow) = (cx.size, cx.theme.scrollbar.into());
        self.line = text.line_height(TextStyle::Regular);
        let before = self.height;
        if self.is_several {
            self.place_chips(text);
        }
        // Another number of lines moves what is around it.
        if self.height == before { Response::none() } else { Response::none().layout() }
    }

    /// The whole of a text that is cut.
    fn tip_measured(&self, at: Point, text: &mut Measure<'_>) -> Option<(Rect, String)> {
        if !self.is_several {
            let choice = self.chosen.first().filter(|_| self.inside().contains(at))?;
            let room = self.inside().w().saturating_sub(PADDING.saturating_mul(2));
            let is_cut = text.width(TextStyle::Regular, &choice.text) > room;
            return is_cut.then(|| (self.inside(), choice.text.clone()));
        }
        if let Some((_, place)) = self.more.filter(|(_, place)| place.contains(at)) {
            let hidden = self.chosen.iter().skip(self.chips.len()).map(Choice::text);
            return Some((place, hidden.collect::<Vec<_>>().join(", ")));
        }
        let chip = self.chips.iter().find(|chip| chip.place.contains(at))?;
        let choice = self.chosen.get(chip.at)?;
        (choice.text != chip.text).then(|| (chip.place, choice.text.clone()))
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Pressed { at, button: Button::Left, .. } => {
                self.lit = None;
                if let Some(cross) = self.cross_at(at) {
                    self.held = Some((cross, true));
                    return Response::none().redraw();
                }
                Response::none().redraw().list(ListAsk::Turn)
            }
            ViewEvent::Moved { at, .. } => {
                let Some((cross, was_on)) = self.held else {
                    return Response::none();
                };
                let is_on = self.cross_at(at) == Some(cross);
                self.held = Some((cross, is_on));
                if is_on == was_on { Response::none() } else { Response::none().redraw() }
            }
            ViewEvent::Released { at, button: Button::Left } => {
                match self.held.take() {
                    // Let go elsewhere, it was not meant.
                    Some((cross, _)) if self.cross_at(at) == Some(cross) => self.remove(cross),
                    Some(_) => Response::none().redraw(),
                    None => Response::none(),
                }
            }
            ViewEvent::Cancelled => {
                self.held = None;
                Response::none().redraw()
            }
            ViewEvent::Focus(_) => {
                self.lit = None;
                Response::none().redraw()
            }
            ViewEvent::Key(key, held) => self.key(key, held),
            // A wheel over it changes nothing: the user means the page it is on.
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::Wheel { .. }
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollTo(_)
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        let all = Rect::of(self.room);
        let (fill, ink) = match (cx.enabled, cx.focused && !self.is_several) {
            (false, _) => (theme.field_disabled, theme.text_disabled),
            (true, true) => (theme.active, theme.text_on_active),
            (true, false) => (theme.field, theme.text_on_field),
        };
        painter.fill(all, fill);
        let inside = self.inside();
        self.paint_chosen(cx, painter, inside, (ink, fill));
        let sign = all.skip_left(inside.w());
        let (face, edges) = if self.is_open {
            (theme.active, theme.sunken())
        } else {
            (theme.face, theme.raised())
        };
        painter.fill(sign, face);
        painter.edge(sign, edges, theme.bevel);
        painter.arrow(sign, Axis::Vertical, true, if cx.enabled { theme.text } else { ink });
        if cx.focus_visible {
            painter.dotted(inside.inset(1), ink);
        }
    }
}

impl<M: 'static> Dropdown<M> {
    fn paint_chosen(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        inside: Rect,
        (ink, fill): (Color, Color),
    ) {
        let w = inside.w().saturating_sub(PADDING.saturating_mul(2)).max(0);
        let room = Rect::new(PADDING, 0, w, inside.h());
        let at = Point::new(room.x(), room.middle(self.line));
        if self.chosen.is_empty() {
            let hint = painter.measure().cut(TextStyle::Regular, &self.hint, room.w());
            painter.text(at, TextStyle::Regular, &hint, ink.over(fill, 0xa0));
            return;
        }
        if self.is_several {
            painter.clipped(inside, |painter| {
                for chip in &self.chips {
                    self.paint_chip(cx.theme, painter, chip, cx.focused);
                }
                if let Some((count, place)) = self.more {
                    let at = Point::new(place.x(), place.middle(self.line));
                    painter.text(at, TextStyle::Regular, &more_text(count), ink);
                }
            });
            return;
        }
        let Some(choice) = self.chosen.first() else {
            return;
        };
        painter.clipped(room, |painter| {
            let mut at = at;
            if let Some(picture) = &choice.picture {
                let place = Point::new(at.x, room.middle(picture.size().h()));
                painter.image(place, picture);
                at.x = at.x.saturating_add(picture.size().w()).saturating_add(GAP);
            }
            let left = room.right().saturating_sub(at.x).max(0);
            let text = painter.measure().cut(TextStyle::Regular, &choice.text, left);
            painter.text(at, TextStyle::Regular, &text, ink);
        });
    }
}

/// The arrow of a control that opens a list.
pub(super) fn paint_arrow(
    canvas: &mut paranoid_ui_base::Canvas,
    theme: &Theme,
    place: Rect,
    is_open: bool,
    enabled: bool,
) {
    let (face, edges) =
        if is_open { (theme.active, theme.sunken()) } else { (theme.face, theme.raised()) };
    canvas.fill(place, face);
    canvas.thick_bevel(place, edges, theme.bevel);
    let ink = if enabled { theme.text } else { theme.text_disabled };
    arrow(canvas, place, Axis::Vertical, true, ink);
}
