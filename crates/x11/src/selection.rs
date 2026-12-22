//! Selections: the clipboard and the primary selection, both ways (ICCCM 2). Everything here deals
//! with other programs, so nothing they do is relied on: what they send is bounded, a transfer that
//! stops is given up, and an error from their windows is none of ours.

use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

use paranoid_ui_base::{Got, Offer, Selection, TEXT, Want};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, CreateWindowAux, EventMask,
    PropMode, Property, PropertyNotifyEvent, SELECTION_NOTIFY_EVENT, SelectionNotifyEvent,
    SelectionRequestEvent, Timestamp, WindowClass,
};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

use crate::Error;

/// The most bytes read from another program: room for a large image, and no more.
const MAX_READ: usize = 64 * 1024 * 1024;

/// The most formats looked at. Office programs offer some 30.
pub(crate) const MAX_FORMATS: usize = 256;

/// How long another program may be silent in the middle of a transfer.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long one may take to begin when something was dropped: it may have to be fetched.
const DROP_PATIENCE: Duration = Duration::from_secs(30);

/// Transfers in pieces to other programs at once.
const MAX_SENDS: usize = 32;

/// The largest piece sent at once. ICCCM asks only for less than a request may hold; this keeps the
/// server's memory small.
const PIECE: usize = 256 * 1024;

/// The names X programs used for plain text before MIME types.
pub(crate) const OLD_TEXT: &str = "UTF8_STRING";

x11rb::atom_manager! {
    pub(crate) Atoms: AtomsCookie {
        CLIPBOARD,
        TARGETS,
        MULTIPLE,
        TIMESTAMP,
        ATOM_PAIR,
        INCR,
        PARANOID_UI_DATA,
    }
}

#[derive(Debug)]
struct Owned {
    offer: Offer,
    since: Timestamp,
}

/// A read that waits for its turn.
#[derive(Debug)]
struct Pending {
    token: u64,
    selection: Atom,
    want: Want,
    /// Of something dropped: the format that is known to be there, by which name, and the time of the drop.
    drop: Option<(String, Atom, Timestamp)>,
}

/// A selection being read. Each read has a window of its own, so that whatever is left of one that
/// was given up cannot be taken for a part of the next.
#[derive(Debug)]
struct Read {
    token: u64,
    selection: Atom,
    want: Want,
    window: u32,
    stage: Stage,
    deadline: Instant,
}

#[derive(Debug)]
enum Stage {
    /// Asked which formats there are.
    Formats,
    /// Asked for this one.
    Data(String),
    /// It is coming in pieces.
    Pieces(String, Vec<u8>),
}

/// Data on its way to another program in pieces.
#[derive(Debug)]
struct Send {
    window: u32,
    property: Atom,
    kind: Atom,
    bytes: Vec<u8>,
    sent: usize,
    deadline: Instant,
}

#[derive(Debug)]
pub(crate) struct Selections {
    atoms: Atoms,
    root: u32,
    /// Owns what we offer.
    pub(crate) owner: u32,
    clipboard: Option<Owned>,
    primary: Option<Owned>,
    reading: Option<Read>,
    waiting: VecDeque<Pending>,
    sends: Vec<Send>,
    /// Atoms by name, for the formats this program uses: atoms are never freed by the server.
    known: BTreeMap<String, Atom>,
    done: VecDeque<(u64, Got)>,
}

impl Selections {
    pub(crate) fn new(connection: &RustConnection, root: u32) -> Result<Self, Error> {
        let atoms = Atoms::new(connection)?.reply()?;
        let owner = helper(connection, root)?;
        Ok(Self {
            atoms,
            root,
            owner,
            clipboard: None,
            primary: None,
            reading: None,
            waiting: VecDeque::new(),
            sends: Vec::new(),
            known: BTreeMap::new(),
            done: VecDeque::new(),
        })
    }

    const fn atom_of(&self, selection: Selection) -> Atom {
        match selection {
            Selection::Clipboard => self.atoms.CLIPBOARD,
            // The predefined atom PRIMARY (X11 protocol, appendix B).
            Selection::Primary => 1,
        }
    }

