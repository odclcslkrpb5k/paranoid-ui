//! A part of a window for a film: for pictures that the application did not draw, from memory that another
//! process may write to. The controls of a player can lie over it.

use std::fmt;

use paranoid_ui_base::{Button as MouseButton, Modifiers, Rect, Size};
use paranoid_ui_x11::{Buffer, Buffers, FilmNews, Room, Time};

use crate::labels::Labels;
use crate::subtitle_pictures::SubtitlePictures;
use crate::subtitles::Subtitles;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::widget::{Container, Kind};

type OnNews<M> = Box<dyn Fn(FilmNews) -> M>;
type OnWheel<M> = Box<dyn Fn(Turn) -> Option<M>>;
type OnPress<M> = Box<dyn Fn(MouseButton, u8) -> Option<M>>;

/// A picture to be shown: the buffer it is in, how large it is, and when, if not as soon as it can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Showing {
    pub buffer: Buffer,
    pub size: Size,
    pub not_before: Option<Time>,
}

/// A wheel that was turned over a film, or fingers that went along a touchpad.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Turn {
    /// How far, in 120ths of a step: positive for down, or to the right. A wheel turns by whole steps, or by a part of
    /// one if it is a fine one. Fingers send many small amounts, each as it comes.
    pub amount: i32,
    /// To the side, or with Shift.
    pub is_aside: bool,
    /// By fingers on a touchpad, as its driver says. False for all else, and where that is not known.
    pub by_fingers: bool,
    pub held: Modifiers,
}

/// Shows a film. The pictures come from `Buffers`, which another process may write to: they never pass through
/// this program, which only says which to show. A picture is shown at its own size in the middle, with black
/// around it, or cut.
///
/// It holds other widgets too: they lie over its lower edge, one below the other and as wide as it is. They
/// are not transparent. Hide them, and the picture is there.
///
/// `Ui::set_subtitles` shows text over it, `Ui::set_subtitle_pictures` subtitles that are pictures, and `Ui::set_labels` the numbers of a scale.
///
/// There is one to a window. If there are more, only the last that was added shows anything.
///
/// ```ignore
/// let buffers = Buffers::new()?;                  // Before `run`, if that saves time.
/// buffers.make_room(size)?;                       // The helper is given `buffers.file(buffer)`.
/// let surface = Surface::new(&buffers).on_news(Message::Film);
/// let surface = ui.add_expanding(ui.root(), surface)?;
/// ui.show_film(surface, Showing { buffer, size, not_before: None })?;
/// // `Message::Film` says when it was shown, and which buffers may be written to again.
/// ```
pub struct Surface<M> {
    buffers: Buffers,
    pub(crate) least: Size,
    on_news: Option<OnNews<M>>,
    on_press: Option<OnPress<M>>,
    on_wheel: Option<OnWheel<M>>,
    is_at_once: bool,
    asked: Vec<Showing>,
    /// The size of the last picture that was to be shown.
    pub(crate) shown: Size,
    pub(crate) subtitles: Subtitles,
    pub(crate) pictures: SubtitlePictures,
    pub(crate) labels: Labels,
    /// The room that the application knows of.
    told: Size,
}

impl<M> fmt::Debug for Surface<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Surface").field("least", &self.least).finish_non_exhaustive()
    }
}

impl<M> Container for Surface<M> {}

impl<M> Surface<M> {
    #[must_use]
    pub fn new(buffers: &Buffers) -> Self {
        Self {
            buffers: buffers.clone(),
            least: Size::default(),
            on_news: None,
            on_press: None,
            on_wheel: None,
            is_at_once: false,
            asked: Vec::new(),
            shown: Size::default(),
            subtitles: Subtitles::default(),
            pictures: SubtitlePictures::default(),
            labels: Labels::default(),
            told: Size::default(),
        }
    }

    /// The least room it asks for.
    #[must_use]
    pub const fn least(mut self, size: Size) -> Self {
        self.least = size;
        self
    }

    /// Shows each picture at once, and does not wait for a refresh of the screen. For what the user types or draws in: the
    /// answer to a key is seen a refresh sooner. Not for a film, whose pictures would come unevenly, and could be seen torn.
    ///
    /// `FilmNews::Shown` then has the time of the last refresh, which may be before the picture was even drawn.
    #[must_use]
    pub const fn at_once(mut self) -> Self {
        self.is_at_once = true;
        self
    }

    /// The message with what became of the pictures.
    #[must_use]
    pub fn on_news(mut self, message: impl Fn(FilmNews) -> M + 'static) -> Self {
        self.on_news = Some(Box::new(message));
        self
    }

    /// The message when a wheel is turned over it, or two fingers scroll there. Not over a view that lies on the film, such as a
    /// slider: that has the wheel for itself, whether it uses it or not. Over a button it is the film's.
    #[must_use]
    pub fn on_wheel(mut self, message: impl Fn(Turn) -> Option<M> + 'static) -> Self {
        self.on_wheel = Some(Box::new(message));
        self
    }

