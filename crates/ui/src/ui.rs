//! The widgets of a window and what the user is doing with them. It knows no window system: events
//! go in, messages and pixels come out, so a test drives it exactly as a person would.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use paranoid_ui_base::{
    Button as MouseButton, Canvas, Edges, Event, Image, Key, Modifiers, Point, Pointer, Rect, Size,
};

use crate::choices::OpenList;
use crate::clipboard::{ClipboardAsk, Reader};
use crate::drag::{Drag, Guest, Rule};
use crate::embed::help::Help;
use crate::entry::Outcome;
use crate::fonts::{Fonts, SharedFonts, Typefaces};
use crate::host::{Hold, Timer};
use crate::icons::ButtonIcon;
use crate::layout::{arrange, measure};
use crate::menu::{Open, is_menu_key, menu_of};
use crate::number::Spin;
use crate::paint::{Shortened, State, field_inside, nearest, paint, scroll};
use crate::record::Recording;
use crate::rest::Rest;
use crate::surface::Turn;
use crate::theme::{CLASSIC, Theme};
use crate::tip::Tip;
use crate::tree::{Id, Node, Raw, Tree, UiError};
use crate::view::{Buttons, ViewEvent};
use crate::widget::{
    Button, Column, Container, Entry, Kind, Label, Picture, Pictured, Progress, Text, Toggle,
    ToggleStyle, Widget,
};

type OnKey<M> = Box<dyn Fn(Key, Modifiers) -> Option<M>>;
type OnFullscreen<M> = Box<dyn Fn(bool) -> Option<M>>;
type OnFrame<M> = Box<dyn Fn(FrameNews) -> Option<M>>;
type OnButton<M> = Box<dyn Fn(MouseButton) -> Option<M>>;

/// What moves by itself does so this often.
const FRAME: Duration = Duration::from_millis(40);

/// What the user is used to, on the whole desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Habits {
    /// Presses this close together, in milliseconds and in pixels, are one double click.
    pub(crate) click_time: u32,
    pub(crate) click_distance: u32,
    /// How far the pointer moves before a press is a drag.
    pub(crate) drag_threshold: u32,
}

impl Default for Habits {
    /// GTK 3's.
    fn default() -> Self {
        Self { click_time: 400, click_distance: 5, drag_threshold: 8 }
    }
}

/// What the menu and shortcuts of a text field do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edit {
    Cut,
    Copy,
    Paste,
    All,
    /// Shows a secret, or hides it.
    Reveal,
    /// Of a text of many lines.
    Undo,
    Redo,
}

/// What became of a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameNews {
    /// It was handed to the X server. `spent` is the time for its layout, painting and sending; what
    /// `App::update` did before is not in it.
    Sent { at: Instant, spent: Duration },
    /// The server has read it, and the next may follow. When it is on the glass, only the server and
    /// the compositor know. Does not come from a server without shared memory, on another computer.
    Read { at: Instant },
}

/// The last press, for counting clicks.
#[derive(Clone, Copy, Debug)]
struct Click {
    button: MouseButton,
    at: Point,
    time: u32,
    count: u8,
}

/// A wheel that goes on with no longer a rest than this is still at the same thing. Firefox waits as long.
const TURN: Duration = Duration::from_millis(1500);

/// A wheel being turned, or fingers that scroll.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Turning {
    raw: Raw,
    /// Where the pointer was at the first step.
    from: Point,
    until: Duration,
}

/// The widgets of one window. `M` is the application's message type.
#[expect(clippy::struct_excessive_bools, reason = "independent facts, not one state")]
pub struct Ui<M> {
    pub(crate) tree: Tree<M>,
    pub(crate) root: Raw,
    pub(crate) fonts: SharedFonts,
    pub(crate) theme: Theme,
    /// Counts changes of the theme.
    pub(crate) look: u64,
    pub(crate) size: Size,
    pub(crate) focus: Option<Raw>,
    /// The widget that shows a text in the making, and whether the user put an end to one.
    pub(crate) composing: Option<Raw>,
    pub(crate) is_composing_ended: bool,
    /// The widget the left button went down on, until it comes up.
    pub(crate) pressed: Option<Raw>,
    /// The widget last drawn as held down.
    drawn_held: Option<Raw>,
    pub(crate) pointer: Point,
    /// The pointer is over the window.
    pub(crate) pointer_inside: bool,
    /// The view that knows of the pointer without a button, and where it was told that it is.
    pub(crate) hovered: Option<(Raw, Point)>,
    /// Something else may be under the pointer than the view was told.
    pub(crate) hover_stale: bool,
    /// The window has the keyboard.
    pub(crate) active: bool,
    /// The keyboard was used last, and not the mouse.
    pub(crate) keyboard_used: bool,
    /// The view that buttons are held from, and which they are.
    pub(crate) capture: Option<Raw>,
    pub(crate) down: Buttons,
    pub(crate) hold: Option<Hold>,
    pub(crate) timers: Vec<Timer>,
    /// The time since the start, as `advance` tells it.
    pub(crate) clock: Duration,
    pub(crate) bell: bool,
    last_click: Option<Click>,
    pub(crate) menu: Option<Open<M>>,
    /// The list of choices that is open. There is never a menu as well.
    pub(crate) list: Option<OpenList>,
    /// The number of the last popup, and of the last read of the clipboard.
    pub(crate) last_popup: u64,
    pub(crate) last_read: u64,
    pub(crate) readers: BTreeMap<u64, Reader<M>>,
    pub(crate) asks: Vec<ClipboardAsk>,
    stale: bool,
    /// The natural size, until something changes it.
    natural: Option<Size>,
    pub(crate) damage: Rect,
    pub(crate) messages: Vec<M>,
    on_close: Option<M>,
    on_key: Option<OnKey<M>>,
    on_button: Option<OnButton<M>>,
    on_frame: Option<OnFrame<M>>,
    title: Option<String>,
    /// Around everything, if it is not the theme's.
    margin: Option<u8>,
    /// What a wheel is being turned over.
    pub(crate) turning: Option<Turning>,
    /// What scrolls is fingers on a touchpad.
    pub(crate) by_fingers: bool,
    /// The key that types is held, and did so before.
    pub(crate) is_repeat: bool,
    pub(crate) on_no_hold: Option<M>,
    /// Whether it has all of a monitor, and what was asked of the window manager since the last frame.
    is_fullscreen: bool,
    wants_fullscreen: Option<bool>,
    on_fullscreen: Option<OnFullscreen<M>>,
    pub(crate) rest: Option<Rest<M>>,
    closing: bool,
    /// What Enter presses when nothing else wants it.
    default: Option<Raw>,
    escape_closes: bool,
    pub(crate) habits: Habits,
    pub(crate) tip: Tip,
    /// The arrow of an entry for numbers that is held down.
    pub(crate) spin: Option<Spin>,
    pub(crate) recording: Recording,
    /// The window has no frame, and closes at a press outside it.
    pub(crate) is_popup: bool,
    /// What may be dropped on which widget.
    pub(crate) rules: BTreeMap<Raw, Rule<M>>,
    /// What may be dropped anywhere.
    pub(crate) anywhere: Option<Rule<M>>,
    /// What is dragged now, or was dropped and is not over, began in this window.
    pub(crate) has_own_drag: bool,
    /// What a right click on which widget says.
    menus: BTreeMap<Raw, M>,
    /// What is dragged over the window.
    pub(crate) guest: Option<Guest>,
    /// What a view wants to drag.
    pub(crate) drag: Option<Drag<M>>,
    /// The view is being told of a movement that may start a drag.
    pub(crate) may_drag: bool,
    /// Where something was dropped, while its message is handled.
    pub(crate) menu_at: Option<Point>,
    /// A bar whose selected tab the next layout brings in sight.
    pub(crate) reveal: Option<Raw>,
    /// The views that show other applications, and the name of this window for those.
    pub(crate) embeds: Vec<Raw>,
    pub(crate) helps: Vec<Help<M>>,
    pub(crate) window_name: String,
    /// It is shown in another program's window, where the keyboard goes on once it was at the last widget.
    pub(crate) is_served: bool,
    /// Nothing here had a use for the last key, or the last button at the side of the mouse.
    pub(crate) was_unused: bool,
}

