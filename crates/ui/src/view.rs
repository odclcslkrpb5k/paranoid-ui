//! A widget whose content the application keeps and draws. `docs/view.md` says what a view may count
//! on; this is the interface, and `host.rs` is the toolkit's side of it.

use std::any::Any;
use std::fmt;
use std::time::Duration;

use paranoid_ui_base::{
    Button, Canvas, Color, DragOver, Edges, Got, Image, Key, Modifiers, Offer, Point, Pointer,
    Rect, Selection, Size, Want,
};
use paranoid_ui_text::{Font, Layout, RichText};

use crate::choices::ListAsk;
use crate::drag::{Drag, Taking, Verdict};
use crate::fonts::{Fonts, Typefaces};
use crate::icons::Icon;
use crate::layout::low_button_size;
use crate::menu::Menu;
use crate::paint::low_button;
use crate::scrollbar::arrow;
use crate::theme::Theme;
use crate::writing::{Composed, Written};

/// What an application draws itself. It is given all it may use, so a test needs no display.
pub trait View<M>: Any {
    /// The room, the fonts or the theme changed, or a response asked for a layout: work out where
    /// everything is. It may be called two or three times in a row, with less room beside each
    /// scrollbar, so it must not write down a new scroll position.
    fn layout(&mut self, cx: &Context<'_>, text: &mut Measure<'_>) -> Response<M>;

    /// The least height of the whole view, with its edge, if that follows from the fonts. What `add_view` was
    /// told counts where it is more.
    fn height(&self, _theme: &Theme, _text: &mut Measure<'_>) -> i32 {
        0
    }

    /// The least width of the whole view, with its edge, if that follows from what it shows. It is asked for often, so what takes
    /// long to measure should be kept. As with `height`, the larger counts.
    fn width(&mut self, _theme: &Theme, _text: &mut Measure<'_>) -> i32 {
        0
    }

    /// Where text is typed into it now, in the view: for one that takes text from an input method, with `write`. None while it takes none.
    fn writes_at(&self) -> Option<Rect> {
        None
    }

    /// Takes what an input method has made. A text in the making is shown at the caret until another comes in its place.
    fn write(&mut self, _cx: &Context<'_>, _what: Written, _text: &mut Measure<'_>) -> Response<M> {
        Response::unused()
    }

    /// The text in the making that it shows.
    fn composed(&self) -> Option<Composed> {
        None
    }

    /// Whether what it shows was changed by somebody else, another view of the same, say, so that it has to be laid out again. Asked before each
    /// frame, so it should be quick.
    fn is_behind(&self) -> bool {
        false
    }

    /// What the scrollbar shows. Asked after each call to `layout` and `event`.
    fn scroll(&self) -> Scroll {
        Scroll::default()
    }

    /// What the other scrollbar shows, across that of `scroll`, for a view that is larger in both directions. Its axis
    /// is the other one, whatever this says. Asked at the same times.
    fn scroll_aside(&self) -> Scroll {
        Scroll::default()
    }

    fn event(&mut self, cx: &Context<'_>, event: ViewEvent) -> Response<M>;

    /// What the mouse looks like over this point of the view.
    fn pointer(&self, _at: Point) -> Pointer {
        Pointer::Arrow
    }

    /// Whether the view hears of the pointer while no button is down: `ViewEvent::Hover`.
    fn hovers(&self) -> bool {
        false
    }

    /// What there is to say about this point, and the part of the view it is about: where a link leads.
    /// Shown when the pointer rests there. It is asked at each movement, so it should be quick.
    fn tip(&self, _at: Point) -> Option<(Rect, String)> {
        None
    }

    /// The same for a view that has to measure for it: whether a text is cut, say. Without this it is `tip`.
    fn tip_measured(&self, at: Point, _text: &mut Measure<'_>) -> Option<(Rect, String)> {
        self.tip(at)
    }

    /// The same as `event` for a view that has to measure for it: one in which text is typed, say. Without this it is `event`.
    fn event_measured(
        &mut self,
        cx: &Context<'_>,
        event: ViewEvent,
        _text: &mut Measure<'_>,
    ) -> Response<M> {
        self.event(cx, event)
    }

    /// What was read for it, after `Response::paste` or `paste_selected`.
    fn pasted(&mut self, _cx: &Context<'_>, _got: Got, _text: &mut Measure<'_>) -> Response<M> {
        Response::none()
    }

    /// Whether Tab is a key for the view, and Ctrl and Tab goes on to the next widget instead. If it answers Tab with
    /// `Response::unused`, that does so too.
    fn takes_tab(&self) -> bool {
        false
    }

    /// Paints what meets `painter.exposed()`. The background is already there.
    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>);