    /// The message when a button goes down on it, with how many clicks that makes. It takes no keyboard.
    /// A double click is told twice, as 1 and as 2: what the first did is there to be taken back by the second.
    #[must_use]
    pub fn on_press(mut self, message: impl Fn(MouseButton, u8) -> Option<M> + 'static) -> Self {
        self.on_press = Some(Box::new(message));
        self
    }
}

/// What the window system has to know of a film.
#[derive(Clone, Debug)]
pub struct FilmPlan {
    pub buffers: Buffers,
    pub room: Room,
}

/// Films.
impl<M: Clone + 'static> Ui<M> {
    /// Shows a picture of a film, at the first refresh of the screen that is not before its time. Only one waits for
    /// that: a newer one takes its place, and the older is told to be free.
    ///
    /// # Errors
    /// When the surface was removed.
    pub fn show_film(&mut self, id: Id<Surface<M>>, showing: Showing) -> Result<(), UiError> {
        let Some(Node { kind: Kind::Surface(surface), .. }) = self.tree.get_mut(id.raw) else {
            return Err(UiError::Gone);
        };
        surface.asked.push(showing);
        if std::mem::replace(&mut surface.shown, showing.size) != showing.size {
            self.settle_subtitle_pictures(id.raw);
        }
        Ok(())
    }

    /// The last surface there is, shown or not.
    pub(crate) fn surface(&self) -> Option<Raw> {
        let is_one = |raw: &Raw| {
            self.tree.get(*raw).is_some_and(|node| matches!(node.kind, Kind::Surface(_)))
        };
        self.tree.all(self.root).into_iter().rfind(is_one)
    }

    /// Where the film is, once this was laid out. `None` without a surface.
    #[must_use]
    pub fn film(&self) -> Option<FilmPlan> {
        let raw = self.surface()?;
        let Node { kind: Kind::Surface(surface), rect, children, .. } = self.tree.get(raw)? else {
            return None;
        };
        let buffers = surface.buffers.clone();
        if !self.tree.walk(self.root).contains(&raw) {
            return Some(FilmPlan { buffers, room: Room::default() });
        }
        let nodes = children.iter().filter_map(|&child| self.tree.get(child));
        let covers = nodes.filter(|node| node.visible).map(|node| node.rect).collect();
        let rect = rect.intersect(Rect::of(self.size));
        Some(FilmPlan {
            buffers,
            room: Room {
                rect,
                covers,
                // What comes later lies over the others.
                letters: (surface.labels.letters())
                    .chain(surface.pictures.letters())
                    .chain(surface.subtitles.letters())
                    .collect(),
                is_at_once: surface.is_at_once,
            },
        })
    }

    /// The pictures to be shown since the last call.
    pub fn take_film(&mut self) -> Vec<Showing> {
        match self.surface().and_then(|raw| self.tree.get_mut(raw)) {
            Some(Node { kind: Kind::Surface(surface), .. }) => std::mem::take(&mut surface.asked),
            _ => Vec::new(),
        }
    }

    /// What the window system says of the pictures.
    pub fn film_news(&mut self, news: FilmNews) {
        if let Some(Node { kind: Kind::Surface(surface), .. }) =
            self.surface().and_then(|raw| self.tree.get(raw))
        {
            self.messages.extend(surface.on_news.as_ref().map(|message| message(news)));
        }
    }

    /// After a layout: says how much room there is, if that is news.
    pub(crate) fn tell_room(&mut self) {
        let Some(FilmPlan { room, .. }) = self.film() else { return };
        // While it is hidden there is nothing to draw for.
        let size = room.rect.size();
        if size.w() <= 0 || size.h() <= 0 {
            return;
        }
        let surface = self.surface().and_then(|raw| self.tree.get_mut(raw));
        if let Some(Node { kind: Kind::Surface(surface), .. }) = surface
            && std::mem::replace(&mut surface.told, size) != size
        {
            self.film_news(FilmNews::Room(size));
        }
    }

    /// A wheel was turned over a widget: tells the film that it lies on, or that it is, unless it scrolls itself.
    pub(crate) fn turn_surface(&mut self, raw: Raw, turn: Turn) {
        let mut next = Some(raw);
        while let Some(node) = next.and_then(|raw| self.tree.get(raw)) {
            if let Kind::Surface(surface) = &node.kind {
                self.messages.extend(surface.on_wheel.as_ref().and_then(|message| message(turn)));
                return;
            }
            let is_its_own = matches!(&node.kind, Kind::View(_) | Kind::Tabs(_))
                || matches!(&node.kind, Kind::Entry(entry) if entry.number.is_some());
            next = node.parent.filter(|_| !is_its_own);
        }
    }

    pub(crate) fn press_surface(&mut self, raw: Raw, button: MouseButton, count: u8) {
        if let Some(Node { kind: Kind::Surface(surface), .. }) = self.tree.get(raw) {
            let message = surface.on_press.as_ref().and_then(|message| message(button, count));
            self.messages.extend(message);
        }
    }
}
