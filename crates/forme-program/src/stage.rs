//! A page without a window: requests come in, and pictures and what the page says go out.

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use paranoid_ui::theme::CLASSIC;
use paranoid_ui::{
    Canvas, ClipboardAsk, Event, Family, Fonts, GivenFont, Key, Modifiers, MouseButton, Point,
    Pointer, Rect, Selection, Size, TextSize, Ui, UiError,
};
use paranoid_ui_forme::{
    Address, Board, Button, Bytes, Done, Face, FontFamily, Frame, Granted, Held, Look, Moment,
    Nonsense, Place, Rectangle, Request, Said, Shape, Side, Slot, Text, What,
};

use crate::desk::{Ask, Desk, Notes};
use crate::slice::Slice;

/// How often a page may answer its own messages before the next picture.
const ROUNDS: usize = 32;
/// The most characters that one font is asked for.
const CHARACTERS: usize = 64;

/// A file to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Opened {
    pub name: String,
    /// Its type, such as `text/markdown`.
    pub media: String,
    /// A heading to go to, or empty.
    pub place: String,
    /// What this page said with `Desk::state` at another time, maybe in another version of this program: check it. Or empty.
    pub state: Vec<u8>,
    pub contents: Vec<u8>,
}

/// What a program shows in the window of another. All is called on the one thread there is.
pub trait Page: Sized {
    /// What its widgets say.
    type Message: Clone + 'static;

    /// Makes the widgets. There is no file yet.
    ///
    /// # Errors
    /// Those of the `Ui`. The forme then ends.
    fn new(ui: &mut Ui<Self::Message>) -> Result<Self, UiError>;

    /// Shows a file. It comes again with another text when the file was changed.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn open(&mut self, desk: &mut Desk<'_, Self::Message>, file: Opened) -> Result<(), UiError>;

    /// A widget says something.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn update(
        &mut self,
        desk: &mut Desk<'_, Self::Message>,
        message: Self::Message,
    ) -> Result<(), UiError>;

    /// Goes to a state that this page has said for this file.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn go(&mut self, desk: &mut Desk<'_, Self::Message>, state: &[u8]) -> Result<(), UiError>;

    /// The user chose what was offered under this number with `Desk::actions`.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn act(&mut self, _desk: &mut Desk<'_, Self::Message>, _number: u32) -> Result<(), UiError> {
        Ok(())
    }

    /// A key that no widget had a use for. `true` if this has one; otherwise it is the host's.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn key(
        &mut self,
        _desk: &mut Desk<'_, Self::Message>,
        _key: Key,
        _held: Modifiers,
    ) -> Result<bool, UiError> {
        Ok(false)
    }

    /// What was asked for has come, or `None`: there is none, or it is not allowed.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn answer(
        &mut self,
        _desk: &mut Desk<'_, Self::Message>,
        _ask: Ask,
        _bytes: Option<Vec<u8>>,
    ) -> Result<(), UiError> {
        Ok(())
    }

    /// Does some of the work that `Desk::begin_work` was called for, until the slice is over, and says whether there is more.
    ///
    /// # Errors
    /// Those of the `Ui`.
    fn work(
        &mut self,
        _desk: &mut Desk<'_, Self::Message>,
        _slice: &mut Slice,
    ) -> Result<bool, UiError> {
        Ok(false)
    }
}

/// The widgets and the page, which come with the first `Look`.
struct Scene<P: Page> {
    ui: Ui<P::Message>,
    page: P,
}

/// Answers requests, whoever brings them.
pub struct Stage<P: Page> {
    scene: Option<Scene<P>>,
    fonts: Vec<GivenFont>,
    further: Vec<(Arc<[u8]>, u32)>,
    size: TextSize,
    canvas: Canvas,
    room: Size,
    /// What has changed since each place was written.
    stale: [Rect; Slot::ALL.len()],
    /// The bytes of a place.
    length: usize,
    now: Option<u64>,
    slice: Slice,
    /// The last answer was a slice of work.
    was_slice: bool,
    /// Where the mouse is, if it is here.
    mouse: Option<Place>,
    shape: Shape,
    notes: Notes,
    /// The fonts that are asked for, and for which characters.
    asked: BTreeMap<u32, Vec<char>>,
    /// All characters that were ever missing, and those that no font was asked for yet.
    missed: BTreeSet<char>,
    to_ask: BTreeSet<char>,
    /// A key that no widget wanted.
    unused: Rc<Cell<Option<(Key, Modifiers)>>>,
}

