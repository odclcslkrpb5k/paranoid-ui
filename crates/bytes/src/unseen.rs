//! Signs that nobody sees, and those that turn the writing around: `gpj.exe` can look like an image. What a stranger says is shown with a sign
//! in their place.

/// Whether nobody would see this, or what it does to others. Line ends are among them.
#[must_use]
pub const fn is_unseen(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{61c}'
                | '\u{115f}'
                | '\u{1160}'
                | '\u{180e}'
                | '\u{200b}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{3164}'
                | '\u{feff}'
                | '\u{ffa0}'
        )
        || matches!(
            c,
            '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// A text with a sign for each of these, in one line.
#[must_use]
pub fn in_sight(text: &str) -> String {
    text.chars().map(|c| if is_unseen(c) { '\u{fffd}' } else { c }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_nobody_would_see_has_a_sign() {
        assert_eq!(
            in_sight("a\u{202e}gpj.exe\n\u{200b}ä 中"),
            "a\u{fffd}gpj.exe\u{fffd}\u{fffd}ä 中"
        );
    }
}
