//! Cells as spreadsheets give them to each other: text with tabs between the columns, and a table in HTML.

/// The most cells that are copied or pasted at once, and the longest text for them, in bytes.
pub(super) const MOST_CELLS: usize = 1_000_000;
pub(super) const MOST_BYTES: usize = 64 << 20;

/// Rows of cells, each with its columns.
pub(super) type Texts = Vec<Vec<String>>;

/// Text with tabs. What has a tab, a line end or a quotation mark at its start is quoted, as Excel and `LibreOffice` do.
pub(super) fn to_text(rows: &[Vec<String>]) -> String {
    let mut all = String::new();
    for row in rows {
        for (at, text) in row.iter().enumerate() {
            if at > 0 {
                all.push('\t');
            }
            if text.starts_with('"') || text.contains(['\t', '\n', '\r']) {
                all.push('"');
                all.push_str(&text.replace('"', "\"\""));
                all.push('"');
            } else {
                all.push_str(text);
            }
        }
        // One text alone is no table: it may go into a line of something else.
        if rows.len() > 1 {
            all.push('\n');
        }
    }
    all
}

pub(super) fn to_html(rows: &[Vec<String>]) -> String {
    let mut all = String::from("<meta charset=\"utf-8\"><table>");
    for row in rows {
        all.push_str("<tr>");
        for text in row {
            all.push_str("<td>");
            for c in text.chars() {
                match c {
                    '&' => all.push_str("&amp;"),
                    '<' => all.push_str("&lt;"),
                    '>' => all.push_str("&gt;"),
                    '\n' => all.push_str("<br>"),
                    c => all.push(c),
                }
            }
            all.push_str("</td>");
        }
        all.push_str("</tr>");
    }
    all.push_str("</table>");
    all
}

/// Reads text with tabs, which may be a stranger's. None if it is too much. Rows may have different lengths, and nothing that is
/// not seen comes in unseen.
pub(super) fn from_text(text: &str) -> Option<Texts> {
    if text.len() > MOST_BYTES {
        return None;
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    // The last line end ends the last row, and begins no other.
    let mut rest = text.strip_suffix('\n').unwrap_or(&text);
    let (mut rows, mut row, mut count) = (Vec::new(), Vec::new(), 0_usize);
    loop {
        count = count.saturating_add(1);
        if count > MOST_CELLS {
            return None;
        }
        let (cell, after) = quoted(rest).unwrap_or_else(|| {
            let end = rest.find(['\t', '\n']).unwrap_or(rest.len());
            let (cell, after) = rest.split_at_checked(end).unwrap_or((rest, ""));
            (cell.to_owned(), after)
        });
        row.push(cell.chars().filter(|&c| !c.is_control() || matches!(c, '\n' | '\t')).collect());
        let mut chars = after.chars();
        match chars.next() {
            Some('\t') => {}
            Some(_) => rows.push(std::mem::take(&mut row)),
            None => {
                rows.push(row);
                return Some(rows);
            }
        }
        rest = chars.as_str();
    }
}

/// A quoted cell and what is after it: a tab, a line end or nothing. None if it is not that, and only begins with such a mark.
fn quoted(text: &str) -> Option<(String, &str)> {
    let mut rest = text.strip_prefix('"')?;
    let mut cell = String::new();
    loop {
        let (part, after) = rest.split_once('"')?;
        cell.push_str(part);
        if let Some(more) = after.strip_prefix('"') {
            cell.push('"');
            rest = more;
            continue;
        }
        return (after.is_empty() || after.starts_with(['\t', '\n'])).then_some((cell, after));
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn rows(all: &[&[&str]]) -> Texts {
        all.iter().map(|row| row.iter().map(|&text| text.to_owned()).collect()).collect()
    }

    #[test]
    fn text_is_as_other_spreadsheets_write_it() {
        let cells = rows(&[&["a", "b\tc", "\"d\" e"], &["", "two\nlines", "5\" pipe"]]);
        let text = "a\t\"b\tc\"\t\"\"\"d\"\" e\"\n\t\"two\nlines\"\t5\" pipe\n";
        assert_eq!(to_text(&cells), text);
        assert_eq!(from_text(text), Some(cells.clone()));
        assert_eq!(from_text(&text.replace('\n', "\r\n")), Some(cells));
        assert_eq!(to_text(&rows(&[&["one"]])), "one");
        let html = "<meta charset=\"utf-8\"><table><tr><td>a&amp;b &lt;i&gt;<br>c</td><td>\"</td></tr></table>";
        assert_eq!(to_html(&rows(&[&["a&b <i>\nc", "\""]])), html);
    }

    #[test]
    fn what_a_stranger_gives_is_taken_for_text() {
        assert_eq!(from_text(""), Some(rows(&[&[""]])));
        assert_eq!(from_text("a\n\nb\tc"), Some(rows(&[&["a"], &[""], &["b", "c"]])));
        // Marks that never end, or end before the cell does.
        assert_eq!(from_text("\"a\tb"), Some(rows(&[&["\"a", "b"]])));
        assert_eq!(from_text("\"a\"b\tc"), Some(rows(&[&["\"a\"b", "c"]])));
        assert_eq!(from_text("a\u{1b}[31m\0b"), Some(rows(&[&["a[31mb"]])));
        assert!(from_text(&"\t".repeat(MOST_CELLS - 1)).is_some());
        assert_eq!(from_text(&"\t".repeat(MOST_CELLS)), None);
        // Every one of them looks for its end.
        let start = std::time::Instant::now();
        assert!(from_text(&"\"a\t".repeat(200_000)).is_some());
        assert!(start.elapsed() < std::time::Duration::from_secs(20), "{:?}", start.elapsed());
    }

    proptest! {
        #[test]
        fn what_is_copied_is_pasted_as_it_was(
            (cells, _) in (1..5_usize).prop_flat_map(|columns| {
                let row = prop::collection::vec("[ab \"\t\n\u{e9}]{0,5}", columns);
                (prop::collection::vec(row, 1..5), Just(columns))
            }),
        ) {
            prop_assert_eq!(from_text(&to_text(&cells)), Some(cells));
        }

        #[test]
        fn any_text_is_read(text in "([ab\"\t\n\r]|.){0,40}") {
            let rows = from_text(&text).unwrap();
            prop_assert!(!rows.is_empty() && rows.iter().all(|row| !row.is_empty()));
        }
    }
}
