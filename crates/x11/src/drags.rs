//! XDND on the connection: finding windows, sending and reading its messages, and handing over what
//! is dragged. What it all means is in `drag`.

use std::collections::{BTreeMap, VecDeque};
use std::time::Instant;

use paranoid_ui_base::{Action, DragEnd, DragOver, Point, TEXT, Want};
use x11rb::NONE;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt as _, EventMask,
    PropMode, SelectionRequestEvent, Timestamp,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

use crate::drag::{OLDEST, Out, Over, Place, Say, VERSION};
use crate::selection::{MAX_FORMATS, OLD_TEXT, Selections, answer};
use crate::{Error, WindowId};

/// Windows inside windows looked through for one that takes drops. Few programs have 4.
const MAX_DEPTH: usize = 16;

/// Requests for data that wait for an answer at once.
const MAX_ASKS: usize = 32;

x11rb::atom_manager! {
    pub(crate) Atoms: AtomsCookie {
        TARGETS,
        XdndAware,
        XdndSelection,
        XdndEnter,
        XdndPosition,
        XdndStatus,
        XdndLeave,
        XdndDrop,
        XdndFinished,
        XdndTypeList,
        XdndActionList,
        XdndActionDescription,
        XdndActionCopy,
        XdndActionMove,
        XdndActionLink,
        XdndActionAsk,
    }
}

/// What a drag brings to the program.
#[derive(Debug)]
pub enum DragNews {
    /// Something is over a window. `Display::answer_drag` says whether it may be dropped.
    Over(WindowId, DragOver),
    /// It has left, or is dropped.
    Left(WindowId),
    /// It was let go over a window that would take it. `Display::take_drop` says what of it.
    Dropped(WindowId, DragOver),
    /// Another program wants what we drag, in one of its formats. `Display::give` answers.
    Wanted { drag: u64, request: u64, format: String, dropped: bool },
    /// A drag of ours is over.
    Ended(u64, DragEnd),
}

/// A drag of ours: what it offers, and how it goes.
#[derive(Debug)]
struct Offered {
    number: u64,
    /// With the atoms each goes by.
    formats: Vec<(String, Atom)>,
    out: Out,
}

#[derive(Debug)]
struct Ask {
    drag: u64,
    event: SelectionRequestEvent,
}

/// A drop on a window of ours, until its data is here.
#[derive(Clone, Copy, Debug)]
struct Drop {
    source: u32,
    window: u32,
    time: Timestamp,
}

#[derive(Debug)]
pub(crate) struct Drags {
    atoms: Atoms,
    /// The drag the pointer has, and those that were dropped and are not finished. Newest last.
    ours: Vec<Offered>,
    asks: BTreeMap<u64, Ask>,
    last_ask: u64,
    over: Option<Over>,
    /// A drop the program has not said yet what to do with.
    dropped: Option<(Drop, Vec<(String, Atom)>)>,
    /// Drops whose data is on its way, by the token of the read.
    reading: BTreeMap<u64, Drop>,
    pub(crate) news: VecDeque<DragNews>,
}

impl Drags {
    pub(crate) fn new(connection: &RustConnection) -> Result<Self, Error> {
        Ok(Self {
            atoms: Atoms::new(connection)?.reply()?,
            ours: Vec::new(),
            asks: BTreeMap::new(),
            last_ask: 0,
            over: None,
            dropped: None,
            reading: BTreeMap::new(),
            news: VecDeque::new(),
        })
    }

    /// Says that a window takes drops.
    pub(crate) fn welcome(&self, connection: &RustConnection, window: u32) -> Result<(), Error> {
        let (replace, atom) = (PropMode::REPLACE, AtomEnum::ATOM);
        let version = [u32::from(VERSION)];
        connection.change_property32(replace, window, self.atoms.XdndAware, atom, &version)?;
        Ok(())
    }

    const fn atom_of(&self, action: Action) -> Atom {
        match action {
            Action::Copy => self.atoms.XdndActionCopy,
            Action::Move => self.atoms.XdndActionMove,
            Action::Link => self.atoms.XdndActionLink,
            Action::Ask => self.atoms.XdndActionAsk,
        }
    }

    fn action(&self, atom: Atom) -> Option<Action> {
        let all = [Action::Copy, Action::Move, Action::Link, Action::Ask];
        all.into_iter().find(|&action| self.atom_of(action) == atom)
    }

