//! The text of the editor: one string, where its display rows start, undo, selection, folds and marks.
//!
//! The string is the document's own text, `\r\n` included, so a text that was not edited is written
//! back as it was read. A row is a line without its end, or a piece of a very long line.

use crate::xml::{self, State};
use std::ops::Range;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use unicode_segmentation::{GraphemeCursor, UnicodeSegmentation};

/// A longer line is shown in pieces: an invoice without line breaks is one line of megabytes.
pub const MAX_ROW: usize = 1000;
/// The oldest undo steps go when all of them together hold more text than this.
const UNDO_BYTES: usize = 32 << 20;
/// Typing goes on in the same undo step until it pauses this long.
const TYPING_PAUSE: Duration = Duration::from_secs(1);

/// One state of one text. Undo and redo bring back the state's own number; no two different texts ever
/// share one, in this document or another, so a result made for a revision fits only that text.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct Revision(u64);

impl Revision {
    fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        Revision(LAST.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// How the lines of a text end; new lines take the text's own.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LineEnd {
    Lf,
    CrLf,
}

impl LineEnd {
    pub fn as_str(self) -> &'static str {
        match self {
            LineEnd::Lf => "\n",
            LineEnd::CrLf => "\r\n",
        }
    }

    /// What most lines of `text` end with.
    fn of(text: &str) -> Self {
        let crlf = text.matches("\r\n").count();
        if crlf * 2 > text.matches('\n').count() { LineEnd::CrLf } else { LineEnd::Lf }
    }

    /// `text` with every line end written this way.
    pub fn apply(self, text: &str) -> String {
        let unix = text.replace("\r\n", "\n").replace('\r', "\n");
        if self == LineEnd::Lf { unix } else { unix.replace('\n', "\r\n") }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Warning,
    Error,
}

/// A finding's place in the text. It moves with the edits around it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Mark {
    pub range: Range<usize>,
    pub level: Level,
    /// The caller's own number for it.
    pub id: usize,
}

struct Edit {
    at: usize,
    old: String,
    new: String,
    before: (usize, usize),
    after: (usize, usize),
    revision_before: Revision,
    revision_after: Revision,
    /// For Replace all: what really changed between the first match and the last.
    pieces: Option<Box<Pieces>>,
}

impl Edit {
    fn size(&self) -> usize {
        let pieces = self.pieces.as_ref().map_or(0, |p| (p.old.len() + p.new.len()) * size_of::<Range<usize>>());
        self.old.len() + self.new.len() + pieces
    }
}

/// The same pieces before and after a change, ascending and apart.
struct Pieces {
    old: Vec<Range<usize>>,
    new: Vec<Range<usize>>,
}

/// Where a place goes when the pieces `from` become `to`; one inside a piece goes to its end.
fn moved(at: usize, from: &[Range<usize>], to: &[Range<usize>]) -> usize {
    match from.partition_point(|r| r.start < at) {
        0 => at,
        i if at <= from[i - 1].end => to[i - 1].end,
        i => at - from[i - 1].end + to[i - 1].end,
    }
}

fn moved_marks(mut marks: Vec<Mark>, from: &[Range<usize>], to: &[Range<usize>]) -> Vec<Mark> {
    for m in &mut marks {
        m.range = moved(m.range.start, from, to)..moved(m.range.end, from, to);
    }
    marks
}

pub struct Buffer {
    text: String,
    /// Where each row starts.
    rows: Vec<u32>,
    /// What the colours of each row start from.
    states: Vec<State>,
    /// The rows that go on with a line begun before them, ascending.
    pieces: Vec<u32>,
    /// The end of the selection that stays, and the one that moves.
    anchor: usize,
    caret: usize,
    undo: Vec<Edit>,
    undo_bytes: usize,
    redo: Vec<Edit>,
    /// Set while the last undo step still takes in what is typed next.
    typing: Option<Instant>,
    /// Hidden rows, from the row after a start tag up to its end tag's row. Ascending and apart.
    folds: Vec<Range<usize>>,
    /// Ascending by start.
    marks: Vec<Mark>,
    revision: Revision,
    line_end: LineEnd,
    limit: usize,
}

/// Where the rows of `text[range]` start; the range starts a row and ends at a line's or the text's end.
fn split(text: &str, range: Range<usize>, out: &mut Vec<u32>) {
    let whole = |i: usize| text.is_char_boundary(i) && GraphemeCursor::new(i, text.len(), true).is_boundary(text, 0).unwrap_or(true);
    let mut at = range.start;
    while at < range.end {
        let end = text[at..range.end].find('\n').map_or(range.end, |k| at + k + 1);
        while end - at > MAX_ROW {
            out.push(at as u32);
            // The last two pieces share evenly: a piece with room takes the next letters without a new split.
            let size = MAX_ROW.min((end - at) / 2);
            let mut most = at + size;
            while !text.is_char_boundary(most) {
                most -= 1;
            }
            // Between two tags when there is a place for it.
            let mut cut = most;
            if let Some(k) = text[at..most].rfind('>')
                && k > size / 2
            {
                cut = at + k + 1;
            }
            // Never between a letter and its accent, `\r` and `\n`, or the characters of a mark like `-->`.
            while cut > at && !(whole(cut) && !xml::cuts_token(text.as_bytes(), cut)) {
                cut -= 1;
            }
            at = if cut > at { cut } else { most };
        }
        out.push(at as u32);
        at = end;
    }
}

