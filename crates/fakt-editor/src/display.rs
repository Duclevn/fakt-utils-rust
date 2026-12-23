//! A row as it is drawn. Everything shows as it is but tabs, which go to the next tab stop, and control
//! characters, which get a sign of their own. Places in the row and in what is drawn differ only then.

use std::borrow::Cow;

const TAB: usize = 4;
/// What the hidden sign of a control character looks like.
const CONTROL: char = '\u{b7}';

fn plain(row: &str) -> bool {
    !row.contains(|c: char| c.is_control())
}

/// Appends `c`, drawn at column `column`, and returns how many columns it takes.
fn push(out: &mut String, c: char, column: usize) -> usize {
    match c {
        '\t' => {
            let n = TAB - column % TAB;
            out.extend(std::iter::repeat_n(' ', n));
            n
        }
        c => {
            out.push(if c.is_control() { CONTROL } else { c });
            1
        }
    }
}

/// The row as it is drawn.
pub fn shown(row: &str) -> Cow<'_, str> {
    if plain(row) {
        return Cow::Borrowed(row);
    }
    let (mut out, mut column) = (String::with_capacity(row.len() + 16), 0);
    for c in row.chars() {
        column += push(&mut out, c, column);
    }
    Cow::Owned(out)
}

/// The place in what is drawn of a place in the row.
pub fn to_shown(row: &str, at: usize) -> usize {
    // What is drawn of a row's beginning does not depend on the rest of the row.
    shown(&row[..at]).len()
}

/// The place in the row of a place in what is drawn; inside a tab, the nearer side of it.
pub fn from_shown(row: &str, at: usize) -> usize {
    if plain(row) {
        return at.min(row.len());
    }
    let (mut out, mut column) = (String::new(), 0);
    for (i, c) in row.char_indices() {
        let before = out.len();
        column += push(&mut out, c, column);
        if out.len() > at {
            return if (at - before) * 2 > out.len() - before { i + c.len_utf8() } else { i };
        }
    }
    row.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tabs_go_to_the_next_stop_and_places_go_there_and_back() {
        assert_eq!(shown("\ta\té\r"), "    a   é\u{b7}");
        assert!(matches!(shown("a é"), Cow::Borrowed(_)));
        let row = "\ta\té\rb";
        for at in (0..=row.len()).filter(|i| row.is_char_boundary(*i)) {
            assert_eq!(from_shown(row, to_shown(row, at)), at);
        }
        assert_eq!((from_shown("\ta", 1), from_shown("\ta", 3), from_shown("\ta", 99)), (0, 1, 2));
    }
}
