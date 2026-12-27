//! A shuttle to drag along a length of time, or of anything else that is counted. It may move over a film
//! strip: stills of what is there.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::ops::Range;

use paranoid_ui_base::{Button, Edges, Image, Key, Modifiers, Point, Rect, Size};

use crate::theme::Theme;
use crate::view::{Context, Measure, Painter, Response, View, ViewEvent};

/// The most stills in a strip. The widest screen has room for some fifty of a usual size, and each costs the
/// application work.
const MAX_STILLS: i32 = 256;

/// What the user does with a shuttle. All but the last come with the place that it is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shuttling {
    /// It was taken, or the pointer went down beside it and it is there now.
    Pressed(i64),
    /// It is held, and somewhere else. Each comes with the newest place: older ones that were not dealt with yet
    /// need not be.
    Dragged(i64),
    /// It was let go. It stays there until `Shuttle::set_position`.
    Released(i64),
    /// A key moved it: see `Shuttle::steps`.
    Stepped(i64),
    /// It is held no more, without being let go: the window lost the pointer. It is back where the
    /// application had it last.
    Cancelled,
}

/// The stills that a film strip has room for: see `Shuttle::film_strip`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stills {
    /// How large each is to be. A larger one is made smaller, which costs time.
    pub size: Size,
    /// The places that they show, from the start on.
    pub times: Vec<i64>,
}

type OnMove<M> = Box<dyn Fn(Shuttling) -> M>;
type OnStills<M> = Box<dyn Fn(Stills) -> M>;

/// While it is held.
#[derive(Clone, Copy, Debug)]
struct Held {
    /// From its left side to the pointer.
    grab: i32,
    /// Where the pointer was last.
    x: i32,
    position: i64,
}

/// A view that shows a place between 0 and an end, and lets the user drag it. Places are whole numbers of
/// whatever the application counts in.
///
/// ```ignore
/// let shuttle = Shuttle::new(film.length)
///     .on_move(Message::Shuttle)
///     .film_strip(Size::new(96, 54))
///     .on_stills(Message::Stills);
/// // In a row it is as high as it needs to be. In a column it would share what is left.
/// let row = ui.add(ui.root(), Row::new())?;
/// let shuttle = ui.add_view(row, shuttle, Size::new(200, 0))?;
/// // As the film goes on, which does not disturb a user who holds it:
/// ui.update_view(shuttle, |shuttle| shuttle.set_position(now))?;
/// // For each of `stills.times`, as soon as there is one:
/// ui.update_view(shuttle, |shuttle| shuttle.set_still(time, image))?;
/// ```
pub struct Shuttle<M> {
    end: i64,
    position: i64,
    held: Option<Held>,
    /// How far the arrow and page keys go.
    steps: Option<(i64, i64)>,
    /// What a notch of the wheel moves, and the part of one that it was turned since.
    wheel: Option<i64>,
    turned: i32,
    /// The least size of a still, and its shape. `None` without a film strip.
    still: Option<Size>,
    /// What was asked for last.
    wanted: Option<Stills>,
    /// Those there are, by the place each shows. Some may be of a strip before this one.
    stills: BTreeMap<i64, Image>,
    room: Size,
    thumb: i32,
    on_move: Option<OnMove<M>>,
    on_stills: Option<OnStills<M>>,
}

impl<M> fmt::Debug for Shuttle<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut s = f.debug_struct("Shuttle");
        s.field("end", &self.end).field("position", &self.position).field("held", &self.held);
        s.finish_non_exhaustive()
    }
}

/// `whole * part / of`, rounded to the nearest, for a part within `of`.
fn share(whole: i64, part: i64, of: i64) -> i64 {
    let (whole, part, of) = (i128::from(whole), i128::from(part), i128::from(of.max(1)));
    let nearest = whole.saturating_mul(part).saturating_add(of / 2).checked_div(of);
    nearest.and_then(|share| i64::try_from(share).ok()).unwrap_or(0)
}

/// The same for pixels.
fn pixels(whole: i32, part: i64, of: i64) -> i32 {
    i32::try_from(share(whole.into(), part, of)).unwrap_or(whole)
}

