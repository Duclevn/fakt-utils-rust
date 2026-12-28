//! One document's editor: the text, how far it is scrolled, and what commands, the pointer and an input
//! method do. [`View::frame`] says what is on screen; drawing it is the user interface's work.

use crate::buffer::{Buffer, Level, Revision};
use crate::display::{from_shown, shown, to_shown};
use crate::keys::{Command, Motion};
use crate::xml::{self, Kind};
use std::ops::{Range, RangeInclusive};
use unicode_segmentation::UnicodeSegmentation;

/// Asks the text engine for widths. Only texts with more than ASCII are asked for.
pub trait Measure {
    fn width(&self, shown: &str) -> f32;
}

/// Sizes in the user interface's own unit: of a row, a plain letter, and the part of the pane the text has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Metrics {
    pub line: f32,
    pub advance: f32,
    pub width: f32,
    pub height: f32,
    /// Room above the first row; it scrolls away with the text.
    pub above: f32,
}

/// What a command did to the text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Applied {
    /// The caret, a fold or nothing.
    Unchanged,
    Edited,
    /// The text would get longer than it may: nothing changed, and the user should hear why.
    TooLong,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Fold {
    #[default]
    No,
    Open,
    Closed,
}

/// A line that is not in the text: an element that is missing, where it belongs. It takes a row on screen, and
/// nothing can be done with it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ghost {
    /// It shows above this line, from 1; below the last one when there is no such line.
    pub line: usize,
    pub indent: usize,
    pub tag: String,
    pub reason: String,
    pub level: Level,
    /// The lines of the element it belongs in.
    pub scope: Option<RangeInclusive<usize>>,
}

/// Those that are missing in one state of the text.
#[derive(Default)]
struct Ghosts {
    of: Option<Revision>,
    all: Vec<Ghost>,
    /// The lines the errors belong in, and the warnings: in order, and apart from each other.
    scopes: [Vec<RangeInclusive<usize>>; 2],
}

/// A row on screen. Two equal ones look the same.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct RowView {
    /// Its place among all that shows.
    pub view: usize,
    /// All else but `scope` is empty then.
    pub ghost: Option<Ghost>,
    /// Something is missing in the element around it.
    pub scope: Option<Level>,
    /// The line's number, on the first row of a line.
    pub line: Option<usize>,
    pub text: String,
    /// The coloured pieces of `text`, in order and without gaps.
    pub spans: Vec<(Kind, Range<usize>)>,
    pub fold: Fold,
    pub level: Option<Level>,
    /// Where the selected part starts, and its width.
    pub selected: Option<(f32, f32)>,
    /// The marked parts, the same way.
    pub marked: Vec<(f32, f32, Level)>,
}

/// The text an input method and assistive programs work on: the caret's row.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct InputLine {
    pub text: String,
    pub anchor: usize,
    pub caret: usize,
    pub line: usize,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Frame {
    /// The rows in sight; the first one starts `shift` above the pane's upper edge.
    pub rows: Vec<RowView>,
    pub first: usize,
    pub shift: f32,
    /// How far the text is scrolled to the right.
    pub left: f32,
    pub caret_view: usize,
    pub caret_x: f32,
    /// Where an input method's text shows, and its width.
    pub composing: Option<(f32, f32)>,
    /// `None` while an input method composes: a text set anew would end what it is doing.
    pub input: Option<InputLine>,
    /// The scroll bar's thumb: where it is, from 0 to 1, and its share of the bar.
    pub thumb_at: f32,
    pub thumb_size: f32,
    /// The same for the bar that scrolls to the right.
    pub across_at: f32,
    pub across_size: f32,
}

struct Composing {
    text: String,
    caret: usize,
}

pub struct View {
    pub buffer: Buffer,
    metrics: Metrics,
    top: f64,
    left: f32,
    /// The widest row in sight.
    wide: f32,
    /// Where Up and Down want to be on their row.
    goal: Option<f32>,
    dragging: bool,
    composing: Option<Composing>,
    ghosts: Ghosts,
}

impl View {
    pub fn new(text: String, limit: usize) -> Self {
        View {
            buffer: Buffer::new(text, limit),
            metrics: Metrics { line: 18., advance: 7., width: 600., height: 400., above: 0. },
            top: 0.,
            left: 0.,
            wide: 0.,
            goal: None,
            dragging: false,
            composing: None,
            ghosts: Ghosts::default(),
        }
    }

    pub fn metrics(&self) -> Metrics {
        self.metrics
    }

    /// New sizes keep the first row in sight where it is.
    pub fn set_metrics(&mut self, metrics: Metrics) {
        self.top *= metrics.line as f64 / self.metrics.line as f64;
        self.left *= metrics.advance / self.metrics.advance;
        self.metrics = metrics;
        self.goal = None;
    }

    // What is missing.

