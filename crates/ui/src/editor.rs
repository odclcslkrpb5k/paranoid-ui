//! An editor for text of many lines.

mod beside;
mod block;
mod carets;
mod compose;
mod find;
mod find_bar;
mod follow;
mod heights;
mod history;
mod indent;
mod input;
mod shared;
mod since;
mod text;

use std::collections::BTreeMap;
use std::fmt;
use std::ops::Range;
use std::sync::Arc;

use paranoid_ui_base::{Point, Pointer, Rect, Size};
use paranoid_ui_text::{Family, Layout, Mark, RichText, TextFace, TextSize};

pub use self::beside::LineMark;
use self::block::Placed;
pub use self::block::TextBlock;
use self::carets::{Caret, Column};
pub use self::carets::{MOST_CARETS, Selected};
use self::compose::{Within, with_composed};
pub use self::find::Find;
pub use self::find_bar::{FindBar, Finding};
use self::follow::Moves;
pub use self::follow::{Edit, Edits, LinePoint};
use self::heights::{Guess, Heights};
pub use self::history::Version;
use self::history::{Kind, Swap};
pub use self::indent::Indent;
pub use self::shared::{EditorText, LineEnds, NotInOrder, TextCopy};
use self::text::{Found, Text};
use crate::view::{Context, Measure, Painter, Response, Scroll, View, ViewEvent};
use crate::writing::{Composed, Written};

/// A sign that nobody sees, as long as a `\r`.
const UNSEEN: &str = "\u{1}";
/// The room beside the text, and above and below it.
const GAP: i32 = 4;

/// The longest text, in bytes, unless `max_bytes` says otherwise.
const MAX_BYTES: usize = 64 << 20;

/// Bytes of text whose layouts are kept beside those in sight.
const MAX_KEPT: usize = 1 << 18;

/// How often the place in sight is worked out again. Heights are guessed until they are seen, so what is in sight may move the
/// place that it was worked out from.
const TRIES: usize = 6;

/// A piece of the text that is in sight.
#[derive(Clone, Debug)]
struct Shown {
    start: usize,
    /// From the top of all.
    top: i64,
    ends: bool,
    layout: Arc<Layout>,
    /// The line that it is in, and its number once more if that begins there.
    line: usize,
    number: Option<usize>,
    /// What is looked for and is here, in bytes of the piece.
    found: Vec<Range<usize>>,
    /// What an input method is making there.
    within: Option<Within>,
}

/// Where the caret is, or was when a selection was begun.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Place {
    byte: usize,
    /// At the end of a line that was broken there, and not at the start of the next.
    is_end: bool,
}

impl Place {
    const fn at(byte: usize) -> Self {
        Self { byte, is_end: false }
    }
}

/// Where an editor is in its text: what is selected and what is in sight. For another editor of the same text that goes on in its place, in
/// another window, say: `Editor::at`.
#[derive(Clone, Debug, PartialEq)]
pub struct EditorPlace {
    /// Of the text with this number.
    number: u64,
    anchor: usize,
    caret: Place,
    others: Vec<Caret>,
    top: LinePoint,
    aside: i64,
    widest: i32,
}

/// What a drag selects by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum By {
    Letters,
    Words,
    Lines,
}

/// What the parts of a line look like.
type Marks = Box<dyn Fn(LinePart<'_>) -> Vec<(Range<usize>, Mark)>>;

/// What `Editor::style` is asked about: a line, or a part of one that is over 8 KiB long.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct LinePart<'a> {
    /// The number of the line, counted from 0.
    pub line: usize,
    /// The byte of the line that the part begins at: 0 for all but the later parts of a long one.
    pub start: usize,
    pub text: &'a str,
}

