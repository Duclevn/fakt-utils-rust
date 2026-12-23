//! Finds a text without regard to case, accents kept apart: `é` finds `É`, not `e`.

use crate::buffer::{Buffer, Revision};
use std::ops::Range;

fn lower(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase()
}

/// The end of a match of `what` (lower case) at the start of `text`.
fn match_here(text: &str, what: &str) -> Option<usize> {
    let mut want = what.chars().peekable();
    for (i, c) in text.char_indices() {
        if want.peek().is_none() {
            return Some(i);
        }
        for l in lower(c) {
            if want.next() != Some(l) {
                return None;
            }
        }
    }
    want.peek().is_none().then_some(text.len())
}

/// Every match, in order and apart.
pub fn find_all(text: &str, what: &str) -> Vec<Range<usize>> {
    let what: String = what.chars().flat_map(lower).collect();
    let Some(first) = what.chars().next() else { return vec![] };
    let mut out = vec![];
    let mut from = 0;
    if what.is_ascii() {
        // The same places in both texts, and a search whose time does not depend on what is looked for.
        return text.to_ascii_lowercase().match_indices(&what).map(|(at, m)| at..at + m.len()).collect();
    }
    while let Some(k) = text[from..].find(|c: char| lower(c).next() == Some(first)) {
        let at = from + k;
        match match_here(&text[at..], &what) {
            Some(len) => {
                out.push(at..at + len);
                from = at + len;
            }
            None => from = at + text[at..].chars().next().map_or(1, char::len_utf8),
        }
    }
    out
}

/// What the find bar looks for, and where that is in the text as it stands.
#[derive(Default)]
pub struct Finder {
    what: String,
    matches: Vec<Range<usize>>,
    /// The text `matches` was made from. A revision belongs to one document only.
    revision: Option<Revision>,
}

/// Which match is selected, from 1, and how many there are.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Found {
    pub current: usize,
    pub count: usize,
}

impl Finder {
    /// Looks for `what` from now on; empty to look for nothing.
    pub fn set(&mut self, what: &str) {
        if self.what != what {
            *self = Finder { what: what.to_string(), ..Finder::default() };
        }
    }

    pub fn is_active(&self) -> bool {
        !self.what.is_empty()
    }

    fn update(&mut self, text: &Buffer) {
        if self.revision != Some(text.revision()) {
            self.matches = find_all(text.text(), &self.what);
            self.matches.shrink_to_fit();
            self.revision = Some(text.revision());
        }
    }

    /// The match that is selected now, if one is.
    pub fn found(&mut self, text: &Buffer) -> Found {
        self.update(text);
        let selection = text.selection();
        let i = self.matches.partition_point(|m| m.start < selection.start);
        let current = if self.matches.get(i) == Some(&selection) { i + 1 } else { 0 };
        Found { current, count: self.matches.len() }
    }

    /// Selects the first match at or after the selection's start: what typing in the find bar does.
    pub fn nearest(&mut self, text: &mut Buffer) -> Found {
        self.update(text);
        let start = text.selection().start;
        self.choose(text, |m| m.partition_point(|m| m.start < start))
    }

    /// Selects the next match after the selection, or the one before it; around the ends of the text.
    pub fn step(&mut self, text: &mut Buffer, forward: bool) -> Found {
        self.update(text);
        let selection = text.selection();
        let here = !selection.is_empty() && self.found(text).current > 0;
        self.choose(text, |m| match (forward, here) {
            (true, true) => m.partition_point(|m| m.start <= selection.start),
            (true, false) => m.partition_point(|m| m.start < selection.start),
            (false, _) => m.partition_point(|m| m.start < selection.start) + m.len() - 1,
        })
    }

    fn choose(&self, text: &mut Buffer, which: impl Fn(&[Range<usize>]) -> usize) -> Found {
        if self.matches.is_empty() {
            return Found::default();
        }
        let i = which(&self.matches) % self.matches.len();
        text.select(self.matches[i].clone());
        Found { current: i + 1, count: self.matches.len() }
    }

    /// Replaces the selected match and selects the next; without a selected match it only selects one.
    /// False when the text would get too long.
    pub fn replace(&mut self, text: &mut Buffer, with: &str) -> bool {
        if self.found(text).current > 0 {
            if !text.edit(text.selection(), with, false) {
                return false;
            }
            self.update(text);
        }
        self.nearest(text);
        true
    }

    /// Replaces every match in one undo step and returns how many; `None` when the text would get too long.
    pub fn replace_all(&mut self, text: &mut Buffer, with: &str) -> Option<usize> {
        self.update(text);
        text.replace_each(&self.matches, with).then_some(self.matches.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn case_does_not_matter_accents_do() {
        assert_eq!(find_all("aAbÄä", "a"), [0..1, 1..2]);
        assert_eq!(find_all("aAbÄä", "ä"), [3..5, 5..7]);
        assert_eq!(find_all("Straße ÉTÉ été", "Été"), [8..13, 14..19]);
        assert_eq!(find_all("aaaa", "aa"), [0..2, 2..4]);
        assert_eq!(find_all("abc", ""), []);
        assert_eq!(find_all("ab", "abc"), []);
        assert_eq!(find_all("é", "éa"), []);
        assert_eq!(find_all("été", "é"), [0..2, 3..5]);
    }

    #[test]
    fn steps_go_around_and_replace_keeps_its_place() {
        let mut b = Buffer::new("a1 a2 a3".into(), 1000);
        let mut f = Finder::default();
        f.set("a");
        assert_eq!(f.found(&b), Found { current: 0, count: 3 });
        assert_eq!(f.nearest(&mut b).current, 1);
        assert_eq!(f.step(&mut b, true).current, 2);
        assert_eq!(f.step(&mut b, true).current, 3);
        assert_eq!(f.step(&mut b, true).current, 1);
        assert_eq!(f.step(&mut b, false).current, 3);
        b.set_caret(4, false);
        assert_eq!(f.step(&mut b, true).current, 3);
        b.set_caret(4, false);
        assert_eq!(f.step(&mut b, false).current, 2);
        // A replacement that holds what is looked for is not found again at once.
        assert!(f.replace(&mut b, "aa"));
        assert_eq!((b.text(), b.selection()), ("a1 aa2 a3", 7..8));
        b.set_caret(6, false);
        assert_eq!(f.replace_all(&mut b, "bcd"), Some(4));
        assert_eq!((b.text(), b.caret()), ("bcd1 bcdbcd2 bcd3", 12));
        assert!(b.undo());
        assert_eq!(b.text(), "a1 aa2 a3");
        assert_eq!(f.replace_all(&mut b, &"x".repeat(500)), None);
        assert_eq!(b.text(), "a1 aa2 a3");
        f.set("");
        assert_eq!(f.step(&mut b, true), Found::default());
        assert_eq!(f.replace_all(&mut b, "x"), Some(0));
    }
}