    /// Shows what the text as it is now lacks. It is out of sight while the text is another one.
    pub fn set_ghosts(&mut self, mut all: Vec<Ghost>) {
        all.sort_by_key(|g| g.line);
        let scopes = [Level::Error, Level::Warning].map(|level| {
            let mut lines: Vec<_> = all.iter().filter(|g| g.level == level).filter_map(|g| g.scope.clone()).collect();
            lines.sort_by_key(|s| *s.start());
            let mut apart: Vec<RangeInclusive<usize>> = vec![];
            for s in lines {
                match apart.last_mut() {
                    Some(last) if *s.start() <= *last.end() => *last = *last.start()..=*last.end().max(s.end()),
                    _ => apart.push(s),
                }
            }
            apart
        });
        self.ghosts = Ghosts { of: Some(self.buffer.revision()), all, scopes };
    }
    /// Those in force now.
    pub fn ghosts(&self) -> &[Ghost] {
        if self.ghosts.of == Some(self.buffer.revision()) { &self.ghosts.all } else { &[] }
    }
    /// The row of a ghost on screen; nothing when it is folded away.
    pub fn ghost_place(&self, line: usize, tag: &str) -> Option<usize> {
        let i = self.ghosts().iter().position(|g| g.line == line && g.tag == tag)?;
        self.ghost_views().into_iter().find(|(_, ghost)| *ghost == i).map(|(at, _)| at)
    }

    /// Where those in sight show, and which they are; in order.
    fn ghost_views(&self) -> Vec<(usize, usize)> {
        let ghosts = self.ghosts();
        if ghosts.is_empty() {
            return vec![];
        }
        let lines = self.buffer.line_count();
        // The last row of the line above.
        let row = |g: &Ghost| if g.line > lines { self.buffer.row_count() } else { self.buffer.row_of_line(g.line) }.max(1) - 1;
        let below = self.buffer.shown_down_to(ghosts.iter().map(row));
        below.into_iter().enumerate().filter_map(|(i, at)| Some((at?, i))).enumerate().map(|(before, (at, i))| (at + before, i)).collect()
    }

    /// The place on screen of a row that is not folded away.
    fn on_screen(&self, view: usize) -> usize {
        let ghosts = self.ghost_views();
        // Each one above moves it down by one.
        view + (0..ghosts.len()).take_while(|&i| ghosts[i].0 - i <= view).count()
    }
    fn rows_on_screen(&self) -> usize {
        self.buffer.visible_rows() + self.ghost_views().len()
    }
    /// The row of the text at a place on screen; for a ghost, the one above it.
    pub fn row_on_screen(&self, at: usize) -> usize {
        let ghosts = self.ghost_views();
        let before = ghosts.partition_point(|(place, _)| *place < at);
        let is_ghost = ghosts.get(before).is_some_and(|(place, _)| *place == at);
        self.buffer.view_to_row((at - before).saturating_sub(usize::from(is_ghost)))
    }

    // Places.

    fn width(&self, measure: &dyn Measure, shown: &str) -> f32 {
        if shown.is_ascii() { shown.len() as f32 * self.metrics.advance } else { measure.width(shown) }
    }

    /// How far to the right a place in row `r` is.
    fn x_of(&self, measure: &dyn Measure, r: usize, at: usize) -> f32 {
        self.width(measure, &shown(&self.buffer.text()[self.buffer.row_start(r)..at]))
    }

    /// Where a place shows: its row on screen, and how far to the right.
    pub fn place(&self, at: usize, measure: &dyn Measure) -> (usize, f32) {
        let r = self.buffer.row_at(at);
        (self.on_screen(self.buffer.row_to_view(r)), self.x_of(measure, r, at))
    }

    /// The last place on row `r`. The end of a piece of a long line is the start of the next piece.
    fn row_last(&self, r: usize) -> usize {
        let end = self.buffer.row_range(r).end;
        let goes_on = r + 1 < self.buffer.row_count() && !self.buffer.starts_line(r + 1);
        if goes_on { self.buffer.prev(end) } else { end }
    }

    /// The place in row `r` nearest to `x`.
    fn at_x(&self, measure: &dyn Measure, r: usize, x: f32) -> usize {
        let row = self.buffer.row(r);
        let drawn = shown(row);
        let at = if drawn.is_ascii() {
            ((x / self.metrics.advance).round().max(0.) as usize).min(drawn.len())
        } else {
            let cuts: Vec<usize> = drawn.grapheme_indices(true).map(|(i, _)| i).chain([drawn.len()]).collect();
            let i = cuts.partition_point(|c| self.width(measure, &drawn[..*c]) < x);
            if i == 0 {
                0
            } else if i == cuts.len() {
                drawn.len()
            } else {
                let (a, z) = (self.width(measure, &drawn[..cuts[i - 1]]), self.width(measure, &drawn[..cuts[i]]));
                cuts[i - if x - a < z - x { 1 } else { 0 }]
            }
        };
        (self.buffer.row_start(r) + from_shown(row, at)).min(self.row_last(r))
    }

    fn row_at_y(&self, y: f32) -> usize {
        let at = ((y as f64 + self.top - self.metrics.above as f64) / self.metrics.line as f64).max(0.) as usize;
        self.row_on_screen(at.min(self.rows_on_screen() - 1))
    }