/// An editor for text of many lines: notes, mail, settings, code. It is a `View`: add it with `Ui::add_view`, and change it with
/// `Ui::update_view`.
///
/// ```
/// # use paranoid_ui::Editor;
/// # #[derive(Clone)]
/// # enum Message { Edited }
/// let notes = Editor::new().with_text("Milk\nBread\n").on_change(|| Message::Edited);
/// // For `Message::Edited`: `ui.view(notes)?.is_changed()` says whether there is anything to save.
/// ```
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct Editor<M> {
    /// The text as the application has it, which others may change too.
    shared: EditorText,
    /// As this editor knows it, with its number. All below is about this one.
    text: Text,
    known: u64,
    heights: Heights,
    caret: Place,
    /// The other end of the selection.
    anchor: usize,
    /// How far to the right Up and Down go, once they were used.
    goal: Option<i32>,
    /// The other carets, if there are several. This one was made last.
    others: Vec<Caret>,
    /// Whether the user may make several, and a column that is being selected.
    has_many: bool,
    column: Option<Column>,
    /// What the left button selects by while it is down, and the first of it.
    drag: Option<(By, Range<usize>)>,
    /// What an input method is making, at the caret.
    composed: Option<Composed>,
    position: i64,
    aside: i64,
    room: Size,
    line: i32,
    /// The widest line seen yet, if none is broken. And what another editor had seen that was here before.
    widest: i32,
    told_widest: i32,
    shown: Vec<Shown>,
    /// Layouts by their text, and by the line and the place in it if they are styled. And the length of those texts.
    kept: BTreeMap<(usize, usize, Arc<str>), Arc<Layout>>,
    kept_bytes: usize,
    /// What the layouts were made for: their room, and the look.
    made_for: Option<(Option<i32>, Option<TextSize>, u8, u64)>,
    /// The text was changed from elsewhere since it was laid out, and whether the caret is to be brought in sight.
    is_stale: bool,
    is_to_reveal: bool,
    family: Family,
    wraps: bool,
    is_read_only: bool,
    takes_tab: bool,
    keeps_indent: bool,
    /// What Tab puts lines in with, if this is for code.
    indent: Option<Indent>,
    tab_width: u8,
    max: usize,
    /// What is looked for.
    find: Option<Find>,
    /// The room for the numbers of lines: none if there are to be none.
    has_numbers: bool,
    gutter: i32,
    marks: Option<Marks>,
    /// How large its text is, if not as all other.
    size: Option<TextSize>,
    /// What is beside its lines, and what a press on one says. Without that there is no room for them.
    line_marks: Vec<LineMark>,
    on_mark: Option<Box<dyn Fn(usize) -> M>>,
    /// What is shown between two lines, and what its buttons say.
    block: Option<Placed>,
    on_block: Option<Box<dyn Fn(usize) -> M>>,
    /// The next answer is to draw all.
    is_drawn_whole: bool,
    /// The number of the text that `take_edits` told of last.
    told: Option<u64>,
    /// The place that is to be at the top, once the heights there are known.
    goes_to: Option<LinePoint>,
    /// What was in sight before something was done for the user, which is told once it is laid out.
    seen: Option<(LinePoint, LinePoint)>,
    on_sight: Option<Box<dyn Fn() -> M>>,
    on_change: Option<Box<dyn Fn() -> M>>,
    on_move: Option<Box<dyn Fn() -> M>>,
}

impl<M> fmt::Debug for Editor<M> {
    /// Without the text, which is nobody else's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editor").field("bytes", &self.text.len()).finish_non_exhaustive()
    }
}

impl<M> Default for Editor<M> {
    fn default() -> Self {
        Self::new()
    }
}

/// Before the first layout, which guesses again.
const NO_GUESS: Guess = Guess { line: 1, bytes: 80 };

impl<M> Editor<M> {
    #[must_use]
    pub fn new() -> Self {
        Self::showing(&EditorText::default())
    }

    /// One that shows a text of the application's. There may be several of one text, in several windows: what is typed in one is seen in
    /// all. Each has its own caret and its own place.
    #[must_use]
    pub fn showing(text: &EditorText) -> Self {
        let own = text.text();
        Self {
            heights: Heights::new(&own, NO_GUESS),
            text: own,
            known: text.number(),
            shared: text.clone(),
            caret: Place::default(),
            anchor: 0,
            goal: None,
            others: Vec::new(),
            has_many: false,
            column: None,
            drag: None,
            composed: None,
            position: 0,
            aside: 0,
            room: Size::default(),
            line: 1,
            widest: 0,
            told_widest: 0,
            shown: Vec::new(),
            kept: BTreeMap::new(),
            kept_bytes: 0,
            made_for: None,
            is_stale: true,
            is_to_reveal: false,
            family: Family::Interface,
            wraps: true,
            is_read_only: false,
            takes_tab: true,
            keeps_indent: false,
            indent: None,
            tab_width: 8,
            max: MAX_BYTES,
            find: None,
            has_numbers: false,
            gutter: 0,
            marks: None,
            size: None,
            line_marks: Vec::new(),
            on_mark: None,
            block: None,
            on_block: None,
            is_drawn_whole: false,
            told: None,
            goes_to: None,
            seen: None,
            on_sight: None,
            on_change: None,
            on_move: None,
        }
    }

    /// Begins where another editor of the same text was.
    #[must_use]
    pub fn at(mut self, place: EditorPlace) -> Self {
        (self.known, self.anchor, self.caret) = (place.number, place.anchor, place.caret);
        self.others = place.others;
        // Ours is the text of that number, unless it was changed since.
        self.follow();
        self.anchor = self.text.stop_at(self.anchor);
        self.caret.byte = self.text.stop_at(self.caret.byte);
        self.follow_moves(&Moves::default());
        (self.goes_to, self.aside) = (Some(place.top), place.aside);
        self.told_widest = place.widest;
        self
    }

    /// Where it is, for `at`.
    #[must_use]
    pub fn place(&self) -> EditorPlace {
        let (top, _) = self.in_sight();
        let (anchor, caret, aside) = (self.anchor, self.caret, self.scroll_across().position);
        let (number, others, widest) = (self.known, self.others.clone(), self.widest);
        EditorPlace { number, anchor, caret, others, top, aside, widest }
    }

    /// The text at the start. If others show it as well, they have it too.
    #[must_use]
    pub fn with_text(mut self, text: &str) -> Self {
        self.shared.set(text);
        self.follow();
        self
    }

    /// Letters of one width, say. Without this it has those of the widgets.
    #[must_use]
    pub const fn family(mut self, family: Family) -> Self {
        self.family = family;
        self
    }

    /// Does not break lines that are too long for the view: they scroll to the side. For code.
    #[must_use]
    pub const fn without_wrapping(mut self) -> Self {
        self.wraps = false;
        self
    }