    const fn owned(&mut self, selection: Atom) -> Option<&mut Option<Owned>> {
        if selection == self.atoms.CLIPBOARD {
            Some(&mut self.clipboard)
        } else if selection == 1 {
            Some(&mut self.primary)
        } else {
            None
        }
    }

    pub(crate) fn atom(&mut self, connection: &RustConnection, name: &str) -> Result<Atom, Error> {
        if let Some(&atom) = self.known.get(name) {
            return Ok(atom);
        }
        let atom = connection.intern_atom(false, name.as_bytes())?.reply()?.atom;
        self.known.insert(name.to_owned(), atom);
        Ok(atom)
    }

    /// Offers something, or with nothing in the offer gives the selection up. `time` is that of the
    /// input that asked for it.
    pub(crate) fn offer(
        &mut self,
        connection: &RustConnection,
        selection: Selection,
        offer: Offer,
        time: Timestamp,
    ) -> Result<(), Error> {
        let atom = self.atom_of(selection);
        let is_empty = offer.formats().next().is_none();
        let owner = if is_empty { NONE } else { self.owner };
        connection.set_selection_owner(owner, atom, time)?;
        // The server refuses when someone took it later than `time`.
        let taken = connection.get_selection_owner(atom)?.reply()?.owner == self.owner;
        if let Some(owned) = self.owned(atom) {
            *owned = (taken && !is_empty).then_some(Owned { offer, since: time });
        }
        Ok(())
    }

    pub(crate) fn lost(&mut self, selection: Atom) {
        if let Some(owned) = self.owned(selection) {
            *owned = None;
        }
    }

    /// Reads a selection. The answer comes from `take_done` with the same token.
    pub(crate) fn read(
        &mut self,
        connection: &RustConnection,
        token: u64,
        selection: Selection,
        want: Want,
        time: Timestamp,
    ) -> Result<(), Error> {
        let selection = self.atom_of(selection);
        self.waiting.push_back(Pending { token, selection, want, drop: None });
        self.start_next(connection, time)
    }

    /// Reads something dropped, like `read`.
    pub(crate) fn read_drop(
        &mut self,
        connection: &RustConnection,
        token: u64,
        selection: Atom,
        (format, atom): (String, Atom),
        time: Timestamp,
    ) -> Result<(), Error> {
        let (want, drop) = (Want::Formats, Some((format, atom, time)));
        self.waiting.push_back(Pending { token, selection, want, drop });
        self.start_next(connection, time)
    }

    fn start_next(&mut self, connection: &RustConnection, time: Timestamp) -> Result<(), Error> {
        if self.reading.is_some() {
            return Ok(());
        }
        let Some(Pending { token, selection, want, drop }) = self.waiting.pop_front() else {
            return Ok(());
        };
        let window = helper(connection, self.root)?;
        let property = self.atoms.PARANOID_UI_DATA;
        let (target, stage, time, patience) = match drop {
            None => (self.atoms.TARGETS, Stage::Formats, time, PATIENCE),
            Some((format, atom, time)) => (atom, Stage::Data(format), time, DROP_PATIENCE),
        };
        connection.convert_selection(window, selection, target, property, time)?;
        let deadline = Instant::now().checked_add(patience).unwrap_or_else(Instant::now);
        self.reading = Some(Read { token, selection, want, window, stage, deadline });
        Ok(())
    }

    /// Ends the current read and starts the next.
    fn finish(&mut self, connection: &RustConnection, got: Got) -> Result<(), Error> {
        if let Some(read) = self.reading.take() {
            connection.destroy_window(read.window)?;
            self.done.push_back((read.token, got));
        }
        self.start_next(connection, CURRENT_TIME)
    }

    pub(crate) fn take_done(&mut self) -> Option<(u64, Got)> {
        self.done.pop_front()
    }