impl Buffer {
    /// `limit`: no edit makes the text longer than this many bytes.
    pub fn new(text: String, limit: usize) -> Self {
        assert!(text.len() < u32::MAX as usize);
        let mut b = Buffer {
            rows: vec![],
            states: vec![],
            pieces: vec![],
            line_end: LineEnd::of(&text),
            text,
            anchor: 0,
            caret: 0,
            undo: vec![],
            undo_bytes: 0,
            redo: vec![],
            typing: None,
            folds: vec![],
            marks: vec![],
            revision: Revision::next(),
            limit,
        };
        split(&b.text, 0..b.text.len(), &mut b.rows);
        if b.text.is_empty() || b.text.ends_with('\n') {
            b.rows.push(b.text.len() as u32);
        }
        b.rows.shrink_to_fit();
        b.pieces = (0..b.rows.len()).filter(|r| !b.starts_line(*r)).map(|r| r as u32).collect();
        b.states = Vec::with_capacity(b.rows.len());
        let mut state = State::Text;
        for r in 0..b.rows.len() {
            b.states.push(state);
            state = b.state_after(r);
        }
        b
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn revision(&self) -> Revision {
        self.revision
    }
    pub fn line_end(&self) -> LineEnd {
        self.line_end
    }
    pub fn caret(&self) -> usize {
        self.caret
    }
    pub fn anchor(&self) -> usize {
        self.anchor
    }
    pub fn selection(&self) -> Range<usize> {
        self.anchor.min(self.caret)..self.anchor.max(self.caret)
    }
    pub fn selected(&self) -> &str {
        &self.text[self.selection()]
    }

    // Rows and lines.

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }
    pub fn row_start(&self, r: usize) -> usize {
        self.rows[r] as usize
    }
    fn next_row_start(&self, r: usize) -> usize {
        self.rows.get(r + 1).map_or(self.text.len(), |e| *e as usize)
    }
    /// The row's text in the document, without its line end.
    pub fn row_range(&self, r: usize) -> Range<usize> {
        let (start, end) = (self.row_start(r), self.next_row_start(r));
        let row = &self.text[start..end];
        let row = row.strip_suffix("\r\n").or_else(|| row.strip_suffix('\n')).unwrap_or(row);
        start..start + row.len()
    }
    pub fn row(&self, r: usize) -> &str {
        &self.text[self.row_range(r)]
    }
    pub fn row_at(&self, at: usize) -> usize {
        self.rows.partition_point(|s| *s as usize <= at) - 1
    }
    pub fn state(&self, r: usize) -> State {
        self.states[r]
    }
    fn state_after(&self, r: usize) -> State {
        let end = xml::lex(self.states[r], self.row(r), |_, _, _| {});
        if self.text[..self.next_row_start(r)].ends_with('\n') { xml::line_break(end) } else { end }
    }
    /// Whether row `r` starts a line, not only another piece of one.
    pub fn starts_line(&self, r: usize) -> bool {
        r == 0 || self.text.as_bytes()[self.row_start(r) - 1] == b'\n'
    }
    /// The line a row belongs to, from 1. Only a text with very long lines has more rows than lines.
    pub fn line_of_row(&self, r: usize) -> usize {
        r + 1 - self.pieces.partition_point(|p| *p as usize <= r)
    }
    pub fn line_count(&self) -> usize {
        self.line_of_row(self.rows.len() - 1)
    }
    /// The first row of line `n`, from 1; the last line's when there are fewer.
    pub fn row_of_line(&self, n: usize) -> usize {
        let (mut a, mut z) = (0, self.rows.len());
        while a < z {
            let m = (a + z) / 2;
            if self.line_of_row(m) < n { a = m + 1 } else { z = m }
        }
        let mut r = a.min(self.rows.len() - 1);
        while !self.starts_line(r) {
            r -= 1;
        }
        r
    }
    /// The line and the column of a place, from 1, as other programs count them.
    pub fn line_column(&self, at: usize) -> (usize, usize) {
        let r = self.row_at(at);
        let line = self.line_of_row(r);
        let start = self.row_start(self.row_of_line(line));
        (line, self.text[start..at].chars().count() + 1)
    }

    // Edits.