    /// The user can select and copy, and change nothing. The application still can.
    #[must_use]
    pub const fn read_only(mut self) -> Self {
        self.is_read_only = true;
        self
    }

    /// Tab goes to the next widget, and types nothing: for a few lines in a form. Without this Ctrl and Tab does that.
    #[must_use]
    pub const fn tab_leaves(mut self) -> Self {
        self.takes_tab = false;
        self
    }

    /// Its text as large as this, and not as all other. The user may want it larger here than elsewhere.
    #[must_use]
    pub const fn text_size(mut self, size: TextSize) -> Self {
        self.size = Some(size);
        self
    }

    /// Numbers the lines, on the left.
    #[must_use]
    pub const fn line_numbers(mut self) -> Self {
        self.has_numbers = true;
        self
    }

    /// Says what the parts of a line look like: colours for code, or bold for what a filter has found. The bytes are those of the text it
    /// is told, `LinePart::text`. It is asked for each line that comes in sight, and again when that has changed or has another number. If it
    /// goes by anything else, by a table that is made on a thread, say, call `restyle` when that is another.
    #[must_use]
    pub fn style(
        mut self,
        marks: impl Fn(LinePart<'_>) -> Vec<(Range<usize>, Mark)> + 'static,
    ) -> Self {
        self.marks = Some(Box::new(marks));
        self
    }

    /// For code: Tab goes to the next stop, with a tab or with spaces. With several lines selected it puts them in by one step, and Shift and Tab takes them out, or the
    /// line of the caret. Backspace goes back a stop among the spaces that a line begins with. Ctrl, Shift and Tab goes to the widget before.
    #[must_use]
    pub const fn indents_with(mut self, indent: Indent) -> Self {
        self.indent = Some(indent);
        self
    }

    /// How many letters wide the places are that a tab goes to: 8 if this is not said.
    #[must_use]
    pub fn tab_width(mut self, letters: u8) -> Self {
        self.tab_width = letters.max(1);
        self
    }

    /// Enter begins the next line with the spaces and tabs that this one has: for code.
    #[must_use]
    pub const fn keeps_indent(mut self) -> Self {
        self.keeps_indent = true;
        self
    }

    /// The longest text that can be typed or pasted, in bytes: 64 MiB if this is not said. What goes over it is left out, with a
    /// beep.
    #[must_use]
    pub const fn max_bytes(mut self, max: usize) -> Self {
        self.max = max;
        self
    }

    /// The message when the user has changed the text. It does not have the text, which may be long: read it when it is
    /// needed.
    #[must_use]
    pub fn on_change(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_change = Some(Box::new(message));
        self
    }

    /// The message when the caret or the selection moved, also with a change: for what shows its line and column.
    #[must_use]
    pub fn on_move(mut self, message: impl Fn() -> M + 'static) -> Self {
        self.on_move = Some(Box::new(message));
        self
    }

    /// The text that it shows, for another editor of it, or for the application to keep.
    #[must_use]
    pub const fn shared(&self) -> &EditorText {
        &self.shared
    }

    /// The whole text, with the line ends that it was set with. For a long one, or for a thread, there is `shared().copy()`.
    #[must_use]
    pub fn text(&self) -> String {
        self.shared.copy().to_string()
    }

    /// Bytes in the text, with one for the end of each line. All places in it count so.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.text.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.text.len() == 0
    }

    /// How many lines there are: at least one.
    #[must_use]
    pub const fn lines(&self) -> usize {
        self.text.lines()
    }

    /// The line and the column that the caret is in, both from 0. A column is what a reader sees as a character.
    #[must_use]
    pub fn line_and_column(&self) -> (usize, usize) {
        (self.text.line(self.caret.byte), self.text.column(self.caret.byte))
    }

