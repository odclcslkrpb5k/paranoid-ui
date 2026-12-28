//! What a page works with.

use std::collections::BTreeMap;

use paranoid_ui::Ui;
use paranoid_ui_forme::{
    Action, Address, Board, Bytes, List, Place, Problem, Said, Text, What, Where, Whose, limits,
};

/// The name of something that was asked of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Ask(pub(crate) u32);

/// A message, and what of which only the last one matters, by a number.
#[derive(Debug)]
struct Note {
    replaces: Option<u8>,
    bytes: Vec<u8>,
}

/// Messages and bytes that are kept free for `Working` and `Done`.
const LAST_MESSAGES: usize = 2;
const LAST_BYTES: usize = 256;

/// What there is to say to the host, for one request. It never becomes more than a host takes: what is over is left
/// out.
#[derive(Debug, Default)]
pub(crate) struct Notes {
    said: Vec<Note>,
    /// Without what is copied.
    bytes: usize,
    /// The links that were told last, by whose they are.
    links: BTreeMap<bool, Address<2048>>,
    /// Goes up for ever, so that a late answer is none to something newer.
    last_ask: u32,
    /// How much was asked for of each: files since the text came, images and fonts ever.
    files: usize,
    images: usize,
    image_bytes: usize,
    fonts: usize,
    pub(crate) under_way: usize,
    pub(crate) has_copied: bool,
    /// There is work left that `Page::work` does.
    pub(crate) has_work: bool,
}

/// Of these only the last one counts.
const fn replaces(said: &Said) -> Option<u8> {
    match said {
        Said::Title { .. } => Some(1),
        Said::Status { .. } => Some(2),
        Said::Notice { .. } => Some(3),
        Said::Problem { .. } => Some(4),
        Said::Actions { .. } => Some(5),
        Said::Menu { .. } => Some(6),
        Said::Pointer { .. } => Some(7),
        Said::State { jumped: false, .. } => Some(8),
        Said::Background { .. } => Some(9),
        Said::Link { whose: Whose::Mouse, .. } => Some(10),
        Said::Link { whose: Whose::Keyboard, .. } => Some(11),
        Said::Follow { .. } => Some(12),
        Said::State { jumped: true, .. }
        | Said::Tip { .. }
        | Said::Copy { .. }
        | Said::Want { .. }
        | Said::Working { .. } => None,
    }
}

impl Notes {
    /// `false` if there is no room for it.
    pub(crate) fn say(&mut self, said: &Said) -> bool {
        let (replaces, bytes) = (replaces(said), said.to_bytes());
        let place =
            self.said.iter().position(|note| replaces.is_some() && note.replaces == replaces);
        if let Some(old) = place.map(|place| self.said.remove(place)) {
            self.bytes = self.bytes.saturating_sub(old.bytes.len());
        }
        let counts = if matches!(said, Said::Copy { .. }) { 0 } else { bytes.len() };
        let all = self.bytes.saturating_add(counts);
        let has_room = self.said.len() < limits::MESSAGES.saturating_sub(LAST_MESSAGES)
            && all <= limits::MESSAGE_BYTES.saturating_sub(LAST_BYTES);
        if has_room {
            self.bytes = all;
            self.said.push(Note { replaces, bytes });
        }
        has_room
    }

    /// All that was said, as messages.
    pub(crate) fn take(&mut self) -> impl Iterator<Item = Vec<u8>> {
        self.bytes = 0;
        std::mem::take(&mut self.said).into_iter().map(|note| note.bytes)
    }

    /// The file has come, or another text of it.
    pub(crate) const fn begin_file(&mut self) {
        self.files = 0;
    }

    pub(crate) fn want(&mut self, what: What) -> Option<Ask> {
        let (count, most) = match &what {
            What::File(_) => (&mut self.files, limits::FILES),
            What::Image(address) => {
                let bytes = self.image_bytes.saturating_add(address.as_str().len());
                if bytes > limits::IMAGE_BYTES {
                    return None;
                }
                self.image_bytes = bytes;
                (&mut self.images, limits::IMAGES)
            }
            What::Font(_) => (&mut self.fonts, limits::FONTS),
        };
        if *count >= most || self.under_way >= limits::UNDER_WAY {
            return None;
        }
        *count = count.saturating_add(1);
        self.last_ask = self.last_ask.saturating_add(1);
        if !self.say(&Said::Want { ask: self.last_ask, what }) {
            return None;
        }
        self.under_way = self.under_way.saturating_add(1);
        Some(Ask(self.last_ask))
    }

