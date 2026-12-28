//! What every widget looks like, as one value. A theme is Rust, so a program can carry its own and
//! switch while it runs, and there is no theme file and no parser for one to attack.

use paranoid_ui_base::{Color, Edges};

/// The colours and measures of a look. Start from [`CLASSIC`] and change what differs, so that a
/// theme keeps working when a later version adds a field:
///
/// ```
/// use paranoid_ui::{Color, theme};
///
/// const NIGHT: theme::Theme = {
///     let mut theme = theme::CLASSIC;
///     theme.face = Color::rgb(0x40, 0x40, 0x48);
///     theme.text = Color::rgb(0xff, 0xff, 0xff);
///     theme
/// };
/// ```
///
/// Measures are pixels in a `u8`, or a `u16` for the largest: none can be negative, or large enough to matter to anything but
/// the look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Theme {
    /// The face of windows, buttons and panels.
    pub face: Color,
    /// The lit edge of a bevel.
    pub light: Color,
    /// The shaded edge of a bevel.
    pub shade: Color,
    /// Fields to type in, and toggles that are on.
    pub field: Color,
    /// A disabled field.
    pub field_disabled: Color,
    /// What is held down, and the field that has the keyboard.
    pub active: Color,
    /// Text on the face.
    pub text: Color,
    /// Text on a field, and on toggles that are on.
    pub text_on_field: Color,
    /// Text on what is active.
    pub text_on_active: Color,
    /// Text of what is disabled, which is also italic.
    pub text_disabled: Color,
    /// How much of a disabled picture still shows, out of 255.
    pub disabled_alpha: u8,
    /// Behind selected text.
    pub selection: Color,
    /// Selected text.
    pub text_on_selection: Color,
    /// Behind the items of a list or file view.
    pub view: Color,
    /// An item's text.
    pub text_on_view: Color,
    /// Behind a selected item, while its view has the keyboard.
    pub selected: Color,
    /// Behind a selected item, while something else has the keyboard.
    pub selected_inactive: Color,
    /// A selected item's text, with or without the keyboard.
    pub text_on_selected: Color,
    /// Behind the item that what is being dragged would drop into.
    pub drop_target: Color,
    /// The text of that item.
    pub text_on_drop_target: Color,
    /// Behind a tip.
    pub tip: Color,
    pub text_on_tip: Color,
    /// The part of a scrollbar that its shuttle moves in.
    pub trough: Color,
    /// The lines and bars of a chart, on `view`, in this order.
    pub series: [Color; 6],
    /// The width of a bevel. 0 is a flat design, which was a mistake.
    pub bevel: u8,
    /// Between a control's bevel and its text.
    pub padding: u8,
    /// Between a panel's edge, or the window's, and what is inside.
    pub panel_padding: u8,
    /// Between widgets, unless a container says otherwise.
    pub spacing: u8,
    /// The side of a check box or radio button's indicator.
    pub indicator: u8,
    /// Around each item of a menu.
    pub menu_padding: u8,
    /// The widest a tab gets.
    pub tab_width: u8,
    /// The widest a tip's text gets.
    pub tip_width: u16,
    /// How wide a scrollbar is, and how high a progress bar.
    pub scrollbar: u8,
    /// On each side of a panel's title, between it and the edge it interrupts.
    pub title_gap: u8,
    /// From a panel's corner to the gap before its title.
    pub title_indent: u8,
}

