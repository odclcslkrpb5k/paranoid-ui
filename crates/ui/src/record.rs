//! A button that shows a hotkey and records another: a click, then the keys.
//!
//! While it records, every key is its own, Tab and Escape too. Only the window system can take one away
//! before: what another program has claimed as its hotkey never arrives here.

use std::sync::Arc;
use std::time::Duration;

use paranoid_ui_base::Hotkey;

use crate::icons::ButtonIcon;
use crate::tree::{Id, Node, Raw, UiError};
use crate::ui::Ui;
use crate::widget::{Button, Kind};

/// What the button says while it waits, and without a hotkey.
pub(crate) const PROMPT: &str = "Press the keys";
const NOTHING: &str = "None";

/// A key that is held comes again and again, at the latest after this long. What it began or ended is not
/// to be done again by that.
const HELD: Duration = Duration::from_millis(1000);

type OnHotkey<M> = Arc<dyn Fn(Hotkey) -> M>;

#[derive(Clone)]
pub(crate) struct Recorder<M> {
    now: Option<Hotkey>,
    message: OnHotkey<M>,
    pub(crate) is_on: bool,
}

/// What a window knows of the keys that are recorded.
#[derive(Debug, Default)]
pub(crate) struct Recording {
    /// The button that waits for them.
    by: Option<Raw>,
    /// The last key that went down, and one that is passed over until then while it is held.
    last: Option<Hotkey>,
    held: Option<(Hotkey, Duration)>,
    /// What the key types is nobody's.
    is_deaf: bool,
}

impl<M> Button<M> {
    /// Shows a hotkey. After a click, the next keys pressed are the new one: `message` says which. Escape
    /// alone, another click and anything that takes the keyboard away leave it as it was.
    ///
    /// Any key with a name will do, alone or with others. If one cannot be used, say why and give the old
    /// one to `Ui::set_hotkey`; `Ui::record_hotkey` waits for the next.
    #[must_use]
    pub fn hotkey(now: Option<Hotkey>, message: impl Fn(Hotkey) -> M + 'static) -> Self {
        let recorder = Recorder { now, message: Arc::new(message), is_on: false };
        Self {
            text: label(now),
            message: None,
            closes: false,
            letter: None,
            icon: ButtonIcon::default(),
            is_compact: false,
            recorder: Some(recorder),
        }
    }

    pub(crate) fn is_recording(&self) -> bool {
        self.recorder.as_ref().is_some_and(|recorder| recorder.is_on)
    }
}

fn label(hotkey: Option<Hotkey>) -> String {
    hotkey.map_or_else(|| String::from(NOTHING), Hotkey::label)
}

/// Hotkeys.
impl<M: Clone + 'static> Ui<M> {
    /// The hotkey that a button made with `Button::hotkey` shows.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn hotkey(&self, id: Id<Button<M>>) -> Result<Option<Hotkey>, UiError> {
        Ok(self.get(id)?.recorder.as_ref().and_then(|recorder| recorder.now))
    }

    /// Shows another hotkey, or that there is none. Sends no message.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn set_hotkey(&mut self, id: Id<Button<M>>, to: Option<Hotkey>) -> Result<(), UiError> {
        self.get(id)?;
        self.stop_recording();
        self.write_hotkey(id.raw, |recorder| recorder.now = to);
        Ok(())
    }

    /// Waits for keys as after a click.
    ///
    /// # Errors
    /// When the widget was removed.
    pub fn record_hotkey(&mut self, id: Id<Button<M>>) -> Result<(), UiError> {
        self.get(id)?;
        self.focus(id)?;
        if self.focus == Some(id.raw) {
            self.start_recording(id.raw);
        }
        Ok(())
    }

    /// Changes what a button knows, and has it say so.
    fn write_hotkey(&mut self, raw: Raw, change: impl FnOnce(&mut Recorder<M>)) {
        if let Some(Node { kind: Kind::Button(button), .. }) = self.tree.get_mut(raw)
            && let Some(recorder) = &mut button.recorder
        {
            change(recorder);
            button.text = if recorder.is_on { PROMPT.to_owned() } else { label(recorder.now) };
            self.touch();
            self.redraw(raw);
        }
    }

    /// False if this is no button for a hotkey.
    pub(crate) fn start_recording(&mut self, raw: Raw) -> bool {
        let is_recorder = matches!(
            self.tree.get(raw).map(|node| &node.kind),
            Some(Kind::Button(Button { recorder: Some(_), .. }))
        );
        if is_recorder {
            self.stop_recording();
            self.recording.by = Some(raw);
            self.pass_over_last();
            self.write_hotkey(raw, |recorder| recorder.is_on = true);
        }
        is_recorder
    }

    /// The button that was waiting for keys, and does no more.
    pub(crate) fn stop_recording(&mut self) -> Option<Raw> {
        let raw = self.recording.by.take()?;
        self.write_hotkey(raw, |recorder| recorder.is_on = false);
        Some(raw)
    }

    /// The key that is down has done its work.
    fn pass_over_last(&mut self) {
        let until = self.clock.saturating_add(HELD);
        self.recording.held = self.recording.last.map(|key| (key, until));
    }

    /// A key went down. What it types comes after this.
    pub(crate) fn key_down(&mut self, key: Option<Hotkey>) {
        self.recording.last = key;
        let is_held = |(held, until): (Hotkey, Duration)| Some(held) == key && self.clock <= until;
        if self.recording.held.is_some_and(is_held) {
            self.pass_over_last();
            self.recording.is_deaf = true;
            return;
        }
        self.recording.held = None;
        self.recording.is_deaf = self.recording.by.is_some();
        // Shift alone is not all of it yet.
        let (Some(raw), Some(key)) = (self.recording.by, key) else {
            return;
        };
        self.stop_recording();
        self.pass_over_last();
        if key.is_escape() {
            return;
        }
        self.write_hotkey(raw, |recorder| recorder.now = Some(key));
        if let Some(Node { kind: Kind::Button(button), .. }) = self.tree.get(raw) {
            self.messages.extend(button.recorder.as_ref().map(|recorder| (recorder.message)(key)));
        }
    }

    /// The last key is held. One that was recorded, or that began the recording, still belongs to that.
    pub(crate) const fn key_repeats(&mut self) {
        self.recording.is_deaf |= self.recording.by.is_some() || self.recording.held.is_some();
    }

    /// What was typed belongs to a hotkey.
    pub(crate) const fn is_deaf(&self) -> bool {
        self.recording.is_deaf
    }
}