    /// Replaces a range and brings rows, colours, folds and marks up to date.
    fn splice(&mut self, range: Range<usize>, new: &str) {
        let (mut r0, mut r1) = (self.row_at(range.start), self.row_at(range.end));
        // What starts a piece can belong to the end of the piece before: an accent, or the `\n` of `\r\n`.
        if range.start == self.row_start(r0) && !self.starts_line(r0) {
            r0 -= 1;
        }
        // A piece that got short takes in the next piece of its line.
        let left = self.next_row_start(r1) - self.row_start(r0) + new.len() - range.len();
        if left < MAX_ROW / 4 && r1 + 1 < self.rows.len() && !self.starts_line(r1 + 1) {
            r1 += 1;
        }
        let (from, old_end, last) = (self.row_start(r0), self.next_row_start(r1), r1 + 1 == self.rows.len());
        let shift = |x: usize| x + new.len() - range.len();
        for m in &mut self.marks {
            // Text put right before a marked element is not part of it.
            let start = if m.range.start >= range.end { shift(m.range.start) } else { m.range.start.min(range.start) };
            let end = if m.range.end >= range.end && m.range.end > range.start { shift(m.range.end) } else { m.range.end.min(range.start) };
            m.range = start..end.max(start);
        }
        self.text.replace_range(range.clone(), new);
        let mut fresh = vec![];
        split(&self.text, from..shift(old_end), &mut fresh);
        // The text after the last line end is a row even when it is empty.
        if last && (self.text.is_empty() || self.text.ends_with('\n')) {
            fresh.push(self.text.len() as u32);
        }
        for s in &mut self.rows[r1 + 1..] {
            *s = shift(*s as usize) as u32;
        }
        let made = fresh.len();
        let moved = |r: usize| r + made - (r1 + 1 - r0);
        self.rows.splice(r0..=r1, fresh);
        self.states.splice(r0..=r1, std::iter::repeat_n(State::Text, made));

        let mut state = if r0 == 0 { State::Text } else { self.state_after(r0 - 1) };
        // The rows before this one can have other tags than they had: a comment can start above them.
        let mut changed_to = r0 + made;
        for r in r0..self.rows.len() {
            if r >= r0 + made && self.states[r] == state {
                break;
            }
            changed_to = r + 1;
            self.states[r] = state;
            state = self.state_after(r);
        }

        let a = self.pieces.partition_point(|p| (*p as usize) < r0);
        let z = self.pieces.partition_point(|p| *p as usize <= r1);
        for p in &mut self.pieces[z..] {
            *p = moved(*p as usize) as u32;
        }
        let pieces: Vec<u32> = (r0..r0 + made).filter(|r| !self.starts_line(*r)).map(|r| r as u32).collect();
        self.pieces.splice(a..z, pieces);

        // A fold stays when the edit is outside it and does not touch the rows of its two tags.
        self.folds.retain(|f| f.end < r0 || f.start > r1 + 1);
        for f in &mut self.folds {
            if f.start > r1 {
                *f = moved(f.start)..moved(f.end);
            }
        }
        if changed_to > r0 + made {
            self.folds.retain(|f| f.end < r0 || f.start > changed_to);
        }
    }

    /// Whether replacing `less` bytes by `more` keeps the text within its limit.
    pub fn fits(&self, less: usize, more: usize) -> bool {
        more <= less || self.text.len() - less + more <= self.limit
    }

    /// Replaces `range` by `new` in one undo step and puts the caret behind it. `typing` joins it to the
    /// step before while typing goes on. False, and nothing changed, when the text would get too long.
    pub fn edit(&mut self, range: Range<usize>, new: &str, typing: bool) -> bool {
        if !self.fits(range.len(), new.len()) {
            return false;
        }
        if self.text[range.clone()] == *new {
            self.set_caret(range.end, false);
            return true;
        }
        let (before, revision_before) = ((self.anchor, self.caret), self.revision);
        let old = self.text[range.clone()].to_string();
        self.splice(range.clone(), new);
        self.revision = Revision::next();
        self.caret = self.whole(range.start + new.len());
        self.anchor = self.caret;
        let after = (self.anchor, self.caret);
        self.redo = vec![];
        let joins = typing && self.typing.is_some_and(|t| t.elapsed() < TYPING_PAUSE);
        match self.undo.last_mut() {
            // The step before grows to cover this one: letters typed, Backspaces, an input method's corrections.
            Some(l) if joins && range.start <= l.at + l.new.len() && range.end >= l.at => {
                self.undo_bytes -= l.size();
                if range.end > l.at + l.new.len() {
                    let tail = &old[l.at + l.new.len() - range.start..];
                    l.old.push_str(tail);
                    l.new.push_str(tail);
                }
                if range.start < l.at {
                    let head = &old[..l.at - range.start];
                    l.old.insert_str(0, head);
                    l.new.insert_str(0, head);
                    l.at = range.start;
                }
                let at = range.start - l.at;
                l.new.replace_range(at..at + old.len(), new);
                l.after = after;
                l.revision_after = self.revision;
                self.undo_bytes += l.size();
            }
            _ => {
                let step = Edit { at: range.start, old, new: new.to_string(), before, after, revision_before, revision_after: self.revision, pieces: None };
                self.undo_bytes += step.size();
                self.undo.push(step);
            }
        }
        // A space ends a word, and the undo step with it.
        self.typing = (typing && !new.ends_with(char::is_whitespace)).then(Instant::now);
        let mut drop = 0;
        while self.undo_bytes > UNDO_BYTES && drop + 1 < self.undo.len() {
            self.undo_bytes -= self.undo[drop].size();
            drop += 1;
        }
        self.undo.drain(..drop);
        self.reveal();
        true
    }