impl<M> fmt::Debug for Ui<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ui").field("size", &self.size).finish_non_exhaustive()
    }
}

/// Building and changing widgets.
impl<M: Clone + 'static> Ui<M> {
    /// # Errors
    /// Never in practice: an empty tree has room for its first widget.
    pub fn new(fonts: Fonts) -> Result<Self, UiError> {
        Self::with_theme(fonts, CLASSIC)
    }

    /// # Errors
    /// Never in practice: an empty tree has room for its first widget.
    pub fn with_theme(fonts: Fonts, theme: Theme) -> Result<Self, UiError> {
        Self::with_shared(SharedFonts::new(fonts), theme)
    }

    pub(crate) fn with_shared(fonts: SharedFonts, theme: Theme) -> Result<Self, UiError> {
        let mut tree = Tree::new();
        let root = tree.add(None, Kind::Column(Column::new()), false)?;
        Ok(Self {
            tree,
            root,
            fonts,
            theme,
            look: 0,
            size: Size::default(),
            focus: None,
            composing: None,
            is_composing_ended: false,
            pressed: None,
            drawn_held: None,
            pointer: Point::new(-1, -1),
            pointer_inside: false,
            hovered: None,
            hover_stale: false,
            active: true,
            keyboard_used: false,
            capture: None,
            down: Buttons::default(),
            hold: None,
            timers: Vec::new(),
            clock: Duration::ZERO,
            bell: false,
            last_click: None,
            menu: None,
            list: None,
            last_popup: 0,
            last_read: 0,
            readers: BTreeMap::new(),
            asks: Vec::new(),
            stale: true,
            natural: None,
            damage: Rect::default(),
            messages: Vec::new(),
            on_close: None,
            on_key: None,
            on_button: None,
            on_frame: None,
            title: None,
            margin: None,
            turning: None,
            by_fingers: false,
            is_repeat: false,
            on_no_hold: None,
            is_fullscreen: false,
            wants_fullscreen: None,
            on_fullscreen: None,
            rest: None,
            closing: false,
            default: None,
            escape_closes: false,
            habits: Habits::default(),
            tip: Tip::default(),
            spin: None,
            recording: Recording::default(),
            is_popup: false,
            rules: BTreeMap::new(),
            anywhere: None,
            has_own_drag: false,
            menus: BTreeMap::new(),
            guest: None,
            drag: None,
            may_drag: false,
            menu_at: None,
            reveal: None,
            embeds: Vec::new(),
            helps: Vec::new(),
            window_name: String::new(),
            is_served: false,
            was_unused: false,
        })
    }

    #[must_use]
    pub const fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Changes the fonts, for a `Ui` that belongs to no window of a `Program`; that has its own `set_fonts`.
    pub fn set_fonts(&mut self, fonts: Fonts) {
        self.fonts.replace(fonts);
        self.fonts_changed();
    }

    /// The font files of this window: a thread can have them, such as to give them to another program.
    #[must_use]
    pub fn typefaces(&self) -> Typefaces {
        self.fonts.get().typefaces()
    }

    /// The characters that no font has had since this was last asked. See `Fonts::given`.
    #[must_use]
    pub fn take_missing(&self) -> Vec<char> {
        self.fonts.get().take_missing()
    }

    /// Changes the look of everything at once.
    pub fn set_theme(&mut self, theme: Theme) {
        if self.theme != theme {
            self.close_list();
            self.theme = theme;
            self.look = self.look.saturating_add(1);
            self.touch();
            self.damage = Rect::of(self.size);
        }
    }

    /// The outermost column. It fills the window, less a margin.
    #[must_use]
    pub const fn root(&self) -> Id<Column> {
        Id::new(self.root)
    }

    /// Adds a widget at the end of a container, at its natural size along the container.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add<W: Widget<M>>(
        &mut self,
        parent: Id<impl Container>,
        widget: W,
    ) -> Result<Id<W>, UiError> {
        self.touch();
        self.tree.add(Some(parent.raw), widget.into_kind(), false).map(Id::new)
    }

    /// Like `add`, but the widget also takes a share of the room its container has left.
    ///
    /// # Errors
    /// When the container was removed, or is nested too deeply.
    pub fn add_expanding<W: Widget<M>>(
        &mut self,
        parent: Id<impl Container>,
        widget: W,
    ) -> Result<Id<W>, UiError> {
        self.touch();
        self.tree.add(Some(parent.raw), widget.into_kind(), true).map(Id::new)
    }

    /// Reads a widget, `entry.text()` say.
    ///
    /// # Errors
    /// When it was removed.
    pub fn get<W: Widget<M>>(&self, id: Id<W>) -> Result<&W, UiError> {
        self.tree.get(id.raw).and_then(|node| W::of(&node.kind)).ok_or(UiError::Gone)
    }

    /// Removes a widget and all it holds. Their handles find nothing from then on.
    ///
    /// # Errors
    /// When it was removed before, or is the outermost column.
    pub fn remove<W>(&mut self, id: Id<W>) -> Result<(), UiError> {
        self.redraw(id.raw);
        let parent = self.tree.get(id.raw).and_then(|node| node.parent);
        self.tree.remove(id.raw)?;
        self.follow_panes(parent);
        self.touch();
        self.settle();
        Ok(())
    }

    /// Replaces a widget's text. An entry sends no message for it.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_text<W: Text>(&mut self, id: Id<W>, text: &str) -> Result<(), UiError> {
        let node = self.tree.get_mut(id.raw).ok_or(UiError::Gone)?;
        let old = match &mut node.kind {
            Kind::Label(label) => {
                if label.text != text {
                    label.set_text(text);
                    self.touch();
                    self.redraw(id.raw);
                }
                return Ok(());
            }
            Kind::Button(button) => &mut button.text,
            Kind::Toggle(toggle) => &mut toggle.text,
            Kind::Entry(entry) => {
                entry.line.set(text, entry.max);
                if let Some(number) = &mut entry.number {
                    number.set(text);
                }
                // The user asked to see another one.
                self.hide_secret(id.raw);
                self.redraw(id.raw);
                return Ok(());
            }
            Kind::Picture(_)
            | Kind::Column(_)
            | Kind::Row(_)
            | Kind::Grid(_)
            | Kind::Panel(_)
            | Kind::View(_)
            | Kind::Progress(_)
            | Kind::Surface(_)
            | Kind::Split(_)
            | Kind::Bar
            | Kind::Tabs(_) => {
                return Err(UiError::Gone);
            }
        };
        if old != text {
            text.clone_into(old);
            self.touch();
            self.redraw(id.raw);
        }
        Ok(())
    }

    /// Selects a part of an entry's text, given in bytes: `0..text.len()` for all of it, or a file's
    /// name without its extension. An end inside a perceived character moves to before it.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn select(
        &mut self,
        id: Id<Entry<M>>,
        part: std::ops::Range<usize>,
    ) -> Result<(), UiError> {
        let node = self.tree.get_mut(id.raw).ok_or(UiError::Gone)?;
        if let Kind::Entry(entry) = &mut node.kind {
            entry.line.select(part);
        }
        self.redraw(id.raw);
        Ok(())
    }

    /// Shows another image.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_image(
        &mut self,
        id: Id<Picture>,
        image: impl Into<Arc<Image>>,
    ) -> Result<(), UiError> {
        self.redraw(id.raw);
        let node = self.tree.get_mut(id.raw).ok_or(UiError::Gone)?;
        node.kind = Kind::Picture(Picture::new(image));
        self.touch();
        Ok(())
    }

    /// Shows that `done` parts of `all` are done. Of nothing, it is all done.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_progress(&mut self, id: Id<Progress>, done: u64, all: u64) -> Result<(), UiError> {
        self.show_progress(id, Progress::share(done, all))
    }

    /// Shows that something moves, but not how far it has to go.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_busy(&mut self, id: Id<Progress>) -> Result<(), UiError> {
        self.show_progress(id, Progress::busy())
    }

    fn show_progress(&mut self, id: Id<Progress>, progress: Progress) -> Result<(), UiError> {
        let node = self.tree.get_mut(id.raw).ok_or(UiError::Gone)?;
        if let Kind::Progress(shown) = &mut node.kind
            && *shown != progress
        {
            *shown = progress;
            self.redraw(id.raw);
        }
        Ok(())
    }

    /// Says which widget a label with a letter names: the keyboard goes there.
    ///
    /// # Errors
    /// When either was removed.
    pub fn set_label_for<W>(&mut self, label: Id<Label>, widget: Id<W>) -> Result<(), UiError> {
        self.tree.get(widget.raw).ok_or(UiError::Gone)?;
        if let Kind::Label(label) = &mut self.tree.get_mut(label.raw).ok_or(UiError::Gone)?.kind {
            label.names = Some(widget.raw);
        }
        Ok(())
    }

    /// Changes the picture of a button or toggle: to another, to an `Icon`, or to `None`.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_icon<W: Pictured>(
        &mut self,
        id: Id<W>,
        icon: impl Into<ButtonIcon>,
    ) -> Result<(), UiError> {
        let node = self.tree.get_mut(id.raw).ok_or(UiError::Gone)?;
        if let Kind::Button(Button { icon: shown, .. }) | Kind::Toggle(Toggle { icon: shown, .. }) =
            &mut node.kind
        {
            *shown = icon.into();
        }
        self.touch();
        self.redraw(id.raw);
        Ok(())
    }

    /// The message when the user wants a menu of a widget: at a right press on it, or at the Menu key
    /// while it has the keyboard. `open_menu` then opens it at the right place. On a container it
    /// covers everything in it that has no menu of its own. It replaces the menu of an entry. A view
    /// tells of right presses itself.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn on_menu<W>(&mut self, id: Id<W>, message: M) -> Result<(), UiError> {
        self.tree.get(id.raw).ok_or(UiError::Gone)?;
        // Those of widgets that are gone.
        self.menus.retain(|&raw, _| self.tree.get(raw).is_some());
        self.menus.insert(id.raw, message);
        Ok(())
    }

    /// Asks for the menu of a widget, or of what it is in. False when there is none, or a nearer one.
    fn ask_for_menu(&mut self, from: Option<Raw>) -> bool {
        let mut at = from;
        while let Some(raw) = at {
            let Some(node) = self.tree.get(raw).filter(|_| self.tree.usable(raw)) else {
                return false;
            };
            if matches!(node.kind, Kind::View(_)) {
                return false;
            }
            if let Some(message) = self.menus.get(&raw) {
                self.messages.push(message.clone());
                return true;
            }
            if menu_of(node, raw).is_some() {
                return false;
            }
            at = node.parent;
        }
        false
    }

    /// Turns a toggle, and the rest of its group for a radio one. Sends no message.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_on(&mut self, id: Id<Toggle<M>>, on: bool) -> Result<(), UiError> {
        self.get(id)?;
        self.turn(id.raw, on);
        Ok(())
    }

    /// Enables or disables a widget and all it holds.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_enabled<W>(&mut self, id: Id<W>, enabled: bool) -> Result<(), UiError> {
        self.tree.get_mut(id.raw).ok_or(UiError::Gone)?.enabled = enabled;
        self.redraw(id.raw);
        self.settle();
        Ok(())
    }

    /// Shows or hides a widget and all it holds. Hidden, it takes no room.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_visible<W>(&mut self, id: Id<W>, visible: bool) -> Result<(), UiError> {
        self.redraw(id.raw);
        let node = self.tree.get_mut(id.raw).ok_or(UiError::Gone)?;
        node.visible = visible;
        let parent = node.parent;
        self.follow_panes(parent);
        self.redraw(id.raw);
        self.touch();
        self.settle();
        Ok(())
    }

    /// Gives a widget no more width than this, however much there is: what it leaves in a `Row` goes to the others that take
    /// a share. It still gets what it needs. For a volume in a wide window, say.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn limit_width<W>(&mut self, id: Id<W>, most: i32) -> Result<(), UiError> {
        self.tree.get_mut(id.raw).ok_or(UiError::Gone)?.most = Some(most);
        self.touch();
        Ok(())
    }

    /// A widget and all it holds never take the keyboard, by a click or by Tab: it stays where it is, and with nobody
    /// every key goes to `on_key`. For the controls of a player, where Space is to pause whatever was clicked last.
    /// Their letters with Alt still work. Whoever uses no mouse needs a key of the program's own for each.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn keep_from_keyboard<W>(&mut self, id: Id<W>) -> Result<(), UiError> {
        self.tree.get_mut(id.raw).ok_or(UiError::Gone)?.has_no_keyboard = true;
        if self.focus.is_some_and(|raw| self.tree.has_no_keyboard(raw)) {
            self.move_focus(None);
        }
        Ok(())
    }

    /// Gives a widget the keyboard, if it can have it now.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn focus<W>(&mut self, id: Id<W>) -> Result<(), UiError> {
        let node = self.tree.get(id.raw).ok_or(UiError::Gone)?;
        if node.kind.takes_focus() && self.tree.usable(id.raw) {
            self.move_focus(Some(id.raw));
        }
        Ok(())
    }

    pub(crate) fn has_focus<W>(&self, id: Id<W>) -> bool {
        self.focus == Some(id.raw)
    }

    /// Where a widget is in the window. Up to date after `layout`.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn rect<W>(&self, id: Id<W>) -> Result<Rect, UiError> {
        self.tree.get(id.raw).map(|node| node.rect).ok_or(UiError::Gone)
    }

    /// Leaves this much free around everything in the window, and not what the theme says: nothing, for a film
    /// that goes to the edges.
    pub fn set_margin(&mut self, margin: u8) {
        self.touch();
        self.margin = Some(margin);
    }

    fn margin(&self) -> i32 {
        self.margin.unwrap_or(self.theme.panel_padding).into()
    }

    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }

    /// Asks for all of the monitor that the window is on, or gives it back. That is the window manager's to
    /// do, and the user may do it there too: `on_fullscreen` tells.
    pub const fn set_fullscreen(&mut self, fullscreen: bool) {
        self.wants_fullscreen = Some(fullscreen);
    }

    /// Whether the window has all of a monitor, as far as is known.
    #[must_use]
    pub const fn is_fullscreen(&self) -> bool {
        self.is_fullscreen
    }

    /// Hears when the window gets all of a monitor and when it no longer has it, whoever wanted that.
    pub fn on_fullscreen(&mut self, message: impl Fn(bool) -> Option<M> + 'static) {
        self.on_fullscreen = Some(Box::new(message));
    }

    /// The message when the user closes the window. Without one, the program ends.
    pub fn on_close(&mut self, message: M) {
        self.on_close = Some(message);
    }

    /// Sees each key that the widget with the keyboard has no use for: shortcuts, Escape.
    pub fn on_key(&mut self, message: impl Fn(Key, Modifiers) -> Option<M> + 'static) {
        self.on_key = Some(Box::new(message));
    }

    /// Sees the buttons at the mouse's side, back and forward, wherever the pointer is.
    pub fn on_button(&mut self, message: impl Fn(MouseButton) -> Option<M> + 'static) {
        self.on_button = Some(Box::new(message));
    }

    /// Hears of each frame of the window that is drawn: to measure, or to start what can wait until
    /// there is something to see. A message that changes what is seen causes the next frame.
    pub fn on_frame(&mut self, message: impl Fn(FrameNews) -> Option<M> + 'static) {
        self.on_frame = Some(Box::new(message));
    }

    pub(crate) fn framed(&mut self, news: FrameNews) {
        self.messages.extend(self.on_frame.as_ref().and_then(|on_frame| on_frame(news)));
    }

    /// Closes this window once the messages of its widgets are handled.
    pub const fn close(&mut self) {
        self.closing = true;
    }

    /// Whether the window is to close.
    #[must_use]
    pub const fn closing(&self) -> bool {
        self.closing
    }

    /// The button that Enter presses, unless the widget with the keyboard uses Enter itself. It has a
    /// dark edge.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_default(&mut self, button: Id<Button<M>>) -> Result<(), UiError> {
        self.get(button)?;
        for raw in [self.default, Some(button.raw)].into_iter().flatten() {
            self.redraw(raw);
        }
        self.default = Some(button.raw);
        Ok(())
    }

    /// Whether Escape does what closing the window does, when nothing else wants it.
    pub(crate) const fn escape_closes(&mut self, closes: bool) {
        self.escape_closes = closes;
    }
}