    /// Something is dragged over the view, by this program or another: says whether it may be dropped
    /// there. `None` when it has left or was dropped: take away what showed the place.
    ///
    /// It is asked at each movement, when the view scrolled or was changed under it, and once more
    /// at the drop.
    fn drag_over(&mut self, _cx: &Context<'_>, _over: Option<&DragOver>) -> (Verdict, Response<M>) {
        (Verdict::No, Response::none())
    }

    /// Something was dropped where `drag_over` would take it.
    fn dropped(&mut self, _cx: &Context<'_>, _over: &DragOver) -> Taking<M> {
        Taking::none()
    }
}

/// What a view is told with each call.
#[derive(Clone, Copy, Debug)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
#[non_exhaustive]
pub struct Context<'a> {
    /// The view's own, without its scrollbars.
    pub size: Size,
    pub theme: &'a Theme,
    /// It has the keyboard, and its window does.
    pub focused: bool,
    /// Focused, and the keyboard was used last and not the mouse: draw where the keyboard is.
    pub focus_visible: bool,
    /// Where the pointer is, while it is over the view or a button is held from it.
    pub pointer: Option<Point>,
    /// How far the pointer moves, in pixels, before a press is a drag.
    pub drag_threshold: i32,
    /// For a key: it is held, and came before. What is meant once should not be done again.
    pub is_repeat: bool,
    /// While painting: whether the user can do something with it. A view that is disabled hears of nothing.
    pub enabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    #[default]
    Vertical,
}

impl Axis {
    /// The one across it.
    #[must_use]
    pub const fn other(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
}

/// What a scrollbar shows: `page` pixels of `length` are in sight, from `position` on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scroll {
    pub axis: Axis,
    pub length: i64,
    pub page: i64,
    pub position: i64,
    /// What one press on an arrow moves.
    pub step: i64,
}

impl Scroll {
    /// The furthest position there is.
    #[must_use]
    pub fn end(&self) -> i64 {
        self.length.saturating_sub(self.page).max(0)
    }

    /// The nearest position there is.
    #[must_use]
    pub fn clamp(&self, position: i64) -> i64 {
        position.clamp(0, self.end())
    }
}

/// The buttons that are down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Buttons {
    pub left: bool,
    pub middle: bool,
    pub right: bool,
}

impl Buttons {
    pub(crate) const fn set(&mut self, button: Button, down: bool) {
        match button {
            Button::Left => self.left = down,
            Button::Middle => self.middle = down,
            Button::Right => self.right = down,
            Button::Back | Button::Forward => {}
        }
    }

    #[must_use]
    pub const fn any(self) -> bool {
        self.left || self.middle || self.right
    }
}

/// What happens to a view. Points are from its top left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum ViewEvent {
    /// `count` is 2 for a double click, and counts on.
    Pressed {
        at: Point,
        button: Button,
        held: Modifiers,
        count: u8,
    },
    Released {
        at: Point,
        button: Button,
    },
    /// The pointer moved with a button down.
    Moved {
        at: Point,
        down: Buttons,
    },
    /// The pointer is here with no button down, or has left. Only for a view that `hovers`. Told when the
    /// pointer moved, and when something else may be under it: after a scroll, a layout or a release.
    /// While a button is down there is none.
    Hover(Option<Point>),
    /// Every press is over, and no release follows.
    Cancelled,
    /// 120ths of a step, positive for further on, whichever wheel it was.
    Wheel {
        amount: i32,
        held: Modifiers,
    },
    /// The same for the other scrollbar, while there is one: the wheel to the side, or the usual one with Shift.
    WheelAside {
        amount: i32,
        held: Modifiers,
    },
    /// The user moved the scrollbar. The position is one that `scroll` allows.
    ScrollTo(i64),
    /// The user moved the other one. The position is one that `scroll_aside` allows.
    ScrollAsideTo(i64),
    Key(Key, Modifiers),
    /// The view got or lost the keyboard.
    Focus(bool),
    /// The timer with this tag is due.
    Timer(u32),
}