    /// Replaces each of `ranges` (ascending, apart) by `new`, all in one undo step, and keeps the caret and
    /// the marks at their places. False, and nothing changed, when the text would get too long.
    pub fn replace_each(&mut self, ranges: &[Range<usize>], new: &str) -> bool {
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else { return true };
        let less: usize = ranges.iter().map(|r| r.len()).sum();
        if ranges.len().checked_mul(new.len()).is_none_or(|more| !self.fits(less, more)) {
            return false;
        }
        let whole = first.start..last.end;
        let mut text = String::with_capacity(whole.len() - less + ranges.len() * new.len());
        let mut from = whole.start;
        let mut made = Vec::with_capacity(ranges.len());
        for r in ranges {
            text.push_str(&self.text[from..r.start]);
            text.push_str(new);
            from = r.end;
            let end = whole.start + text.len();
            made.push(end - new.len()..end);
        }
        if self.text[whole.clone()] == text {
            return true;
        }
        let pieces = Pieces { old: ranges.to_vec(), new: made };
        let caret = moved(self.caret, &pieces.old, &pieces.new);
        let marks = std::mem::take(&mut self.marks);
        self.edit(whole, &text, false);
        self.set_marks(moved_marks(marks, &pieces.old, &pieces.new));
        self.set_caret(caret, false);
        if let Some(step) = self.undo.last_mut() {
            // Redo comes back here too, not to the end of the last match.
            step.after = (self.anchor, self.caret);
            self.undo_bytes -= step.size();
            step.pieces = Some(Box::new(pieces));
            self.undo_bytes += step.size();
        }
        true
    }

    /// Puts back what `step` changed, or changes it again, with the marks at their places.
    fn replay(&mut self, step: &Edit, back: bool) {
        let (from, to) = if back { (&step.new, &step.old) } else { (&step.old, &step.new) };
        let marks = std::mem::take(&mut self.marks);
        match &step.pieces {
            Some(p) => {
                self.splice(step.at..step.at + from.len(), to);
                let (from, to) = if back { (&p.new, &p.old) } else { (&p.old, &p.new) };
                self.set_marks(moved_marks(marks, from, to));
            }
            None => {
                self.marks = marks;
                self.splice(step.at..step.at + from.len(), to);
            }
        }
    }

    /// The next typing starts an undo step of its own, so that undo can come back to the text as it is now.
    pub fn seal(&mut self) {
        self.typing = None;
    }

