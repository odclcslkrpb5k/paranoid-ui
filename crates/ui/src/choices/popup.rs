//! The list that opens by a control: a window within the window, which is a `Ui` of its own with a `List` and perhaps an `Entry`
//! to search with. So both do here what they do elsewhere. It is shown as a menu is, and like one it has the mouse and the
//! keyboard while it is open.

use std::any::Any;
use std::fmt;
use std::time::Duration;

use paranoid_ui_base::{Button, Canvas, Event, Key, Modifiers, Rect, Size};

use super::{Choice, Dropdown, Source};
use crate::clipboard::{ClipboardAsk, Reader};
use crate::list::{List, ListRow};
use crate::menu::{PopupId, PopupPlan};
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::view::{Measure, Response, TextStyle, View as _};
use crate::widget::{Entry, Kind};
use crate::writing::{WriteSpot, Written};

/// How many rows are in sight, if there are as many.
const ROWS: usize = 10;

/// So many are measured for its width. Far longer ones further down are cut.
const MEASURED: usize = 500;

/// The widest that it gets for a long text. It is never narrower than its control.
const WIDEST: i32 = 600;

/// This long after the last letter what was typed is asked for. Each question may go to another computer.
const REST: Duration = Duration::from_millis(200);

/// Letters typed within this time are the start of one word.
const WORD: Duration = Duration::from_secs(1);

/// What a view wants done about its list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListAsk {
    /// Opens it, with a letter that was typed.
    Open(Option<char>),
    /// Opens it or closes it.
    Turn,
    /// There is something else in it.
    Refresh,
}

/// What happens in the popup.
#[derive(Clone, Copy, Debug)]
enum News {
    Typed,
    Picked(usize),
}

/// The open list.
pub(crate) struct OpenList {
    owner: Raw,
    plan: PopupPlan,
    /// What it got: the screen may be smaller.
    size: Size,
    ui: Box<Ui<News>>,
    list: Id<List<News>>,
    search: Option<Id<Entry<News>>>,
    /// Which choice is in which row. One row more says what there is to say.
    shown: Vec<usize>,
    /// What was typed when the rows were last chosen.
    text: String,
    is_several: bool,
    /// It only suggests: any text will do.
    is_free: bool,
    /// When what was typed is to be asked for.
    ask_at: Option<Duration>,
    /// Letters typed without a field for them, and when the last came.
    word: (String, Duration),
}

impl fmt::Debug for OpenList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenList").field("rows", &self.shown.len()).finish_non_exhaustive()
    }
}

impl OpenList {
    pub(crate) const fn plan(&self) -> PopupPlan {
        self.plan
    }

    pub(crate) const fn owner(&self) -> Raw {
        self.owner
    }

    /// When it has something to do.
    pub(crate) fn due(&self, clock: Duration) -> Option<Duration> {
        let inner = self.ui.next_due().map(|after| clock.saturating_add(after));
        inner.into_iter().chain(self.ask_at).min()
    }

    fn typed(&self) -> String {
        let entry = self.search.and_then(|search| self.ui.get(search).ok());
        entry.map_or_else(|| self.text.clone(), |entry| entry.text().to_owned())
    }

    /// The row that Enter would choose.
    fn lit(&self) -> Option<usize> {
        self.ui.view(self.list).ok().and_then(List::lit)
    }

    /// Changes the list. It is there for as long as its popup.
    fn update(&mut self, change: impl FnOnce(&mut List<News>) -> Response<News>) {
        match self.ui.update_view(self.list, change) {
            Ok(()) | Err(_) => {}
        }
    }

    /// A press on the list does not take the keyboard from the field above it.
    fn keep_searching(&mut self) {
        if let Some(search) = self.search.filter(|search| self.ui.focus != Some(search.raw)) {
            // It is there for as long as its popup.
            match self.ui.focus(search) {
                Ok(()) | Err(_) => {}
            }
        }
    }

    fn lay_out(&mut self) {
        self.ui.layout(self.size);
    }

    /// Lights another row, so many further on.
    fn step(&mut self, by: isize) {
        let is_first = self.lit().is_none();
        self.update(|list| if is_first { list.stand_for(Some(0)) } else { list.step(by) });
    }
}