    // What we drag.

    pub(crate) fn begin(
        &mut self,
        connection: &RustConnection,
        selections: &mut Selections,
        number: u64,
        formats: &[String],
        actions: &[Action],
        place: Place,
    ) -> Result<(), Error> {
        let owner = selections.owner;
        let mut known = Vec::new();
        for format in formats.iter().take(MAX_FORMATS) {
            known.push((format.clone(), selections.atom(connection, format)?));
            if format == TEXT {
                known.push((format.clone(), selections.atom(connection, OLD_TEXT)?));
            }
        }
        let types: Vec<Atom> = known.iter().map(|&(_, atom)| atom).collect();
        let list: Vec<Atom> = actions.iter().map(|&action| self.atom_of(action)).collect();
        // For people, one for each action. Nobody is known to show them.
        let mut names = String::new();
        for action in actions {
            names.push_str(match action {
                Action::Copy => "Copy\0",
                Action::Move => "Move\0",
                Action::Link => "Link\0",
                Action::Ask => "Ask\0",
            });
        }
        let (replace, atom) = (PropMode::REPLACE, AtomEnum::ATOM);
        connection.change_property32(replace, owner, self.atoms.XdndTypeList, atom, &types)?;
        connection.change_property32(replace, owner, self.atoms.XdndActionList, atom, &list)?;
        let (name, string) = (self.atoms.XdndActionDescription, AtomEnum::STRING);
        connection.change_property8(replace, owner, name, string, names.as_bytes())?;
        connection.set_selection_owner(owner, self.atoms.XdndSelection, place.time)?;
        self.ours.push(Offered { number, formats: known, out: Out::new(place) });
        Ok(())
    }

    /// The drag the pointer has.
    pub(crate) fn held(&mut self) -> Option<&mut Out> {
        self.ours.iter_mut().map(|ours| &mut ours.out).find(|out| out.is_held())
    }

    /// The window at a point of the screen that takes drops, and the version it speaks.
    pub(crate) fn find(
        &self,
        connection: &RustConnection,
        root: u32,
        at: Point,
    ) -> Result<Option<(u32, u8)>, Error> {
        let small = |n: i32| i16::try_from(n).unwrap_or(i16::MAX);
        let (x, y) = (small(at.x), small(at.y));
        let mut window = root;
        for _ in 0..MAX_DEPTH {
            // Any of these windows may be gone already.
            let Ok(reply) = connection.translate_coordinates(root, window, x, y)?.reply() else {
                return Ok(None);
            };
            if reply.child == NONE {
                return Ok(None);
            }
            window = reply.child;
            let (name, any) = (self.atoms.XdndAware, AtomEnum::ANY);
            let aware = connection.get_property(false, window, name, any, 0, 1)?.reply().ok();
            let version = aware.and_then(|reply| reply.value32()?.next());
            if let Some(version) = version {
                let version = u8::try_from(version).unwrap_or(u8::MAX).min(VERSION);
                return Ok((version >= OLDEST).then_some((window, version)));
            }
        }
        Ok(None)
    }

    /// Sends what our drags have to say, and takes note of those that are over.
    pub(crate) fn speak(
        &mut self,
        connection: &RustConnection,
        owner: u32,
        is_ours: impl Fn(u32) -> bool,
    ) -> Result<(), Error> {
        let mut says = Vec::new();
        for ours in &mut self.ours {
            let types: Vec<Atom> = ours.formats.iter().map(|&(_, atom)| atom).collect();
            says.extend(ours.out.says.drain(..).map(|say| (say, types.clone())));
        }
        for (say, types) in says {
            match say {
                Say::Enter { window, version } => {
                    if !is_ours(window) {
                        watch(connection, window)?;
                    }
                    let first = |at: usize| types.get(at).copied().unwrap_or(NONE);
                    let more = u32::from(types.len() > 3);
                    let data =
                        [owner, u32::from(version) << 24 | more, first(0), first(1), first(2)];
                    send(connection, window, self.atoms.XdndEnter, data)?;
                }
                Say::Position { window, at, time, action } => {
                    let half = |n: i32| u32::from(u16::try_from(n).unwrap_or(0));
                    let place = half(at.x) << 16 | half(at.y);
                    let data = [owner, 0, place, time, self.atom_of(action)];
                    send(connection, window, self.atoms.XdndPosition, data)?;
                }
                Say::Leave { window } => {
                    send(connection, window, self.atoms.XdndLeave, [owner, 0, 0, 0, 0])?;
                }
                Say::Drop { window, time } => {
                    send(connection, window, self.atoms.XdndDrop, [owner, 0, time, 0, 0])?;
                }
            }
        }
        let mut over = Vec::new();
        self.ours.retain(|ours| {
            let end = ours.out.end();
            over.extend(end.map(|end| (ours.number, end)));
            end.is_none()
        });
        for (number, end) in over {
            let left: Vec<u64> =
                self.asks.iter().filter(|(_, ask)| ask.drag == number).map(|(&n, _)| n).collect();
            for request in left {
                if let Some(ask) = self.asks.remove(&request) {
                    answer(connection, &ask.event, NONE)?;
                }
            }
            self.news.push_back(DragNews::Ended(number, end));
        }
        Ok(())
    }