    /// Says that the text is again the one it was in `revision`, however it came back to it.
    pub fn is_again(&mut self, revision: Revision) {
        self.revision = revision;
        // An undo that came here left its step to redo, and that one knows the revision too.
        if let Some(step) = self.undo.last_mut() {
            step.revision_after = revision;
        }
        if let Some(step) = self.redo.last_mut() {
            step.revision_before = revision;
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) -> bool {
        let Some(e) = self.undo.pop() else { return false };
        self.undo_bytes -= e.size();
        self.replay(&e, true);
        self.revision = e.revision_before;
        (self.anchor, self.caret) = e.before;
        self.redo.push(e);
        self.typing = None;
        self.reveal();
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some(e) = self.redo.pop() else { return false };
        self.replay(&e, false);
        self.revision = e.revision_after;
        (self.anchor, self.caret) = e.after;
        self.undo_bytes += e.size();
        self.undo.push(e);
        self.typing = None;
        self.reveal();
        true
    }

    // Caret and places in the text.

    /// The nearest place at or before `at` where a caret can stand.
    fn whole(&self, at: usize) -> usize {
        let mut at = at.min(self.text.len());
        while !self.text.is_char_boundary(at) {
            at -= 1;
        }
        if self.text[at..].starts_with('\n') && self.text[..at].ends_with('\r') { at - 1 } else { at }
    }

    /// Moves the caret; `select` keeps the other end of the selection. A fold over it opens.
    pub fn set_caret(&mut self, to: usize, select: bool) {
        self.caret = self.whole(to);
        if !select {
            self.anchor = self.caret;
        }
        self.typing = None;
        self.reveal();
    }

    pub fn select(&mut self, range: Range<usize>) {
        self.set_caret(range.start, false);
        self.set_caret(range.end, true);
    }

    /// Selects everything without opening the folds.
    pub fn select_all(&mut self) {
        (self.anchor, self.caret, self.typing) = (0, self.text.len(), None);
    }

    pub fn prev(&self, at: usize) -> usize {
        GraphemeCursor::new(at, self.text.len(), true).prev_boundary(&self.text, 0).ok().flatten().unwrap_or(0)
    }
    pub fn next(&self, at: usize) -> usize {
        GraphemeCursor::new(at, self.text.len(), true).next_boundary(&self.text, 0).ok().flatten().unwrap_or(self.text.len())
    }
    pub fn prev_word(&self, at: usize) -> usize {
        let start = self.row_start(self.row_at(at));
        if at == start {
            return self.prev(at);
        }
        self.text[start..at].unicode_word_indices().last().map_or(start, |(i, _)| start + i)
    }
    pub fn next_word(&self, at: usize) -> usize {
        let end = self.row_range(self.row_at(at)).end;
        if at >= end {
            return self.next(at);
        }
        self.text[at..end].unicode_word_indices().next().map_or(end, |(i, w)| at + i + w.len())
    }
    pub fn word_at(&self, at: usize) -> Range<usize> {
        let r = self.row_range(self.row_at(at));
        self.text[r.clone()].split_word_bound_indices().map(|(i, w)| r.start + i..r.start + i + w.len()).find(|w| w.contains(&at)).unwrap_or(at..at)
    }

    // Folds.

    pub fn visible_rows(&self) -> usize {
        self.rows.len() - self.folds.iter().map(|f| f.len()).sum::<usize>()
    }
    /// Where row `r` shows, counting only the rows that are not folded away.
    pub fn row_to_view(&self, r: usize) -> usize {
        r - self.folds.iter().take_while(|f| f.start <= r).map(|f| f.end.min(r + 1) - f.start).sum::<usize>()
    }
    pub fn view_to_row(&self, view: usize) -> usize {
        let mut r = view;
        for f in &self.folds {
            if f.start > r {
                break;
            }
            r += f.len();
        }
        r.min(self.rows.len() - 1)
    }
    /// The row that shows below row `r`; past the last row when `r` is that.
    pub fn next_visible(&self, r: usize) -> usize {
        self.folds.binary_search_by(|f| f.start.cmp(&(r + 1))).map_or(r + 1, |i| self.folds[i].end)
    }
    /// How many rows show down to each of these rows, which are in order; nothing where a fold begins below the
    /// row, or hides it.
    pub(crate) fn shown_down_to(&self, rows: impl Iterator<Item = usize>) -> Vec<Option<usize>> {
        let (mut folds, mut hidden) = (self.folds.iter().peekable(), 0);
        rows.map(|r| {
            while let Some(f) = folds.next_if(|f| f.end <= r) {
                hidden += f.len();
            }
            folds.peek().is_none_or(|f| f.start > r + 1).then_some(r + 1 - hidden)
        })
        .collect()
    }
    /// Whether the element that starts on row `r` is folded.
    pub fn folded(&self, r: usize) -> bool {
        self.folds.binary_search_by(|f| f.start.cmp(&(r + 1))).is_ok()
    }
    pub fn foldable(&self, r: usize) -> bool {
        r + 1 < self.rows.len() && xml::balance(self.states[r], self.row(r)).0 > 0
    }
    /// The rows an element starting on row `r` hides: up to the one with its end tag.
    fn fold_range(&self, r: usize) -> Option<Range<usize>> {
        let mut depth = xml::balance(self.states[r], self.row(r)).0;
        if depth == 0 {
            return None;
        }
        for i in r + 1..self.rows.len() {
            let (opened, ended) = xml::balance(self.states[i], self.row(i));
            if ended >= depth {
                return (i > r + 1).then_some(r + 1..i);
            }
            depth = depth - ended + opened;
        }
        None
    }
    /// Folds the innermost element around the caret that is not folded yet: again and again, further out.
    pub fn fold_at_caret(&mut self) {
        let caret = self.row_at(self.caret);
        if !self.folded(caret) && self.fold_range(caret).is_some() {
            return self.fold(caret);
        }
        // The rows that opened what is still open, once for each element. Those that started above the caret and end
        // on its row or below come off from the inside out.
        let mut open: Vec<usize> = vec![];
        for r in 0..self.rows.len() {
            let (opened, ended) = xml::balance(self.states[r], self.row(r));
            for _ in 0..ended {
                let Some(start) = open.pop() else { break };
                let is_whole = open.last() != Some(&start);
                if r >= caret && start < caret && is_whole && r > start + 1 && !self.folded(start) {
                    return self.fold(start);
                }
            }
            open.extend(std::iter::repeat_n(r, opened));
        }
    }
    /// Whether a fold hides the place `at`.
    pub fn is_hidden(&self, at: usize) -> bool {
        let r = self.row_at(at.min(self.text.len()));
        self.folds.iter().any(|f| f.contains(&r))
    }
    pub fn fold(&mut self, r: usize) {
        if self.folded(r) {
            return;
        }
        let Some(f) = self.fold_range(r) else { return };
        self.folds.retain(|o| o.end <= f.start || o.start >= f.end);
        let i = self.folds.partition_point(|o| o.start < f.start);
        self.folds.insert(i, f);
        self.caret_out_of_folds();
    }
    pub fn unfold(&mut self, r: usize) {
        if let Ok(i) = self.folds.binary_search_by(|f| f.start.cmp(&(r + 1))) {
            self.folds.remove(i);
        }
    }
    pub fn toggle_fold(&mut self, r: usize) {
        if self.folded(r) { self.unfold(r) } else { self.fold(r) }
    }
    /// Folds every child of the document element, which itself stays open.
    pub fn fold_all(&mut self) {
        let (mut open, mut all): (Vec<usize>, Vec<Range<usize>>) = (vec![], vec![]);
        for r in 0..self.rows.len() {
            let (opened, ended) = xml::balance(self.states[r], self.row(r));
            for _ in 0..ended {
                if let Some(start) = open.pop()
                    && open.len() == 1
                    && r > start + 1
                    && all.last().is_none_or(|f| f.end <= start)
                {
                    all.push(start + 1..r);
                }
            }
            open.extend(std::iter::repeat_n(r, opened));
        }
        self.folds = all;
        self.caret_out_of_folds();
    }
    pub fn unfold_all(&mut self) {
        self.folds = vec![];
    }
    /// A caret inside hidden rows goes to the end of the start tag that stays in sight.
    fn caret_out_of_folds(&mut self) {
        let hidden = |b: &Buffer, at: usize| {
            let r = b.row_at(at);
            b.folds.iter().find(|f| f.contains(&r)).map(|f| f.start - 1)
        };
        if let Some(r) = hidden(self, self.caret).or_else(|| hidden(self, self.anchor)) {
            self.caret = self.row_range(r).end;
            self.anchor = self.caret;
        }
    }
    /// Opens the folds that hide the caret.
    fn reveal(&mut self) {
        if !self.folds.is_empty() {
            let (a, b) = (self.row_at(self.caret), self.row_at(self.anchor));
            self.folds.retain(|f| !f.contains(&a) && !f.contains(&b));
        }
    }

    // Marks.

    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }
    pub fn set_marks(&mut self, mut marks: Vec<Mark>) {
        for m in &mut marks {
            let start = self.whole(m.range.start);
            m.range = start..self.whole(m.range.end).max(start);
        }
        marks.sort_by_key(|m| (m.range.start, m.id));
        self.marks = marks;
    }
    /// The marks that start on row `r`.
    pub fn marks_on(&self, r: usize) -> &[Mark] {
        let start = self.row_start(r);
        // The very end of the text belongs to the last row.
        let end = if r + 1 == self.rows.len() { usize::MAX } else { self.next_row_start(r) };
        &self.marks[self.marks.partition_point(|m| m.range.start < start)..self.marks.partition_point(|m| m.range.start < end)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buffer(text: &str) -> Buffer {
        Buffer::new(text.to_string(), 1 << 20)
    }

    /// What must hold after any edit.
    fn check(b: &Buffer) {
        assert_eq!(b.rows.len(), b.states.len());
        assert_eq!(b.rows[0], 0);
        assert!(b.rows.windows(2).all(|w| w[0] < w[1]), "rows not ascending");
        for (i, c) in b.text.bytes().enumerate() {
            if c == b'\n' {
                assert!(b.rows.binary_search(&(i as u32 + 1)).is_ok(), "no row after the line break at {i}");
            }
        }
        let (mut state, mut line) = (State::Text, 0);
        for r in 0..b.rows.len() {
            assert!(b.row(r).len() <= MAX_ROW && b.text.is_char_boundary(b.row_start(r)));
            assert!(!(b.text[..b.row_start(r)].ends_with('\r') && b.text[b.row_start(r)..].starts_with('\n')), "a row starts inside a line end");
            assert_eq!(b.states[r], state, "state of row {r}");
            state = b.state_after(r);
            line += b.starts_line(r) as usize;
            assert_eq!(b.line_of_row(r), line);
        }
        assert_eq!(b.caret, b.whole(b.caret));
        for v in 0..b.visible_rows() {
            assert_eq!(b.row_to_view(b.view_to_row(v)), v);
        }
        assert!(b.folds.windows(2).all(|w| w[0].end < w[1].start) && b.folds.iter().all(|f| f.end < b.rows.len() && f.start < f.end));
        assert!(b.marks.windows(2).all(|w| w[0].range.start <= w[1].range.start), "marks out of order");
        assert!(b.marks.iter().all(|m| m.range.start <= m.range.end && m.range.end <= b.text.len()));
        assert_eq!(b.undo_bytes, b.undo.iter().map(Edit::size).sum::<usize>());
    }

    #[test]
    fn random_edits_undo_and_redo_match_a_plain_string() {
        let mut seed = 7u64;
        let mut random = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        let long = "<b>é</b>".repeat(300);
        let dashes = "-".repeat(1500);
        let pieces = [
            "a", "\n", "\r\n", "\r", "<a>", "</a>", "ü", "<!--", "-->", "\"", "x=\"1\"", "漢字", "<b/>", "", "\n\n", "e\u{301}", "\u{301}", &long, &dashes,
        ];
        for round in 0..80 {
            let start = ["", "<a>\r\n  <b>1</b>\r\n</a>\r\n", &long, "<a>\n<b>\n1\n2\n</b>\n<c>\n3\n4\n</c>\n</a>"][round % 4].to_string();
            let mut b = buffer(&start);
            let (mut plain, mut history) = (start.clone(), vec![(start, b.revision)]);
            check(&b);
            for _ in 0..80 {
                let inside = |b: &Buffer, mut i: usize| {
                    i = i.min(b.text.len());
                    while !b.text.is_char_boundary(i) {
                        i -= 1;
                    }
                    i
                };
                let (x, y) = (random(b.text.len() + 1), random(12));
                let start = inside(&b, x);
                let end = inside(&b, start + y).max(start);
                let new = pieces[random(pieces.len())];
                let same = plain[start..end] == *new;
                assert!(b.edit(start..end, new, false));
                plain.replace_range(start..end, new);
                assert_eq!(b.text, plain);
                assert_eq!(same, b.revision == history.last().unwrap().1, "a new text has a new revision");
                if !same {
                    history.push((plain.clone(), b.revision));
                }
                check(&b);
                match random(8) {
                    0 => {
                        let r = random(b.rows.len());
                        b.toggle_fold(r);
                    }
                    1 => b.fold_all(),
                    2 => {
                        let m = (0..5).map(|id| {
                            let at = random(b.text.len() + 1);
                            Mark { range: at..at + random(9), level: Level::Error, id }
                        });
                        let m = m.collect();
                        b.set_marks(m);
                    }
                    _ => {}
                }
                check(&b);
            }
            for (text, revision) in history.iter().rev().skip(1) {
                assert!(b.undo());
                assert_eq!((&b.text, b.revision), (text, *revision));
                check(&b);
            }
            assert!(!b.undo());
            for (text, revision) in history.iter().skip(1) {
                assert!(b.redo());
                assert_eq!((&b.text, b.revision), (text, *revision));
            }
            assert!(!b.redo());
        }
    }

    #[test]
    fn long_lines_split_between_letters_and_evenly() {
        for before in 990..1010 {
            let b = buffer(&format!("{}a\u{301}{}", "x".repeat(before), "y".repeat(1500)));
            check(&b);
            assert!((0..b.row_count()).all(|r| !b.row(r).starts_with('\u{301}')));
            let b = buffer(&format!("{}<!-- a -->{}", "x".repeat(before), "y".repeat(1500)));
            assert!((0..b.row_count()).any(|r| b.row(r).contains("<!--")) && (0..b.row_count()).any(|r| b.row(r).contains("-->")));
        }
        let mut b = buffer(&"x".repeat(20_000));
        let rows = b.row_count();
        for _ in 0..500 {
            b.edit(5..5, "a", false);
        }
        check(&b);
        assert!(b.row_count() <= rows + 2, "{} rows from {rows}", b.row_count());
        while b.text().len() > 10 {
            b.edit(3..b.text().len().min(40), "", false);
        }
        check(&b);
        assert!(b.row_count() < 3);
    }

    #[test]
    fn a_text_over_the_limit_is_refused_whole() {
        let mut b = Buffer::new("a".repeat(1000), 1003);
        assert!(!b.edit(0..0, "1234", true));
        assert_eq!((b.text().len(), b.can_undo()), (1000, false));
        assert!(b.edit(0..1, "1234", true));
        assert_eq!(b.text().len(), 1003);
        // A text already over the limit can still get shorter.
        let mut b = Buffer::new("a".repeat(20), 10);
        assert!(b.edit(0..5, "bb", true) && !b.edit(0..0, "b", true));
    }

    #[test]
    fn typing_is_one_undo_step_a_word_and_backspace_joins_it() {
        let mut b = buffer("<n></n>");
        b.set_caret(3, false);
        for t in ["v", "u", "e"] {
            b.edit(b.selection(), t, true);
        }
        b.edit(b.prev(b.caret)..b.caret, "", true);
        b.edit(b.caret..b.caret, "é ", true);
        b.edit(b.caret..b.caret, "x", true);
        assert_eq!(b.text(), "<n>vué x</n>");
        assert!(b.undo());
        assert_eq!(b.text(), "<n>vué </n>");
        assert!(b.undo());
        assert_eq!((b.text(), b.caret), ("<n></n>", 3));
        assert!(b.redo());
        assert_eq!(b.text(), "<n>vué </n>");
    }

    #[test]
    fn undo_comes_back_to_a_sealed_revision() {
        let mut b = buffer("");
        b.edit(0..0, "a", true);
        let saved = b.revision();
        b.seal();
        b.edit(1..1, "b", true);
        assert_ne!(b.revision(), saved);
        b.undo();
        assert_eq!((b.text(), b.revision()), ("a", saved));
    }

    #[test]
    fn the_caret_never_stands_inside_a_line_end() {
        let mut b = buffer("a\r\nb\r\n");
        assert_eq!(b.line_end(), LineEnd::CrLf);
        b.set_caret(2, false);
        assert_eq!(b.caret, 1);
        assert_eq!((b.next(1), b.prev(3)), (3, 1));
        assert_eq!(b.row(0), "a");
        // Taking out what stood between them makes a line end; the caret steps out of it.
        let mut b = buffer("\rx\n");
        b.edit(1..2, "", false);
        assert_eq!((b.caret, b.row_count()), (0, 2));
        check(&b);
    }

    #[test]
    fn line_ends_follow_the_text() {
        assert_eq!(LineEnd::of("a\r\nb\r\nc\n"), LineEnd::CrLf);
        assert_eq!(LineEnd::of("a\nb\r\n"), LineEnd::Lf);
        assert_eq!(LineEnd::CrLf.apply("a\nb\r\nc\rd"), "a\r\nb\r\nc\r\nd");
        assert_eq!(LineEnd::Lf.apply("a\nb\r\nc\rd"), "a\nb\nc\nd");
    }

    #[test]
    fn folds_hide_an_element_up_to_its_end_tag() {
        let mut b = buffer("<r>\n<a>\n1\n2\n</a>\n<c>\n3\n</c>\n</r>");
        b.toggle_fold(1);
        assert_eq!((b.visible_rows(), b.view_to_row(2)), (7, 4));
        // An edit elsewhere keeps it.
        b.edit(b.row_start(6)..b.row_start(6), "x", false);
        assert!(b.folded(1));
        b.edit(0..0, "\n", false);
        assert!(b.folded(2));
        b.undo();
        b.unfold_all();
        b.fold_all();
        assert_eq!(b.visible_rows(), 6);
        b.set_caret(b.row_start(3), false);
        assert_eq!(b.visible_rows(), 8, "the caret opens its fold");
        // Again, from inside: the next one around it.
        b.unfold_all();
        b.set_caret(b.row_start(3), false);
        b.fold_at_caret();
        assert!(b.folded(1) && !b.folded(0) && b.is_hidden(b.row_start(3)) && !b.is_hidden(b.row_start(1)));
        b.fold_at_caret();
        assert!(b.folded(0) && b.is_hidden(b.row_start(1)));
        b.fold_at_caret();
        assert!(b.folded(0));
        b.unfold_all();
        for (row, folds) in [(3, 1), (4, 1), (7, 5), (8, 0)] {
            b.unfold_all();
            b.set_caret(b.row_start(row), false);
            b.fold_at_caret();
            assert_eq!((0..9).filter(|r| b.folded(*r)).collect::<Vec<_>>(), [folds], "from row {row}");
        }
        b.unfold_all();
        b.set_caret(b.row_start(3), false);
        b.fold(1);
        assert_eq!(b.caret, b.row_range(1).end, "a caret in hidden rows goes to the start tag");
    }

    #[test]
    fn elements_nobody_closed_do_not_hold_up_a_fold() {
        // Two on a row fold together; what ended before the caret is not around it.
        let mut b = buffer("<r>\n<a><b>\n1\n</b></a>\n<c>\n2\n</c>\n<d>\n3\n</d></r>");
        b.set_caret(b.row_start(2), false);
        b.fold_at_caret();
        assert!(b.folded(1));
        b.unfold_all();
        b.set_caret(b.row_start(8), false);
        b.fold_at_caret();
        assert!(b.folded(7) && !b.folded(4));

        let mut b = Buffer::new("<a>\n".repeat(100_000), 1 << 20);
        b.set_caret(b.text().len(), false);
        let started = Instant::now();
        b.fold_at_caret();
        assert_eq!(b.visible_rows(), b.row_count());
        // Looking for the end of each of them alone takes hours.
        assert!(started.elapsed().as_secs() < 20, "{:?}", started.elapsed());
    }

    #[test]
    fn a_text_that_came_back_has_its_revision_again() {
        let mut b = buffer("ab");
        let first = b.revision();
        b.edit(2..2, "c", false);
        b.edit(2..3, "", false);
        assert_ne!(b.revision(), first);
        b.is_again(first);
        assert!(b.undo());
        assert!(b.text() == "abc" && b.revision() != first);
        assert!(b.redo());
        assert_eq!((b.text(), b.revision()), ("ab", first));
    }

    #[test]
    fn a_fold_opens_when_its_tags_become_a_comment() {
        let mut b = buffer("<r>\n<a>\nvalue\n</a>\n</r>");
        b.toggle_fold(1);
        assert_eq!(b.visible_rows(), 4);
        assert_eq!((b.next_visible(0), b.next_visible(1), b.next_visible(3)), (1, 3, 4));
        b.edit(3..3, "<!--", false);
        assert_eq!(b.visible_rows(), 5);
        check(&b);
    }

    #[test]
    fn marks_stay_on_their_elements_through_undo_and_redo_of_replace_all() {
        let mut b = buffer("x <m/> x <n/> x");
        let mark = |range: Range<usize>, id| Mark { range, level: Level::Error, id };
        b.set_marks(vec![mark(2..6, 0), mark(9..13, 1)]);
        let marked = |b: &Buffer| b.marks().iter().map(|m| b.text()[m.range.clone()].to_string()).collect::<Vec<_>>();
        assert!(b.replace_each(&[0..1, 7..8, 14..15], "yyy"));
        assert_eq!((b.text(), marked(&b)), ("yyy <m/> yyy <n/> yyy", vec!["<m/>".to_string(), "<n/>".into()]));
        for _ in 0..2 {
            b.undo();
            assert_eq!((b.text(), marked(&b)), ("x <m/> x <n/> x", vec!["<m/>".to_string(), "<n/>".into()]));
            b.redo();
            assert_eq!((b.text(), marked(&b)), ("yyy <m/> yyy <n/> yyy", vec!["<m/>".to_string(), "<n/>".into()]));
        }
        // Replacing by the same is no step.
        let revision = b.revision();
        assert!(b.replace_each(&[0..3], "yyy") && b.revision() == revision);
    }

    #[test]
    fn marks_move_with_the_text() {
        let mut b = buffer("<a>1</a><b>2</b>");
        b.set_marks(vec![Mark { range: 8..11, level: Level::Error, id: 1 }, Mark { range: 0..3, level: Level::Warning, id: 0 }]);
        b.edit(3..4, "1234", false);
        assert_eq!(b.marks[1].range, 11..14);
        assert_eq!(b.marks[0].range, 0..3);
        b.edit(11..11, "\n", false);
        assert_eq!(b.marks_on(1).len(), 1);
        b.edit(0..b.text().len(), "", false);
        assert!(b.marks.iter().all(|m| m.range == (0..0)));
    }

    #[test]
    fn lines_and_columns() {
        let b = buffer("<a>\r\n  é<b/>\r\n</a>");
        assert_eq!(b.line_column(b.text().find("<b").unwrap()), (2, 4));
        assert_eq!(b.line_count(), 3);
        let b = buffer(&format!("x\n{}\ny", "z".repeat(5000)));
        assert_eq!(b.line_count(), 3);
        assert_eq!(b.line_column(4002), (2, 4001));
        assert_eq!((b.row(b.row_of_line(3)), b.row_of_line(2)), ("y", 1));
    }
}