    /// The selected bytes, or where the caret is if nothing is.
    #[must_use]
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret.byte)..self.anchor.max(self.caret.byte)
    }

    /// Some of the text, with lines that end in `\n`.
    #[must_use]
    pub fn part(&self, bytes: Range<usize>) -> String {
        self.text.part(bytes)
    }

    #[must_use]
    pub fn selected_text(&self) -> String {
        self.text.part(self.selection())
    }

    /// Whether the text is another than it was when it was set, or than the last one that was `saved`. Undoing back to that is as good.
    #[must_use]
    pub fn is_changed(&self) -> bool {
        self.shared.is_changed()
    }

    /// Which text this is. Read it together with the text that is to be saved, and give it to `saved`.
    #[must_use]
    pub fn version(&self) -> Version {
        self.shared.version()
    }

    /// The text that had this version has been saved. What was typed while it was written is not, and `is_changed` says so.
    pub fn saved(&self, version: Version) {
        self.shared.saved(version);
    }

    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.shared.can_undo()
    }

    #[must_use]
    pub fn can_redo(&self) -> bool {
        self.shared.can_redo()
    }

    /// Another text was set: begins at its start.
    fn begin(&mut self) {
        (self.caret, self.anchor, self.goal) = (Place::default(), 0, None);
        self.goes_to = None;
        (self.position, self.aside, self.widest) = (0, 0, 0);
        self.made_for = None;
        self.line_marks.clear();
        self.block = None;
        self.others.clear();
        (self.drag, self.column) = (None, None);
        self.text = self.shared.text();
        self.heights = Heights::new(&self.text, NO_GUESS);
        self.is_stale = true;
    }

    /// Goes over to the text as it is now. What is selected stays where it is in the text.
    fn follow(&mut self) {
        let known = std::mem::replace(&mut self.known, self.shared.number());
        if known == self.known {
            return;
        }
        let mut moves = Moves::default();
        if !self.shared.shifts_since(known, |shift| shift.add_to(&mut moves)) {
            return self.begin();
        }
        let moves = moves.ready();
        let old = std::mem::replace(&mut self.text, self.shared.text());
        self.heights.follow(&old, &self.text);
        beside::follow(&mut self.line_marks, &old, &self.text, &moves);
        self.follow_block(&moves);
        self.follow_moves(&moves);
        self.is_stale = true;
    }

    /// The same if somebody else has changed it: what is in sight stays there as well, and a drag that began in the old text is over.
    fn follow_others(&mut self) {
        if self.known != self.shared.number() {
            self.follow_in_place();
            (self.drag, self.column) = (None, None);
        }
    }

    /// Goes over to the text as it is now, with what is in sight where it is.
    fn follow_in_place(&mut self) {
        let known = self.known;
        let y = self.scroll_down().position.saturating_sub(GAP.into());
        let first = self.text.get(self.heights.find_down(&self.text, y));
        let (top, own) = (first.start, y.saturating_sub(self.heights.top(&self.text, first.at)));
        let mut moves = Moves::default();
        let is_known = self.shared.shifts_since(known, |shift| shift.add_to(&mut moves));
        self.follow();
        // At the very top it stays at the top, whatever is new there.
        if is_known && self.position > 0 && self.goes_to.is_none() {
            let top = moves.ready().of(top, false);
            let top = self.heights.top(&self.text, self.text.find(top).at);
            self.position = top.saturating_add(own).saturating_add(GAP.into());
        }
    }
}

/// What the application changes. None of it sends a message.
impl<M> Editor<M> {
    /// Another text, with nothing to undo and the caret at its start.
    pub fn set_text(&mut self, text: &str) -> Response<M> {
        self.shared.set(text);
        self.follow();
        Response::none().layout()
    }

    /// Asks `style` again for all that is in sight.
    pub fn restyle(&mut self) -> Response<M> {
        self.kept.clear();
        self.kept_bytes = 0;
        self.is_stale = true;
        Response::none().layout()
    }

    /// How large its text is, or as large as all other with `None`. The top line in sight stays there, and the caret in sight if it is.
    pub fn set_text_size(&mut self, size: Option<TextSize>) -> Response<M> {
        self.size = size;
        self.looks_different()
    }

    /// What Tab puts lines in with from now on: see `indents_with`.
    pub fn set_indent(&mut self, indent: Indent) -> Response<M> {
        self.indent = Some(indent);
        Response::none()
    }

    /// How many letters wide the places are that a tab goes to.
    pub fn set_tab_width(&mut self, letters: u8) -> Response<M> {
        self.tab_width = letters.max(1);
        self.looks_different()
    }

    /// Whether lines that are too long are broken, or go on to the side.
    pub fn set_wrapping(&mut self, wraps: bool) -> Response<M> {
        self.wraps = wraps;
        self.looks_different()
    }

    /// Whether the numbers of its lines are beside them.
    pub fn set_line_numbers(&mut self, has_numbers: bool) -> Response<M> {
        self.has_numbers = has_numbers;
        self.looks_different()
    }

    fn looks_different(&mut self) -> Response<M> {
        let all = Rect::of(self.room);
        let caret = self.caret_rect(self.caret);
        self.is_to_reveal |= caret.is_some_and(|caret| !caret.intersect(all).is_empty());
        self.is_stale = true;
        Response::none().layout()
    }

    /// Selects these bytes, or puts the caret there if there are none, and brings the end in sight.
    pub fn select(&mut self, bytes: Range<usize>) -> Response<M> {
        self.follow_others();
        self.others.clear();
        self.anchor = self.text.stop_at(bytes.start);
        self.caret = Place::at(self.text.stop_at(bytes.end.max(bytes.start)));
        self.moved_from_outside()
    }

    /// Puts a text in the place of these bytes, which can be undone. The caret goes after it. Its lines end as the others do, whether that is
    /// with `\n` or `\r\n`. For what another program wrote there is `EditorText::change`, which moves nothing.
    pub fn replace(&mut self, bytes: Range<usize>, new: &str) -> Response<M> {
        self.follow_others();
        self.others.clear();
        let start = self.text.stop_at(bytes.start);
        let end = self.text.stop_at(bytes.end.max(bytes.start));
        // In a text whose lines all end so, each end has its `\r` when the text is read.
        let new = self.shared.line_ends().fit(new);
        self.change(start..end, &new, Kind::Other);
        self.moved_from_outside()
    }

    /// Takes the last step back.
    pub fn undo(&mut self) -> Response<M> {
        self.follow_others();
        self.note_sight();
        self.turn_back();
        self.moved_from_outside()
    }

    /// Does again what was undone last.
    pub fn redo(&mut self) -> Response<M> {
        self.follow_others();
        self.note_sight();
        self.turn_forward();
        self.moved_from_outside()
    }