    /// How high all of it is.
    fn length(&self) -> f64 {
        self.metrics.above as f64 + self.rows_on_screen() as f64 * self.metrics.line as f64 + 12.
    }

    /// Where a row begins.
    fn y_of(&self, view: usize) -> f64 {
        self.metrics.above as f64 + view as f64 * self.metrics.line as f64
    }

    fn max_top(&self) -> f64 {
        (self.length() - self.metrics.height as f64).max(0.)
    }

    // Scrolling.

    /// How far down it is scrolled.
    pub fn top(&self) -> f32 {
        self.top as f32
    }

    pub fn scroll_by(&mut self, right: f32, down: f32) {
        self.top = (self.top + down as f64).clamp(0., self.max_top());
        self.left = (self.left + right).clamp(0., self.max_left());
    }

    /// To a place of the scroll bar's thumb, from 0 to 1.
    pub fn scroll_to(&mut self, at: f32) {
        self.top = (at as f64).clamp(0., 1.) * self.max_top();
    }

    pub fn scroll_across_to(&mut self, at: f32) {
        self.left = at.clamp(0., 1.) * self.max_left();
    }

    fn max_left(&self) -> f32 {
        (self.wide + 24. - self.metrics.width).max(0.)
    }

    /// Scrolls as little as needed to have the caret in sight.
    pub fn show_caret(&mut self, measure: &dyn Measure) {
        let (line, height, width) = (self.metrics.line as f64, self.metrics.height as f64, self.metrics.width);
        let r = self.buffer.row_at(self.buffer.caret());
        let view = self.on_screen(self.buffer.row_to_view(r));
        let y = self.y_of(view);
        if y < self.top || height < line {
            self.top = if view == 0 { 0. } else { y };
        } else if y + line > self.top + height {
            self.top = y + line - height;
        }
        let x = self.x_of(measure, r, self.buffer.caret());
        self.wide = self.wide.max(x);
        if x < self.left + 4. {
            self.left = (x - width / 4.).max(0.);
        } else if x > self.left + width - 24. {
            self.left = x - width * 3. / 4.;
        }
    }

    /// Has the caret's row in sight with room around it, for what is shown beside it.
    pub fn show_caret_with_room(&mut self, measure: &dyn Measure, above: f32, below: f32) {
        let view = self.on_screen(self.buffer.row_to_view(self.buffer.row_at(self.buffer.caret())));
        self.show_with_room(measure, view, above, below);
    }

    /// Has the caret's row in sight, and the one on screen at `view`, with room around that for what is shown
    /// beside it.
    pub fn show_with_room(&mut self, measure: &dyn Measure, view: usize, above: f32, below: f32) {
        self.show_caret(measure);
        let (line, height) = (self.metrics.line as f64, self.metrics.height as f64);
        let y = self.y_of(view);
        if y < self.top + above as f64 || y + line + below as f64 > self.top + height {
            self.top = (y - height / 3.).clamp(0., self.max_top());
        }
    }

    // What the user does.

    /// Does a command. Copy, Cut and Paste need the clipboard, which is the user interface's.
    pub fn apply(&mut self, command: &Command, measure: &dyn Measure) -> Applied {
        if self.composing.is_some() {
            return Applied::Unchanged;
        }
        let goal = self.goal.take();
        let caret = self.buffer.caret();
        let selection = self.buffer.selection();
        let or = |range: Range<usize>| if selection.is_empty() { range } else { selection.clone() };
        let done = match command {
            Command::Move { motion, select } => {
                self.go(*motion, *select, goal, measure);
                Applied::Unchanged
            }
            Command::Type(text) => self.edit(selection, text, true),
            Command::Backspace { word } => {
                let from = if *word { self.buffer.prev_word(caret) } else { self.buffer.prev(caret) };
                self.edit(or(from..caret), "", true)
            }
            Command::Delete { word } => {
                let to = if *word { self.buffer.next_word(caret) } else { self.buffer.next(caret) };
                self.edit(or(caret..to), "", true)
            }
            Command::Enter => {
                let r = self.buffer.row_at(selection.start);
                let before = &self.buffer.text()[self.buffer.row_start(r)..selection.start];
                let blanks = if self.buffer.starts_line(r) { before.len() - before.trim_start_matches([' ', '\t']).len() } else { 0 };
                let new = format!("{}{}", self.buffer.line_end().as_str(), &before[..blanks]);
                self.edit(selection, &new, false)
            }
            Command::Indent => self.edit(selection, "  ", false),
            Command::SelectAll => {
                self.buffer.select_all();
                return Applied::Unchanged;
            }
            Command::Undo | Command::Redo => {
                let changed = if *command == Command::Undo { self.buffer.undo() } else { self.buffer.redo() };
                if changed { Applied::Edited } else { Applied::Unchanged }
            }
            Command::Fold => {
                self.buffer.fold_at_caret();
                Applied::Unchanged
            }
            Command::Unfold => {
                self.buffer.unfold(self.buffer.row_at(caret));
                Applied::Unchanged
            }
            Command::Copy | Command::Cut | Command::Paste => return Applied::Unchanged,
        };
        self.show_caret(measure);
        done
    }