/// What to draw again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Redraw {
    Part(Rect),
    All,
}

/// What a view wants of the clipboard.
pub(crate) enum Clip {
    Offer(Selection, Offer),
    Read(Selection, Want),
}

/// What there is to do with a text now, for its menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub(crate) struct Editing {
    pub(crate) has_selection: bool,
    pub(crate) has_text: bool,
    pub(crate) can_change: bool,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
}

/// What a view wants done, from any of its calls. Start with `none` or `unused` and add to it.
#[must_use]
pub struct Response<M> {
    pub(crate) used: bool,
    pub(crate) messages: Vec<M>,
    pub(crate) redraw: Redraw,
    pub(crate) layout: bool,
    /// Tags, with when each is due or `None` to stop it.
    pub(crate) timers: Vec<(u32, Option<Duration>)>,
    pub(crate) bell: bool,
    pub(crate) drag: Option<Drag<M>>,
    pub(crate) menu: Option<(Rect, Menu<M>)>,
    /// What becomes of the list of choices that belongs to the view.
    pub(crate) list: Option<ListAsk>,
    pub(crate) clips: Vec<Clip>,
    /// The menu of a text, by this part.
    pub(crate) edit_menu: Option<(Rect, Editing)>,
}

impl<M> fmt::Debug for Response<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Response");
        s.field("used", &self.used).field("messages", &self.messages.len());
        s.field("redraw", &self.redraw).field("layout", &self.layout).finish_non_exhaustive()
    }
}

impl<M> Response<M> {
    /// The event was dealt with, and nothing changed that shows.
    pub const fn none() -> Self {
        Self {
            used: true,
            messages: Vec::new(),
            redraw: Redraw::Part(Rect::new(0, 0, 0, 0)),
            layout: false,
            timers: Vec::new(),
            bell: false,
            drag: None,
            menu: None,
            list: None,
            clips: Vec::new(),
            edit_menu: None,
        }
    }

    /// The view has no use for this key: it goes to the application's `on_key`.
    pub const fn unused() -> Self {
        let mut none = Self::none();
        none.used = false;
        none
    }

    /// Drags something out of the view. Only in answer to `Moved` with the left button down; every
    /// press is over then. The messages of this response are handled before anything moves.
    pub fn drag(mut self, drag: Drag<M>) -> Self {
        self.drag = Some(drag);
        self
    }

    /// Opens a menu by a part of the view, after this event.
    pub fn menu(mut self, by: Rect, menu: Menu<M>) -> Self {
        self.menu = Some((by, menu));
        self
    }

    /// Puts something on the clipboard. Only in answer to what the user did: a window system may refuse it at any other
    /// time.
    pub fn copy(mut self, offer: Offer) -> Self {
        self.clips.push(Clip::Offer(Selection::Clipboard, offer));
        self
    }

    /// Offers what the user has just selected, for the middle button to paste elsewhere: at the end of a drag over it.
    pub fn offer_selected_text(mut self, text: impl Into<String>) -> Self {
        self.clips.push(Clip::Offer(Selection::Primary, Offer::new().text(text)));
        self
    }

    /// Reads the clipboard. `View::pasted` is told what came of it.
    pub fn paste(mut self, want: Want) -> Self {
        self.clips.push(Clip::Read(Selection::Clipboard, want));
        self
    }

    /// Reads what was last selected anywhere: for a press of the middle button.
    pub fn paste_selected(mut self, want: Want) -> Self {
        self.clips.push(Clip::Read(Selection::Primary, want));
        self
    }

    pub(crate) const fn edit_menu(mut self, by: Rect, editing: Editing) -> Self {
        self.edit_menu = Some((by, editing));
        self
    }