impl<P: Page> std::fmt::Debug for Stage<P> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Stage").field("room", &self.room).finish_non_exhaustive()
    }
}

/// The page or the host did what cannot be gone on from.
impl From<UiError> for Stuck {
    fn from(why: UiError) -> Self {
        Self::Page(why)
    }
}

impl From<Nonsense> for Stuck {
    fn from(_: Nonsense) -> Self {
        Self::Host
    }
}

/// Why a stage ends.
#[derive(Debug)]
pub enum Stuck {
    /// The host asked what it may not, or in the wrong order.
    Host,
    Page(UiError),
}

const fn size_of(width: Side, height: Side) -> (u32, u32) {
    (width.pixels(), height.pixels())
}

fn point(place: Place) -> Point {
    Point::new(place.x, place.y)
}

const fn modifiers(held: Held) -> Modifiers {
    let Held { shift, ctrl, alt, logo } = held;
    Modifiers { shift, ctrl, alt, logo }
}

const fn button(button: Button) -> MouseButton {
    match button {
        Button::Left => MouseButton::Left,
        Button::Middle => MouseButton::Middle,
        Button::Right => MouseButton::Right,
    }
}

const fn key(key: paranoid_ui_forme::Key) -> Key {
    use paranoid_ui_forme::Key as Said;
    match key {
        Said::Char(c) => Key::Char(c),
        Said::Tab => Key::Tab,
        Said::Enter => Key::Enter,
        Said::Escape => Key::Escape,
        Said::Backspace => Key::Backspace,
        Said::Delete => Key::Delete,
        Said::Left => Key::Left,
        Said::Right => Key::Right,
        Said::Up => Key::Up,
        Said::Down => Key::Down,
        Said::Home => Key::Home,
        Said::End => Key::End,
        Said::PageUp => Key::PageUp,
        Said::PageDown => Key::PageDown,
        Said::Menu => Key::Menu,
        Said::F(number) => Key::F(number),
    }
}

fn given(face: &Face<'_>) -> GivenFont {
    let family = match face.family {
        FontFamily::Interface => Family::Interface,
        FontFamily::Sans => Family::Sans,
        FontFamily::Mono => Family::Mono,
    };
    let Face { data, index, bold, italic, .. } = *face;
    GivenFont { data: data.into(), index, family, bold, italic }
}