    /// The owner of a selection answered a read.
    pub(crate) fn answered(
        &mut self,
        connection: &RustConnection,
        e: &SelectionNotifyEvent,
    ) -> Result<(), Error> {
        let Some(read) = &self.reading else {
            return Ok(());
        };
        if e.requestor != read.window || e.selection != read.selection {
            return Ok(());
        }
        if e.property == NONE {
            return self.finish(connection, Got::Nothing);
        }
        let window = read.window;
        let Some((kind, bytes)) = self.take_property(connection, window)? else {
            return self.finish(connection, Got::Nothing);
        };
        let Some(read) = &mut self.reading else {
            return Ok(());
        };
        match &mut read.stage {
            Stage::Formats => {
                let atoms: Vec<Atom> =
                    bytes.as_chunks().0.iter().map(|&atom| Atom::from_ne_bytes(atom)).collect();
                self.choose(connection, &atoms, e.time)
            }
            Stage::Data(format) if kind == self.atoms.INCR => {
                // Taking the property off the window told the owner to begin.
                read.stage = Stage::Pieces(std::mem::take(format), Vec::new());
                read.deadline = Instant::now().checked_add(PATIENCE).unwrap_or(read.deadline);
                Ok(())
            }
            Stage::Data(format) => {
                let format = std::mem::take(format);
                self.finish(connection, Got::Data { format, bytes })
            }
            Stage::Pieces(..) => Ok(()),
        }
    }

    /// The formats are known: ask for the best, or report them.
    fn choose(
        &mut self,
        connection: &RustConnection,
        atoms: &[Atom],
        time: Timestamp,
    ) -> Result<(), Error> {
        let Some(want) = self.reading.as_ref().map(|read| read.want.clone()) else {
            return Ok(());
        };
        let wanted = match want {
            Want::Formats => {
                let formats = Self::formats(connection, atoms)?;
                let names = formats.into_iter().map(|(name, _)| name).collect();
                return self.finish(connection, Got::Formats(names));
            }
            Want::FirstOf(wanted) => wanted,
        };
        for format in wanted {
            // Text goes by its old name in some programs.
            let old = (format == TEXT).then_some(OLD_TEXT);
            for name in std::iter::once(format.as_str()).chain(old) {
                let target = self.atom(connection, name)?;
                if atoms.contains(&target)
                    && let Some(read) = &mut self.reading
                {
                    read.stage = Stage::Data(format.clone());
                    let property = self.atoms.PARANOID_UI_DATA;
                    let (window, selection) = (read.window, read.selection);
                    connection.convert_selection(window, selection, target, property, time)?;
                    return Ok(());
                }
            }
        }
        self.finish(connection, Got::Nothing)
    }

    /// The formats among some atoms, and the atom each goes by. The ones that are X's own business are
    /// left out.
    pub(crate) fn formats(
        connection: &RustConnection,
        atoms: &[Atom],
    ) -> Result<Vec<(String, Atom)>, Error> {
        let cookies: Vec<_> = atoms
            .iter()
            .take(MAX_FORMATS)
            .map(|&atom| Ok((atom, connection.get_atom_name(atom)?)))
            .collect::<Result<_, Error>>()?;
        let mut formats: Vec<(String, Atom)> = Vec::new();
        for (atom, cookie) in cookies {
            // An atom that does not exist is the owner's mistake.
            let Ok(reply) = cookie.reply() else {
                continue;
            };
            let name = String::from_utf8_lossy(&reply.name).into_owned();
            let name = if name == OLD_TEXT { TEXT.to_owned() } else { name };
            if name.contains('/') && !formats.iter().any(|(known, _)| *known == name) {
                formats.push((name, atom));
            }
        }
        Ok(formats)
    }

    /// Takes our property off a window of ours: its type and bytes, or nothing if it is not there
    /// or too large.
    fn take_property(
        &self,
        connection: &RustConnection,
        window: u32,
    ) -> Result<Option<(Atom, Vec<u8>)>, Error> {
        let words = u32::try_from(MAX_READ / 4).unwrap_or(u32::MAX);
        let property = self.atoms.PARANOID_UI_DATA;
        let reply = connection.get_property(true, window, property, AtomEnum::ANY, 0, words)?;
        let reply = reply.reply()?;
        let is_whole = reply.type_ != NONE && reply.bytes_after == 0;
        Ok(is_whole.then_some((reply.type_, reply.value)))
    }