    fn moved_from_outside(&mut self) -> Response<M> {
        self.shared.close_step();
        self.goal = None;
        (self.is_stale, self.is_to_reveal) = (true, true);
        Response::none().layout()
    }
}

/// The text and what is done to it, without a look at where it is seen.
impl<M> Editor<M> {
    /// Every change goes through here. The caret goes after what is new.
    fn change(&mut self, bytes: Range<usize>, new: &str, kind: Kind) {
        let end = bytes.start.saturating_add(new.len());
        let swap =
            Swap { at: bytes.start, removed: self.text.part(bytes), inserted: new.to_owned() };
        self.shared.swap(vec![swap], kind, self.places(), None);
        self.follow();
        self.put_caret(end);
    }

    /// Puts the caret at a byte, or after the character that this is in: an accent that was typed joins the letter before it.
    fn put_caret(&mut self, byte: usize) {
        let stop = self.stop_after(byte);
        (self.caret, self.anchor) = (Place::at(stop), stop);
    }

    fn stop_after(&self, byte: usize) -> usize {
        let stop = self.text.stop_at(byte);
        if stop < byte { self.text.step(stop, true) } else { stop }
    }

    /// After a change of its own at so many places. With several, what is in sight stays there: most of them are elsewhere.
    fn follow_own(&mut self, places: usize) {
        if places > 1 {
            self.follow_in_place();
        } else {
            self.follow();
        }
    }

    /// False if there is nothing to undo.
    fn turn_back(&mut self) -> bool {
        let Some(step) = self.shared.turn_back() else {
            return false;
        };
        // What nobody did with a caret moves none, and nothing that is in sight.
        match step.before {
            Some(before) => {
                self.others.clear();
                self.follow_own(before.len());
                self.set_places(&before);
            }
            None => self.follow_others(),
        }
        true
    }

    fn turn_forward(&mut self) -> bool {
        let Some(step) = self.shared.turn_forward() else {
            return false;
        };
        if step.before.is_some() {
            self.others.clear();
            self.follow_own(step.swaps.len());
            match &step.after {
                Some(after) => self.set_places(after),
                None => self.put_caret(step.end()),
            }
        } else {
            self.follow_others();
        }
        true
    }
}

/// Where the text is seen.
impl<M> Editor<M> {
    /// The height of all, with the room around it.
    fn length(&self) -> i64 {
        self.heights.all().saturating_add(i64::from(GAP).saturating_mul(2))
    }

    fn scroll_down(&self) -> Scroll {
        let page = self.room.h().into();
        let scroll =
            Scroll { length: self.length(), page, step: self.line.into(), ..Scroll::default() };
        Scroll { position: scroll.clamp(self.position), ..scroll }
    }

    /// The width that the text has.
    fn across(&self) -> i32 {
        self.room.w().saturating_sub(self.gutter).saturating_sub(self.strips().1).max(0)
    }

    fn scroll_across(&self) -> Scroll {
        if self.wraps {
            return Scroll::default();
        }
        // With room for a caret after the longest.
        let length = i64::from(self.widest).saturating_add(i64::from(GAP).saturating_mul(2));
        let page = self.across().into();
        let step = i64::from(self.line).saturating_mul(2);
        let scroll = Scroll { length: length.saturating_add(1), page, step, ..Scroll::default() };
        Scroll { position: scroll.clamp(self.aside), ..scroll }
    }

    /// Throws away what was laid out for another room or look.
    fn check_room(&mut self, cx: &Context<'_>, measure: &mut Measure<'_>) {
        self.room = cx.size;
        let (left, right) = self.strips();
        // With the line at its end.
        self.gutter = left.saturating_add(left.min(1));
        if self.has_numbers {
            // For one more than there are, at three digits at least: a line more is no reason to move the text.
            let digits = self.text.lines().to_string().len().max(3);
            let width = measure.lay_out(&self.styled(&"0".repeat(digits), cx, measure), None);
            let width = width.size().w().saturating_add(GAP.saturating_mul(2));
            self.gutter = width.saturating_add(left);
        }
        let beside = self.gutter.saturating_add(right).saturating_add(GAP.saturating_mul(2));
        let room = self.wraps.then(|| self.room.w().saturating_sub(beside).max(1));
        let made_for = Some((room, self.size, self.tab_width, measure.generation()));
        if self.made_for == made_for {
            return;
        }
        self.made_for = made_for;
        self.kept.clear();
        self.kept_bytes = 0;
        self.widest = std::mem::take(&mut self.told_widest);
        // What a line of common letters takes says how high the rest may be.
        let sample = "The quick brown fox jumps over the lazy dog. ";
        let layout = measure.lay_out(&self.styled(sample, cx, measure), None);
        self.line = layout.size().h().max(1);
        let bytes = room.map_or(usize::MAX, |room| {
            let room = usize::try_from(room).unwrap_or(1).saturating_mul(sample.len());
            let width = usize::try_from(layout.size().w()).unwrap_or(1).max(1);
            room.checked_div(width).unwrap_or(1).max(1)
        });
        // What is in sight stays where it is.
        if self.goes_to.is_none() && self.position > 0 {
            self.goes_to = Some(self.in_sight().0);
        }
        self.heights = Heights::new(&self.text, Guess { line: self.line, bytes });
    }