    pub(crate) const fn list(mut self, ask: ListAsk) -> Self {
        self.list = Some(ask);
        self
    }

    /// Everything looks different.
    pub const fn redraw(mut self) -> Self {
        self.redraw = Redraw::All;
        self
    }

    /// This part looks different. Several parts add up.
    pub fn redraw_only(mut self, part: Rect) -> Self {
        if let Redraw::Part(before) = self.redraw {
            self.redraw = Redraw::Part(before.union(part));
        }
        self
    }

    /// Things moved or changed size: call `layout` before the next frame, and draw everything.
    /// Ignored in the answer of `layout` itself.
    pub const fn layout(mut self) -> Self {
        self.layout = true;
        self
    }

    /// Tells the application. Several messages keep their order.
    pub fn message(mut self, message: M) -> Self {
        self.messages.push(message);
        self
    }

    /// What this has done and the other as well. The messages of this one come first.
    pub(crate) fn and(mut self, other: Self) -> Self {
        self.used |= other.used;
        self.messages.extend(other.messages);
        self.redraw = match (self.redraw, other.redraw) {
            (Redraw::Part(one), Redraw::Part(another)) => Redraw::Part(one.union(another)),
            (Redraw::All, _) | (_, Redraw::All) => Redraw::All,
        };
        self.layout |= other.layout;
        self.timers.extend(other.timers);
        self.bell |= other.bell;
        self.drag = other.drag.or(self.drag);
        self.menu = other.menu.or(self.menu);
        self.list = other.list.or(self.list);
        self.clips.extend(other.clips);
        self.edit_menu = other.edit_menu.or(self.edit_menu);
        self
    }

    /// Takes the messages out, for a view that has another within it, and turns those of a menu into its own. That other
    /// view drags nothing.
    pub(crate) fn split<N>(self, turn: &dyn Fn(M) -> Option<N>) -> (Vec<M>, Response<N>) {
        let menu = self.menu.map(|(by, menu)| (by, menu.map(turn)));
        let response = Response {
            used: self.used,
            messages: Vec::new(),
            redraw: self.redraw,
            layout: self.layout,
            timers: self.timers,
            bell: self.bell,
            drag: None,
            menu,
            list: self.list,
            clips: self.clips,
            edit_menu: self.edit_menu,
        };
        (self.messages, response)
    }