impl<M> Shuttle<M> {
    /// From 0 to `end`, both included. With an end of 0 it cannot be moved.
    #[must_use]
    pub fn new(end: i64) -> Self {
        Self {
            end: end.max(0),
            position: 0,
            held: None,
            steps: None,
            wheel: None,
            turned: 0,
            still: None,
            wanted: None,
            stills: BTreeMap::new(),
            room: Size::default(),
            thumb: 0,
            on_move: None,
            on_stills: None,
        }
    }

    #[must_use]
    pub fn on_move(mut self, message: impl Fn(Shuttling) -> M + 'static) -> Self {
        self.on_move = Some(Box::new(message));
        self
    }

    /// Lets the arrow keys go one step, Page Up and Page Down a page, and Home and End all the way, while
    /// it has the keyboard. Otherwise these keys go to the application's `on_key`.
    #[must_use]
    pub const fn steps(mut self, step: i64, page: i64) -> Self {
        self.steps = Some((step, page));
        self
    }

    /// Lets the wheel move it by so much a notch, up for further on: for a volume. Each is told as `Shuttling::Stepped`.
    #[must_use]
    pub const fn wheel(mut self, step: i64) -> Self {
        self.wheel = Some(step);
        self
    }

    /// Paints what it moves over with a row of stills. They have the shape of `still` and are at least that high:
    /// as high as the view is.
    #[must_use]
    pub const fn film_strip(mut self, still: Size) -> Self {
        self.still = Some(still);
        self
    }

    /// The message that asks for stills, whenever the strip has room for others than before. What was asked
    /// for earlier is not needed any more.
    #[must_use]
    pub fn on_stills(mut self, message: impl Fn(Stills) -> M + 'static) -> Self {
        self.on_stills = Some(Box::new(message));
        self
    }

    /// Where it is: under the user's hand, or where the application put it.
    #[must_use]
    pub fn position(&self) -> i64 {
        self.held.map_or(self.position, |held| held.position)
    }

    #[must_use]
    pub const fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Moves it. While the user holds it, it stays in their hand.
    pub fn set_position(&mut self, position: i64) -> Response<M> {
        let before = self.place();
        self.position = position.clamp(0, self.end);
        self.moved(before)
    }

    /// Another length. The stills stay until there are others in their places.
    pub fn set_end(&mut self, end: i64) -> Response<M> {
        self.end = end.max(0);
        self.position = self.position.min(self.end);
        if let Some(held) = &mut self.held {
            held.position = held.position.min(self.end);
        }
        Response::none().layout()
    }

    /// Turns the film strip on, with stills of this shape and at least this height, or off.
    pub fn set_film_strip(&mut self, still: Option<Size>) -> Response<M> {
        self.still = still;
        if still.is_none() {
            self.stills.clear();
            self.wanted = None;
        }
        Response::none().layout()
    }

    /// Puts a still in its place. One that the strip has no room for now is dropped, so it does no harm if it
    /// comes late.
    pub fn set_still(&mut self, time: i64, still: &Image) -> Response<M> {
        /// Of this strip, and as many of those before it.
        const MOST: usize = 512;
        let Some(wanted) = self.wanted.as_ref().filter(|wanted| wanted.times.contains(&time))
        else {
            return Response::none();
        };
        self.stills.insert(time, still.fitted(wanted.size));
        let times: BTreeSet<i64> = wanted.times.iter().copied().collect();
        if self.stills.len() > MOST || times.iter().all(|time| self.stills.contains_key(time)) {
            self.stills.retain(|time, _| times.contains(time));
        }
        Response::none().redraw()
    }

    /// Takes all stills away and asks for new ones: for another film.
    pub fn clear_stills(&mut self) -> Response<M> {
        self.stills.clear();
        self.wanted = None;
        Response::none().layout()
    }

    /// How far its left side can go.
    fn travel(&self) -> i32 {
        self.room.w().saturating_sub(self.thumb).max(0)
    }

    /// Where it is in the view.
    fn place(&self) -> Rect {
        let x = pixels(self.travel(), self.position(), self.end);
        Rect::new(x, 0, self.thumb, self.room.h())
    }

    /// The position with its left side at a pixel.
    fn position_at(&self, x: i32) -> i64 {
        let travel = self.travel();
        share(self.end, x.clamp(0, travel).into(), travel.into())
    }

    fn moved(&self, before: Rect) -> Response<M> {
        let now = self.place();
        if now == before {
            Response::none()
        } else {
            Response::none().redraw_only(before).redraw_only(now)
        }
    }