    fn styled(&self, text: &str, cx: &Context<'_>, measure: &Measure<'_>) -> RichText {
        let size = self.size.unwrap_or_else(|| measure.typefaces().size());
        let face = TextFace { family: self.family, bold: false, italic: false, size };
        // It would end a line there. Another sign that is not shown is as long.
        let text = RichText::new(text.replace('\r', UNSEEN), face, cx.theme.text_on_view);
        text.tab_width(self.tab_width)
    }

    /// The layout of the piece that a byte is in, and notes how high it is.
    fn lay_out(&mut self, byte: usize, cx: &Context<'_>, measure: &mut Measure<'_>) -> Shown {
        let text = self.text.clone();
        let found = text.find(byte);
        // Lines that say the same look the same, unless their looks go by their numbers.
        let line = if self.marks.is_some() { text.line(found.start) } else { 0 };
        let within = if self.marks.is_some() {
            found.start.saturating_sub(text.line_start(line))
        } else {
            0
        };
        let top = self.heights.top(&text, found.at);
        self.lay_out_piece(&found, (line, within), top, cx, measure)
    }

    /// The same for one that was found, with the number of its line, where it is in that, and how far down.
    fn lay_out_piece(
        &mut self,
        found: &Found<'_>,
        (line, within): (usize, usize),
        top: i64,
        cx: &Context<'_>,
        measure: &mut Measure<'_>,
    ) -> Shown {
        let (at, start, ends) = (found.at, found.start, found.ends);
        let made = self.made_in(start);
        let text: Arc<str> = found.text.into();
        let key = (line, within, Arc::clone(&text));
        let layout = if let Some(kept) = self.kept.get(&key).filter(|_| made.is_none()) {
            Arc::clone(kept)
        } else if let Some(made) = &made {
            let room = self.made_for.and_then(|made_for| made_for.0);
            let part = LinePart { line, start: within, text: &text };
            let marks = self.marks.iter().flat_map(|marks| marks(part)).collect();
            let styled = |text: &str| self.styled(text, cx, measure);
            let all = with_composed(made, &text, marks, (styled, cx.theme));
            Arc::new(measure.lay_out(&all, room))
        } else {
            let room = self.made_for.and_then(|made_for| made_for.0);
            let part = LinePart { line, start: within, text: &text };
            let marks = self.marks.iter().flat_map(|marks| marks(part));
            let plain = self.styled(&text, cx, measure);
            let styled = marks.fold(plain, |text, (bytes, mark)| text.mark(bytes, mark));
            let layout = Arc::new(measure.lay_out(&styled, room));
            if self.kept_bytes.saturating_add(text.len()) > MAX_KEPT {
                self.kept.clear();
                self.kept_bytes = 0;
            }
            self.kept_bytes = self.kept_bytes.saturating_add(text.len());
            self.kept.insert(key, Arc::clone(&layout));
            layout
        };
        self.widest = self.widest.max(layout.size().w());
        self.heights.set(&self.text, at, layout.size().h());
        let within = made.map(|made| made.0);
        let number = None;
        Shown { start, top, ends, layout, line, number, found: Vec::new(), within }
    }

    /// Lays out what is in sight, and brings the caret there first if that is wanted.
    fn settle(&mut self, reveal: bool, cx: &Context<'_>, measure: &mut Measure<'_>) {
        let made_for = self.made_for;
        self.check_room(cx, measure);
        self.lay_out_block(self.made_for != made_for, cx, measure);
        (self.is_stale, self.is_to_reveal) = (false, false);
        let (mut position, mut length) = (self.position, 0);
        for _ in 0..TRIES {
            if let Some(to) = self.goes_to {
                self.position = self.position_of(to);
            }
            if reveal {
                self.reveal(cx, measure);
            }
            self.position = self.scroll_down().position;
            self.show(cx, measure);
            if (position, length) == (self.position, self.heights.all()) {
                break;
            }
            (position, length) = (self.position, self.heights.all());
        }
        self.goes_to = None;
        self.position = self.scroll_down().position;
        self.aside = self.scroll_across().position;
    }

    /// Lays out what the application changed since the last time, before anything else is done to it.
    fn catch_up(&mut self, cx: &Context<'_>, measure: &mut Measure<'_>) {
        self.follow_others();
        if self.is_stale {
            let is_to_reveal = self.is_to_reveal;
            self.settle(is_to_reveal, cx, measure);
        }
    }

    /// Lays out the pieces from the first in sight to the last, going from one to the next.
    fn show(&mut self, cx: &Context<'_>, measure: &mut Measure<'_>) {
        self.shown.clear();
        let text = self.text.clone();
        let bottom = self.position.saturating_add(self.room.h().into());
        let y = self.position.saturating_sub(GAP.into());
        let mut found = text.get(self.heights.find_down(&text, y));
        let mut top = self.heights.top(&text, found.at);
        let mut number = text.line(found.start);
        let mut line_start = text.line_start(number);
        loop {
            let own = found.start.saturating_sub(line_start);
            let look = if self.marks.is_some() { (number, own) } else { (0, 0) };
            let mut shown = self.lay_out_piece(&found, look, top, cx, measure);
            (shown.line, shown.number) = (number, (own == 0).then_some(number));
            if let Some(find) = &self.find {
                shown.found = find.in_line(shown.layout.text());
            }
            top = top.saturating_add(shown.layout.size().h().into());
            self.shown.push(shown);
            let Some(next) = text.next(&found) else {
                break;
            };
            top = top.saturating_add(self.heights.gap_before(next.at));
            if top >= bottom {
                break;
            }
            if found.ends {
                (number, line_start) = (number.saturating_add(1), next.start);
            }
            found = next;
        }
    }

