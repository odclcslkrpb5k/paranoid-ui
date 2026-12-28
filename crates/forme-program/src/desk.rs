//! What a page works with.

use std::collections::BTreeMap;

use paranoid_ui::Ui;
use paranoid_ui_forme::{
    Action, Address, Board, Bytes, List, Place, Problem, Said, Text, What, Where, Whose,
};

/// The most that a page may want from the host for one file, and how much of it at once.
const MOST_WANTS: u32 = 1000;
const MOST_UNDER_WAY: usize = 64;

/// The name of something that was asked of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ask(pub(crate) u32);

/// What there is to say to the host, for one request.
#[derive(Debug, Default)]
pub(crate) struct Notes {
    pub(crate) said: Vec<Said>,
    /// The links that were told last, by whose they are.
    links: BTreeMap<bool, Address<2048>>,
    last_ask: u32,
    pub(crate) under_way: usize,
    pub(crate) has_copied: bool,
    /// There is work left that `Page::work` does.
    pub(crate) has_work: bool,
}

impl Notes {
    pub(crate) fn say(&mut self, said: Said) {
        self.said.push(said);
    }

    pub(crate) fn want(&mut self, what: What) -> Option<Ask> {
        if self.last_ask >= MOST_WANTS || self.under_way >= MOST_UNDER_WAY {
            return None;
        }
        self.last_ask = self.last_ask.saturating_add(1);
        self.under_way = self.under_way.saturating_add(1);
        self.say(Said::Want { ask: self.last_ask, what });
        Some(Ask(self.last_ask))
    }

    fn link(&mut self, is_mouse: bool, address: Address<2048>) {
        let last = self.links.insert(is_mouse, address.clone());
        if last.unwrap_or_default() != address {
            let whose = if is_mouse { Whose::Mouse } else { Whose::Keyboard };
            self.say(Said::Link { whose, address });
        }
    }
}

/// What a page works with: its widgets, and what it can say to the host. What a document makes too long is shortened
/// here, so a page need not think of it.
#[derive(Debug)]
pub struct Desk<'a, M> {
    pub ui: &'a mut Ui<M>,
    pub(crate) notes: &'a mut Notes,
}

impl<M> Desk<'_, M> {
    /// What the file is called, if it says so itself. Empty: its file's name.
    pub fn title(&mut self, title: &str) {
        self.notes.say(Said::Title { text: Text::cut(title) });
    }

    pub fn status(&mut self, status: &str) {
        self.notes.say(Said::Status { text: Text::cut(status) });
    }

    /// Something the user should know, above the page until it is closed. Empty: no longer.
    pub fn notice(&mut self, notice: &str) {
        self.notes.say(Said::Notice { text: Text::cut(notice) });
    }

    /// The file cannot be shown.
    pub fn problem(&mut self, which: Problem) {
        self.notes.say(Said::Problem { which });
    }

    /// All that the user can do now. More than 64 are left out.
    pub fn actions(&mut self, mut actions: Vec<Action>) {
        actions.truncate(64);
        self.notes.say(Said::Actions { actions: List::new(actions).unwrap_or_default() });
    }

    /// Opens a menu at a place of the room, of actions by their numbers.
    pub fn menu(&mut self, place: Place, mut actions: Vec<u32>) {
        actions.truncate(64);
        self.notes.say(Said::Menu { place, actions: List::new(actions).unwrap_or_default() });
    }

    /// Where the user is in the file, for the next time. Say it whenever that changes: the host may end this program
    /// while it is hidden. With `jumped` it is a new step for Back.
    ///
    /// `false`, and nothing is said, if it is longer than 4 KiB.
    pub fn state(&mut self, state: &[u8], jumped: bool) -> bool {
        let state = Bytes::new(state);
        state.map(|state| self.notes.say(Said::State { state, jumped })).is_some()
    }

    /// The link under the mouse, or `None`. Say it at each move over the page: only what is new is passed on. One whose address
    /// is too long is none.
    pub fn link_under_mouse(&mut self, address: Option<&str>) {
        self.notes.link(true, short(address));
    }

    /// The link that the keyboard is on, or `None`.
    pub fn link_at_keyboard(&mut self, address: Option<&str>) {
        self.notes.link(false, short(address));
    }

    /// The user clicked a link, or pressed Enter on it. The host opens it if it is the one that it shows.
    pub fn follow(&mut self, address: &str, place: Where) {
        if let Some(address) = Address::new(address) {
            self.notes.say(Said::Follow { address, place });
        }
    }

    /// Asks for a file beside the shown one, such as an image, by the name as written in it. The answer comes to
    /// `Page::answer`. `None` if the name is too long, or too much was asked for already.
    pub fn want_file(&mut self, name: &str) -> Option<Ask> {
        self.notes.want(What::File(Address::new(name)?))
    }

    /// Asks for an image from the network. The user may say no.
    pub fn want_image(&mut self, address: &str) -> Option<Ask> {
        self.notes.want(What::Image(Address::new(address)?))
    }

    /// Puts something on a clipboard, which the host takes only in answer to something that copies. `false` if it is too
    /// long, or something was copied already in this answer.
    pub fn copy(&mut self, to: Board, text: String) -> bool {
        let text = Address::new(text).filter(|_| !self.notes.has_copied);
        let copied = text.map(|text| self.notes.say(Said::Copy { to, text })).is_some();
        self.notes.has_copied |= copied;
        copied
    }

    /// There is long work to do: `Page::work` is called, in slices, until it says that there is no more.
    pub const fn begin_work(&mut self) {
        self.notes.has_work = true;
    }
}

fn short(address: Option<&str>) -> Address<2048> {
    address.and_then(Address::new).unwrap_or_default()
}