    fn tell(&self, response: Response<M>, what: Shuttling) -> Response<M> {
        match &self.on_move {
            Some(message) => response.message(message(what)),
            None => response,
        }
    }

    /// The wheel was turned, perhaps by less than a notch.
    fn turn(&mut self, amount: i32) -> Response<M> {
        /// Of a wheel's 120ths.
        const NOTCH: i32 = 120;
        let Some(step) = self.wheel.filter(|_| self.held.is_none()) else {
            return Response::none();
        };
        let all = self.turned.saturating_add(amount);
        self.turned = all % NOTCH;
        let up = i64::from(all / NOTCH).saturating_neg();
        let to = self.position.saturating_add(up.saturating_mul(step)).clamp(0, self.end);
        if to == self.position {
            return Response::none();
        }
        let before = self.place();
        self.position = to;
        self.tell(self.moved(before), Shuttling::Stepped(to))
    }

    fn press(&mut self, at: Point) -> Response<M> {
        if self.end == 0 || self.travel() == 0 {
            return Response::none();
        }
        let before = self.place();
        let held = if before.contains(at) {
            // Taken by hand, it does not move.
            let grab = at.x.saturating_sub(before.x());
            Held { grab, x: at.x, position: self.position }
        } else {
            let grab = self.thumb / 2;
            Held { grab, x: at.x, position: self.position_at(at.x.saturating_sub(grab)) }
        };
        self.held = Some(held);
        // It looks held, even where it was.
        let response = Response::none().redraw_only(before).redraw_only(self.place());
        self.tell(response, Shuttling::Pressed(held.position))
    }

    /// Follows the pointer. True if that is another position.
    fn follow(&mut self, at: Point) -> bool {
        let Some(held) = self.held.filter(|held| held.x != at.x) else {
            return false;
        };
        let position = self.position_at(at.x.saturating_sub(held.grab));
        self.held = Some(Held { x: at.x, position, ..held });
        position != held.position
    }

    fn release(&mut self, at: Point) -> Response<M> {
        let before = self.place();
        self.follow(at);
        let Some(held) = self.held.take() else {
            return Response::none();
        };
        self.position = held.position;
        let response = Response::none().redraw_only(before).redraw_only(self.place());
        self.tell(response, Shuttling::Released(held.position))
    }

    fn key(&mut self, key: Key, held: Modifiers) -> Response<M> {
        let Some((step, page)) = self.steps.filter(|_| held == Modifiers::default()) else {
            return Response::unused();
        };
        let now = self.position;
        let to = if key == Key::Left {
            now.saturating_sub(step)
        } else if key == Key::Right {
            now.saturating_add(step)
        } else if key == Key::PageUp {
            now.saturating_sub(page)
        } else if key == Key::PageDown {
            now.saturating_add(page)
        } else if key == Key::Home {
            0
        } else if key == Key::End {
            self.end
        } else {
            return Response::unused();
        };
        // The hand counts for more.
        if self.held.is_some() {
            return Response::none();
        }
        let response = self.set_position(to);
        if self.position == now {
            return response;
        }
        self.tell(response, Shuttling::Stepped(self.position))
    }

    /// The stills that there is room for now.
    fn strip(&self) -> Option<Stills> {
        let still = self.still.filter(|still| still.w() > 0 && still.h() > 0)?;
        let height = self.room.h().max(1);
        let width = pixels(height, still.w().into(), still.h().into()).max(1);
        // Rather a little cut off each than a gap at the end.
        let count = self.room.w().saturating_add(width.saturating_sub(1)).checked_div(width);
        let count = i64::from(count.unwrap_or(1).clamp(1, MAX_STILLS));
        // The middle of what each stands for. It does not depend on the width of the view, but for the
        // count: while a window changes its size, few of them change.
        let middle = |at: i64| {
            share(self.end, at.saturating_mul(2).saturating_add(1), count.saturating_mul(2))
        };
        Some(Stills { size: Size::new(width, height), times: (0..count).map(middle).collect() })
    }

    /// The still for a place: the one asked for, or one from close by until that is there.
    fn still_for(&self, time: i64, count: i64) -> Option<&Image> {
        let near = self.end.checked_div(count).unwrap_or(0);
        let range: Range<i64> =
            time.saturating_sub(near)..time.saturating_add(near).saturating_add(1);
        let nearest = self.stills.range(range).min_by_key(|(other, _)| other.abs_diff(time));
        nearest.map(|(_, still)| still)
    }