    /// The same with other messages, those of a menu and of a drag as well. For a view that is to run in several programs: inside it has
    /// messages of its own, and translates them once, where it answers as a `View<M>` for every `M: From<Own>`.
    pub fn map<N>(self, translate: impl Fn(M) -> N + 'static) -> Response<N>
    where
        M: 'static,
        N: 'static,
    {
        let messages = self.messages.into_iter().map(&translate).collect();
        let turn = |message| Some(translate(message));
        let menu = self.menu.map(|(by, menu)| (by, menu.map(&turn)));
        Response {
            used: self.used,
            messages,
            redraw: self.redraw,
            layout: self.layout,
            timers: self.timers,
            bell: self.bell,
            menu,
            drag: self.drag.map(|drag| drag.map(translate)),
            list: self.list,
            clips: self.clips,
            edit_menu: self.edit_menu,
        }
    }

    /// Sends `ViewEvent::Timer` once, after this long. It replaces a timer with the same tag.
    pub fn timer(mut self, tag: u32, after: Duration) -> Self {
        self.timers.push((tag, Some(after)));
        self
    }

    pub fn stop_timer(mut self, tag: u32) -> Self {
        self.timers.push((tag, None));
        self
    }

    /// Beeps: what was typed matches nothing, say.
    pub const fn bell(mut self) -> Self {
        self.bell = true;
        self
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextStyle {
    #[default]
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl Fonts {
    const fn style(&mut self, style: TextStyle) -> &mut Font {
        match style {
            TextStyle::Regular => &mut self.regular,
            TextStyle::Bold => &mut self.bold,
            TextStyle::Italic => &mut self.italic,
            TextStyle::BoldItalic => &mut self.bold_italic,
        }
    }
}

/// Measures text.
#[derive(Debug)]
pub struct Measure<'a> {
    pub(crate) fonts: &'a mut Fonts,
}

impl<'a> Measure<'a> {
    pub const fn new(fonts: &'a mut Fonts) -> Self {
        Self { fonts }
    }

    pub fn width(&mut self, style: TextStyle, text: &str) -> i32 {
        self.fonts.style(style).width(text)
    }

    /// How far from its start a byte of a text is. That is not the width of the text before it: a letter
    /// may stand nearer to the one after it.
    pub fn width_to(&mut self, style: TextStyle, text: &str, at: usize) -> i32 {
        self.fonts.style(style).width_to(text, at)
    }

    pub const fn line_height(&mut self, style: TextStyle) -> i32 {
        self.fonts.style(style).line_height()
    }

    /// Text that fits in `room` pixels, shortened in the middle if it must be.
    pub fn shorten(&mut self, style: TextStyle, text: &str, room: i32) -> String {
        self.fonts.style(style).shorten(text, room).into_owned()
    }

    /// Text that fits in `room` pixels, with its end left out if it must be.
    pub fn cut(&mut self, style: TextStyle, text: &str, room: i32) -> String {
        self.fonts.style(style).cut(text, room).into_owned()
    }

    /// At most `lines` lines of `room` pixels, the last shortened to hold what is left.
    pub fn wrap(&mut self, style: TextStyle, text: &str, room: i32, lines: usize) -> Vec<String> {
        self.fonts.style(style).wrap(text, room, lines)
    }

    /// Lays out a text of mixed styles in lines of at most `room` pixels, or as wide as it needs.
    pub fn lay_out(&mut self, text: &RichText, room: Option<i32>) -> Layout {
        self.fonts.typesetter.lay_out(text, room)
    }

    /// The font files, for a `Typesetter` on another thread.
    #[must_use]
    pub fn typefaces(&self) -> Typefaces {
        self.fonts.typesetter.typefaces().clone()
    }

    /// The size of a compact push button that is no widget.
    pub(crate) fn low_button(&mut self, text: &str, theme: &Theme) -> Size {
        low_button_size(text, self.fonts, theme)
    }

    /// Changes when any width may have. Widths kept from before are good while it is the same.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.fonts.generation
    }
}

/// Draws in a view, with points from its top left corner. Nothing it draws leaves the part that is
/// exposed.
#[derive(Debug)]
pub struct Painter<'a> {
    pub(crate) canvas: &'a mut Canvas,
    pub(crate) fonts: &'a mut Fonts,
    pub(crate) origin: Point,
}

impl Painter<'_> {
    /// The part to paint. What does not meet it can be passed over.
    #[must_use]
    pub const fn exposed(&self) -> Rect {
        let back =
            Point::new(0_i32.saturating_sub(self.origin.x), 0_i32.saturating_sub(self.origin.y));
        self.canvas.clip().moved(back.x, back.y)
    }

    pub(crate) const fn placed(&self, rect: Rect) -> Rect {
        rect.moved(self.origin.x, self.origin.y)
    }

    pub fn fill(&mut self, rect: Rect, color: Color) {
        self.canvas.fill(self.placed(rect), color);
    }

    /// An outline of every second pixel, just inside `rect`: where the keyboard is.
    pub fn dotted(&mut self, rect: Rect, color: Color) {
        self.canvas.dotted(self.placed(rect), color);
    }

    /// Pixels that were drawn elsewhere, without anything of what is below.
    pub fn canvas(&mut self, at: Point, from: &Canvas) {
        let at = self.placed(Rect::new(at.x, at.y, 0, 0));
        self.canvas.canvas(at.x(), at.y(), from);
    }

    pub fn image(&mut self, at: Point, image: &Image) {
        let at = self.placed(Rect::new(at.x, at.y, 0, 0));
        self.canvas.image(at.x(), at.y(), image, u8::MAX);
    }