    fn edit(&mut self, range: Range<usize>, new: &str, typing: bool) -> Applied {
        let before = self.buffer.revision();
        match self.buffer.edit(range, new, typing) {
            false => Applied::TooLong,
            true if before == self.buffer.revision() => Applied::Unchanged,
            true => Applied::Edited,
        }
    }

    /// Puts `text` in place of the selection, with the document's own line ends.
    pub fn paste(&mut self, text: &str, measure: &dyn Measure) -> Applied {
        if self.composing.is_some() {
            return Applied::Unchanged;
        }
        self.goal = None;
        let done = self.edit(self.buffer.selection(), &self.buffer.line_end().apply(text), false);
        self.show_caret(measure);
        done
    }

    fn go(&mut self, motion: Motion, select: bool, goal: Option<f32>, measure: &dyn Measure) {
        let b = &self.buffer;
        let (caret, selection) = (b.caret(), b.selection());
        let r = b.row_at(caret);
        // Without Shift, Left and Right first go to the selection's end on their side.
        let leaves = !select && !selection.is_empty();
        let page = ((self.metrics.height / self.metrics.line) as i64 - 1).max(1);
        let rows = match motion {
            Motion::Up => -1,
            Motion::Down => 1,
            Motion::PageUp => -page,
            Motion::PageDown => page,
            _ => 0,
        };
        let to = match motion {
            Motion::Left if leaves => selection.start,
            Motion::Right if leaves => selection.end,
            Motion::Left => b.prev(caret),
            Motion::Right => b.next(caret),
            Motion::WordLeft => b.prev_word(caret),
            Motion::WordRight => b.next_word(caret),
            Motion::LineStart => {
                let row = b.row(r);
                let first = b.row_start(r) + row.len() - row.trim_start().len();
                if caret == first { b.row_start(r) } else { first }
            }
            Motion::LineEnd => self.row_last(r),
            Motion::TextStart => 0,
            Motion::TextEnd => b.text().len(),
            Motion::Up | Motion::Down | Motion::PageUp | Motion::PageDown => {
                let x = goal.unwrap_or_else(|| self.x_of(measure, r, caret));
                self.goal = Some(x);
                let view = self.buffer.row_to_view(r) as i64 + rows;
                if view < 0 {
                    0
                } else if view >= self.buffer.visible_rows() as i64 {
                    self.buffer.text().len()
                } else {
                    self.at_x(measure, self.buffer.view_to_row(view as usize), x)
                }
            }
        };
        self.buffer.set_caret(to, select);
        if rows.abs() > 1 {
            // A page scrolls by a page, so that the caret keeps its place on screen.
            self.scroll_by(0., rows as f32 * self.metrics.line);
        }
    }

    /// The pointer went down on the text, `x` and `y` from the pane's upper left corner.
    pub fn press(&mut self, x: f32, y: f32, select: bool, measure: &dyn Measure) {
        if self.composing.is_some() {
            return;
        }
        self.goal = None;
        self.dragging = true;
        let at = self.at_x(measure, self.row_at_y(y), x + self.left);
        self.buffer.set_caret(at, select);
    }