impl<P: Page> Stage<P> {
    /// With these fonts, of which the first is the plain one, and so many bytes for pictures in all four places.
    ///
    /// # Errors
    /// When there is no memory for a picture.
    pub fn new(fonts: &[Face<'_>], pictures: usize) -> Result<Self, Stuck> {
        let length = pictures.checked_div(Slot::ALL.len()).unwrap_or(0);
        let canvas = Canvas::with_room(length.checked_div(4).unwrap_or(0));
        Ok(Self {
            scene: None,
            fonts: fonts.iter().map(given).collect(),
            further: Vec::new(),
            size: TextSize::pixels(13),
            canvas: canvas.map_err(|_no_memory| Stuck::Host)?,
            room: Size::default(),
            stale: [Rect::default(); Slot::ALL.len()],
            length,
            now: None,
            slice: Slice::default(),
            was_slice: false,
            mouse: None,
            shape: Shape::Arrow,
            notes: Notes::default(),
            asked: BTreeMap::new(),
            missed: BTreeSet::new(),
            to_ask: BTreeSet::new(),
            unused: Rc::default(),
        })
    }

    /// Does what the host asks, and returns the messages to send. `pictures` is the memory of all four places.
    ///
    /// # Errors
    /// When there is no going on. End the program.
    pub fn answer(
        &mut self,
        moment: Moment,
        request: Request,
        pictures: &mut [u8],
    ) -> Result<Vec<Vec<u8>>, Stuck> {
        self.notes.has_copied = false;
        let took = u64::from(moment.took).saturating_mul(1000);
        if std::mem::take(&mut self.was_slice) {
            self.slice.begin(took);
        }
        let last = *self.now.get_or_insert(moment.now);
        self.now = Some(moment.now);
        if let Some(scene) = &mut self.scene {
            scene.ui.advance(Duration::from_nanos(moment.now.saturating_sub(last)));
        }
        let is_wake = matches!(request, Request::Wake {});
        let used = self.act(request)?;
        self.listen()?;
        if is_wake && self.notes.has_work {
            self.was_slice = true;
            self.with(|page, desk, slice| {
                let has_more = page.work(desk, slice)?;
                desk.notes.has_work = has_more;
                Ok(())
            })?;
            self.listen()?;
        }
        self.look_under_mouse()?;
        let frame = self.paint(moment, pictures);
        self.want_fonts();
        self.tell_clipboards();
        self.tell_shape();
        let due = self.scene.as_ref().and_then(|scene| scene.ui.next_due());
        let due = due.and_then(|due| u64::try_from(due.as_nanos()).ok());
        let wake = if self.notes.has_work {
            // It has passed already, so that is soon.
            moment.now.max(1)
        } else {
            due.map_or(0, |due| moment.now.saturating_add(due).max(1))
        };
        let done = Done { frame, used, wake };
        let said = std::mem::take(&mut self.notes.said);
        Ok(said.iter().map(Said::to_bytes).chain([done.to_bytes()]).collect())
    }

    /// Lets the page do something. Before the first `Look` there is none.
    fn with<T>(
        &mut self,
        act: impl FnOnce(&mut P, &mut Desk<'_, P::Message>, &mut Slice) -> Result<T, UiError>,
    ) -> Result<T, Stuck> {
        let Scene { ui, page } = self.scene.as_mut().ok_or(Stuck::Host)?;
        Ok(act(page, &mut Desk { ui, notes: &mut self.notes }, &mut self.slice)?)
    }

    fn event(&mut self, event: Event) -> Result<(), Stuck> {
        self.scene.as_mut().ok_or(Stuck::Host)?.ui.event(event);
        Ok(())
    }

    /// Passes on what the widgets say, and what the page says to that.
    fn listen(&mut self) -> Result<(), Stuck> {
        for _ in 0..ROUNDS {
            let messages = self.scene.as_mut().ok_or(Stuck::Host)?.ui.take_messages();
            if messages.is_empty() {
                break;
            }
            for message in messages {
                self.with(|page, desk, _| page.update(desk, message))?;
            }
        }
        Ok(())
    }

    /// Does what is asked, and says whether there was a use for it.
    fn act(&mut self, request: Request) -> Result<bool, Stuck> {
        match request {
            Request::Look { look } => self.look(&look)?,
            Request::Room { width, height } => {
                let (width, height) = size_of(width, height);
                let side = |side: u32| i32::try_from(side).map_err(|_never| Nonsense);
                let room = Size::new(side(width)?, side(height)?);
                if !self.canvas.reshape(room) {
                    return Err(Stuck::Host);
                }
                self.room = room;
                self.stale = [Rect::of(room); Slot::ALL.len()];
                self.event(Event::Exposed(Rect::of(room)))?;
            }
            Request::File { name, media, place, state, contents } => {
                let file = Opened {
                    name: name.as_str().to_owned(),
                    media: media.as_str().to_owned(),
                    place: place.as_str().to_owned(),
                    state: state.into_vec(),
                    contents: contents.into_vec(),
                };
                self.with(|page, desk, _| page.open(desk, file))?;
            }
            Request::Key { key: which, held, repeats } => {
                if repeats {
                    self.event(Event::KeyRepeats)?;
                }
                self.unused.set(None);
                self.event(Event::Key(key(which), modifiers(held)))?;
                return match self.unused.take() {
                    Some((key, held)) => self.with(|page, desk, _| page.key(desk, key, held)),
                    None => Ok(true),
                };
            }
            // The toolkit counts clicks itself, by time and place.
            Request::Press { place, button: which, held, count: _ } => {
                let time = self.now.unwrap_or(0).checked_div(1_000_000).unwrap_or(0) & 0xffff_ffff;
                let time = u32::try_from(time).unwrap_or(0);
                self.mouse = Some(place);
                self.event(Event::Pressed(point(place), button(which), modifiers(held), time))?;
            }
            Request::Release { place, button: which } => {
                self.event(Event::Released(point(place), button(which)))?;
            }
            Request::Move { place } => {
                self.mouse = Some(place);
                self.event(Event::PointerMoved(point(place)))?;
            }
            Request::Leave {} => {
                self.mouse = None;
                self.event(Event::PointerLeft)?;
                self.with(|_, desk, _| {
                    desk.link_under_mouse(None);
                    Ok(())
                })?;
            }
            Request::Wheel { place, across, down, held, fingers } => {
                let (at, held) = (point(place), modifiers(held));
                self.event(Event::Fingers(fingers))?;
                if across != 0 {
                    self.event(Event::WheelAside(at, across, held))?;
                }
                if down != 0 {
                    self.event(Event::Wheel(at, down, held))?;
                }
            }
            Request::Focus { has_keyboard, is_window_active } => {
                self.event(Event::Active(has_keyboard && is_window_active))?;
            }
            Request::Action { number } => self.with(|page, desk, _| page.act(desk, number))?,
            Request::Return { state } => {
                self.with(|page, desk, _| page.go(desk, state.as_slice()))?;
            }
            Request::Wake {} => {}
            Request::Answer { ask, bytes } => self.answered(ask, bytes)?,
        }
        Ok(true)
    }

    /// Makes the page at the first look, and changes it at later ones.
    fn look(&mut self, look: &Look) -> Result<(), Stuck> {
        let mut theme = CLASSIC;
        for (name, color) in look.colors.as_slice() {
            theme.set_color(
                name.as_str(),
                paranoid_ui::Color::rgb(color.red, color.green, color.blue),
            );
        }
        let size = TextSize::parts(u16::try_from(look.text_size).map_err(|_huge| Nonsense)?);
        let is_other_size = std::mem::replace(&mut self.size, size) != size;
        if let Some(scene) = &mut self.scene {
            scene.ui.set_theme(theme);
            if is_other_size {
                self.renew_fonts()?;
            }
            return Ok(());
        }
        let mut ui = Ui::with_theme(self.fonts()?, theme)?;
        ui.set_margin(0);
        let page = P::new(&mut ui)?;
        let unused = Rc::clone(&self.unused);
        ui.on_key(move |key, held| {
            unused.set(Some((key, held)));
            None
        });
        self.scene = Some(Scene { ui, page });
        Ok(())
    }

    fn fonts(&self) -> Result<Fonts, Stuck> {
        Fonts::given(&self.fonts, self.further.clone(), self.size).map_err(|_no_fonts| Stuck::Host)
    }

    fn renew_fonts(&mut self) -> Result<(), Stuck> {
        let fonts = self.fonts()?;
        self.scene.as_mut().ok_or(Stuck::Host)?.ui.set_fonts(fonts);
        Ok(())
    }

    fn answered(&mut self, ask: u32, granted: Granted) -> Result<(), Stuck> {
        self.notes.under_way = self.notes.under_way.saturating_sub(1);
        let bytes = match granted {
            Granted::Here(bytes) => Some(Bytes::into_vec(bytes)),
            Granted::None => None,
        };
        let Some(characters) = self.asked.remove(&ask) else {
            return self.with(|page, desk, _| page.answer(desk, Ask(ask), bytes));
        };
        // One that lacks them all would be asked for again and again.
        if let Some(font) = bytes
            && characters.iter().any(|c| Fonts::covers(&font, 0, *c))
        {
            self.further.push((font.into(), 0));
            self.renew_fonts()?;
        }
        Ok(())
    }

    /// Something else may be under a mouse that rests, as the page moved. So nobody clicks on a link that is gone.
    fn look_under_mouse(&mut self) -> Result<(), Stuck> {
        let room = self.room;
        self.scene.as_mut().ok_or(Stuck::Host)?.ui.layout(room);
        if let Some(place) = self.mouse {
            self.event(Event::PointerMoved(point(place)))?;
        }
        self.listen()?;
        self.scene.as_mut().ok_or(Stuck::Host)?.ui.layout(room);
        Ok(())
    }

    /// Draws what changed, and brings the place that was named up to date.
    fn paint(&mut self, moment: Moment, pictures: &mut [u8]) -> Option<Frame> {
        let scene = self.scene.as_mut()?;
        let changed = scene.ui.paint(&mut self.canvas);
        for stale in &mut self.stale {
            *stale = stale.union(changed);
        }
        let all = Rect::of(self.room);
        let stale = self.stale.get_mut(moment.slot.number())?;
        if moment.emptied {
            *stale = all;
        }
        if changed.is_empty() && !moment.emptied {
            return None;
        }
        let stale = std::mem::take(stale).intersect(all);
        let rows = Rect::new(0, stale.y(), all.w(), stale.h());
        let from = self.canvas.rows(rows);
        let before = usize::try_from(i64::from(rows.y()).saturating_mul(all.w().into())).ok()?;
        let start = moment.slot.number().saturating_mul(self.length);
        let start = start.saturating_add(before.saturating_mul(4));
        let end = start.saturating_add(from.len());
        pictures.get_mut(start..end)?.copy_from_slice(from);
        let side = |side: i32| Side::new(u32::try_from(side).ok()?);
        let changed = if moment.emptied { all } else { changed };
        let changed =
            Rectangle { x: changed.x(), y: changed.y(), width: changed.w(), height: changed.h() };
        Some(Frame { width: side(all.w())?, height: side(all.h())?, changed })
    }

    /// Asks for a font for the characters that none here has. Each is asked for once, whatever comes of it.
    fn want_fonts(&mut self) {
        let missing = self.scene.as_ref().map(|scene| scene.ui.take_missing()).unwrap_or_default();
        let new = missing.into_iter().filter(|c| self.missed.insert(*c));
        self.to_ask.extend(new);
        while !self.to_ask.is_empty() {
            let some: Vec<char> = self.to_ask.iter().copied().take(CHARACTERS).collect();
            let text = Text::new(some.iter().collect::<String>()).unwrap_or_default();
            let Some(Ask(ask)) = self.notes.want(What::Font(text)) else { return };
            self.to_ask.retain(|c| !some.contains(c));
            self.asked.insert(ask, some);
        }
    }

    /// Passes on what a widget copied. Nothing can be pasted here.
    fn tell_clipboards(&mut self) {
        let asks = self.scene.as_mut().map(|scene| scene.ui.take_clipboard_asks());
        for ask in asks.unwrap_or_default() {
            let ClipboardAsk::Offer(selection, offer) = ask else { continue };
            let to = match selection {
                Selection::Clipboard => Board::Clipboard,
                Selection::Primary => Board::Primary,
            };
            let format = offer.formats().find(|format| format.starts_with("text/plain"));
            let text = format.and_then(|format| offer.make(format));
            let text = text.and_then(|text| String::from_utf8(text).ok()).and_then(Address::new);
            if let Some(text) = text.filter(|_| !self.notes.has_copied) {
                self.notes.has_copied = true;
                self.notes.say(Said::Copy { to, text });
            }
        }
    }

    fn tell_shape(&mut self) {
        let shape = match self.scene.as_ref().map(|scene| scene.ui.pointer_shape()) {
            Some(Pointer::Text) => Shape::Text,
            Some(Pointer::Link) => Shape::Link,
            Some(Pointer::Arrow | Pointer::Sideways | Pointer::UpAndDown | Pointer::Hidden)
            | None => Shape::Arrow,
        };
        if std::mem::replace(&mut self.shape, shape) != shape {
            self.notes.say(Said::Pointer { shape });
        }
    }
}