    pub(crate) fn is_selection(&self, selection: Atom) -> bool {
        selection == self.atoms.XdndSelection
    }

    /// Another program wants the data of a drag of ours.
    pub(crate) fn asked(
        &mut self,
        connection: &RustConnection,
        e: &SelectionRequestEvent,
    ) -> Result<(), Error> {
        // After a drop its time says which drag is meant: there may be a new one already.
        let by_time = |ours: &Offered| e.time != 0 && ours.out.dropped() == Some(e.time);
        let at = self.ours.iter().position(by_time).or(self.ours.len().checked_sub(1));
        let property = if e.property == NONE { e.target } else { e.property };
        let Some(ours) = at.and_then(|at| self.ours.get_mut(at)) else {
            return answer(connection, e, NONE);
        };
        if e.target == self.atoms.TARGETS {
            let mut targets = vec![self.atoms.TARGETS];
            targets.extend(ours.formats.iter().map(|&(_, atom)| atom));
            let (replace, atom) = (PropMode::REPLACE, AtomEnum::ATOM);
            connection
                .change_property32(replace, e.requestor, property, atom, &targets)?
                .ignore_error();
            return answer(connection, e, property);
        }
        // Among what is refused here is the old request to delete the original.
        let format = ours.formats.iter().find(|(_, atom)| *atom == e.target);
        let Some((format, _)) = format.filter(|_| self.asks.len() < MAX_ASKS) else {
            return answer(connection, e, NONE);
        };
        let format = format.clone();
        ours.out.asked(Instant::now());
        self.last_ask = self.last_ask.saturating_add(1);
        let (drag, request) = (ours.number, self.last_ask);
        let dropped = ours.out.dropped().is_some();
        self.asks.insert(request, Ask { drag, event: *e });
        self.news.push_back(DragNews::Wanted { drag, request, format, dropped });
        Ok(())
    }

    /// Answers a `Wanted`.
    pub(crate) fn give(
        &mut self,
        connection: &RustConnection,
        selections: &mut Selections,
        request: u64,
        bytes: Option<Vec<u8>>,
    ) -> Result<(), Error> {
        let Some(Ask { drag, event: e }) = self.asks.remove(&request) else {
            return Ok(());
        };
        let property = if e.property == NONE { e.target } else { e.property };
        let is_given = match bytes {
            Some(bytes) => selections.put(connection, e.requestor, property, e.target, bytes)?,
            None => false,
        };
        if let Some(ours) = self.ours.iter_mut().find(|ours| ours.number == drag) {
            ours.out.answered(is_given, Instant::now());
        }
        answer(connection, &e, if is_given { property } else { NONE })
    }

    pub(crate) fn due(&self) -> Option<Instant> {
        self.ours.iter().filter_map(|ours| ours.out.due()).min()
    }

    pub(crate) fn expire(&mut self, now: Instant) {
        for ours in &mut self.ours {
            ours.out.expire(now);
        }
    }

    // What others say.

