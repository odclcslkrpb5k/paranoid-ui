//! What has changed since a whole copy was written, in a file beside it that only grows: a title, the copy that it belongs to, and then for each time what is
//! other than the time before. Who changes a letter in a gigabyte has a line written and not the gigabyte.

use std::ops::Range;

use super::Changes;
use crate::FileVersion;

/// The first line. Another number would be another form.
const TITLE: &str = "Changes of an unsaved text, form 1";

/// What the file starts with.
pub(super) fn head(id: &str) -> String {
    format!("{TITLE}\ncopy: {id}\n\n")
}

/// Which bytes these are, and that they are the ones after so many others of this copy.
fn version(id: &str, number: usize, body: &[u8]) -> FileVersion {
    let mut all = FileVersion::of(id.as_bytes());
    all.add(format!(" {number} ").as_bytes());
    all.add(body);
    all
}

/// All that changed at once, as it is in the file. `length` is that of the text afterwards.
pub(super) fn record(id: &str, number: usize, changes: &Changes, length: u64) -> Vec<u8> {
    let mut body = format!("{length}\n").into_bytes();
    for (bytes, text) in changes {
        body.extend(format!("{} {} {}\n", bytes.start, bytes.end, text.len()).bytes());
        body.extend(text.bytes());
        body.push(b'\n');
    }
    let version = version(id, number, &body);
    [format!("{:016x} {}\n", version.hash, body.len()).as_bytes(), &body].concat()
}

/// How long a text is after changes, or `None` if they are not in its order, or not of it.
pub(super) fn length_after(length: u64, changes: &Changes) -> Option<u64> {
    let (mut after, mut last) = (length, 0);
    for (bytes, text) in changes {
        if bytes.start < last || bytes.end < bytes.start {
            return None;
        }
        last = bytes.end;
        let gone = u64::try_from(bytes.len()).ok()?;
        after = after.checked_sub(gone)?.checked_add(u64::try_from(text.len()).ok()?)?;
    }
    (u64::try_from(last).ok()? <= length).then_some(after)
}

/// Some bytes in a row of the text as it is after some changes: of the whole copy, or of the file of the changes.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Span {
    is_new: bool,
    bytes: Range<usize>,
}

fn length(spans: &[Span]) -> usize {
    spans.iter().map(|span| span.bytes.len()).fold(0, usize::saturating_add)
}

/// Takes the first line off, which ends with `\n`.
fn line<'a>(rest: &mut &'a [u8]) -> Option<&'a str> {
    let end = rest.iter().position(|byte| *byte == b'\n')?;
    let (line, after) = rest.split_at_checked(end)?;
    *rest = after.get(1..)?;
    str::from_utf8(line).ok()
}

fn numbers<const N: usize>(line: &str) -> Option<[usize; N]> {
    let mut all = [0; N];
    let mut words = line.split(' ');
    for number in &mut all {
        *number = words.next()?.parse().ok()?;
    }
    words.next().is_none().then_some(all)
}

/// Puts what changed at once into the text that `spans` say. `None` if it cannot be of this text.
fn apply(spans: &[Span], mut body: &[u8], all: usize) -> Option<Vec<Span>> {
    let [after] = numbers(line(&mut body)?)?;
    let (mut new, mut old) = (Vec::with_capacity(spans.len()), spans.iter().cloned());
    // Of the text before: how far it is gone through, and what is left of the span there.
    let (mut at, mut left) = (0_usize, old.next());
    // Goes on to a byte, and keeps what is passed, or not.
    let mut pass = |to: usize, new: &mut Vec<Span>, keeps: bool| {
        while at < to {
            let span = left.take()?;
            let some = span.bytes.len().min(to.checked_sub(at)?);
            let middle = span.bytes.start.checked_add(some)?;
            if keeps && some > 0 {
                new.push(Span { is_new: span.is_new, bytes: span.bytes.start..middle });
            }
            at = at.checked_add(some)?;
            left = if middle < span.bytes.end {
                Some(Span { is_new: span.is_new, bytes: middle..span.bytes.end })
            } else {
                old.next()
            };
        }
        (at == to).then_some(())
    };
    while !body.is_empty() {
        let [start, end, length] = numbers(line(&mut body)?)?;
        pass(start, &mut new, true)?;
        pass(end, &mut new, false)?;
        // Where it is in the file.
        let from = all.checked_sub(body.len())?;
        body = body.get(length..)?.strip_prefix(b"\n")?;
        if length > 0 {
            new.push(Span { is_new: true, bytes: from..from.checked_add(length)? });
        }
    }
    pass(length(spans), &mut new, true)?;
    (length(&new) == after).then_some(new)
}

/// The text with all that was changed since, given the copy with this name and the file of its changes. What was cut short when the program stopped, at the end of the file, is left
/// out. `None` if there is something whole that cannot be right.
pub(super) fn applied(whole: String, id: &str, file: &[u8]) -> Option<String> {
    // Else those of the copy before this one, or not even the first lines are there.
    let Some(mut rest) = file.strip_prefix(head(id).as_bytes()) else { return Some(whole) };
    let mut spans = vec![Span { is_new: false, bytes: 0..whole.len() }];
    let mut number = 0_usize;
    while let Some((body, after)) = next(rest, id, number) {
        // As if there were nothing after it, so that places in it can be told from its end.
        spans = apply(&spans, body, file.len().checked_sub(after.len())?)?;
        rest = after;
        number = number.checked_add(1)?;
    }
    if number == 0 {
        return Some(whole);
    }
    let mut text = Vec::new();
    text.try_reserve_exact(length(&spans)).ok()?;
    for Span { is_new, bytes } in spans {
        let from = if is_new { file } else { whole.as_bytes() };
        text.extend_from_slice(from.get(bytes)?);
    }
    String::from_utf8(text).ok()
}

/// What changed at once, if it is whole, and what is after it.
fn next<'a>(mut rest: &'a [u8], id: &str, number: usize) -> Option<(&'a [u8], &'a [u8])> {
    let (hash, length) = line(&mut rest)?.split_once(' ')?;
    let (body, after) = rest.split_at_checked(length.parse().ok()?)?;
    let is_whole = version(id, number, body).hash == u64::from_str_radix(hash, 16).ok()?;
    is_whole.then_some((body, after))
}

/// Any bytes as what changed at once, as if they were whole: how long the text is then.
#[cfg(test)]
pub(super) fn tried(text: &str, body: &[u8]) -> Option<usize> {
    apply(&[Span { is_new: false, bytes: 0..text.len() }], body, body.len()).map(|all| length(&all))
}