    /// The pointer moved. Above or below the pane, the text scrolls with it.
    pub fn drag(&mut self, x: f32, y: f32, measure: &dyn Measure) {
        if self.dragging {
            let y = y.clamp(-self.metrics.line, self.metrics.height + self.metrics.line);
            let at = self.at_x(measure, self.row_at_y(y), x + self.left);
            self.buffer.set_caret(at, true);
            self.show_caret(measure);
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn release(&mut self) {
        self.dragging = false;
    }

    pub fn select_word(&mut self, x: f32, y: f32, measure: &dyn Measure) {
        if self.composing.is_none() {
            let word = self.buffer.word_at(self.at_x(measure, self.row_at_y(y), x + self.left));
            self.buffer.select(word);
            self.dragging = false;
        }
    }

    /// Whether a point lies on selected text.
    pub fn is_in_selection(&self, x: f32, y: f32, measure: &dyn Measure) -> bool {
        self.buffer.selection().contains(&self.at_x(measure, self.row_at_y(y), x + self.left))
    }

    /// The row of the text at `y`, for a click beside it.
    pub fn row_of_pointer(&self, y: f32) -> usize {
        self.row_at_y(y)
    }

    // Input methods and assistive programs.

    pub fn is_composing(&self) -> bool {
        self.composing.is_some()
    }

    /// An input method shows `text`, its caret at `caret`; empty when it gives up. The document keeps its
    /// text and its selection until [`View::commit`].
    pub fn compose(&mut self, text: &str, caret: Option<usize>) {
        let caret = caret.filter(|c| text.is_char_boundary(*c)).unwrap_or(text.len());
        self.composing = (!text.is_empty()).then(|| Composing { text: text.to_string(), caret });
    }

    /// The input method is done: `text` takes the place of the selection.
    pub fn commit(&mut self, text: &str, measure: &dyn Measure) -> Applied {
        self.composing = None;
        if text.is_empty() {
            return Applied::Unchanged;
        }
        self.goal = None;
        let done = self.edit(self.buffer.selection(), &self.buffer.line_end().apply(text), true);
        self.show_caret(measure);
        done
    }

    /// Something other than the keyboard changed the caret's row, [`InputLine::text`], to `new`.
    pub fn set_input_line(&mut self, new: &str, measure: &dyn Measure) -> Applied {
        self.composing = None;
        let r = self.buffer.row_at(self.buffer.caret());
        let (row, start) = (self.buffer.row(r), self.buffer.row_start(r));
        let old = shown(row).into_owned();
        let mut a = old.bytes().zip(new.bytes()).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(a) || !new.is_char_boundary(a) {
            a -= 1;
        }
        let most = old.len().min(new.len()) - a;
        let mut z = old.bytes().rev().zip(new.bytes().rev()).take(most).take_while(|(x, y)| x == y).count();
        while !old.is_char_boundary(old.len() - z) || !new.is_char_boundary(new.len() - z) {
            z -= 1;
        }
        let range = start + from_shown(row, a)..start + from_shown(row, old.len() - z);
        let text = self.buffer.line_end().apply(&new[a..new.len() - z]);
        let done = self.edit(range, &text, true);
        self.show_caret(measure);
        done
    }

    // What is on screen.

    pub fn frame(&mut self, measure: &dyn Measure) -> Frame {
        let Metrics { line, advance, width, height, above } = self.metrics;
        self.top = self.top.clamp(0., self.max_top()).round();
        let total = self.rows_on_screen();
        let first = ((self.top - above as f64) / line as f64).max(0.) as usize;
        let count = (height / line).ceil().max(0.) as usize + 1;
        let ghosts = self.ghost_views();
        let mut next = ghosts.partition_point(|(at, _)| *at < first);
        let mut row = self.buffer.view_to_row(first - next);
        let rows: Vec<RowView> = (first..total.min(first + count))
            .map(|v| match ghosts.get(next).filter(|(at, _)| *at == v) {
                Some((_, i)) => {
                    next += 1;
                    let ghost = self.ghosts.all[*i].clone();
                    RowView { view: v, scope: Some(ghost.level), ghost: Some(ghost), ..RowView::default() }
                }
                None => {
                    let shown = self.row_view(v, row, measure);
                    row = self.buffer.next_visible(row);
                    shown
                }
            })
            .collect();
        let selection = self.buffer.selection();
        let caret_row = self.buffer.row_at(if self.composing.is_some() { selection.start } else { self.buffer.caret() });
        let mut caret_x = match self.composing {
            Some(_) => self.x_of(measure, caret_row, selection.start),
            None => self.x_of(measure, caret_row, self.buffer.caret()),
        };
        self.wide = rows
            .iter()
            .map(|r| if r.text.is_ascii() { r.text.len() as f32 * advance } else { r.text.chars().count() as f32 * advance })
            .fold(caret_x, f32::max);
        let (composing, input) = match &self.composing {
            Some(c) => {
                let whole = self.width(measure, &c.text);
                let start = caret_x;
                caret_x += self.width(measure, &c.text[..c.caret]);
                self.wide = self.wide.max(start + whole);
                (Some((start, whole)), None)
            }
            None => {
                let (range, row) = (self.buffer.row_range(caret_row), self.buffer.row(caret_row));
                let place = |at: usize| to_shown(row, at.clamp(range.start, range.end) - range.start);
                let input = InputLine {
                    text: shown(row).into_owned(),
                    anchor: place(self.buffer.anchor()),
                    caret: place(self.buffer.caret()),
                    line: self.buffer.line_of_row(caret_row),
                };
                (None, Some(input))
            }
        };
        self.left = self.left.clamp(0., self.max_left()).round();
        if composing.is_some() && caret_x > self.left + width - 24. {
            self.left = (caret_x - width * 3. / 4.).round();
        }
        let max_top = self.max_top();
        Frame {
            rows,
            first,
            shift: (self.top - self.y_of(first)) as f32,
            left: self.left,
            caret_view: self.on_screen(self.buffer.row_to_view(caret_row)),
            caret_x,
            composing,
            input,
            thumb_at: if max_top > 0. { (self.top / max_top) as f32 } else { 0. },
            thumb_size: (height as f64 / self.length()).min(1.) as f32,
            across_at: if self.max_left() > 0. { self.left / self.max_left() } else { 0. },
            across_size: (width / (self.wide + 24.)).min(1.),
        }
    }

    /// The caret's row while an input method composes in place of a selection: without the selected text,
    /// and the place where the input method's text goes.
    pub fn composing_line(&self) -> (String, usize) {
        let s = self.buffer.selection();
        let head = shown(&self.buffer.text()[self.buffer.row_start(self.buffer.row_at(s.start))..s.start]).into_owned();
        let tail = shown(&self.buffer.text()[s.end..self.buffer.row_range(self.buffer.row_at(s.end)).end.max(s.end)]).into_owned();
        let at = head.len();
        (head + &tail, at)
    }

    fn row_view(&self, view: usize, r: usize, measure: &dyn Measure) -> RowView {
        let b = &self.buffer;
        let (range, row) = (b.row_range(r), b.row(r));
        let text = shown(row);
        let mut spans: Vec<(Kind, Range<usize>)> = vec![];
        let same = matches!(text, std::borrow::Cow::Borrowed(_));
        xml::lex(b.state(r), row, |kind, a, z| {
            let piece = if same { a..z } else { to_shown(row, a)..to_shown(row, z) };
            match spans.last_mut() {
                Some((k, last)) if *k == kind => last.end = piece.end,
                _ => spans.push((kind, piece)),
            }
        });
        let x = |at: usize| self.width(measure, &shown(&row[..at.clamp(range.start, range.end) - range.start]));
        let s = b.selection();
        let next = if r + 1 < b.row_count() { b.row_start(r + 1) } else { usize::MAX };
        let selected = (!s.is_empty() && s.start < next && s.end > range.start && !(s.start > range.end)).then(|| {
            let (a, mut z) = (x(s.start), x(s.end));
            // A selected line end shows as a letter's width of its own.
            if s.end >= next && next > range.end {
                z += self.metrics.advance;
            }
            (a, z - a)
        });
        let marks = b.marks_on(r);
        let mut marked: Vec<(f32, f32, Level)> = vec![];
        for m in marks {
            let (a, z) = (x(m.range.start), x(m.range.end));
            let w = (z - a).max(self.metrics.advance);
            // Several findings on one element draw once, the worst of them.
            match marked.iter_mut().find(|(oa, ow, _)| *oa == a && *ow == w) {
                Some(same) => same.2 = same.2.max(m.level),
                None => marked.push((a, w, m.level)),
            }
        }
        let line = b.line_of_row(r);
        let scope = [Level::Error, Level::Warning].into_iter().zip(&self.ghosts.scopes).find_map(|(level, scopes)| {
            let i = scopes.partition_point(|s| *s.end() < line);
            (!self.ghosts().is_empty() && scopes.get(i)?.contains(&line)).then_some(level)
        });
        RowView {
            view,
            ghost: None,
            scope,
            line: b.starts_line(r).then(|| b.line_of_row(r)),
            text: text.into_owned(),
            spans,
            fold: if b.folded(r) {
                Fold::Closed
            } else if b.foldable(r) {
                Fold::Open
            } else {
                Fold::No
            },
            level: marks.iter().map(|m| m.level).max(),
            selected: selected.filter(|(_, w)| *w > 0.),
            marked,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buffer::Mark;
    use crate::keys::{self, Key, Mods};

    /// Every letter 10 wide, a CJK one 20: as a real font has it for texts the layout must ask about.
    struct Font;
    impl Measure for Font {
        fn width(&self, shown: &str) -> f32 {
            shown.graphemes(true).map(|g| if g.starts_with(|c| c >= '\u{2e80}') { 20. } else { 10. }).sum()
        }
    }

    fn view(text: &str) -> View {
        let mut v = View::new(text.to_string(), 1 << 20);
        v.set_metrics(Metrics { line: 20., advance: 10., width: 400., height: 100., above: 0. });
        v
    }
    fn key(v: &mut View, key: Key, mods: Mods) -> Applied {
        v.apply(&keys::command(key, mods).unwrap(), &Font)
    }
    const NONE: Mods = Mods { control: false, alt: false, shift: false };
    const SHIFT: Mods = Mods { shift: true, ..NONE };

    #[test]
    fn typing_with_dead_keys_and_altgr() {
        let mut v = view("<n></n>");
        v.buffer.set_caret(3, false);
        // As a German, a French and a US-International keyboard send them.
        for t in ["ß", "ê", "@", "'s", "€"] {
            assert_eq!(key(&mut v, Key::Text(t), NONE), Applied::Edited);
        }
        key(&mut v, Key::Text("ą"), Mods { control: true, alt: true, shift: false });
        assert_eq!(v.buffer.text(), "<n>ßê@'s€ą</n>");
        key(&mut v, Key::Backspace, NONE);
        key(&mut v, Key::Left, SHIFT);
        key(&mut v, Key::Text("é"), NONE);
        assert_eq!(v.buffer.text(), "<n>ßê@'sé</n>");
    }

    #[test]
    fn a_cancelled_composition_leaves_everything_as_it_was() {
        let mut v = view("<n>old</n>");
        v.buffer.select(3..6);
        let before = v.buffer.revision();
        v.compose("´", None);
        assert_eq!(v.composing_line(), ("<n></n>".to_string(), 3));
        let f = v.frame(&Font);
        assert_eq!((f.composing, f.input), (Some((30., 10.)), None));
        // Keys belong to the input method meanwhile.
        assert_eq!(key(&mut v, Key::Backspace, NONE), Applied::Unchanged);
        v.compose("", None);
        assert_eq!((v.buffer.revision(), v.buffer.selection()), (before, 3..6));
        assert_eq!(v.commit("", &Font), Applied::Unchanged, "an empty commit takes nothing away");
        assert_eq!(v.buffer.text(), "<n>old</n>");
        v.compose("´", None);
        assert_eq!(v.commit("é", &Font), Applied::Edited);
        assert_eq!(v.buffer.text(), "<n>é</n>");
        v.buffer.undo();
        assert_eq!((v.buffer.text(), v.buffer.selection()), ("<n>old</n>", 3..6));
    }

    #[test]
    fn up_and_down_keep_their_column_over_short_rows_tabs_and_wide_letters() {
        let mut v = view("0123456789\n\n\tabcdefgh\n漢字漢字漢字x");
        v.buffer.set_caret(7, false);
        key(&mut v, Key::Down, NONE);
        assert_eq!(v.buffer.caret(), 11);
        key(&mut v, Key::Down, NONE);
        assert_eq!(&v.buffer.text()[v.buffer.caret()..v.buffer.caret() + 1], "d", "a tab is four wide");
        key(&mut v, Key::Down, NONE);
        let at = v.buffer.caret() - v.buffer.row_start(3);
        assert!(at == 9 || at == 12, "between the third and the fourth letter, not in one: {at}");
        for _ in 0..3 {
            key(&mut v, Key::Up, NONE);
        }
        assert_eq!(v.buffer.caret(), 7);
        key(&mut v, Key::Up, NONE);
        assert_eq!(v.buffer.caret(), 0);
    }

    #[test]
    fn end_stays_on_the_piece_of_a_long_line() {
        let mut v = view(&"x".repeat(5000));
        v.buffer.set_caret(10, false);
        key(&mut v, Key::End, NONE);
        assert_eq!(v.buffer.row_at(v.buffer.caret()), 0);
        key(&mut v, Key::Home, NONE);
        assert_eq!(v.buffer.caret(), 0);
    }

    #[test]
    fn enter_and_paste_take_the_documents_line_ends() {
        let mut v = view("<a>\r\n  <b/>\r\n</a>\r\n");
        v.buffer.set_caret(11, false);
        key(&mut v, Key::Enter, NONE);
        assert_eq!(v.buffer.text(), "<a>\r\n  <b/>\r\n  \r\n</a>\r\n");
        v.paste("1\n2\r\n3", &Font);
        assert_eq!(v.buffer.text(), "<a>\r\n  <b/>\r\n  1\r\n2\r\n3\r\n</a>\r\n");
        key(&mut v, Key::Backspace, NONE);
        key(&mut v, Key::Backspace, NONE);
        assert_eq!(v.buffer.text(), "<a>\r\n  <b/>\r\n  1\r\n2\r\n</a>\r\n", "Backspace takes a whole line end");
    }

    #[test]
    fn a_frame_holds_only_what_is_in_sight() {
        let mut v = view(&"<a>1</a>\n".repeat(1000));
        let f = v.frame(&Font);
        assert_eq!((f.rows.len(), f.first, f.thumb_at), (6, 0, 0.));
        key(&mut v, Key::End, Mods { control: true, ..NONE });
        let f = v.frame(&Font);
        assert_eq!(f.rows.last().unwrap().line, Some(1001));
        assert!(f.first > 990 && f.thumb_at > 0.99 && f.caret_view == 1000);
        assert!(f.rows.len() <= 6);
        v.scroll_by(0., -1e9);
        assert_eq!(v.frame(&Font).first, 0);
    }

    #[test]
    fn the_room_above_the_first_row_scrolls_away() {
        let mut v = view(&"a\n".repeat(50));
        v.set_metrics(Metrics { above: 6., ..v.metrics() });
        let f = v.frame(&Font);
        assert_eq!((f.first, f.shift, v.row_of_pointer(3.), v.row_of_pointer(25.), v.row_of_pointer(27.)), (0, -6., 0, 0, 1));
        v.scroll_by(0., 16.);
        let f = v.frame(&Font);
        assert_eq!((f.first, f.shift, v.row_of_pointer(9.), v.row_of_pointer(11.)), (0, 10., 0, 1));
        v.scroll_by(0., 1e9);
        let f = v.frame(&Font);
        assert_eq!((f.thumb_at, f.first + f.rows.len()), (1., 51));
        v.apply(&Command::Move { motion: Motion::TextStart, select: false }, &Font);
        assert_eq!(v.frame(&Font).shift, -6.);
    }

    #[test]
    fn what_is_missing_takes_rows_of_its_own() {
        let ghost = |line, tag: &str, level, scope| Ghost { line, indent: 2, tag: tag.into(), reason: "".into(), level, scope };
        let mut v = view("<a>\n<b>\n<c/>\n</b>\n<d/>\n</a>");
        v.set_ghosts(vec![ghost(5, "<x>", Level::Warning, None), ghost(3, "<y>", Level::Error, Some(2..=4)), ghost(5, "<z>", Level::Error, None)]);
        v.set_metrics(Metrics { height: 400., ..v.metrics() });
        let seen = |v: &mut View| -> Vec<String> { v.frame(&Font).rows.into_iter().map(|r| r.ghost.map_or(r.text, |g| g.tag)).collect() };
        assert_eq!(seen(&mut v), ["<a>", "<b>", "<y>", "<c/>", "</b>", "<x>", "<z>", "<d/>", "</a>"]);
        let f = v.frame(&Font);
        assert!(f.rows.iter().enumerate().all(|(i, r)| r.view == i));
        assert_eq!(
            f.rows.iter().map(|r| r.scope).collect::<Vec<_>>()[..6],
            [None, Some(Level::Error), Some(Level::Error), Some(Level::Error), Some(Level::Error), Some(Level::Warning)]
        );
        // The caret goes over them, and the pointer to the row above.
        v.buffer.set_caret(5, false);
        key(&mut v, Key::Down, NONE);
        assert_eq!((v.buffer.caret(), v.frame(&Font).caret_view), (9, 3));
        assert_eq!(v.place(v.buffer.row_start(4), &Font).0, 7);
        assert_eq!([0, 1, 2, 3, 6, 7, 8].map(|at| v.row_on_screen(at)), [0, 1, 1, 2, 3, 4, 5]);
        v.press(0., 45., false, &Font);
        assert_eq!(v.buffer.row_at(v.buffer.caret()), 1);
        assert_eq!((v.ghost_place(3, "<y>"), v.ghost_place(5, "<z>"), v.ghost_place(5, "<y>")), (Some(2), Some(6), None));
        // Folded away with the element they are in.
        v.buffer.fold(1);
        assert_eq!(seen(&mut v), ["<a>", "<b>", "</b>", "<x>", "<z>", "<d/>", "</a>"]);
        assert_eq!((v.ghost_place(3, "<y>"), v.ghost_place(5, "<z>")), (None, Some(4)));
        v.buffer.fold_all();
        // They are about this text only.
        v.buffer.unfold_all();
        key(&mut v, Key::Text("x"), NONE);
        assert_eq!(v.frame(&Font).rows.len(), 6);
        assert!(v.frame(&Font).rows.iter().all(|r| r.scope.is_none()));
        v.buffer.undo();
        assert_eq!(v.frame(&Font).rows.len(), 9);
        // At the very end, and scrolled.
        v.set_ghosts((0..50).map(|i| ghost(7, &i.to_string(), Level::Error, None)).collect());
        v.set_metrics(Metrics { height: 100., ..v.metrics() });
        v.scroll_to(1.);
        let f = v.frame(&Font);
        assert_eq!(f.rows.last().unwrap().ghost.as_ref().unwrap().tag, "49");
        assert_eq!(f.rows.last().unwrap().view, 55);
    }

    #[test]
    fn rows_show_their_selection_and_marks() {
        let mut v = view("<a>\n<b x='1'/>\n</a>");
        v.buffer.set_marks(vec![Mark { range: 7..12, level: Level::Warning, id: 0 }, Mark { range: 7..12, level: Level::Error, id: 1 }]);
        v.buffer.select(1..6);
        let f = v.frame(&Font);
        assert_eq!(f.rows[0].selected, Some((10., 30.)), "the line end counts for one letter");
        assert_eq!(f.rows[1].selected, Some((0., 20.)));
        assert_eq!(f.rows[2].selected, None);
        assert_eq!(f.rows[1].marked, [(30., 50., Level::Error)]);
        assert_eq!((f.rows[0].fold, f.rows[1].fold, f.rows[1].level), (Fold::Open, Fold::No, Some(Level::Error)));
        let input = f.input.unwrap();
        assert_eq!((input.text.as_str(), input.anchor, input.caret, input.line), ("<b x='1'/>", 0, 2, 2));
    }

    #[test]
    fn the_pointer_selects_and_scrolls() {
        let mut v = view(&"abc def\n".repeat(50));
        v.press(12., 25., false, &Font);
        assert_eq!(v.buffer.caret(), 9);
        v.drag(31., 45., &Font);
        assert_eq!(v.buffer.selection(), 9..19);
        for _ in 0..10 {
            v.drag(0., 500., &Font);
        }
        assert!(v.frame(&Font).first > 5);
        v.release();
        let caret = v.buffer.caret();
        v.drag(0., 0., &Font);
        assert_eq!(v.buffer.caret(), caret);
        v.scroll_to(0.);
        v.select_word(45., 5., &Font);
        assert_eq!(v.buffer.selected(), "def");
    }

    #[test]
    fn an_assistive_program_writes_the_row() {
        let mut v = view("a\n\tone two\nb");
        v.buffer.set_caret(4, false);
        assert_eq!(v.set_input_line("    one 2 two", &Font), Applied::Edited);
        assert_eq!(v.buffer.text(), "a\n\tone 2 two\nb");
        assert_eq!(v.set_input_line("    one 2 two", &Font), Applied::Unchanged);
    }

    #[test]
    fn a_refused_edit_says_so() {
        let mut v = View::new("abc".into(), 5);
        assert_eq!(v.paste("123", &Font), Applied::TooLong);
        assert_eq!(v.buffer.text(), "abc");
    }
}