/// What the owner of a list has to say about it.
struct Facts {
    is_several: bool,
    is_searchable: bool,
    is_free: bool,
    /// What is in the owner's own field, if it has one.
    text: String,
}

/// The rows for what was typed, which choices they are, and the first of them that is chosen.
struct Rows {
    all: Vec<ListRow>,
    shown: Vec<usize>,
    chosen: Option<usize>,
    /// What to say if there are none.
    empty: String,
}

fn rows<M>(
    source: &Source<M>,
    typed: &str,
    is_several: bool,
    has: impl Fn(&Choice) -> bool,
) -> Rows {
    let shown = source.matching(typed);
    let choices: Vec<&Choice> = shown.iter().filter_map(|&at| source.get(at)).collect();
    let row = |choice: &&Choice| {
        let row = ListRow::new(&*choice.text).detail(&*choice.detail).key(choice.key);
        let row = if is_several { row.check(has(choice)) } else { row };
        match &choice.picture {
            Some(picture) => row.picture(picture.clone()),
            None => row,
        }
    };
    let mut rows: Vec<ListRow> = choices.iter().map(row).collect();
    let chosen = choices.iter().position(|choice| has(choice));
    let note = source.note();
    // Below those that are there already. A press on what failed asks again.
    if let Some(note) = note.filter(|_| !rows.is_empty() || source.has_failed()) {
        let again = if source.has_failed() { "Try again" } else { "" };
        rows.push(ListRow::new(again).detail(note));
    }
    let empty = note.unwrap_or("Nothing found").to_owned();
    Rows { all: rows, shown, chosen, empty }
}