/// Driving it: `run` does this for a window, and a test does it without one.
impl<M: Clone + 'static> Ui<M> {
    /// The size at which everything fits as it wants to.
    pub fn natural_size(&mut self) -> Size {
        if let Some(size) = self.natural {
            return size;
        }
        let inside = measure(&mut self.tree, &mut self.fonts.get(), &self.theme, self.root);
        let size = inside.grow(self.margin());
        self.natural = Some(size);
        size
    }

    /// Lays everything out in a window of this size, as far as anything changed since the last
    /// time. Views may send messages.
    pub fn layout(&mut self, size: Size) {
        self.lay_out(size);
        if self.stale {
            // A view found that it needs another height, now that it knows its width. Once is enough before a frame.
            self.lay_out(size);
        }
    }

    fn lay_out(&mut self, size: Size) {
        if self.size != size || self.stale {
            if self.size != size {
                self.size = size;
                self.damage = Rect::of(size);
            }
            self.stale = false;
            self.natural_size();
            let inside = Rect::of(size).inset(self.margin());
            let moved =
                arrange(&mut self.tree, &mut self.fonts.get(), &self.theme, self.root, inside);
            self.damage = self.damage.union(moved);
        }
        if let Some(raw) = self.reveal.take()
            && let Some(Node { kind: Kind::Tabs(bar), rect, .. }) = self.tree.get_mut(raw)
        {
            bar.reveal(*rect, &self.theme);
        }
        self.lay_out_views();
        if self.hover_stale {
            self.hover();
            // If the answer was another layout, once is enough before a frame.
            self.lay_out_views();
        }
        self.check_tip();
        self.settle_labels();
        self.settle_subtitles();
        if let Some(raw) = self.surface() {
            self.settle_subtitle_pictures(raw);
        }
        self.tell_room();
    }

    /// The rectangle that what changed since the last `paint` lies in, in a window of this size.
    pub(crate) fn damage(&mut self, size: Size) -> Rect {
        if let Some((raw, Node { kind: Kind::Entry(entry), rect, .. })) =
            self.focus.and_then(|raw| self.tree.get_mut(raw).map(|node| (raw, node)))
        {
            let to = scroll(&mut self.fonts.get().regular, &self.theme, entry, *rect);
            if entry.scroll != to {
                entry.scroll = to;
                self.redraw(raw);
            }
        }
        // Whatever changed it: the pointer, the button, or the widget moving away under both.
        let held = self.held();
        if held != self.drawn_held {
            for raw in [held, self.drawn_held].into_iter().flatten() {
                self.redraw(raw);
            }
            self.drawn_held = held;
        }
        self.damage.intersect(Rect::of(size))
    }

    /// Draws what changed since the last time, and returns the rectangle it lies in.
    pub fn paint(&mut self, canvas: &mut Canvas) -> Rect {
        let damage = self.damage(canvas.size());
        self.damage = Rect::default();
        let held = self.drawn_held;
        let state = State {
            focus: self.focus.filter(|_| self.active),
            held,
            focus_visible: self.keyboard_used,
            capture: self.capture,
            pointer: self.pointer,
            bar: self.hold.map(|hold| (hold.raw, hold.part)),
            list: self.list.as_ref().map(OpenList::owner),
            default: self.default,
            phase: self.phase(),
            drop: self.guest.as_ref().and_then(Guest::highlight),
            drag_threshold: i32::try_from(self.habits.drag_threshold).unwrap_or(i32::MAX),
            arrow: self.held_arrow(),
        };
        let edge = self.is_popup.then(|| (Rect::of(self.size), self.theme.raised()));
        let drop = self.guest.as_ref().is_some_and(Guest::is_for_window) && !self.has_own_drag;
        let drop = drop.then(|| Rect::of(self.size));
        let Self { tree, fonts, theme, root, .. } = self;
        canvas.clipped(damage, |canvas| {
            canvas.fill(damage, theme.face);
            paint(tree, &mut fonts.get(), theme, canvas, *root, state, true);
            if let Some(rect) = drop {
                let all = Edges { top_left: theme.drop_target, bottom_right: theme.drop_target };
                canvas.thick_bevel(rect, all, theme.bevel.saturating_mul(2));
            }
            // No window manager draws one.
            if let Some((rect, edges)) = edge {
                canvas.thick_bevel(rect, edges, theme.bevel);
            }
        });
        damage
    }

    /// The messages the user has caused since the last call, oldest first.
    #[must_use]
    pub fn take_messages(&mut self) -> Vec<M> {
        std::mem::take(&mut self.messages)
    }

    /// Whether messages wait for `take_messages`.
    #[must_use]
    pub const fn has_messages(&self) -> bool {
        !self.messages.is_empty()
    }

    /// Whether a view asked for a beep since the last call.
    #[must_use]
    pub const fn take_bell(&mut self) -> bool {
        std::mem::replace(&mut self.bell, false)
    }

    pub(crate) const fn take_title(&mut self) -> Option<String> {
        self.title.take()
    }

    pub(crate) const fn take_fullscreen(&mut self) -> Option<bool> {
        self.wants_fullscreen.take()
    }

    /// Takes one event from the window.
    pub fn event(&mut self, event: Event) {
        self.rest_event(event);
        if let Event::Fingers(is_so) = event {
            self.by_fingers = is_so;
            return;
        }
        if self.key_news(event) {
            return;
        }
        if matches!(event, Event::Key(..)) && self.is_deaf() {
            return;
        }
        self.menu_at = None;
        if matches!(
            event,
            Event::Pressed(..) | Event::Key(..) | Event::Wheel(..) | Event::WheelAside(..)
        ) {
            self.hide_tip();
        }
        if matches!(event, Event::Pressed(..) | Event::Key(..) | Event::Active(false)) {
            self.end_composing();
        }
        if self.has_popup() && self.event_beside_popup(event) {
            return;
        }
        match event {
            Event::Exposed(rect) => self.damage = self.damage.union(rect),
            Event::PointerMoved(at) => self.pointer_to(at),
            Event::PointerLeft => {
                self.pointer_inside = false;
                self.tip_left();
                self.hover();
            }
            Event::Pressed(at, button @ (MouseButton::Back | MouseButton::Forward), held, _) => {
                match self.embed_under(at) {
                    Some((raw, at)) => self.press_side(raw, at, button, held),
                    None => self.tell_button(button),
                }
            }
            Event::Pressed(at, button, held, time) => {
                if let Some((raw, _)) = self.embed_under(at)
                    && let Some(embed) = self.embed_mut(raw)
                {
                    embed.pressed_at = time;
                }
                self.press(at, button, held, time);
            }
            Event::Released(at, button) => {
                self.release(at, button);
                self.hover();
            }
            Event::Wheel(at, amount, held) => self.wheel(at, amount, held, held.shift),
            Event::WheelAside(at, amount, held) => self.wheel(at, amount, held, true),
            // The next `layout` is given the new size, and a key was seen to above.
            Event::Resized(_) | Event::KeyDown(_) | Event::KeyRepeats | Event::Fingers(_) => {}
            Event::NoHold => match self.on_no_hold.take() {
                Some(message) => self.messages.push(message),
                // Nobody could use it.
                None => self.close_requested(),
            },
            Event::Key(key, held) => self.key(key, held),
            Event::Active(active) => {
                self.active = active;
                self.end_presses();
                if let Some(raw) = self.focus {
                    if !active {
                        self.hide_secret(raw);
                    }
                    self.redraw(raw);
                    self.tell(raw, ViewEvent::Focus(active));
                }
            }
            Event::Fullscreen(is_full) => {
                self.is_fullscreen = is_full;
                let message = self.on_fullscreen.as_ref().and_then(|message| message(is_full));
                self.messages.extend(message);
            }
            Event::CloseRequested => self.close_requested(),
        }
    }

    pub(crate) const fn stop_closing(&mut self) {
        self.closing = false;
    }

    pub(crate) fn tell_button(&mut self, button: MouseButton) {
        let message = self.on_button.as_ref().and_then(|on_button| on_button(button));
        self.was_unused |= message.is_none();
        self.messages.extend(message);
    }

    pub(crate) fn close_requested(&mut self) {
        match &self.on_close {
            Some(message) => self.messages.push(message.clone()),
            None => self.closing = true,
        }
    }

    /// A key went down, or goes on. What it types comes after this. False for any other event.
    pub(crate) fn key_news(&mut self, event: Event) -> bool {
        if let Event::KeyDown(key) = event {
            self.is_repeat = false;
            self.key_down(key);
            true
        } else {
            let is_repeat = matches!(event, Event::KeyRepeats);
            if is_repeat {
                self.is_repeat = true;
                self.key_repeats();
            }
            is_repeat
        }
    }

    /// Whether a key does something that is meant once: a button that is there after the first time was not
    /// what it was pressed for. What a view does with its keys is its own to decide.
    fn is_once(&self, key: Key, held: Modifiers) -> bool {
        let kind = self.focus.and_then(|raw| self.tree.get(raw)).map(|node| &node.kind);
        match key {
            Key::Escape => true,
            Key::Enter => !matches!(kind, Some(Kind::View(_))),
            Key::Char(' ') if matches!(kind, Some(Kind::Button(_) | Kind::Toggle(_))) => true,
            Key::Char(_) => held.alt,
            Key::Tab
            | Key::Backspace
            | Key::Delete
            | Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown
            | Key::Menu
            | Key::F(_) => false,
        }
    }

    /// A menu or a list of choices has the mouse and keyboard.
    pub(crate) fn has_popup(&self) -> bool {
        self.menu.is_some() || self.list.is_some() || self.has_embed_menu()
    }

    /// Takes an event in the window while one of those is open. False when the window needs it too.
    pub(crate) fn event_beside_popup(&mut self, event: Event) -> bool {
        if self.list.is_some() {
            self.event_beside_list(event)
        } else if self.menu.is_none() && self.has_embed_menu() {
            self.event_beside_embed_menu(event)
        } else {
            self.event_beside_menu(event)
        }
    }

    /// Takes an event in the window while a menu is open. False when the window needs it too.
    pub(crate) fn event_beside_menu(&mut self, event: Event) -> bool {
        self.hover_stale = true;
        self.rest_event(event);
        match event {
            // The press that closes a menu does nothing else.
            Event::Pressed(..) => self.dismiss_menu(),
            Event::Key(key, _) => self.menu_key(key),
            Event::PointerMoved(at) => (self.pointer, self.pointer_inside) = (at, true),
            Event::PointerLeft => self.pointer_inside = false,
            Event::KeyDown(_) | Event::KeyRepeats => drop(self.key_news(event)),
            Event::Released(..) | Event::Wheel(..) | Event::WheelAside(..) => {}
            Event::Active(false) | Event::CloseRequested | Event::NoHold => {
                self.dismiss_menu();
                return false;
            }
            Event::Active(true)
            | Event::Resized(_)
            | Event::Exposed(_)
            | Event::Fullscreen(_)
            | Event::Fingers(_) => {
                return false;
            }
        }
        true
    }

    /// This has to be drawn again, as nobody has it any more.
    pub(crate) fn expose(&mut self, part: Rect) {
        self.damage = self.damage.union(part);
    }

    /// Ends whatever is held down in the window.
    pub(crate) fn end_presses(&mut self) {
        self.end_spin();
        self.stop_recording();
        self.hide_tip();
        if let Some(raw) = self.pressed.take() {
            self.cancel_tabs(raw);
            self.release_bar(raw, false);
        }
        self.cancel_presses();
    }

    fn pointer_to(&mut self, at: Point) {
        (self.pointer, self.pointer_inside) = (at, true);
        if let Some(spin) = self.spin {
            // It lights up only while the pointer is on it.
            self.redraw(spin.raw());
        }
        if let Some(raw) = self.pressed {
            self.point_caret(raw, at, true);
            self.move_in_tabs(raw, at);
            self.move_bar(raw, at);
        }
        self.move_in_view(at);
        if self.pressed.is_none() && self.capture.is_none() && self.hold.is_none() {
            self.tip_pointer();
            self.hover();
        }
    }

    /// What the mouse looks like now. While a button is held it is that of the widget it went down on.
    pub fn pointer_shape(&self) -> Pointer {
        if self.is_pointer_hidden() {
            return Pointer::Hidden;
        }
        let held = self.pressed.or(self.capture);
        let Some(raw) = held.or_else(|| self.under(self.pointer)) else {
            return Pointer::Arrow;
        };
        match self.tree.get(raw).map(|node| &node.kind) {
            Some(Kind::Entry(entry)) => {
                let rect = self.tree.get(raw).map_or_else(Rect::default, |node| node.rect);
                let arrows = entry.arrows(&self.theme, rect).unwrap_or_default();
                let eye = entry.eye(&self.theme, rect);
                let drop = entry.drop_arrow(&self.theme, rect);
                let is_on =
                    arrows.iter().chain(&eye).chain(&drop).any(|part| part.contains(self.pointer));
                if is_on { Pointer::Arrow } else { Pointer::Text }
            }
            Some(Kind::Label(label)) if label.line.is_some() => Pointer::Text,
            Some(Kind::View(host)) => host.pointer(self.pointer),
            Some(Kind::Bar) => self.bar_pointer(raw),
            _ => Pointer::Arrow,
        }
    }

    /// The usable widget under a point that a press is for.
    pub(crate) fn under(&self, at: Point) -> Option<Raw> {
        let under = |raw: &Raw| {
            self.tree.get(*raw).is_some_and(|n| n.kind.takes_press() && n.rect.contains(at))
        };
        let hit = self.tree.walk(self.root).into_iter().rfind(under);
        hit.filter(|&raw| self.tree.usable(raw))
    }

    fn is_tabs(&self, raw: Raw) -> bool {
        self.tree.get(raw).is_some_and(|node| matches!(node.kind, Kind::Tabs(_)))
    }

    pub(crate) fn is_view(&self, raw: Raw) -> bool {
        self.tree.get(raw).is_some_and(|node| matches!(node.kind, Kind::View(_)))
    }

    fn press(&mut self, at: Point, button: MouseButton, held: Modifiers, time: u32) {
        self.pointer = at;
        if self.is_popup && self.capture.is_none() && !Rect::of(self.size).contains(at) {
            self.close_requested();
            return;
        }
        let count = self.count_click(at, button, time);
        // A click on the button that waits ends that, and does not begin it again.
        if self.stop_recording().is_some_and(|raw| self.under(at) == Some(raw)) {
            return;
        }
        self.set_keyboard_used(false);
        if let Some(raw) = self.capture {
            self.press_view(raw, at, button, held, count);
            return;
        }
        if button == MouseButton::Right {
            let is_here =
                |raw: &Raw| self.tree.get(*raw).is_some_and(|node| node.rect.contains(at));
            let deepest = self.tree.walk(self.root).into_iter().rfind(is_here);
            if self.ask_for_menu(deepest) {
                return;
            }
        }
        let Some(raw) = self.under(at) else {
            return;
        };
        if self.tree.get(raw).is_some_and(|node| matches!(node.kind, Kind::Surface(_))) {
            self.press_surface(raw, button, count);
        } else if self.is_view(raw) {
            self.move_focus(Some(raw));
            self.press_view(raw, at, button, held, count);
        } else if self.is_tabs(raw) {
            self.move_focus(Some(raw));
            self.pressed = Some(raw);
            self.press_tabs(raw, at, button);
        } else if self.tree.get(raw).is_some_and(|node| matches!(node.kind, Kind::Bar)) {
            // The keyboard stays where it is: the user goes on with that once the bar is right.
            if button == MouseButton::Left {
                self.press_bar(raw, at, count);
            }
        } else if button == MouseButton::Left {
            self.move_focus(Some(raw));
            if self.press_number(raw, at)
                || self.press_eye(raw, at)
                || self.press_drop_arrow(raw, at)
            {
                return;
            }
            self.point_caret(raw, at, held.shift && count == 1);
            if count > 1 && self.select_by_clicks(raw, count) {
                // Moving on would select by the letter again.
                self.offer_selected(raw);
                return;
            }
            self.pressed = Some(raw);
            self.redraw(raw);
        } else if button == MouseButton::Middle {
            if self.tree.get(raw).is_some_and(|node| matches!(node.kind, Kind::Label(_))) {
                return;
            }
            self.move_focus(Some(raw));
            self.point_caret(raw, at, false);
            if self.tree.get(raw).is_some_and(|node| matches!(node.kind, Kind::Entry(_))) {
                self.paste_primary(raw);
            }
        } else if let Some(menu) = self.tree.get(raw).and_then(|node| menu_of(node, raw)) {
            self.move_focus(Some(raw));
            self.open_menu(menu);
        }
    }

    /// Two clicks select a word of an entry or label, and three all of it. False for anything else.
    fn select_by_clicks(&mut self, raw: Raw, count: u8) -> bool {
        let is_secret = matches!(
            self.tree.get(raw).map(|node| &node.kind),
            Some(Kind::Entry(entry)) if entry.secret
        );
        let Some(line) = self.line_of(raw) else {
            return false;
        };
        // Where the words of a secret end is part of it.
        if count == 2 && !is_secret {
            line.select_word();
        } else {
            line.select_all();
        }
        self.redraw(raw);
        true
    }

    fn count_click(&mut self, at: Point, button: MouseButton, time: u32) -> u8 {
        let Habits { click_time, click_distance, .. } = self.habits;
        let goes_on = |last: &Click| {
            last.button == button
                && time.wrapping_sub(last.time) <= click_time
                && last.at.x.abs_diff(at.x) <= click_distance
                && last.at.y.abs_diff(at.y) <= click_distance
        };
        let before = self.last_click.filter(goes_on).map_or(0, |last| last.count);
        let count = before.saturating_add(1);
        self.last_click = Some(Click { button, at, time, count });
        count
    }

    fn set_keyboard_used(&mut self, used: bool) {
        if self.keyboard_used != used {
            self.keyboard_used = used;
            if let Some(raw) = self.focus {
                self.redraw(raw);
            }
        }
    }

    fn release(&mut self, at: Point, button: MouseButton) {
        self.pointer = at;
        if self.release_view(at, button) || button != MouseButton::Left || self.end_spin() {
            return;
        }
        self.pointer_to(at);
        let held = self.held();
        if let Some(raw) = self.pressed.take() {
            self.offer_selected(raw);
            self.release_tabs(raw, at);
            self.release_bar(raw, true);
        }
        if let Some(raw) = held {
            self.activate(raw);
        }
    }

    /// What a wheel is turned over. A turn stays with what had its first step, though something else comes under the
    /// pointer meanwhile: controls that were hidden, or another part of what scrolls.
    fn turned_over(&mut self, at: Point) -> Option<Raw> {
        let far = self.habits.drag_threshold;
        let goes_on = |turning: &Turning| {
            let is_near = turning.from.x.abs_diff(at.x).max(turning.from.y.abs_diff(at.y)) <= far;
            is_near && self.clock <= turning.until && self.tree.usable(turning.raw)
        };
        let before = self.turning.filter(goes_on);
        let until = self.clock.saturating_add(TURN);
        self.turning = match before {
            Some(turning) => Some(Turning { until, ..turning }),
            None => self.under(at).map(|raw| Turning { raw, from: at, until }),
        };
        self.turning.map(|turning| turning.raw)
    }

    fn wheel(&mut self, at: Point, amount: i32, held: Modifiers, aside: bool) {
        if let Some((raw, at)) = self.embed_under(at) {
            // What Shift does to the wheel is for the application to say.
            let is_across = aside && !held.shift;
            self.turn_embed(raw, at, if is_across { (amount, 0) } else { (0, amount) }, held);
            return;
        }
        if let Some(raw) = self.turned_over(at) {
            if self.is_tabs(raw) {
                self.scroll_tabs(raw, amount.signum());
            }
            // Only where the user is typing: a page that scrolls under the pointer changes nothing.
            if self.focus == Some(raw) && amount != 0 {
                self.step_number(raw, if amount < 0 { 1 } else { -1 });
            }
            let has_aside =
                |node: &Node<M>| matches!(&node.kind, Kind::View(host) if host.has_aside());
            let is_aside = aside && self.tree.get(raw).is_some_and(has_aside);
            self.turn_surface(
                raw,
                Turn { amount, is_aside: aside, by_fingers: self.by_fingers, held },
            );
            let event = ViewEvent::Wheel { amount, held };
            let sideways = ViewEvent::WheelAside { amount, held };
            self.tell(raw, if is_aside { sideways } else { event });
        }
    }

    fn key(&mut self, key: Key, held: Modifiers) {
        self.set_keyboard_used(true);
        // Clicks before and after it are not one.
        self.last_click = None;
        if key == Key::Tab && self.tab(held) {
            return;
        }
        if self.is_repeat && self.is_once(key, held) {
            return;
        }
        if self.focus.is_some_and(|raw| self.key_to(raw, key, held)) {
            return;
        }
        if self.press_letter(key, held) {
            return;
        }
        if let Some(message) = self.on_key.as_ref().and_then(|on_key| on_key(key, held)) {
            self.messages.push(message);
        } else if held != Modifiers::default() {
            // A shortcut nobody has.
            self.was_unused = true;
        } else if key == Key::Enter
            && let Some(default) = self.default.filter(|&raw| self.tree.usable(raw))
        {
            self.activate(default);
        } else if key == Key::Escape && self.escape_closes {
            self.close_requested();
        } else {
            self.was_unused = true;
        }
    }

    /// Goes to another widget, unless a view has a use for Tab: then Ctrl and Tab does that. False if it is no key for either.
    fn tab(&mut self, held: Modifiers) -> bool {
        let takes_tab = |raw| match self.tree.get(raw).map(|node| &node.kind) {
            Some(Kind::View(host)) => host.takes_tab(),
            _ => false,
        };
        let taker = self.focus.filter(|&raw| takes_tab(raw));
        if let Some(raw) = taker.filter(|_| held.types())
            && self.tell(raw, ViewEvent::Key(Key::Tab, held))
        {
            return true;
        }
        let is_step = held.types() || taker.is_some() && held.ctrl && !held.alt && !held.logo;
        if is_step {
            self.step_focus(held.shift);
        }
        is_step
    }

    /// Does what Alt and a letter stand for. Where several widgets have the letter, the keyboard goes
    /// from one to the next and nothing is clicked. False when none has it.
    fn press_letter(&mut self, key: Key, held: Modifiers) -> bool {
        let Key::Char(letter) = key else {
            return false;
        };
        if !held.alt || held.ctrl || held.logo {
            return false;
        }
        let mut found = Vec::new();
        for raw in self.tree.walk(self.root) {
            let node = self.tree.get(raw).filter(|node| {
                node.kind.letter().is_some_and(|l| l.to_lowercase().eq(letter.to_lowercase()))
            });
            let to = match node.map(|node| &node.kind) {
                Some(Kind::Label(label)) => label.names,
                Some(_) => Some(raw),
                None => None,
            };
            let takes = |&raw: &Raw| {
                self.tree.usable(raw)
                    && self.tree.get(raw).is_some_and(|node| node.kind.takes_focus())
            };
            found.extend(to.filter(takes));
        }
        let after = found.iter().skip_while(|&&raw| Some(raw) != self.focus).nth(1);
        let Some(&next) = after.or_else(|| found.first()) else {
            return false;
        };
        self.move_focus(Some(next));
        if found.len() == 1 {
            self.activate(next);
        }
        if let Some(line) = self.line_of(next) {
            line.select_all();
            self.redraw(next);
        }
        true
    }

    /// Offers a key to a widget. False when it has no use for it.
    fn key_to(&mut self, raw: Raw, key: Key, held: Modifiers) -> bool {
        if self.is_view(raw) {
            return self.tell(raw, ViewEvent::Key(key, held));
        }
        if self.is_tabs(raw) {
            return held.types() && self.key_to_tabs(raw, key);
        }
        if self.open_entry_menu(raw, key, held)
            || self.key_to_number(raw, key, held)
            || self.key_to_bar(raw, key, held)
        {
            return true;
        }
        if let Some(edit) = self.edit_key(raw, key, held) {
            self.edit(raw, edit);
            return true;
        }
        let plain = held.types();
        if let Key::Char(c) = key
            && plain
            && let Some(Node { kind: Kind::Entry(Entry { number: Some(number), .. }), .. }) =
                self.tree.get(raw)
            && !number.takes(c)
        {
            // Typing it would do nothing, but it is no shortcut either.
            return true;
        }
        if self.has_choices(raw) && matches!(key, Key::Up | Key::Down | Key::F(4)) && !held.ctrl {
            self.open_list(raw, None);
            return true;
        }
        if key == Key::Enter {
            self.number_done(raw);
        }
        let Some(node) = self.tree.get_mut(raw) else {
            return false;
        };
        let mut is_changed = false;
        match &mut node.kind {
            Kind::Entry(entry) => {
                let outcome = entry.key(&mut self.fonts.get().regular, key, held);
                match outcome {
                    Outcome::Ignored if key == Key::Enter && plain => {
                        let Some(message) = &entry.on_submit else {
                            return false;
                        };
                        self.messages.push(message.clone());
                    }
                    Outcome::Ignored => return false,
                    Outcome::Moved => {}
                    Outcome::Changed => {
                        is_changed = true;
                        let message = entry.on_change.as_ref().map(|m| m(entry.line.text()));
                        self.messages.extend(message);
                    }
                }
                self.redraw(raw);
                self.number_typed(raw);
                if is_changed {
                    self.suggest(raw);
                }
                if held.shift {
                    self.offer_selected(raw);
                }
                true
            }
            Kind::Button(_) if plain && matches!(key, Key::Char(' ') | Key::Enter) => {
                self.activate(raw);
                true
            }
            Kind::Toggle(_) if plain && key == Key::Char(' ') => {
                self.activate(raw);
                true
            }
            Kind::Label(Label { line: Some(line), .. })
                if plain
                    && held.shift
                    && matches!(key, Key::Left | Key::Right | Key::Home | Key::End) =>
            {
                line.key(key, held, 0);
                self.redraw(raw);
                self.offer_selected(raw);
                true
            }
            Kind::Button(_)
            | Kind::Toggle(_)
            | Kind::Label(_)
            | Kind::Picture(_)
            | Kind::Column(_)
            | Kind::Row(_)
            | Kind::Grid(_)
            | Kind::Panel(_)
            | Kind::View(_)
            | Kind::Progress(_)
            | Kind::Surface(_)
            | Kind::Split(_)
            | Kind::Bar
            | Kind::Tabs(_) => false,
        }
    }

    /// Opens an entry's menu for the Menu key or Shift+F10. False for anything else.
    fn open_entry_menu(&mut self, raw: Raw, key: Key, held: Modifiers) -> bool {
        let is_menu_key = is_menu_key(key, held);
        if is_menu_key && self.ask_for_menu(Some(raw)) {
            // Below the widget, as the pointer may be anywhere.
            let below =
                self.tree.get(raw).map(|node| Point::new(node.rect.x(), node.rect.bottom()));
            self.menu_at = below;
            return true;
        }
        let node = self.tree.get(raw).filter(|_| is_menu_key);
        let Some((menu, anchor)) = node.and_then(|node| Some((menu_of(node, raw)?, node.rect)))
        else {
            return false;
        };
        self.show_menu(menu, anchor);
        true
    }

    /// What a shortcut does in an entry, or in a label to select from, if this is one.
    fn edit_key(&self, raw: Raw, key: Key, held: Modifiers) -> Option<Edit> {
        let kind = &self.tree.get(raw)?.kind;
        let is_entry = matches!(kind, Kind::Entry(_));
        let is_label = matches!(kind, Kind::Label(Label { line: Some(_), .. }));
        let Key::Char(letter) = key else {
            return None;
        };
        if !(is_entry || is_label) || !held.ctrl || held.alt || held.logo || held.shift {
            return None;
        }
        // Caps Lock makes them capitals.
        match letter.to_ascii_lowercase() {
            'x' if is_entry => Some(Edit::Cut),
            'c' => Some(Edit::Copy),
            'v' if is_entry => Some(Edit::Paste),
            'a' => Some(Edit::All),
            _ => None,
        }
    }

    /// What a click does.
    fn activate(&mut self, raw: Raw) {
        if self.press_help(raw) {
            return;
        }
        let Some(node) = self.tree.get(raw) else {
            return;
        };
        match &node.kind {
            Kind::Button(Button { recorder: Some(_), .. }) => {
                self.start_recording(raw);
            }
            Kind::Button(Button { message, closes, .. }) => {
                self.messages.extend(message.clone());
                self.closing |= closes;
            }
            Kind::Toggle(toggle) => {
                let on = toggle.style == ToggleStyle::Radio || !toggle.on;
                if on != toggle.on {
                    let message = toggle.on_change.as_ref().map(|message| message(on));
                    self.messages.extend(message);
                    self.turn(raw, on);
                }
            }
            Kind::Entry(_)
            | Kind::Label(_)
            | Kind::Picture(_)
            | Kind::Column(_)
            | Kind::Row(_)
            | Kind::Grid(_)
            | Kind::Panel(_)
            | Kind::View(_)
            | Kind::Progress(_)
            | Kind::Surface(_)
            | Kind::Split(_)
            | Kind::Bar
            | Kind::Tabs(_) => {}
        }
    }

    fn turn(&mut self, raw: Raw, on: bool) {
        let Some(Node { kind: Kind::Toggle(toggle), parent, .. }) = self.tree.get_mut(raw) else {
            return;
        };
        toggle.on = on;
        let group = if on && toggle.style == ToggleStyle::Radio { *parent } else { None };
        self.redraw(raw);
        let group = group.and_then(|group| self.tree.get(group));
        for other in group.map_or_else(Vec::new, |group| group.children.clone()) {
            if other != raw
                && let Some(Node { kind: Kind::Toggle(toggle), .. }) = self.tree.get_mut(other)
                && toggle.style == ToggleStyle::Radio
                && toggle.on
            {
                toggle.on = false;
                self.redraw(other);
            }
        }
    }

    /// Puts the caret of an entry, or the end of a label's selection, under the pointer.
    fn point_caret(&mut self, raw: Raw, at: Point, select: bool) {
        self.point_in_label(raw, at, select);
        let Some(Node { kind: Kind::Entry(entry), rect, .. }) = self.tree.get_mut(raw) else {
            return;
        };
        let goal =
            at.x.saturating_sub(field_inside(&self.theme, *rect, entry.beside(&self.theme)).x())
                .saturating_add(entry.scroll);
        let mut fonts = self.fonts.get();
        let font = &mut fonts.regular;
        let place = nearest(entry.line.stops(), goal, |stop| entry.x_of(font, stop));
        entry.line.place(place, select);
        drop(fonts);
        self.redraw(raw);
    }

    fn point_in_label(&mut self, raw: Raw, at: Point, select: bool) {
        let Some(Node { kind: Kind::Label(label), rect, .. }) = self.tree.get_mut(raw) else {
            return;
        };
        let mut guard = self.fonts.get();
        let fonts = &mut *guard;
        let font = if label.bold { &mut fonts.bold } else { &mut fonts.regular };
        let out = label.left_out(font, rect.w());
        let Some(line) = &mut label.line else {
            return;
        };
        let goal = at.x.saturating_sub(rect.x());
        let shown = Shortened::new(line.text(), out);
        let stops = line.stops().filter(|&stop| shown.is_shown(stop));
        let place = nearest(stops, goal, |stop| font.width_to(&shown.text, shown.place(stop)));
        line.place(place, select);
        drop(guard);
        self.redraw(raw);
    }

    pub(crate) fn step_focus(&mut self, back: bool) {
        let mut all = self.tree.walk(self.root);
        if back {
            all.reverse();
        }
        let is_stop = |&&raw: &&Raw| {
            self.tree.usable(raw)
                && self.tree.get(raw).is_some_and(|n| n.kind.takes_focus())
                && !self.tree.has_no_keyboard(raw)
        };
        // The keyboard may be at a label, which is no stop but has its place among them.
        let mut after = all.iter().skip_while(|&&raw| Some(raw) != self.focus).skip(1);
        let next = after.find(is_stop).copied();
        // In another program's window the next is there.
        self.was_unused |= self.is_served && next.is_none();
        let next = next.or_else(|| all.iter().find(is_stop).copied());
        self.move_focus(next);
    }

    fn move_focus(&mut self, to: Option<Raw>) {
        if self.focus != to && !to.is_some_and(|raw| self.tree.has_no_keyboard(raw)) {
            self.stop_recording();
            self.end_composing();
            let from = std::mem::replace(&mut self.focus, to);
            if let Some(raw) = from {
                self.hide_secret(raw);
                self.number_done(raw);
            }
            for (raw, has) in [(from, false), (to, true)] {
                if let Some(raw) = raw {
                    self.redraw(raw);
                    self.tell(raw, ViewEvent::Focus(has));
                }
            }
        }
    }

    /// Forgets the keyboard's and the pointer's widget once either cannot be used.
    pub(crate) fn settle(&mut self) {
        let lost = self.focus.filter(|&raw| !self.tree.usable(raw));
        if let Some(raw) = lost {
            self.focus = None;
            self.stop_recording();
            self.hide_secret(raw);
        }
        self.pressed = self.pressed.filter(|&raw| self.tree.usable(raw));
        let held = self.capture.or(self.hold.map(|hold| hold.raw));
        if held.is_some_and(|raw| !self.tree.usable(raw)) {
            self.cancel_presses();
        }
        if self.list.as_ref().is_some_and(|open| !self.tree.usable(open.owner())) {
            self.close_list();
        }
        self.timers.retain(|timer| self.tree.get(timer.raw).is_some());
        self.hover_stale |= self.hovered.is_some_and(|(raw, _)| !self.tree.usable(raw));
    }

    /// The widget held down with the pointer still on it: letting go now would click it.
    fn held(&self) -> Option<Raw> {
        let over =
            |&raw: &Raw| self.tree.get(raw).is_some_and(|node| node.rect.contains(self.pointer));
        self.pressed.filter(over)
    }

    /// The program has other fonts.
    pub(crate) fn fonts_changed(&mut self) {
        self.dismiss_menu();
        self.look = self.look.saturating_add(1);
        self.touch();
        self.damage = Rect::of(self.size);
    }

    /// The progress bars in sight that move by themselves.
    fn busy(&self) -> Vec<Raw> {
        let is_busy = |raw: &Raw| {
            let kind = self.tree.get(*raw).map(|node| &node.kind);
            matches!(kind, Some(Kind::Progress(Progress { done: None })))
        };
        self.tree.walk(self.root).into_iter().filter(is_busy).collect()
    }

    /// How far a busy block is on its way: there in one second, and back in the next.
    fn phase(&self) -> u16 {
        let whole = u32::from(Progress::WHOLE);
        let part = |milliseconds: u32| milliseconds.saturating_mul(whole) / 1000;
        let share = part(self.clock.subsec_millis());
        let is_back = self.clock.as_secs() % 2 == 1;
        let phase = if is_back { whole.saturating_sub(share) } else { share };
        u16::try_from(phase).unwrap_or(Progress::WHOLE)
    }

    /// Moves what moves by itself.
    pub(crate) fn animate(&mut self) {
        for raw in self.busy() {
            self.redraw(raw);
        }
    }

    /// When `animate` next has something to do.
    pub(crate) fn next_frame(&self) -> Option<Duration> {
        (!self.busy().is_empty()).then_some(FRAME)
    }

    /// Sizes may have changed.
    pub(crate) fn touch(&mut self) {
        self.stale = true;
        self.natural = None;
    }

    pub(crate) const fn redraw_all(&mut self) {
        self.damage = Rect::of(self.size);
    }

    pub(crate) fn redraw(&mut self, raw: Raw) {
        if let Some(node) = self.tree.get(raw) {
            self.damage = self.damage.union(node.rect);
        }
    }
}

/// The type of an entry's handle, for signatures.
pub type EntryId<M> = Id<Entry<M>>;
/// The type of a toggle's handle, for signatures.
pub type ToggleId<M> = Id<Toggle<M>>;
