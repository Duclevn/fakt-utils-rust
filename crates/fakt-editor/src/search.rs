//! Finds a text without regard to case, accents kept apart: `é` finds `É`, not `e`.

use crate::buffer::{Buffer, Revision};
use std::ops::Range;

fn lower(c: char) -> impl Iterator<Item = char> {
    c.to_lowercase()
}

/// Every match, in order and apart. The time does not depend on what is looked for (Knuth, Morris and Pratt).
pub fn find_all(text: &str, what: &str) -> Vec<Range<usize>> {
    let what: Vec<char> = what.chars().flat_map(lower).collect();
    if what.is_empty() {
        return vec![];
    }
    if what.iter().all(char::is_ascii) {
        // The same places in both texts.
        let what: String = what.into_iter().collect();
        return text.to_ascii_lowercase().match_indices(&what).map(|(at, m)| at..at + m.len()).collect();
    }
    // How much of the start of `what` its first letters up to each one end with.
    let mut shorter = vec![0; what.len()];
    for i in 1..what.len() {
        let mut n = shorter[i - 1];
        while n > 0 && what[i] != what[n] {
            n = shorter[n - 1];
        }
        shorter[i] = n + usize::from(what[i] == what[n]);
    }
    let mut out = vec![];
    // How many letters fit so far, and where each of the last ones stands: nothing inside a letter that is more
    // than one in lower case, because no match begins there.
    let (mut fit, mut letters, mut starts) = (0, 0, vec![None; what.len()]);
    for (at, c) in text.char_indices() {
        for (i, l) in lower(c).enumerate() {
            starts[letters % what.len()] = (i == 0).then_some(at);
            letters += 1;
            while fit > 0 && l != what[fit] {
                fit = shorter[fit - 1];
            }
            fit += usize::from(l == what[fit]);
            if fit == what.len() {
                // The oldest of the kept ones is the first of the match, which ends with a whole letter.
                fit = match starts[letters % what.len()] {
                    Some(start) if i + 1 == lower(c).count() => {
                        out.push(start..at + c.len_utf8());
                        0
                    }
                    _ => shorter[fit - 1],
                };
            }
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
        // "İ" is two letters in lower case: a match has all of it or nothing.
        assert_eq!(find_all("aİb", "İ"), [1..3]);
        assert_eq!(find_all("aİb", "\u{307}b"), []);
        assert_eq!(find_all("xéxéxéy", "éxéy"), [4..10]);
    }

    /// Every place, looked at one by one.
    fn find_slowly(text: &str, what: &str) -> Vec<Range<usize>> {
        let what: String = what.chars().flat_map(lower).collect();
        let (mut out, mut from) = (vec![], 0);
        for (at, _) in text.char_indices() {
            let ends = text[at..].char_indices().map(|(i, c)| at + i + c.len_utf8());
            if at >= from
                && let Some(end) = ends.take(what.len()).find(|end| text[at..*end].chars().flat_map(lower).eq(what.chars()))
            {
                out.push(at..end);
                from = end;
            }
        }
        out
    }

    #[test]
    fn finds_what_looking_at_every_place_finds() {
        let mut seed = 11u64;
        let mut random = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let letters = ["a", "é", "É", "İ", "i", "\u{307}", "漢"];
        for _ in 0..4000 {
            let mut some = |n: usize| (0..random(n)).map(|_| letters[random(letters.len())]).collect::<String>();
            let (text, what) = (some(30), some(5));
            assert_eq!(find_all(&text, &what), if what.is_empty() { vec![] } else { find_slowly(&text, &what) }, "{what:?} in {text:?}");
        }
    }

    #[test]
    fn a_long_text_that_almost_fits_takes_no_longer() {
        let (text, what) = ("A".repeat(4 << 20), "A".repeat(4096) + "é");
        let started = std::time::Instant::now();
        assert_eq!(find_all(&text, &what), []);
        // Letter by letter at every place it takes minutes.
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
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