/// Lists of choices.
impl<M: Clone + 'static> Ui<M> {
    fn dropdown(&mut self, raw: Raw) -> Option<&mut Dropdown<M>> {
        let Some(Node { kind: Kind::View(host), .. }) = self.tree.get_mut(raw) else {
            return None;
        };
        let view: &mut dyn Any = host.view_mut();
        view.downcast_mut()
    }

    fn source(&mut self, raw: Raw) -> Option<&mut Source<M>> {
        if self.is_view(raw) {
            return self.dropdown(raw).map(|dropdown| &mut dropdown.source);
        }
        let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get_mut(raw) else {
            return None;
        };
        entry.choices.as_deref_mut()
    }

    fn facts(&mut self, raw: Raw) -> Option<Facts> {
        if let Some(dropdown) = self.dropdown(raw) {
            let (is_several, is_searchable) = (dropdown.is_several(), dropdown.is_searchable());
            return Some(Facts { is_several, is_searchable, is_free: false, text: String::new() });
        }
        let Some(Node { kind: Kind::Entry(entry), .. }) = self.tree.get(raw) else {
            return None;
        };
        entry.suggestions()?;
        let text = entry.text().to_owned();
        Some(Facts { is_several: false, is_searchable: false, is_free: true, text })
    }

    fn rows_of(&mut self, raw: Raw, typed: &str) -> Option<Rows> {
        if let Some(dropdown) = self.dropdown(raw) {
            let chosen = dropdown.keys();
            let has = |choice: &Choice| chosen.contains(&choice.key);
            return Some(rows(&dropdown.source, typed, dropdown.is_several(), has));
        }
        let text = self.facts(raw)?.text;
        self.source(raw).map(|source| rows(source, typed, false, |choice| choice.text == text))
    }

    pub(crate) fn list_is_of(&self, raw: Raw) -> bool {
        self.list.as_ref().is_some_and(|open| open.owner == raw)
    }

    /// Does what a view wants done about its list.
    pub(crate) fn ask_list(&mut self, raw: Raw, ask: ListAsk) {
        match ask {
            ListAsk::Turn if self.list_is_of(raw) => self.close_list(),
            ListAsk::Turn => self.open_list(raw, None),
            ListAsk::Open(typed) => self.open_list(raw, typed),
            ListAsk::Refresh if self.list_is_of(raw) => self.refresh_list(),
            ListAsk::Refresh => {}
        }
    }

    /// Opens the list with all there is, or for a letter that was typed.
    pub(crate) fn open_list(&mut self, raw: Raw, typed: Option<char>) {
        self.open_for(raw, "");
        if let Some(typed) = typed {
            self.list_key(Key::Char(typed), Modifiers::default());
        } else {
            self.light_chosen();
        }
    }

    /// Opens the list with those for a text.
    fn open_for(&mut self, raw: Raw, text: &str) {
        self.dismiss_menu();
        self.end_presses();
        // Never in practice: there is room for its two widgets.
        let Ok(Some(open)) = self.make_list(raw, text) else {
            return;
        };
        self.list = Some(open);
        if let Some(dropdown) = self.dropdown(raw) {
            dropdown.is_open = true;
        }
        self.redraw(raw);
        self.ask_choices();
    }

    fn make_list(&mut self, raw: Raw, text: &str) -> Result<Option<OpenList>, UiError> {
        /// What a list has at both sides of its rows, and between their parts.
        const AROUND: i32 = 24;
        let (Some(facts), Some(anchor)) = (self.facts(raw), self.tree.get(raw).map(|n| n.rect))
        else {
            return Ok(None);
        };
        let Some(Rows { all: rows, shown, empty, .. }) = self.rows_of(raw, text) else {
            return Ok(None);
        };
        let is_fetched = self.source(raw).is_some_and(|source| source.is_fetched());
        let mut ui = Ui::with_shared(self.fonts.clone(), self.theme)?;
        ui.is_popup = true;
        ui.habits = self.habits;
        let margin = self.theme.bevel.saturating_add(2);
        ui.set_margin(margin);
        let root = ui.root();
        let search = if facts.is_searchable {
            Some(ui.add(root, Entry::new().hint("Search").on_change(|_| News::Typed))?)
        } else {
            None
        };
        // As high as it may get, or it would jump about while the user types.
        let count = if is_fetched { ROWS } else { rows.len().clamp(1, ROWS) };
        let edges = i32::from(self.theme.bevel).saturating_mul(2);
        let (widest, height) = {
            let mut fonts = self.fonts.get();
            let mut text = Measure::new(&mut fonts);
            let widths = rows.iter().take(MEASURED).map(|row| row.width(&mut text, &self.theme));
            let widest = widths.max().unwrap_or(0);
            let line = text.line_height(TextStyle::Regular).max(text.line_height(TextStyle::Bold));
            let row = line.saturating_add(crate::list::AROUND);
            let all = row.saturating_mul(i32::try_from(count).unwrap_or(1));
            (widest, all.saturating_add(edges))
        };
        let around = i32::from(margin).saturating_mul(2);
        let least = anchor.w().saturating_sub(around);
        let bar = i32::from(self.theme.scrollbar);
        let wide = widest.saturating_add(AROUND).saturating_add(bar).min(WIDEST).max(least);
        let list = List::new()
            .at_one_click()
            .driven()
            .follows_pointer()
            .empty_text(empty)
            .on_activate(News::Picked);
        let list = ui.add_view(root, list, Size::new(wide, height))?;
        ui.update_view(list, |list| {
            drop(list.set_rows(rows));
            list.stand_for(if facts.is_free { None } else { Some(0) })
        })?;
        if let Some(search) = search {
            ui.focus(search)?;
        }
        let size = ui.natural_size();
        self.last_popup = self.last_popup.saturating_add(1);
        let id = PopupId::new(self.last_popup);
        let plan = PopupPlan { id, parent: None, anchor, beside: false, is_tip: false, size };
        let mut open = OpenList {
            owner: raw,
            plan,
            size,
            ui: Box::new(ui),
            list,
            search,
            shown,
            text: text.to_owned(),
            is_several: facts.is_several,
            is_free: facts.is_free,
            ask_at: None,
            word: (String::new(), Duration::ZERO),
        };
        open.lay_out();
        Ok(Some(open))
    }

    /// Lights the row of what is chosen, and brings it in sight.
    fn light_chosen(&mut self) {
        let Some((owner, typed)) = self.list.as_ref().map(|open| (open.owner, open.typed())) else {
            return;
        };
        let chosen = self.rows_of(owner, &typed).and_then(|rows| rows.chosen);
        if let Some(open) = &mut self.list {
            let to = chosen.or((!open.is_free).then_some(0));
            open.update(|list| list.stand_for(to));
            open.lay_out();
        }
    }

    /// Closes the list with nothing more chosen.
    pub(crate) fn close_list(&mut self) {
        let Some(open) = self.list.take() else {
            return;
        };
        if let Some(dropdown) = self.dropdown(open.owner) {
            dropdown.closed();
            // It may need more or fewer lines now, or be wider.
            self.with_view(open.owner, |_, _, _| Response::none().layout());
        }
        self.redraw(open.owner);
        self.hover_stale = true;
    }

    /// Asks for the choices for what is typed, if they have to be fetched.
    fn ask_choices(&mut self) {
        let Some((owner, typed)) = self.list.as_mut().map(|open| {
            open.ask_at = None;
            (open.owner, open.typed())
        }) else {
            return;
        };
        let source = self.source(owner).filter(|source| source.is_other(&typed));
        if let Some(message) = source.and_then(|source| source.ask(&typed)) {
            self.messages.push(message);
            self.refresh_list();
        }
    }

    /// Whether a list is open that has the keyboard, and not the entry that it belongs to.
    pub(crate) fn list_has_keyboard(&self) -> bool {
        self.list.as_ref().is_some_and(|open| !open.is_free)
    }

    /// Where the user writes in the popup.
    pub(crate) fn list_write_spot(&self) -> Option<WriteSpot> {
        let open = self.list.as_ref()?;
        let spot = open.ui.write_spot()?;
        Some(WriteSpot { popup: Some(open.plan.id), ..spot })
    }

    pub(crate) fn list_composing_ended(&mut self) -> bool {
        self.list.as_mut().is_some_and(|open| open.ui.take_composing_ended())
    }

    /// Hands it what an input method has made. False if there is none.
    pub(crate) fn write_in_list(&mut self, what: &Written) -> bool {
        let Some(open) = self.list.as_mut().filter(|open| !open.is_free) else {
            return false;
        };
        open.ui.write(what.clone());
        self.harvest();
        true
    }

    /// Lists what there is now, for what is typed now.
    pub(crate) fn refresh_list(&mut self) {
        let Some((owner, typed, is_free)) =
            self.list.as_ref().map(|open| (open.owner, open.typed(), open.is_free))
        else {
            return;
        };
        let Some(Rows { all: rows, shown, empty, .. }) = self.rows_of(owner, &typed) else {
            return;
        };
        if is_free && rows.is_empty() && self.source(owner).is_none_or(|s| s.note().is_none()) {
            // There is nothing to suggest.
            self.close_list();
            return;
        }
        if let Some(open) = &mut self.list {
            let is_other = typed != open.text;
            (open.text, open.shown) = (typed, shown);
            let lit = open.lit();
            open.update(|list| {
                drop(list.set_empty_text(empty));
                drop(list.set_rows(rows));
                let to = match (is_free, is_other) {
                    (true, true) => None,
                    (true, false) => lit,
                    // Of what was typed, the first is the best.
                    (false, true) => Some(0),
                    (false, false) => Some(lit.unwrap_or(0)),
                };
                list.stand_for(to)
            });
            open.lay_out();
        }
    }

    /// Something else was typed: in the popup, or in the entry that it belongs to.
    fn list_typed(&mut self) {
        let clock = self.clock;
        let Some((owner, typed)) = self.list.as_ref().map(|open| (open.owner, open.typed())) else {
            return;
        };
        let is_other = self.source(owner).is_some_and(|source| source.is_other(&typed));
        if let Some(open) = &mut self.list {
            // What is there stays until there is something else.
            open.ask_at = is_other.then(|| clock.saturating_add(REST));
        }
        if !is_other {
            self.refresh_list();
        }
    }

    /// The text of an entry that has choices was changed by the user.
    pub(crate) fn suggest(&mut self, raw: Raw) {
        let Some(Facts { is_free: true, text, .. }) = self.facts(raw) else {
            return;
        };
        if text.trim().is_empty() {
            self.close_list();
            return;
        }
        if self.list_is_of(raw) {
            if let Some(open) = &mut self.list {
                open.text.clone_from(&text);
            }
            self.list_typed();
            return;
        }
        let is_fetched = self.source(raw).is_some_and(|source| source.is_fetched());
        let has_some = self.rows_of(raw, &text).is_some_and(|rows| !rows.shown.is_empty());
        if is_fetched || has_some {
            self.open_for(raw, &text);
        }
    }

    pub(crate) fn list_advance(&mut self, time: Duration) {
        let Some(open) = &mut self.list else {
            return;
        };
        open.ui.advance(time);
        if open.ask_at.is_some_and(|at| at <= self.clock) {
            self.ask_choices();
        }
        self.harvest();
    }

    /// Does what came of something in the popup.
    fn harvest(&mut self) {
        let Some(open) = &mut self.list else {
            return;
        };
        let id = open.plan.id;
        self.bell |= open.ui.take_bell();
        let (asks, news) = (open.ui.take_clipboard_asks(), open.ui.take_messages());
        for ask in asks {
            match ask {
                ClipboardAsk::Offer(..) => self.asks.push(ask),
                ClipboardAsk::Read(number, selection, want) => {
                    self.read(selection, want, Reader::List(id, number));
                }
            }
        }
        for what in news {
            match what {
                News::Typed => self.list_typed(),
                News::Picked(row) => self.pick_row(row),
            }
        }
        // Those that follow are wanted before the user comes to the end.
        let is_near_end = self.list.as_ref().is_some_and(|open| {
            let scroll = open.ui.view(open.list).map(List::scroll).unwrap_or_default();
            let left = scroll.length.saturating_sub(scroll.position).saturating_sub(scroll.page);
            open.ask_at.is_none() && left <= scroll.page / 2
        });
        if is_near_end && let Some(owner) = self.list.as_ref().map(|open| open.owner) {
            let message = self.source(owner).and_then(Source::ask_more);
            if let Some(message) = message {
                self.messages.push(message);
                self.refresh_list();
            }
        }
    }

    fn pick_row(&mut self, row: usize) {
        let Some(open) = &self.list else {
            return;
        };
        let (owner, is_several) = (open.owner, open.is_several);
        let Some(&at) = open.shown.get(row) else {
            // The last row, which says that it failed.
            self.ask_choices();
            return;
        };
        if self.is_view(owner) {
            self.with_view(owner, |view, _, _| {
                let view: &mut dyn Any = view;
                let dropdown: Option<&mut Dropdown<M>> = view.downcast_mut();
                dropdown.map_or_else(Response::none, |dropdown| dropdown.pick(at))
            });
        } else {
            self.take_suggestion(owner, at);
        }
        if is_several {
            self.refresh_list();
        } else {
            self.close_list();
        }
    }

    /// Takes an event in the window while a list is open. False when the window needs it too.
    pub(crate) fn event_beside_list(&mut self, event: Event) -> bool {
        self.hover_stale = true;
        self.rest_event(event);
        match event {
            Event::Pressed(at, ..) => {
                let owner = self.list.as_ref().and_then(|open| self.tree.get(open.owner));
                let is_on_owner = owner.is_some_and(|node| node.rect.contains(at));
                // A press on its own control is for that: a cross, the arrow, or the text. Any other closes the list, and does
                // nothing else.
                if !is_on_owner {
                    self.close_list();
                }
                !is_on_owner
            }
            Event::Key(key, held) => self.list_key(key, held),
            Event::KeyDown(_) | Event::KeyRepeats => self.key_news(event),
            Event::Wheel(..) | Event::WheelAside(..) => true,
            Event::Active(false) | Event::CloseRequested | Event::NoHold | Event::Resized(_) => {
                self.close_list();
                false
            }
            Event::PointerMoved(_)
            | Event::PointerLeft
            | Event::Released(..)
            | Event::Fingers(_)
            | Event::Active(true)
            | Event::Exposed(_)
            | Event::Fullscreen(_) => false,
        }
    }

    /// Takes a key while a list is open. False if it is not for that.
    fn list_key(&mut self, key: Key, held: Modifiers) -> bool {
        let is_repeat = self.is_repeat;
        let Some(open) = &mut self.list else {
            return false;
        };
        let (has_search, is_free) = (open.search.is_some(), open.is_free);
        let has_field = has_search || is_free;
        // What opened the list may still be held.
        if is_repeat
            && (matches!(key, Key::Escape | Key::Enter) || key == Key::Char(' ') && !has_field)
        {
            return true;
        }
        if key == Key::Up && held.alt || key == Key::Escape || key == Key::F(4) {
            self.close_list();
            return true;
        }
        let page = isize::try_from(ROWS.saturating_sub(1)).unwrap_or(1);
        let by = if key == Key::Up {
            -1
        } else if key == Key::Down {
            1
        } else if key == Key::PageUp {
            page.saturating_neg()
        } else if key == Key::PageDown {
            page
        } else if key == Key::Home && !has_field {
            isize::MIN
        } else if key == Key::End && !has_field {
            isize::MAX
        } else {
            0
        };
        if by != 0 {
            open.step(by);
            open.lay_out();
            self.harvest();
            return true;
        }
        let lit = open.lit();
        if key == Key::Tab {
            // The keyboard goes on from the control.
            self.close_list();
            return false;
        }
        if key == Key::Enter || key == Key::Char(' ') && !has_field && held.types() {
            if let Some(row) = lit {
                self.pick_row(row);
                return true;
            }
            // The text is meant as it is.
            self.close_list();
            return !is_free;
        }
        if has_search {
            // Its field has a menu, for which there is no window here.
            if !matches!(key, Key::Menu | Key::F(_)) {
                open.ui.event(Event::Key(key, held));
                open.lay_out();
                self.harvest();
            }
            return true;
        }
        if let Key::Char(typed) = key
            && !is_free
            && held.types()
        {
            self.go_to_word(typed);
        }
        !is_free
    }

    /// Lights the next row that begins with what was typed.
    fn go_to_word(&mut self, typed: char) {
        let clock = self.clock;
        let Some(open) = &mut self.list else {
            return;
        };
        let (word, last) = &mut open.word;
        if clock.saturating_sub(*last) > WORD {
            word.clear();
        }
        word.extend(typed.to_lowercase());
        *last = clock;
        let (word, shown, lit) = (word.clone(), open.shown.clone(), open.lit().unwrap_or(0));
        let owner = open.owner;
        // The first letter goes on from here, and more of them look at this row again.
        let from = if word.chars().count() > 1 { lit } else { lit.saturating_add(1) };
        let Some(source) = self.source(owner) else {
            return;
        };
        let count = shown.len();
        let begins = |row: &usize| {
            let choice = shown.get(*row).and_then(|&at| source.get(at));
            choice.is_some_and(|choice| choice.text.to_lowercase().starts_with(&word))
        };
        let found = (from..count).chain(0..from.min(count)).find(begins);
        if let (Some(row), Some(open)) = (found, &mut self.list) {
            open.update(|list| list.stand_for(Some(row)));
            open.lay_out();
        }
    }

    /// Takes one event of the list's popup. False if that is not the one.
    pub(crate) fn list_event(&mut self, id: PopupId, event: Event) -> bool {
        let Some(open) = self.list.as_mut().filter(|open| open.plan.id == id) else {
            return false;
        };
        match event {
            Event::Pressed(at, ..) if !Rect::of(open.size).contains(at) => self.close_list(),
            Event::Key(..) | Event::KeyDown(_) | Event::KeyRepeats => self.event(event),
            Event::Resized(size) => self.list_resized(id, size),
            // There is no window here for a menu of the field.
            Event::Pressed(_, Button::Right | Button::Back | Button::Forward, ..)
            | Event::Active(_)
            | Event::Fullscreen(_)
            | Event::Fingers(_)
            | Event::NoHold => {}
            Event::CloseRequested => self.close_list(),
            Event::Pressed(..)
            | Event::Released(..)
            | Event::PointerMoved(_)
            | Event::PointerLeft
            | Event::Wheel(..)
            | Event::WheelAside(..)
            | Event::Exposed(_) => {
                open.ui.event(event);
                open.keep_searching();
                open.lay_out();
                self.harvest();
            }
        }
        true
    }

    pub(crate) fn list_resized(&mut self, id: PopupId, size: Size) {
        if let Some(open) = self.list.as_mut().filter(|open| open.plan.id == id) {
            open.size = size;
            open.lay_out();
        }
    }

    pub(crate) fn paint_list(&mut self, id: PopupId, canvas: &mut Canvas) -> Option<Rect> {
        let open = self.list.as_mut().filter(|open| open.plan.id == id)?;
        open.lay_out();
        Some(open.ui.paint(canvas))
    }

    /// What the popup asked of the clipboard has come.
    pub(crate) fn list_answer(&mut self, id: PopupId, number: u64, got: paranoid_ui_base::Got) {
        if let Some(open) = self.list.as_mut().filter(|open| open.plan.id == id) {
            open.ui.clipboard_answer(number, got);
            open.lay_out();
            self.harvest();
        }
    }
}