    /// A box that is on or off. On a row that is lit, one that is on has the colour of the row: a dot shows it there.
    pub(crate) fn check(&mut self, mark: Rect, is_on: bool, is_lit: bool, theme: &Theme) {
        self.fill(mark, if is_on { theme.field } else { theme.face });
        self.edge(mark, if is_on { theme.sunken() } else { theme.raised() }, theme.bevel);
        if is_on && is_lit {
            self.fill(mark.inset(mark.w() / 3), theme.text_on_selected);
        }
    }

    /// The sign of a branch: a minus on one that is open, and else a plus.
    pub(crate) fn sign(&mut self, sign: Rect, is_open: bool, theme: &Theme) {
        self.fill(sign, theme.face);
        self.edge(sign, theme.raised(), theme.bevel);
        let inside = sign.inset(i32::from(theme.bevel).saturating_add(2));
        self.fill(Rect::new(inside.x(), inside.middle(1), inside.w(), 1), theme.text);
        if !is_open {
            self.fill(Rect::new(inside.center(1), inside.y(), 1, inside.h()), theme.text);
        }
    }

    /// A line through these places, so many pixels wide, with smooth edges and round corners. The view's first pixel goes from 0 to 1 both ways.
    /// Where a place is not a number the line has a gap.
    pub fn line(&mut self, places: &[(f64, f64)], width: f64, color: Color) {
        let (x, y) = (f64::from(self.origin.x), f64::from(self.origin.y));
        let places: Vec<_> = places.iter().map(|place| (place.0 + x, place.1 + y)).collect();
        self.canvas.line(&places, width, color);
    }

    /// A push button that is no widget, drawn as those are. `Measure::low_button` has its size.
    pub(crate) fn low_button(
        &mut self,
        rect: Rect,
        text: &str,
        is_held: bool,
        is_enabled: bool,
        theme: &Theme,
    ) {
        low_button(self.canvas, self.fonts, theme, self.placed(rect), text, is_held, is_enabled);
    }

    /// The bevel of a part.
    pub(crate) fn edge(&mut self, rect: Rect, edges: Edges, width: u8) {
        self.canvas.thick_bevel(self.placed(rect), edges, width);
    }

    /// A triangle in the middle of a part.
    pub(crate) fn arrow(&mut self, rect: Rect, axis: Axis, forward: bool, ink: Color) {
        arrow(self.canvas, self.placed(rect), axis, forward, ink);
    }

    pub(crate) fn icon(&mut self, at: Point, icon: Icon, side: i32, ink: Color) {
        let at = self.placed(Rect::new(at.x, at.y, 0, 0));
        icon.draw(self.canvas, Point::new(at.x(), at.y()), side, ink);
    }

    /// One line of text with its top left corner at `at`.
    pub fn text(&mut self, at: Point, style: TextStyle, text: &str, color: Color) {
        let at = self.placed(Rect::new(at.x, at.y, 0, 0));
        self.fonts.style(style).draw(self.canvas, at.x(), at.y(), text, color);
    }

    /// A text of mixed styles with its top left corner at `at`. What it has rooms for is the caller's to
    /// draw.
    pub fn layout(&mut self, at: Point, layout: &Layout) {
        let at = self.placed(Rect::new(at.x, at.y, 0, 0));
        self.fonts.typesetter.draw(self.canvas, Point::new(at.x(), at.y()), layout);
    }

    /// The same in one colour, and without what its marks put behind it: for what is selected, `clipped` to that.
    pub fn layout_in(&mut self, at: Point, layout: &Layout, ink: Color) {
        let at = self.placed(Rect::new(at.x, at.y, 0, 0));
        let at = Point::new(at.x(), at.y());
        layout.draw_in(self.canvas, at, ink, &mut self.fonts.typesetter);
    }

    pub const fn measure(&mut self) -> Measure<'_> {
        Measure { fonts: self.fonts }
    }

    /// Draws with what may be painted narrowed to `rect`.
    pub fn clipped(&mut self, rect: Rect, draw: impl FnOnce(&mut Painter<'_>)) {
        let Self { canvas, fonts, origin } = self;
        canvas.clipped(rect.moved(origin.x, origin.y), |canvas| {
            draw(&mut Painter { canvas, fonts, origin: *origin });
        });
    }
}
