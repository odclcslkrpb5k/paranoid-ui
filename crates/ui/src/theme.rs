//! The one look: hard one-pixel bevels, square corners, amber under the pointer's button. These
//! are constants because there is one theme; a theme file would be one more parser to defend.

use paranoid_ui_base::{Color, Edges};

/// The face of windows, buttons and panels.
pub const FACE: Color = Color::rgb(0xc6, 0xb2, 0xa8);
/// The lit edge of a bevel.
pub const LIGHT: Color = Color::rgb(0xe7, 0xde, 0xda);
/// The shaded edge of a bevel.
pub const SHADE: Color = Color::rgb(0x6b, 0x60, 0x5b);
/// Fields to type in, and toggles that are on.
pub const FIELD: Color = Color::rgb(0x68, 0x6f, 0x82);
/// A disabled field.
pub const FIELD_DISABLED: Color = Color::rgb(0x8f, 0x95, 0xa3);
/// What is held down, and the field that has the keyboard.
pub const ACTIVE: Color = Color::rgb(0xfe, 0xcb, 0x00);
/// Text on the face and on amber.
pub const TEXT: Color = Color::rgb(0x00, 0x00, 0x00);
/// Text on a field, and selected text.
pub const TEXT_ON_FIELD: Color = Color::rgb(0xff, 0xff, 0xff);
/// Text of what is disabled, which is also italic.
pub const TEXT_DISABLED: Color = Color::rgb(0x77, 0x70, 0x6c);
/// Behind selected text. The field itself is slate already, so slate would not show.
pub const SELECTION: Color = Color::rgb(0x00, 0x00, 0x00);

/// Lit from the top left: stands out.
pub const RAISED: Edges = Edges { top_left: LIGHT, bottom_right: SHADE };
/// The reverse: pushed in.
pub const SUNKEN: Edges = Edges { top_left: SHADE, bottom_right: LIGHT };

/// The width of a bevel's line.
pub const BEVEL: i32 = 1;
/// Between a control's bevel and its text.
pub const PADDING: i32 = 5;
/// Between a panel's edge and what it holds.
pub const PANEL_PADDING: i32 = 10;
/// Between widgets, unless a container says otherwise.
pub const SPACING: i32 = 6;
/// A check box or radio button's indicator.
pub const INDICATOR: i32 = 13;
/// On each side of a panel's title, as wide as the bevel's gap.
pub const TITLE_GAP: i32 = 4;
/// Where a panel's title starts, from the panel's edge.
pub const TITLE_INDENT: i32 = 8;
