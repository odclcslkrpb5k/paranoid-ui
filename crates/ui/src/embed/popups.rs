//! Menus, lists and tips of an embedded application. It draws them, and they are windows of ours: with the mouse and the keyboard, as our own
//! menus have them.
//!
//! What allows one stops mistakes: a menu that opened unasked would take the keys that were meant for the page.

use std::sync::atomic::{AtomicU64, Ordering};

use paranoid_ui_base::{Canvas, Event, Rect, Size};
use paranoid_ui_guest::Question;

use super::words::{button_of, held_of, place_of};
use super::{Embed, side};
use crate::menu::{PopupId, PopupPlan};
use crate::tree::Raw;
use crate::ui::Ui;
use crate::view::{Context, Response};

/// Beyond what a window counts for its own menus.
static NEXT: AtomicU64 = AtomicU64::new(1 << 62);

#[derive(Debug)]
pub(super) struct Popup {
    pub(super) number: u32,
    id: PopupId,
    /// 0 for the view, or another popup.
    on: u32,
    at: Rect,
    is_beside: bool,
    is_tip: bool,
    size: Size,
    pub(super) picture: Option<Canvas>,
    pub(super) damage: Rect,
}

impl Popup {
    pub(super) fn new(
        number: u32,
        on: u32,
        at: Rect,
        is_beside: bool,
        is_tip: bool,
        size: Size,
    ) -> Self {
        let id = PopupId::new(NEXT.fetch_add(1, Ordering::Relaxed));
        let damage = Rect::of(size);
        Self { number, id, on, at, is_beside, is_tip, size, picture: None, damage }
    }
}

impl<M: 'static> Embed<M> {
    /// Opens one that is allowed, and tells the application of one that is not.
    pub(super) fn open_popup(&mut self, cx: &Context<'_>, popup: Popup) {
        let is_allowed = if popup.is_tip {
            self.is_under_pointer
        } else if popup.on != 0 {
            self.popups.iter().any(|other| other.number == popup.on)
        } else {
            self.is_focused && std::mem::replace(&mut self.has_acted, false)
        };
        let is_in_sight = popup.on != 0 || !popup.at.intersect(Rect::of(cx.size)).is_empty();
        if is_allowed && is_in_sight && self.is_seen {
            self.popups.push(popup);
        } else {
            self.queue.push(Question::PopupGone { number: popup.number }, None);
        }
    }

    /// Takes it away, and all that are on it. Each has a higher number than what it is on.
    pub(super) fn close_popup(&mut self, number: u32) {
        let mut gone = vec![number];
        self.popups.retain(|popup| {
            let stays = popup.number != number && !gone.contains(&popup.on);
            if !stays {
                gone.push(popup.number);
            }
            stays
        });
    }

    /// Takes all away, and tells the application.
    pub(super) fn dismiss(&mut self) {
        let roots = self.popups.iter().filter(|popup| popup.on == 0).map(|popup| popup.number);
        for number in roots.collect::<Vec<_>>() {
            self.close_popup(number);
            self.queue.push(Question::PopupGone { number }, None);
        }
    }

    /// The window's number of the popup that the application calls so, and its size.
    pub(super) fn place_of_popup(&self, number: u32) -> Option<(PopupId, Size)> {
        let popup = self.popups.iter().find(|popup| popup.number == number)?;
        Some((popup.id, popup.size))
    }

    fn has_menu(&self) -> bool {
        self.popups.iter().any(|popup| !popup.is_tip)
    }

    fn popup(&mut self, id: PopupId) -> Option<&mut Popup> {
        self.popups.iter_mut().find(|popup| popup.id == id)
    }

    fn plans(&self, inside: Rect) -> impl Iterator<Item = PopupPlan> {
        self.popups.iter().map(move |popup| {
            let parent = self.popups.iter().find(|other| other.number == popup.on);
            let anchor = if parent.is_some() {
                popup.at
            } else {
                popup.at.moved(inside.x(), inside.y()).intersect(inside)
            };
            PopupPlan {
                id: popup.id,
                parent: parent.map(|parent| parent.id),
                anchor,
                beside: popup.is_beside,
                is_tip: popup.is_tip,
                size: popup.size,
            }
        })
    }

    /// Takes one event from a popup.
    fn popup_event(&mut self, id: PopupId, event: Event, is_repeat: bool) -> Response<M> {
        let Some(popup) = self.popup(id) else { return Response::none() };
        let on = popup.number;
        let question = match event {
            Event::PointerMoved(at) => Question::Move { on, place: place_of(at) },
            Event::PointerLeft => Question::Leave { on },
            Event::Pressed(at, button, held, time) => {
                self.pressed_at = time;
                self.press(on, at, button, held);
                return self.pump(Response::none());
            }
            Event::Released(at, button) => {
                Question::Release { on, place: place_of(at), button: button_of(button) }
            }
            Event::Wheel(at, amount, held) | Event::WheelAside(at, amount, held) => {
                let is_aside = matches!(event, Event::WheelAside(..));
                let (across, down) = if is_aside { (amount, 0) } else { (0, amount) };
                let (place, held) = (place_of(at), held_of(held));
                Question::Wheel { on, place, across, down, held, fingers: false }
            }
            Event::Key(key, held) => {
                self.press_key(key, held, is_repeat);
                return self.pump(Response::none());
            }
            Event::Exposed(part) => {
                popup.damage = popup.damage.union(part);
                return Response::none();
            }
            // Another program took the keyboard, or the desktop closes it.
            Event::NoHold | Event::CloseRequested | Event::Active(false) => {
                self.dismiss();
                return self.pump(Response::none());
            }
            Event::Active(true)
            | Event::Resized(_)
            | Event::Fingers(_)
            | Event::KeyDown(_)
            | Event::KeyRepeats
            | Event::Fullscreen(_) => return Response::none(),
        };
        self.input(question, None);
        self.pump(Response::none())
    }
}

