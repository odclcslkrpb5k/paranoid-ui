//! What the user has set for the whole desktop.

/// The desktop's settings that a toolkit follows. `None` for what the desktop does not say.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Desktop {
    /// A font as Pango writes it: `Inclusive Sans Medium 10`.
    pub font: Option<String>,
    /// The name of the theme for widgets, as the desktop's settings give it: `Adwaita-dark`. X11 has no
    /// setting for light or dark, and a name with `dark` in it is all there is to go by.
    pub theme: Option<String>,
    /// The name of the icon theme. It can be a folder's name, and never leads out of the one it is
    /// looked up in.
    pub icon_theme: Option<String>,
    /// Dots per inch, in 1024ths.
    pub dpi: Option<u32>,
    /// Presses this close together, in milliseconds, are a double click.
    pub double_click_time: Option<u32>,
    /// And this close, in pixels.
    pub double_click_distance: Option<u32>,
    /// How far the pointer moves, in pixels, before a press is a drag.
    pub drag_threshold: Option<u32>,
    /// The input method that programs should use, as GTK calls it: `ibus`. Often several, with `:` between them.
    pub input_method: Option<String>,
}
