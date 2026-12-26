//! An icon in the panel's tray, for a program that has no window most of the time.

use std::fmt;
use std::sync::Arc;

use paranoid_ui_base::{Button, Event, Image, Point, Rect, Size};

use crate::menu::Menu;
use crate::theme::Theme;
use crate::ui::Ui;

/// An icon in the panel's tray: `Program::set_tray`.
pub struct Tray<M> {
    pub(crate) title: String,
    pub(crate) icons: Vec<Arc<Image>>,
    pub(crate) shapes: Vec<Arc<Image>>,
    pub(crate) tip: String,
    on_click: Option<M>,
    menu: Menu<M>,
}

impl<M> fmt::Debug for Tray<M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tray").field("title", &self.title).finish_non_exhaustive()
    }
}

impl<M> Tray<M> {
    /// `title` names it for people. It is the tip too, unless `tip` gives another.
    #[must_use]
    pub fn new(title: impl Into<String>, icon: impl Into<Arc<Image>>) -> Self {
        let title = title.into();
        let (tip, icons) = (title.clone(), vec![icon.into()]);
        Self { title, icons, shapes: Vec::new(), tip, on_click: None, menu: Menu::new() }
    }

    /// The same picture in another size. The panel decides how large the icon is, some 16 to 48
    /// pixels: the one that needs the least scaling down is shown, and none is scaled up.
    #[must_use]
    pub fn icon(mut self, icon: impl Into<Arc<Image>>) -> Self {
        self.icons.push(icon.into());
        self
    }

    /// The picture as a shape in one colour, as symbolic icons are, in one or more sizes. Only its opacity counts: the
    /// panel says which colour its icons have, and it changes with the panel's. A panel that names none, or
    /// nonsense, gets the pictures in their own colours.
    #[must_use]
    pub fn symbolic(mut self, shape: impl Into<Arc<Image>>) -> Self {
        self.shapes.push(shape.into());
        self
    }

    /// What shows when the pointer rests on it.
    #[must_use]
    pub fn tip(mut self, tip: impl Into<String>) -> Self {
        self.tip = tip.into();
        self
    }

    /// The message at a click with the left button. Without one, that opens the menu too.
    #[must_use]
    pub fn on_click(mut self, message: M) -> Self {
        self.on_click = Some(message);
        self
    }

    /// What the right button opens. To change it, set the tray again.
    #[must_use]
    pub fn menu(mut self, menu: Menu<M>) -> Self {
        self.menu = menu;
        self
    }
}

/// What the window system needs to know of a tray icon.
#[derive(Clone, Debug)]
pub struct TrayPlan {
    pub title: String,
    pub icons: Vec<Arc<Image>>,
    /// The same as shapes for the panel to colour.
    pub shapes: Vec<Arc<Image>>,
}

/// The icon of a program, with the menu and tip that belong to it.
pub(crate) struct Hung<M> {
    pub(crate) tray: Tray<M>,
    /// It has no widgets, but keeps the menu and the tip.
    pub(crate) ui: Ui<M>,
    /// The left button went down on it.
    is_pressed: bool,
}

impl<M: Clone + 'static> Hung<M> {
    pub(crate) fn new(tray: Tray<M>, mut ui: Ui<M>) -> Self {
        // It is all icon, up to its edge.
        let theme = *ui.theme();
        ui.set_theme(Self::theme(theme));
        let mut hung = Self { tray, ui, is_pressed: false };
        hung.label();
        hung
    }

    pub(crate) const fn theme(mut theme: Theme) -> Theme {
        theme.panel_padding = 0;
        theme
    }

    pub(crate) fn change(&mut self, tray: Tray<M>) {
        self.tray = tray;
        self.label();
    }

    fn label(&mut self) {
        let root = self.ui.root();
        // The outermost column is always there.
        match self.ui.set_tip(root, self.tray.tip.clone()) {
            Ok(()) | Err(_) => {}
        }
    }

    pub(crate) fn event(&mut self, event: Event, size: Size) {
        let all = Rect::of(size);
        let had_menu = self.ui.menu.is_some();
        self.ui.event(event);
        if let Event::Pressed(_, button, ..) = event {
            let clicks = button == Button::Left && self.tray.on_click.is_some();
            // The press that closes a menu does nothing else.
            self.is_pressed = clicks && !had_menu;
            if !clicks && !had_menu && matches!(button, Button::Left | Button::Right) {
                self.ui.show_menu(self.tray.menu.clone(), all);
            }
        } else if let Event::Released(at, Button::Left) = event {
            self.release(all, at);
        }
    }

    fn release(&mut self, all: Rect, at: Point) {
        if std::mem::take(&mut self.is_pressed) && all.contains(at) {
            self.ui.messages.extend(self.tray.on_click.clone());
        }
    }

    /// The press did something else, and no click follows.
    pub(crate) const fn let_go(&mut self) {
        self.is_pressed = false;
    }
}