/// Their part in the window's popups.
impl<M: Clone + 'static> Ui<M> {
    pub(crate) fn embed_plans(&self) -> Vec<PopupPlan> {
        let plans = self.embeds.iter().filter_map(|&raw| {
            let inside = self.view_room(raw)?;
            Some(self.embed(raw)?.plans(inside).collect::<Vec<_>>())
        });
        plans.flatten().collect()
    }

    /// An embedded application has a menu open, which has the mouse and the keyboard.
    pub(crate) fn has_embed_menu(&self) -> bool {
        self.embeds.iter().any(|&raw| self.embed(raw).is_some_and(Embed::has_menu))
    }

    fn owner_of(&self, id: PopupId) -> Option<Raw> {
        let has = |raw: &Raw| {
            self.embed(*raw).is_some_and(|embed| embed.popups.iter().any(|popup| popup.id == id))
        };
        self.embeds.iter().copied().find(has)
    }

    pub(crate) fn embed_popup_resized(&mut self, id: PopupId, size: Size) {
        let Some(raw) = self.owner_of(id) else { return };
        self.with_embed(raw, |embed, _| {
            if let Some(popup) = embed.popup(id) {
                (popup.size, popup.damage) = (size, Rect::of(size));
                let number = popup.number;
                if let Some((width, height)) = side(size.w()).zip(side(size.h())) {
                    embed.queue.push(Question::Popup { number, width, height }, None);
                }
            }
            embed.pump(Response::none())
        });
    }

    /// Draws one. `None` if it is none of theirs.
    pub(crate) fn paint_embed_popup(&mut self, id: PopupId, canvas: &mut Canvas) -> Option<Rect> {
        let raw = self.owner_of(id)?;
        let face = self.theme.face;
        let popup = self.embed_mut(raw)?.popup(id)?;
        let damage = std::mem::take(&mut popup.damage).intersect(Rect::of(canvas.size()));
        canvas.clipped(damage, |canvas| {
            // Until its first picture is there.
            canvas.fill(damage, face);
            if let Some(picture) = &popup.picture {
                canvas.canvas(0, 0, picture);
            }
        });
        Some(damage)
    }

    /// Takes an event of one of their popups. False if it is none of theirs.
    pub(crate) fn embed_popup_event(&mut self, id: PopupId, event: Event) -> bool {
        let Some(raw) = self.owner_of(id) else { return false };
        self.key_news(event);
        if matches!(event, Event::Pressed(..) | Event::Key(..)) {
            self.end_composing();
        }
        let is_repeat = self.is_repeat;
        self.with_embed(raw, |embed, _| embed.popup_event(id, event, is_repeat));
        true
    }

    /// Takes an event in the window while a menu of theirs is open. False when the window needs it too.
    pub(crate) fn event_beside_embed_menu(&mut self, event: Event) -> bool {
        match event {
            // The press that closes a menu does nothing else.
            Event::Pressed(..) => self.dismiss_embed_popups(),
            Event::Key(key, held) => {
                let is_repeat = self.is_repeat;
                let has = |raw: &Raw| self.embed(*raw).is_some_and(Embed::has_menu);
                if let Some(raw) = self.embeds.iter().copied().find(has) {
                    self.with_embed(raw, |embed, _| {
                        embed.press_key(key, held, is_repeat);
                        embed.pump(Response::none())
                    });
                }
            }
            Event::PointerMoved(at) => (self.pointer, self.pointer_inside) = (at, true),
            Event::PointerLeft => self.pointer_inside = false,
            Event::KeyDown(_) | Event::KeyRepeats => drop(self.key_news(event)),
            Event::Released(..) | Event::Wheel(..) | Event::WheelAside(..) => {}
            Event::Active(false) | Event::CloseRequested | Event::NoHold => {
                self.dismiss_embed_popups();
                return false;
            }
            Event::Active(true)
            | Event::Resized(_)
            | Event::Exposed(_)
            | Event::Fullscreen(_)
            | Event::Fingers(_) => return false,
        }
        true
    }

    pub(crate) fn dismiss_embed_popups(&mut self) {
        for raw in self.embeds.clone() {
            self.with_embed(raw, |embed, _| {
                embed.dismiss();
                embed.pump(Response::none())
            });
        }
    }
}