    /// Moves what is in sight so that the caret is in it.
    fn reveal(&mut self, cx: &Context<'_>, measure: &mut Measure<'_>) {
        let place = self.caret;
        let shown = self.lay_out(self.text.find(place.byte).start, cx, measure);
        let caret = shown.layout.caret(shown.own(place.byte), place.is_end);
        let top = shown.top.saturating_add(caret.y().into());
        let bottom =
            top.saturating_add(caret.h().into()).saturating_add(i64::from(GAP).saturating_mul(2));
        let page = i64::from(self.room.h());
        self.position = self.position.max(bottom.saturating_sub(page)).min(top);
        if !self.wraps {
            // With some of what is beside it.
            let beside = i64::from(self.line).saturating_mul(2);
            let x = i64::from(caret.x());
            let end = x.saturating_add(i64::from(GAP).saturating_mul(2)).saturating_add(1);
            let page = i64::from(self.across());
            if end > self.aside.saturating_add(page) {
                self.aside = end.saturating_add(beside).saturating_sub(page);
            } else if x < self.aside {
                self.aside = x.saturating_sub(beside).max(0);
            }
        }
    }

    /// Where the corner of a piece is in the view, or far outside it.
    fn corner(&self, shown: &Shown) -> Point {
        let most = i64::from(i32::MAX);
        let small = |n: i64| i32::try_from(n.clamp(most.saturating_neg(), most)).unwrap_or(0);
        let y = shown.top.saturating_sub(self.position);
        let x = GAP.saturating_add(self.gutter).saturating_sub(small(self.aside));
        Point::new(x, small(y).saturating_add(GAP))
    }

    /// The piece in sight that a byte is in.
    fn shown_at(&self, byte: usize) -> Option<&Shown> {
        let after = self.shown.partition_point(|shown| shown.start <= byte);
        let shown = self.shown.get(after.checked_sub(1)?)?;
        (byte <= shown.end()).then_some(shown)
    }

    /// Where a caret is in the view, if that is in a piece in sight.
    fn caret_rect(&self, place: Place) -> Option<Rect> {
        let shown = self.shown_at(place.byte)?;
        let corner = self.corner(shown);
        let caret = shown.layout.caret(shown.own(place.byte), place.is_end);
        Some(caret.moved(corner.x, corner.y))
    }

    /// The place between two characters that is nearest to a point in the view, or outside it.
    fn place_at(&self, at: Point) -> Place {
        let below = |shown: &Shown| self.corner(shown).y <= at.y;
        let after = self.shown.partition_point(below).saturating_sub(1);
        let Some(shown) = self.shown.get(after) else {
            return self.caret;
        };
        let corner = self.corner(shown);
        let at = Point::new(at.x.saturating_sub(corner.x), at.y.saturating_sub(corner.y));
        place_in(shown, at)
    }
}

/// The place in a piece that is nearest to a point of it.
fn place_in(shown: &Shown, at: Point) -> Place {
    let layout = &shown.layout;
    let line = layout.line_down(at.y);
    let byte = layout.nearest(at);
    let is_last = line.saturating_add(1) >= layout.line_count();
    let bytes = layout.line_bytes(line);
    let is_end = !is_last && byte == bytes.end && byte > bytes.start;
    Place { byte: shown.start.saturating_add(byte), is_end }
}