    /// A property changed on a window of ours or of a program we are sending to.
    pub(crate) fn property_changed(
        &mut self,
        connection: &RustConnection,
        e: &PropertyNotifyEvent,
    ) -> Result<(), Error> {
        if e.state == Property::DELETE {
            return self.send_more(connection, e.window, e.atom);
        }
        let window = match &self.reading {
            Some(Read { window, stage: Stage::Pieces(..), .. })
                if *window == e.window && e.atom == self.atoms.PARANOID_UI_DATA =>
            {
                *window
            }
            _ => return Ok(()),
        };
        let piece = self.take_property(connection, window)?;
        let Some(Read { stage: Stage::Pieces(format, bytes), deadline, .. }) = &mut self.reading
        else {
            return Ok(());
        };
        match piece {
            Some((_, piece)) if piece.is_empty() => {
                let (format, bytes) = (std::mem::take(format), std::mem::take(bytes));
                self.finish(connection, Got::Data { format, bytes })
            }
            Some((_, piece)) if bytes.len().saturating_add(piece.len()) <= MAX_READ => {
                bytes.extend(piece);
                *deadline = Instant::now().checked_add(PATIENCE).unwrap_or(*deadline);
                Ok(())
            }
            _ => self.finish(connection, Got::Nothing),
        }
    }

    /// Another program wants what we offer.
    pub(crate) fn asked(
        &mut self,
        connection: &RustConnection,
        e: &SelectionRequestEvent,
    ) -> Result<(), Error> {
        // Programs from before ICCCM name no property and mean the target.
        let property = if e.property == NONE { e.target } else { e.property };
        let is_ours = e.owner == self.owner;
        let done = is_ours
            && if e.target == self.atoms.MULTIPLE {
                self.answer_several(connection, e, property)?
            } else {
                self.answer(connection, e.selection, e.requestor, e.target, property)?
            };
        answer(connection, e, if done { property } else { NONE })
    }

    /// Several conversions in one request: pairs of a target and a property, in a property.
    fn answer_several(
        &mut self,
        connection: &RustConnection,
        e: &SelectionRequestEvent,
        list: Atom,
    ) -> Result<bool, Error> {
        let limit = u32::try_from(MAX_FORMATS).unwrap_or(u32::MAX);
        let kind = self.atoms.ATOM_PAIR;
        let reply = connection.get_property(false, e.requestor, list, kind, 0, limit)?.reply();
        // The asking window may be gone already.
        let Some(mut atoms) =
            reply.ok().and_then(|reply| reply.value32().map(Iterator::collect::<Vec<_>>))
        else {
            return Ok(false);
        };
        for pair in atoms.as_chunks_mut::<2>().0 {
            let [target, property] = *pair;
            let is_plain = target != self.atoms.MULTIPLE && property != NONE;
            if !is_plain || !self.answer(connection, e.selection, e.requestor, target, property)? {
                *pair = [target, NONE];
            }
        }
        let replace = PropMode::REPLACE;
        connection.change_property32(replace, e.requestor, list, kind, &atoms)?.ignore_error();
        Ok(true)
    }

    /// Puts one format on another program's window. False when we have no such thing.
    fn answer(
        &mut self,
        connection: &RustConnection,
        selection: Atom,
        window: u32,
        target: Atom,
        property: Atom,
    ) -> Result<bool, Error> {
        let replace = PropMode::REPLACE;
        let Some(Some(Owned { offer, since })) = self.owned(selection) else {
            return Ok(false);
        };
        let since = *since;
        let formats: Vec<String> = offer.formats().map(str::to_owned).collect();
        if target == self.atoms.TIMESTAMP {
            let kind = AtomEnum::INTEGER;
            connection.change_property32(replace, window, property, kind, &[since])?.ignore_error();
            return Ok(true);
        }
        let mut found = None;
        let mut targets = vec![self.atoms.TARGETS, self.atoms.MULTIPLE, self.atoms.TIMESTAMP];
        for format in formats {
            let atom = self.atom(connection, &format)?;
            targets.push(atom);
            let mut is_it = atom == target;
            if format == TEXT {
                let old = self.atom(connection, OLD_TEXT)?;
                targets.push(old);
                is_it |= old == target;
            }
            if is_it {
                found = Some(format);
            }
        }
        if target == self.atoms.TARGETS {
            let kind = AtomEnum::ATOM;
            connection.change_property32(replace, window, property, kind, &targets)?.ignore_error();
            return Ok(true);
        }
        let bytes = found.and_then(|format| match self.owned(selection) {
            Some(Some(Owned { offer, .. })) => offer.make(&format),
            _ => None,
        });
        match bytes {
            Some(bytes) => self.put(connection, window, property, target, bytes),
            None => Ok(false),
        }
    }