    fn paint_strip(&self, painter: &mut Painter<'_>, strip: &Stills) {
        let count = i64::try_from(strip.times.len()).unwrap_or(i64::MAX);
        for (at, &time) in (0..count).zip(&strip.times) {
            let edge = |at: i64| pixels(self.room.w(), at, count);
            let (left, right) = (edge(at), edge(at.saturating_add(1)));
            let cell = Rect::new(left, 0, right.saturating_sub(left), self.room.h());
            if cell.intersect(painter.exposed()).is_empty() {
                continue;
            }
            if let Some(still) = self.still_for(time, count) {
                let size = still.size();
                let at = Point::new(cell.center(size.w()), cell.middle(size.h()));
                painter.clipped(cell, |painter| painter.image(at, still));
            }
        }
    }
}

impl<M: 'static> View<M> for Shuttle<M> {
    fn height(&self, theme: &Theme, _text: &mut Measure<'_>) -> i32 {
        let inside = self.still.map_or_else(|| theme.scrollbar.into(), Size::h);
        inside.saturating_add(i32::from(theme.bevel).saturating_mul(2))
    }

    fn layout(&mut self, cx: &Context<'_>, _text: &mut Measure<'_>) -> Response<M> {
        /// Over a film strip it is narrow, to hide little.
        const NARROW: i32 = 5;
        self.room = cx.size;
        let edges = i32::from(cx.theme.bevel).saturating_mul(2);
        let wide = if self.still.is_some() { NARROW } else { cx.theme.scrollbar.into() };
        self.thumb = wide.saturating_add(edges).min(cx.size.w());
        let strip = self.strip();
        if strip == self.wanted {
            return Response::none();
        }
        self.wanted.clone_from(&strip);
        match strip.zip(self.on_stills.as_ref()) {
            Some((strip, message)) => Response::none().message(message(strip)),
            None => Response::none(),
        }
    }

    fn event(&mut self, _cx: &Context<'_>, event: ViewEvent) -> Response<M> {
        match event {
            ViewEvent::Pressed { at, button: Button::Left, .. } => self.press(at),
            ViewEvent::Moved { at, .. } => {
                let before = self.place();
                if !self.follow(at) {
                    return Response::none();
                }
                self.tell(self.moved(before), Shuttling::Dragged(self.position()))
            }
            ViewEvent::Released { at, button: Button::Left } => self.release(at),
            ViewEvent::Cancelled => {
                let before = self.place();
                if self.held.take().is_none() {
                    return Response::none();
                }
                let response = Response::none().redraw_only(before).redraw_only(self.place());
                self.tell(response, Shuttling::Cancelled)
            }
            ViewEvent::Key(key, held) => self.key(key, held),
            ViewEvent::Wheel { amount, .. } => self.turn(amount),
            ViewEvent::Focus(_) => Response::none().redraw_only(self.place()),
            ViewEvent::Pressed { .. }
            | ViewEvent::Released { .. }
            | ViewEvent::Hover(_)
            | ViewEvent::ScrollTo(_)
            | ViewEvent::WheelAside { .. }
            | ViewEvent::ScrollAsideTo(_)
            | ViewEvent::Timer(_) => Response::none(),
        }
    }

    fn paint(&self, cx: &Context<'_>, painter: &mut Painter<'_>) {
        let theme = cx.theme;
        painter.fill(Rect::of(cx.size), theme.trough);
        if let Some(strip) = self.wanted.as_ref() {
            self.paint_strip(painter, strip);
        }
        if self.end == 0 {
            return;
        }
        let place = self.place();
        let (fill, edges, ink): (_, Edges, _) = if self.held.is_some() {
            (theme.active, theme.sunken(), theme.text_on_active)
        } else {
            (theme.face, theme.raised(), theme.text)
        };
        painter.fill(place, fill);
        painter.canvas.thick_bevel(painter.placed(place), edges, theme.bevel);
        // The place itself is a line in its middle.
        let inside = place.inset(theme.bevel.into());
        painter.fill(Rect::new(inside.center(1), inside.y(), 1, inside.h()), ink);
        if cx.focus_visible {
            painter.dotted(inside, ink);
        }
    }
}