impl Theme {
    /// Calls `f` with each colour and its name, which is the field's; those of `series` have a number behind it.
    fn each_color(&mut self, mut f: impl FnMut(&'static str, &mut Color)) {
        f("face", &mut self.face);
        f("light", &mut self.light);
        f("shade", &mut self.shade);
        f("field", &mut self.field);
        f("field_disabled", &mut self.field_disabled);
        f("active", &mut self.active);
        f("text", &mut self.text);
        f("text_on_field", &mut self.text_on_field);
        f("text_on_active", &mut self.text_on_active);
        f("text_disabled", &mut self.text_disabled);
        f("selection", &mut self.selection);
        f("text_on_selection", &mut self.text_on_selection);
        f("view", &mut self.view);
        f("text_on_view", &mut self.text_on_view);
        f("selected", &mut self.selected);
        f("selected_inactive", &mut self.selected_inactive);
        f("text_on_selected", &mut self.text_on_selected);
        f("drop_target", &mut self.drop_target);
        f("text_on_drop_target", &mut self.text_on_drop_target);
        f("tip", &mut self.tip);
        f("text_on_tip", &mut self.text_on_tip);
        f("trough", &mut self.trough);
        let names = ["series_1", "series_2", "series_3", "series_4", "series_5", "series_6"];
        for (name, color) in names.into_iter().zip(&mut self.series) {
            f(name, color);
        }
    }

    /// All colours with their names, to tell another process of them.
    #[must_use]
    pub fn colors(mut self) -> Vec<(&'static str, Color)> {
        let mut all = Vec::new();
        self.each_color(|name, color| all.push((name, *color)));
        all
    }

    /// Sets the colour of this name, if there is one.
    pub fn set_color(&mut self, name: &str, to: Color) {
        self.each_color(|its, color| {
            if its == name {
                *color = to;
            }
        });
    }

    /// Whether light text belongs on this theme's views, for an application with colours of its own
    /// to choose the set that fits.
    #[must_use]
    pub fn is_dark(&self) -> bool {
        self.view.luma() < 128
    }

    /// Lit from the top left: stands out.
    pub(crate) const fn raised(&self) -> Edges {
        Edges { top_left: self.light, bottom_right: self.shade }
    }

    /// The reverse: pushed in.
    pub(crate) const fn sunken(&self) -> Edges {
        Edges { top_left: self.shade, bottom_right: self.light }
    }
}

/// The official theme: the hard bevels of a late 1990s UNIX workstation, slate fields, and amber
/// under the pointer's button.
pub const CLASSIC: Theme = Theme {
    face: Color::rgb(0xc6, 0xb2, 0xa8),
    light: Color::rgb(0xe7, 0xde, 0xda),
    shade: Color::rgb(0x6b, 0x60, 0x5b),
    field: Color::rgb(0x68, 0x6f, 0x82),
    field_disabled: Color::rgb(0x8f, 0x95, 0xa3),
    active: Color::rgb(0xfe, 0xcb, 0x00),
    text: Color::rgb(0x00, 0x00, 0x00),
    text_on_field: Color::rgb(0xff, 0xff, 0xff),
    text_on_active: Color::rgb(0x00, 0x00, 0x00),
    text_disabled: Color::rgb(0x77, 0x70, 0x6c),
    // Not in the style's description: near the contrast of its disabled text.
    disabled_alpha: 0x60,
    // The field itself is slate already, so slate would not show.
    selection: Color::rgb(0x00, 0x00, 0x00),
    text_on_selection: Color::rgb(0xff, 0xff, 0xff),
    // Slate marks what is selected in lists, so their background is the face and not a field.
    view: Color::rgb(0xc6, 0xb2, 0xa8),
    text_on_view: Color::rgb(0x00, 0x00, 0x00),
    selected: Color::rgb(0x68, 0x6f, 0x82),
    // Not in the style's description: the shade between the face and a bevel's dark edge.
    selected_inactive: Color::rgb(0x99, 0x89, 0x81),
    text_on_selected: Color::rgb(0xff, 0xff, 0xff),
    // Amber, as whatever is about to act is.
    drop_target: Color::rgb(0xfe, 0xcb, 0x00),
    text_on_drop_target: Color::rgb(0x00, 0x00, 0x00),
    // The face, as menus have: the style's description knows no colour for tips.
    tip: Color::rgb(0xc6, 0xb2, 0xa8),
    text_on_tip: Color::rgb(0x00, 0x00, 0x00),
    trough: Color::rgb(0xa8, 0x97, 0x8f),
    // Not in the style's description. Found by a search (2026-12-28): each is dark enough to stand out on `view`, and any two can be told apart, also by
    // those who see no red or no green.
    series: [
        Color::rgb(0x11, 0x66, 0x99),
        Color::rgb(0xbb, 0x11, 0x00),
        Color::rgb(0x11, 0x66, 0x33),
        Color::rgb(0x66, 0x00, 0xbb),
        Color::rgb(0x77, 0x33, 0x66),
        Color::rgb(0x11, 0x22, 0xff),
    ],
    bevel: 1,
    padding: 5,
    panel_padding: 10,
    spacing: 6,
    indicator: 13,
    menu_padding: 4,
    tab_width: 180,
    tip_width: 600,
    scrollbar: 15,
    title_gap: 4,
    title_indent: 8,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_can_be_told_and_set() {
        // As many as there are fields that are one, by what the compiler prints of them.
        let printed = format!("{CLASSIC:?}").matches("Color").count();
        assert_eq!(CLASSIC.colors().len(), printed);
        let mut other = CLASSIC;
        for (number, (name, _)) in (0..).zip(CLASSIC.colors()) {
            other.set_color(name, Color::rgb(number, 1, 2));
        }
        for (number, (_, color)) in (0..).zip(other.colors()) {
            assert_eq!(color, Color::rgb(number, 1, 2), "each has a name of its own");
        }
        other.set_color("no such thing", Color::rgb(0, 0, 0));
        for (name, color) in CLASSIC.colors() {
            other.set_color(name, color);
        }
        assert_eq!(other, CLASSIC);
    }
}