    /// Puts bytes on another program's window, in pieces if they are many. False when too much is on
    /// its way already.
    pub(crate) fn put(
        &mut self,
        connection: &RustConnection,
        window: u32,
        property: Atom,
        target: Atom,
        bytes: Vec<u8>,
    ) -> Result<bool, Error> {
        let replace = PropMode::REPLACE;
        let piece = PIECE.min(connection.maximum_request_bytes() / 2);
        if bytes.len() <= piece {
            connection.change_property8(replace, window, property, target, &bytes)?.ignore_error();
            return Ok(true);
        }
        if self.sends.len() >= MAX_SENDS {
            return Ok(false);
        }
        // Each time the other program takes the property off, it wants the next piece.
        let watch = ChangeWindowAttributesAux::new().event_mask(foreign_events());
        connection.change_window_attributes(window, &watch)?.ignore_error();
        let length = u32::try_from(bytes.len()).unwrap_or(u32::MAX);
        let kind = self.atoms.INCR;
        connection.change_property32(replace, window, property, kind, &[length])?.ignore_error();
        let deadline = Instant::now().checked_add(PATIENCE).unwrap_or_else(Instant::now);
        self.sends.push(Send { window, property, kind: target, bytes, sent: 0, deadline });
        Ok(true)
    }

    fn send_more(
        &mut self,
        connection: &RustConnection,
        window: u32,
        property: Atom,
    ) -> Result<(), Error> {
        let is_it = |send: &Send| send.window == window && send.property == property;
        let Some(at) = self.sends.iter().position(is_it) else {
            return Ok(());
        };
        let piece = PIECE.min(connection.maximum_request_bytes() / 2);
        let Some(send) = self.sends.get_mut(at) else {
            return Ok(());
        };
        let rest = send.bytes.get(send.sent..).unwrap_or_default();
        // An empty piece says that it was the last.
        let part = rest.get(..piece).unwrap_or(rest);
        let replace = PropMode::REPLACE;
        connection.change_property8(replace, window, property, send.kind, part)?.ignore_error();
        if part.is_empty() {
            self.sends.swap_remove(at);
        } else {
            send.sent = send.sent.saturating_add(part.len());
            send.deadline = Instant::now().checked_add(PATIENCE).unwrap_or(send.deadline);
        }
        Ok(())
    }

    /// When `give_up` next has something to do.
    pub(crate) fn deadline(&self) -> Option<Instant> {
        let sends = self.sends.iter().map(|send| send.deadline);
        sends.chain(self.reading.as_ref().map(|read| read.deadline)).min()
    }

    /// Ends transfers whose other side has gone quiet.
    pub(crate) fn give_up(&mut self, connection: &RustConnection) -> Result<(), Error> {
        let now = Instant::now();
        self.sends.retain(|send| send.deadline > now);
        if self.reading.as_ref().is_some_and(|read| read.deadline <= now) {
            self.finish(connection, Got::Nothing)?;
        }
        Ok(())
    }
}

/// A window nobody sees, to own a selection or to receive one.
fn helper(connection: &RustConnection, root: u32) -> Result<u32, Error> {
    let window = connection.generate_id()?;
    let look = CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE).override_redirect(1);
    let class = WindowClass::INPUT_ONLY;
    connection.create_window(0, window, root, -1, -1, 1, 1, 0, class, 0, &look)?;
    Ok(window)
}

/// What is to be heard of a window of another program: that it takes a piece of data, and that it is
/// gone. Always both, for asking again replaces what was asked before.
pub(crate) fn foreign_events() -> EventMask {
    EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY
}

/// Tells a program where its data is, or with `NONE` that there is none.
pub(crate) fn answer(
    connection: &RustConnection,
    e: &SelectionRequestEvent,
    property: Atom,
) -> Result<(), Error> {
    let answer = SelectionNotifyEvent {
        response_type: SELECTION_NOTIFY_EVENT,
        sequence: 0,
        time: e.time,
        requestor: e.requestor,
        selection: e.selection,
        target: e.target,
        property,
    };
    connection.send_event(false, e.requestor, EventMask::NO_EVENT, answer)?.ignore_error();
    Ok(())
}
