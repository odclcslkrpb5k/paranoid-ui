//! How much a forme may say and want. Both sides read them here, so that an honest forme never says more than its host takes.

/// Messages to one request, with `Done`.
pub const MESSAGES: usize = 256;
/// Bytes of messages to one request, but for what is copied.
pub const MESSAGE_BYTES: usize = 1 << 20;
/// Files beside the shown one, for each text of it.
pub const FILES: usize = 1000;
/// Images from the network, for the file over all its formes. They are a way out for what is in it.
pub const IMAGES: usize = 100;
/// The bytes of all their addresses.
pub const IMAGE_BYTES: usize = 8 << 10;
/// Fonts, for a process.
pub const FONTS: usize = 32;
/// Everything that is wanted and not answered yet.
pub const UNDER_WAY: usize = 64;