    /// Reads a message of the protocol. False when it is none.
    pub(crate) fn heard(
        &mut self,
        connection: &RustConnection,
        root: u32,
        owner: u32,
        is_ours: impl Fn(u32) -> bool,
        e: &ClientMessageEvent,
    ) -> Result<bool, Error> {
        let kinds = [
            self.atoms.XdndEnter,
            self.atoms.XdndPosition,
            self.atoms.XdndLeave,
            self.atoms.XdndDrop,
            self.atoms.XdndStatus,
            self.atoms.XdndFinished,
        ];
        if e.format != 32 || !kinds.contains(&e.type_) {
            return Ok(false);
        }
        let data = e.data.as_data32();
        let [from, ..] = data;
        if e.type_ == self.atoms.XdndStatus || e.type_ == self.atoms.XdndFinished {
            // Only for the window that drags.
            if e.window == owner {
                self.heard_target(from, e.type_, data);
            }
        } else if is_ours(e.window) {
            self.heard_source(connection, root, owner, e, data)?;
        }
        Ok(true)
    }

    fn heard_target(&mut self, from: u32, kind: Atom, [_, flags, third, _, last]: [u32; 5]) {
        let yes = flags & 1 == 1;
        if kind == self.atoms.XdndStatus {
            let accepted = yes.then(|| self.action(last).unwrap_or(Action::Copy));
            for ours in &mut self.ours {
                ours.out.status(from, accepted);
            }
            return;
        }
        // Copying, unless it says something else that we know.
        let action = self.action(third).unwrap_or(Action::Copy);
        // The oldest: two drops on one window are finished in their order.
        let ours = self.ours.iter_mut().map(|ours| &mut ours.out);
        if let Some(out) = ours.filter(|out| out.dropped().is_some()).find(|out| out.is_at(from)) {
            // Only version 5 says whether it took anything.
            let took = (yes || out.version() < Some(VERSION)).then_some(action);
            out.finished(from, took);
        }
    }

    fn heard_source(
        &mut self,
        connection: &RustConnection,
        root: u32,
        owner: u32,
        e: &ClientMessageEvent,
        [source, flags, second, third, last]: [u32; 5],
    ) -> Result<(), Error> {
        if e.type_ == self.atoms.XdndEnter {
            self.left();
            let version = u8::try_from(flags >> 24).unwrap_or(u8::MAX);
            if (OLDEST..=VERSION).contains(&version) && source != NONE {
                if source != owner {
                    watch(connection, source)?;
                }
                let types = if flags & 1 == 1 {
                    list(connection, source, self.atoms.XdndTypeList)?
                } else {
                    [second, third, last].into_iter().filter(|&atom| atom != NONE).collect()
                };
                let formats = Selections::formats(connection, &types)?;
                let (actions, accepted, last) = (Vec::new(), None, None);
                let window = e.window;
                self.over = Some(Over { source, window, formats, actions, last, accepted });
            }
            return Ok(());
        }
        // Whoever has not entered has nothing to say.
        let Some(over) = self.over.as_mut().filter(|over| over.is_from(source, e.window)) else {
            return Ok(());
        };
        if e.type_ == self.atoms.XdndLeave {
            self.left();
        } else if e.type_ == self.atoms.XdndPosition {
            let half = |n: u32| i16::try_from(n & 0xffff).unwrap_or(i16::MAX);
            let (x, y) = (half(second >> 16), half(second));
            let Ok(place) = connection.translate_coordinates(root, e.window, x, y)?.reply() else {
                return Ok(());
            };
            let at = Point::new(place.dst_x.into(), place.dst_y.into());
            let before = over.last.map(|(_, action)| action);
            // An action of its own is none of ours, and copying is what every program knows.
            let asked = self.action(last).unwrap_or(Action::Copy);
            // The list may change with the action.
            let named = if before == Some(asked) {
                None
            } else {
                Some(list(connection, source, self.atoms.XdndActionList)?)
            };
            let actions: Option<Vec<Action>> =
                named.map(|list| list.into_iter().filter_map(|atom| self.action(atom)).collect());
            if let Some(over) = &mut self.over {
                over.last = Some((at, asked));
                if let Some(actions) = actions {
                    over.actions = actions;
                }
                let news = over.seen().map(|seen| DragNews::Over(WindowId(over.window), seen));
                self.news.extend(news);
            }
        } else if let Some(over) = self.over.take() {
            let drop = Drop { source, window: e.window, time: second };
            if let Some(seen) = over.seen().filter(|_| over.accepted.is_some()) {
                // One that the program never answered is not to wait for ever.
                if let Some((older, _)) = self.dropped.replace((drop, over.formats)) {
                    self.finish(connection, older, false)?;
                }
                self.news.push_back(DragNews::Dropped(WindowId(e.window), seen));
            } else {
                self.news.push_back(DragNews::Left(WindowId(e.window)));
                self.finish(connection, drop, false)?;
            }
        }
        Ok(())
    }