impl<M: 'static> View<M> for Editor<M> {
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M> {
        self.follow_others();
        // In another room the lines before it may take more.
        let all = Rect::of(self.room);
        let was_seen = self.room != cx.size
            && self.caret_rect(self.caret).is_some_and(|caret| !caret.intersect(all).is_empty());
        let is_to_reveal = self.is_to_reveal || was_seen;
        self.settle(is_to_reveal, cx, text);
        let before = self.seen.take();
        self.tell_sight(before, Response::none())
    }

    fn is_behind(&self) -> bool {
        self.known != self.shared.number()
    }

    fn scroll(&self) -> Scroll {
        self.scroll_down()
    }

    fn scroll_aside(&self) -> Scroll {
        self.scroll_across()
    }

    fn event(&mut self, _cx: &Context<'_>, _event: ViewEvent) -> Response<M> {
        // All of them come with the means to measure.
        Response::unused()
    }

    fn event_measured(
        &mut self,
        cx: &Context<'_>,
        event: ViewEvent,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        self.catch_up(cx, text);
        let before = self.sight();
        let response = self.take(cx, event, text);
        let is_whole = std::mem::take(&mut self.is_drawn_whole);
        let response = if is_whole { response.redraw() } else { response };
        self.tell_sight(before, response)
    }

    fn pasted(
        &mut self,
        cx: &Context<'_>,
        got: paranoid_ui_base::Got,
        text: &mut Measure<'_>,
    ) -> Response<M> {
        match got.text() {
            Some(new) if !self.is_read_only => {
                self.catch_up(cx, text);
                let before = self.sight();
                let response = self.paste(cx, &new, text);
                self.tell_sight(before, response)
            }
            _ => Response::none(),
        }
    }

    fn writes_at(&self) -> Option<Rect> {
        self.written_at()
    }

    fn write(&mut self, cx: &Context<'_>, what: Written, text: &mut Measure<'_>) -> Response<M> {
        self.catch_up(cx, text);
        let before = self.sight();
        let response = self.written(cx, what, text);
        self.tell_sight(before, response)
    }

    fn composed(&self) -> Option<Composed> {
        self.composed.clone()
    }

    fn takes_tab(&self) -> bool {
        self.takes_tab && !self.is_read_only
    }

    fn pointer(&self, at: Point) -> Pointer {
        if self.is_on_mark(at) {
            return Pointer::Link;
        }
        if self.is_beside(at) {
            return Pointer::Arrow;
        }
        self.pointer_on_block(at).unwrap_or(Pointer::Text)
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let selections = self.all_selections();
        // While something is looked for, what is selected is what was found last, wherever the keyboard is.
        let is_lit = cx.focused || self.find.is_some();
        let behind = if is_lit { cx.theme.selected } else { cx.theme.selected_inactive };
        self.paint_numbers(cx, painter);
        self.paint_marks(cx, painter);
        let beside = Rect::new(self.gutter, 0, self.across(), self.room.h());
        painter.clipped(beside, |painter| self.paint_text(cx, painter, &selections, behind));
        painter.clipped(beside, |painter| self.paint_block(cx, painter));
        if cx.focused {
            let own = (self.caret, self.anchor);
            let all = self.others.iter().map(|caret| (caret.place, caret.anchor)).chain([own]);
            let carets = all.filter(|(place, anchor)| place.byte == *anchor);
            painter.clipped(beside, |painter| {
                for caret in carets.filter_map(|(place, _)| self.caret_rect(place)) {
                    painter.fill(caret, cx.theme.text_on_view);
                }
            });
        }
    }
}

impl<M> Editor<M> {
    /// The numbers of the lines that begin in sight, at the right of their room.
    fn paint_numbers(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        if self.gutter == 0 {
            return;
        }
        let edge = Rect::new(self.gutter.saturating_sub(1), 0, 1, self.room.h());
        painter.fill(edge, cx.theme.selected_inactive);
        if !self.has_numbers {
            return;
        }
        let ink = cx.theme.text_on_view.over(cx.theme.view, 0xa0);
        let right = self.gutter.saturating_sub(self.strips().0).saturating_sub(GAP);
        for shown in &self.shown {
            let y = self.corner(shown).y;
            let is_seen = y < painter.exposed().bottom()
                && y.saturating_add(self.line) > painter.exposed().y();
            if let Some(number) = shown.number.filter(|_| is_seen) {
                let text = number.saturating_add(1).to_string();
                let size = self.size.unwrap_or_else(|| painter.measure().typefaces().size());
                let face = TextFace { family: self.family, bold: false, italic: false, size };
                let layout = painter.measure().lay_out(&RichText::new(text, face, ink), None);
                let x = right.saturating_sub(layout.size().w());
                painter.layout(Point::new(x, y), &layout);
            }
        }
    }

    fn paint_text(
        &self,
        cx: &Context<'_>,
        painter: &mut Painter<'_>,
        selections: &[Range<usize>],
        behind: paranoid_ui_base::Color,
    ) {
        for shown in &self.shown {
            let corner = self.corner(shown);
            let place = Rect::new(corner.x, corner.y, self.room.w(), shown.layout.size().h());
            if place.bottom() < painter.exposed().y() || place.y() > painter.exposed().bottom() {
                continue;
            }
            painter.layout(corner, &shown.layout);
            for found in &shown.found {
                for rect in shown.layout.rects(found) {
                    let rect = rect.moved(corner.x, corner.y);
                    painter.fill(rect, cx.theme.active);
                    painter.clipped(rect, |painter| {
                        painter.layout_in(corner, &shown.layout, cx.theme.text_on_active);
                    });
                }
            }
            let length = shown.layout.text().len();
            let own = |byte: usize| shown.own(byte).min(length);
            let end = shown.end();
            let first = selections.partition_point(|bytes| bytes.end <= shown.start);
            let here = selections.iter().skip(first).take_while(|bytes| bytes.start <= end);
            let mut rects = Vec::new();
            let mut has_end = false;
            for selection in here {
                rects.extend(shown.layout.rects(&(own(selection.start)..own(selection.end))));
                has_end |= selection.contains(&end);
            }
            if shown.ends && has_end {
                // The end of a line is something, too.
                let last = shown.layout.caret(length, true);
                rects.push(Rect::new(last.x(), last.y(), self.line / 3, last.h()));
            }
            for rect in rects {
                let rect = rect.moved(corner.x, corner.y);
                painter.fill(rect, behind);
                painter.clipped(rect, |painter| {
                    painter.layout_in(corner, &shown.layout, cx.theme.text_on_selected);
                });
            }
        }
    }
}