    fn link(&mut self, is_mouse: bool, address: Address<2048>) {
        let last = self.links.insert(is_mouse, address.clone());
        if last.unwrap_or_default() != address {
            let whose = if is_mouse { Whose::Mouse } else { Whose::Keyboard };
            self.say(&Said::Link { whose, address });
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
        self.notes.say(&Said::Title { text: Text::cut(title) });
    }

    pub fn status(&mut self, status: &str) {
        self.notes.say(&Said::Status { text: Text::cut(status) });
    }

    /// Something the user should know, above the page until it is closed. Empty: no longer.
    pub fn notice(&mut self, notice: &str) {
        self.notes.say(&Said::Notice { text: Text::cut(notice) });
    }

    /// The file cannot be shown.
    pub fn problem(&mut self, which: Problem) {
        self.notes.say(&Said::Problem { which });
    }

    /// All that the user can do now. More than 64 are left out.
    pub fn actions(&mut self, mut actions: Vec<Action>) {
        actions.truncate(64);
        self.notes.say(&Said::Actions { actions: List::new(actions).unwrap_or_default() });
    }

    /// Opens a menu at a place of the room, of actions by their numbers.
    pub fn menu(&mut self, place: Place, mut actions: Vec<u32>) {
        actions.truncate(64);
        self.notes.say(&Said::Menu { place, actions: List::new(actions).unwrap_or_default() });
    }

    /// Where the user is in the file, for the next time. Say it whenever that changes: the host may end this program
    /// while it is hidden. With `jumped` it is a new step for Back.
    ///
    /// `false`, and nothing is said, if it is longer than 4 KiB.
    pub fn state(&mut self, state: &[u8], jumped: bool) -> bool {
        let state = Bytes::new(state);
        state.is_some_and(|state| self.notes.say(&Said::State { state, jumped }))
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
            self.notes.say(&Said::Follow { address, place });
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
        let copied = text.is_some_and(|text| self.notes.say(&Said::Copy { to, text }));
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

#[cfg(test)]
mod tests {
    use paranoid_ui_forme::{Answers, Done, HEAD, Rectangle, Turn};

    use super::*;

    /// What a host makes of it, which must not be nonsense.
    fn heard(notes: &mut Notes) -> Vec<Said> {
        let mut answers = Answers::new();
        for message in notes.take().chain([Done::default().to_bytes()]) {
            let (head, rest) = message.split_first_chunk::<HEAD>().unwrap();
            let header = answers.header(*head).unwrap();
            if let Turn::Done(said, _) = answers.read(header, rest).unwrap() {
                return said;
            }
        }
        panic!("no end")
    }

    #[test]
    fn a_page_cannot_say_more_than_a_host_takes() {
        let mut notes = Notes::default();
        let status = |text: &str| Said::Status { text: Text::cut(text) };
        for number in 0..1000 {
            assert!(notes.say(&status(&number.to_string())));
        }
        assert_eq!(heard(&mut notes), [status("999")], "only the last one matters");
        // Many small ones, and few that are long.
        for length in [1, 900] {
            let text = Text::cut(&"\u{1f600}".repeat(length));
            let tip = Said::Tip { area: Rectangle::default(), text };
            let fitted = (0..1000).filter(|_| notes.say(&tip)).count();
            assert_eq!(fitted, heard(&mut notes).len());
            assert!((200..255).contains(&fitted), "{fitted}");
        }
        let long = Said::State { state: Bytes::new([1; 4096]).unwrap(), jumped: true };
        let fitted = (0..1000).filter(|_| notes.say(&long)).count();
        assert_eq!(fitted, heard(&mut notes).len());
        // What is copied is counted by itself.
        let copy =
            Said::Copy { to: Board::Clipboard, text: Address::new("x".repeat(8 << 20)).unwrap() };
        assert!(notes.say(&copy) && notes.say(&status("after")));
        assert_eq!(heard(&mut notes).len(), 2);
    }

    #[test]
    fn each_kind_that_is_wanted_has_its_own_end() {
        let mut notes = Notes::default();
        let mut most = |what: fn(usize) -> What| {
            let mut count = 0;
            while notes.want(what(count)).is_some() {
                count = count.saturating_add(1);
                notes.under_way = 0;
                notes.take().for_each(drop);
            }
            count
        };
        let address = |length: usize| Address::new("a".repeat(length)).unwrap_or_default();
        assert_eq!(most(|_| What::Font(Text::cut("a"))), limits::FONTS);
        assert_eq!(most(|_| What::File(Address::default())), limits::FILES);
        assert_eq!(most(|_| What::Image(Address::default())), limits::IMAGES);
        let mut notes = Notes::default();
        let long = (0..1000).filter(|_| notes.want(What::Image(address(500))).is_some()).count();
        assert_eq!(long, limits::IMAGE_BYTES / 500);
        // Only so many at once.
        let mut notes = Notes::default();
        let files =
            (0..1000).filter(|_| notes.want(What::File(Address::default())).is_some()).count();
        assert_eq!(files, limits::UNDER_WAY);
    }
}