    fn left(&mut self) {
        if let Some(over) = self.over.take()
            && over.last.is_some()
        {
            self.news.push_back(DragNews::Left(WindowId(over.window)));
        }
    }

    /// Tells the source whether its place would take a drop, and what would become of it.
    pub(crate) fn answer(
        &mut self,
        connection: &RustConnection,
        window: u32,
        verdict: Option<Action>,
    ) -> Result<(), Error> {
        let Some(over) = self.over.as_mut().filter(|over| over.window == window) else {
            return Ok(());
        };
        over.accepted = verdict;
        let source = over.source;
        let action = verdict.map_or(NONE, |action| self.atom_of(action));
        // The second bit asks for every movement, whatever the empty rectangle says.
        let flags = 2 | u32::from(verdict.is_some());
        send(connection, source, self.atoms.XdndStatus, [window, flags, 0, 0, action])
    }

    /// Reads what was just dropped, or refuses it. False when there is nothing to read.
    pub(crate) fn take(
        &mut self,
        connection: &RustConnection,
        selections: &mut Selections,
        token: u64,
        want: Option<Want>,
    ) -> Result<bool, Error> {
        let Some((drop, formats)) = self.dropped.take() else {
            return Ok(false);
        };
        let wanted = match want {
            Some(Want::FirstOf(wanted)) => wanted,
            Some(Want::Formats) | None => Vec::new(),
        };
        let find = |wanted: String| formats.iter().find(|(format, _)| *format == wanted);
        let Some((format, atom)) = wanted.into_iter().find_map(find).cloned() else {
            self.finish(connection, drop, false)?;
            return Ok(false);
        };
        self.reading.insert(token, drop);
        selections.read_drop(
            connection,
            token,
            self.atoms.XdndSelection,
            (format, atom),
            drop.time,
        )?;
        Ok(true)
    }

    /// The data of a drop is here, or will never be.
    pub(crate) fn read(
        &mut self,
        connection: &RustConnection,
        token: u64,
        took: bool,
    ) -> Result<(), Error> {
        match self.reading.remove(&token) {
            Some(drop) => self.finish(connection, drop, took),
            None => Ok(()),
        }
    }

    /// Always as a copy: a program that hears of a move may delete what it dragged.
    fn finish(&self, connection: &RustConnection, drop: Drop, took: bool) -> Result<(), Error> {
        let action = if took { self.atoms.XdndActionCopy } else { NONE };
        let data = [drop.window, u32::from(took), action, 0, 0];
        send(connection, drop.source, self.atoms.XdndFinished, data)
    }

    /// A window of another program, or of ours, is gone.
    pub(crate) fn vanished(&mut self, window: u32) {
        if self.over.as_ref().is_some_and(|over| over.source == window) {
            self.left();
        }
        self.over = self.over.take().filter(|over| over.window != window);
        for ours in &mut self.ours {
            ours.out.vanished(window);
        }
    }
}

/// Hears of the end of another program's window.
fn watch(connection: &RustConnection, window: u32) -> Result<(), Error> {
    let look = ChangeWindowAttributesAux::new().event_mask(crate::selection::foreign_events());
    connection.change_window_attributes(window, &look)?.ignore_error();
    Ok(())
}

fn send(connection: &RustConnection, to: u32, kind: Atom, data: [u32; 5]) -> Result<(), Error> {
    let message = ClientMessageEvent::new(32, to, kind, data);
    connection.send_event(false, to, EventMask::NO_EVENT, message)?.ignore_error();
    Ok(())
}

/// A list of atoms on another program's window. An empty one if anything is wrong with it.
fn list(connection: &RustConnection, window: u32, name: Atom) -> Result<Vec<Atom>, Error> {
    let limit = u32::try_from(MAX_FORMATS).unwrap_or(u32::MAX);
    let reply = connection.get_property(false, window, name, AtomEnum::ATOM, 0, limit)?.reply();
    Ok(reply.ok().and_then(|reply| Some(reply.value32()?.collect())).unwrap_or_default())
}
