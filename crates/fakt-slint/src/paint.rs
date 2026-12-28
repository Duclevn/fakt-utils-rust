//! Puts a [`fakt_editor::Frame`] on screen. Only the rows that look different from what is on screen
//! already are set again: Slint draws exactly those.

use crate::{AppWindow, EditorRow, RowFold, RowPart, Theme};
use fakt_editor::view::Fold;
use fakt_editor::{Frame, Kind, Level, Measure, Metrics, RowView};
use fakt_views::Language;
use slint::{ComponentHandle, Model, ModelRc, StyledText, VecModel};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// The text size at 100%, how much higher a row is, and the room over the first one.
const FONT: f32 = 12.6;
const LINE: f32 = 17. / 12.6;
const ABOVE: f32 = 6.;

/// Asks Slint for the widths of texts, through a text in the window that nobody sees.
pub struct Font {
    ui: slint::Weak<AppWindow>,
    pub advance: f32,
    known: RefCell<HashMap<String, f32>>,
}

impl Font {
    fn new(ui: &AppWindow) -> Font {
        // A long text, so that rounding does not show.
        ui.set_probe("0".repeat(1000).into());
        Font { ui: ui.as_weak(), advance: ui.get_probe_width() / 1000., known: RefCell::default() }
    }
}

impl Measure for Font {
    fn width(&self, shown: &str) -> f32 {
        if shown.is_empty() {
            return 0.;
        }
        if let Some(width) = self.known.borrow().get(shown) {
            return *width;
        }
        let Some(ui) = self.ui.upgrade() else { return 0. };
        // Blanks at the end of a text do not count, so there is something behind them.
        ui.set_probe(format!("{shown}|").into());
        let width = ui.get_probe_width() - self.advance;
        let mut known = self.known.borrow_mut();
        // Enough for the rows in sight; forgotten all at once, which costs one frame.
        if known.len() > 2000 {
            known.clear();
        }
        known.insert(shown.to_string(), width);
        width
    }
}

impl Font {
    /// Keeps nothing of the texts it measured.
    fn forget(&self) {
        self.known.take();
        if let Some(ui) = self.ui.upgrade() {
            ui.set_probe(slint::SharedString::default());
        }
    }
}

pub struct Painter {
    pub font: Font,
    line: f32,
    percent: u32,
    /// Pixels in a unit of length: the display's.
    scale: f32,
    rows: Rc<VecModel<EditorRow>>,
    /// What each slot shows. A row's slot is its place modulo their number, so a row keeps its slot while
    /// the text scrolls.
    shown: Vec<Option<RowView>>,
    colours: Colours,
}

/// The colours of the theme, as Slint's Markdown takes them.
#[derive(Default)]
struct Colours {
    punctuation: String,
    tag: String,
    prefix: String,
    processing: String,
    attribute: String,
    value: String,
    comment: String,
    cdata: String,
    folded: String,
}

impl Colours {
    fn of(ui: &AppWindow) -> Colours {
        let theme = ui.global::<Theme>();
        let name = |c: slint::Color| format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue());
        Colours {
            punctuation: name(theme.get_xml_punctuation()),
            tag: name(theme.get_xml_tag()),
            prefix: name(theme.get_xml_prefix()),
            processing: name(theme.get_xml_processing()),
            attribute: name(theme.get_xml_attribute()),
            value: name(theme.get_xml_value()),
            comment: name(theme.get_xml_comment()),
            cdata: name(theme.get_xml_cdata()),
            folded: name(theme.get_card_soft()),
        }
    }
    fn get(&self, kind: Kind) -> Option<&str> {
        match kind {
            Kind::Text => None,
            Kind::Punctuation => Some(&self.punctuation),
            Kind::Tag => Some(&self.tag),
            Kind::Meta => Some(&self.processing),
            Kind::Attribute => Some(&self.attribute),
            Kind::Value => Some(&self.value),
            Kind::Comment => Some(&self.comment),
            Kind::Cdata => Some(&self.cdata),
        }
    }
}

impl Painter {
    pub fn new(ui: &AppWindow) -> Painter {
        let rows = Rc::new(VecModel::default());
        ui.set_rows(ModelRc::from(rows.clone()));
        let mut painter = Painter { font: Font::new(ui), line: 0., percent: 100, scale: 0., rows, shown: vec![], colours: Colours::of(ui) };
        painter.set_zoom(ui, 100);
        painter
    }

    /// The theme is another one.
    pub fn take_colours(&mut self, ui: &AppWindow) {
        self.colours = Colours::of(ui);
        self.forget();
    }

    pub fn zoom(&self) -> u32 {
        self.percent
    }

    /// Follows the window to a display with another scale.
    pub fn check_scale(&mut self, ui: &AppWindow) {
        if self.scale != ui.window().scale_factor() {
            self.set_zoom(ui, self.percent);
        }
    }

    pub fn set_zoom(&mut self, ui: &AppWindow, percent: u32) {
        self.percent = percent;
        self.scale = ui.window().scale_factor();
        let size = FONT * percent as f32 / 100.;
        // Whole pixels, so that every row is drawn alike.
        self.line = (size * LINE * self.scale).round() / self.scale;
        ui.set_font_size(size);
        ui.set_line_height(self.line);
        ui.set_zoom(slint::format!("{percent}%"));
        self.font = Font::new(ui);
        self.forget();
    }

    /// Everything is drawn anew next time.
    pub fn forget(&mut self) {
        self.shown.clear();
        self.font.forget();
    }

    /// Lets go of the rows while no document is open.
    pub fn detach(&mut self) {
        self.shown = vec![];
        self.rows.set_vec(vec![]);
    }

    pub fn attach(&self, ui: &AppWindow) {
        if self.shown.is_empty() {
            ui.set_rows(ModelRc::from(self.rows.clone()));
        }
    }

    pub fn metrics(&self, ui: &AppWindow) -> Metrics {
        Metrics { line: self.line, advance: self.font.advance, width: ui.get_text_width(), height: ui.get_text_height(), above: ABOVE }
    }

    /// Sets the room for line numbers of a text with this many lines.
    pub fn gutter(&self, ui: &AppWindow, lines: usize) {
        ui.set_gutter(lines.to_string().len().max(3) as f32 * self.font.advance + 46.5);
    }

    pub fn draw(&mut self, ui: &AppWindow, lang: Language, frame: Frame) {
        let slots = (ui.get_text_height() / self.line).ceil().max(0.) as usize + 1;
        if self.shown.len() != slots {
            self.shown = vec![None; slots];
            self.rows.set_vec(vec![empty_row(); slots]);
        }
        ui.set_first(frame.first as i32);
        ui.set_shift(frame.shift);
        ui.set_left(frame.left);
        let mut rows = frame.rows.into_iter();
        for view in frame.first..frame.first + slots {
            let slot = view % slots;
            let row = rows.next();
            if self.shown[slot] != row {
                self.rows.set_row_data(slot, row.as_ref().map_or_else(empty_row, |r| self.row(r)));
                self.shown[slot] = row;
            }
        }
        ui.set_caret_view(frame.caret_view as i32);
        ui.set_caret_x(frame.caret_x);
        ui.set_thumb_at(frame.thumb_at);
        ui.set_thumb_size(frame.thumb_size);
        ui.set_across_at(frame.across_at);
        ui.set_across_size(frame.across_size);
        ui.set_composing(frame.composing.is_some());
        if let Some((x, width)) = frame.composing {
            ui.set_composing_x(x);
            ui.set_composing_width(width);
        }
        if let Some(input) = frame.input {
            // Only what differs: a text set anew would end what an input method is about to do.
            if ui.get_input_text() != input.text.as_str() {
                ui.set_input_text(input.text.into());
            }
            ui.invoke_select(input.anchor as i32, input.caret as i32);
            ui.set_input_label(lang.format("app.xml.line", &[&input.line.to_string()]).into());
        }
    }

    /// Whether the row in this place shows a line, and not what is missing.
    pub fn is_text(&self, view: usize) -> bool {
        self.shown.get(view % self.shown.len().max(1)).is_some_and(|row| row.as_ref().is_some_and(|r| r.view == view && r.ghost.is_none()))
    }

    fn row(&self, r: &RowView) -> EditorRow {
        let level = |level: Option<Level>| match level {
            None => 0,
            Some(Level::Warning) => 1,
            Some(Level::Error) => 2,
        };
        if let Some(ghost) = &r.ghost {
            return EditorRow {
                view: r.view as i32,
                x: ghost.indent as f32 * self.font.advance,
                level: level(Some(ghost.level)),
                ghost: true,
                ghost_tag: ghost.tag.as_str().into(),
                ghost_reason: ghost.reason.as_str().into(),
                ..EditorRow::default()
            };
        }
        let lead = r.text.len() - r.text.trim_start_matches(' ').len();
        let marked: Vec<RowPart> = r.marked.iter().map(|(x, width, level)| RowPart { x: *x, width: *width, error: *level == Level::Error }).collect();
        let (selected_x, selected_width) = r.selected.unwrap_or_default();
        EditorRow {
            view: r.view as i32,
            text: styled(r, lead, &self.colours),
            plain: r.text.as_str().into(),
            x: lead as f32 * self.font.advance,
            line: r.line.map(|n| slint::format!("{n}")).unwrap_or_default(),
            level: level(r.level),
            scope: level(r.scope),
            fold: match r.fold {
                Fold::No => RowFold::None,
                Fold::Open => RowFold::Open,
                Fold::Closed => RowFold::Closed,
            },
            selected_x,
            selected_width,
            marked: if marked.is_empty() { ModelRc::default() } else { ModelRc::new(VecModel::from(marked)) },
            ..EditorRow::default()
        }
    }
}

fn empty_row() -> EditorRow {
    EditorRow { view: -1, ..EditorRow::default() }
}

fn styled(row: &RowView, lead: usize, colours: &Colours) -> StyledText {
    StyledText::from_markdown(&markdown(row, lead, colours)).unwrap_or_else(|_| StyledText::from_plain_text(&row.text[lead..]))
}

/// The row in colours, without the `lead` blanks in front. Slint takes coloured text as Markdown only, so
/// every sign that could mean something there is escaped.
fn markdown(row: &RowView, lead: usize, colours: &Colours) -> String {
    let mut markdown = String::with_capacity(row.text.len() * 3);
    for (kind, range) in &row.spans {
        let text = &row.text[range.start.max(lead).min(range.end)..range.end];
        if text.is_empty() {
            continue;
        }
        // The prefix of a tag has a colour of its own.
        let prefix = if *kind == Kind::Tag { text.find(':').map_or(0, |i| i + 1) } else { 0 };
        for (colour, text) in [(Some(colours.prefix.as_str()), &text[..prefix]), (colours.get(*kind), &text[prefix..])] {
            let colour = colour.filter(|_| !text.trim().is_empty());
            if let Some(c) = colour {
                markdown.push_str("<font color=\"");
                markdown.push_str(c);
                markdown.push_str("\">");
            }
            for c in text.chars() {
                if c.is_ascii_punctuation() {
                    markdown.push('\\');
                }
                markdown.push(c);
            }
            if colour.is_some() {
                markdown.push_str("</font>");
            }
        }
    }
    if row.fold == Fold::Closed {
        markdown.push_str(&format!("<font color=\"{}\"> …</font>", colours.folded));
    }
    markdown
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_editor::View;

    /// Whatever is in a file, its rows must be Markdown that Slint takes: the fallback has no colours.
    #[test]
    fn every_row_is_valid_markdown() {
        struct Plain;
        impl Measure for Plain {
            fn width(&self, shown: &str) -> f32 {
                shown.chars().count() as f32 * 7.
            }
        }
        let text = "<a b=\"*_`#[x](y)\">1. # &amp; é ~~x~~ http://x.y <!-- > - --> </a>\n    - item | table\n\\<b>\\</b>\n\t+ 1) \u{1} $x$ ^y^ :smile:\n<![CDATA[ ** ]]>\n***\n===\n&lt;font&gt;\n\u{a0}\u{2028}x";
        let grey = || "#808080".to_string();
        let colours = Colours {
            punctuation: grey(),
            tag: grey(),
            prefix: grey(),
            processing: grey(),
            attribute: grey(),
            value: grey(),
            comment: grey(),
            cdata: grey(),
            folded: grey(),
        };
        let mut view = View::new(text.into(), 1 << 20);
        for row in view.frame(&Plain).rows {
            let lead = row.text.len() - row.text.trim_start_matches(' ').len();
            let all: String = row.spans.iter().map(|(_, r)| &row.text[r.clone()]).collect();
            assert_eq!(all, row.text);
            if let Err(e) = StyledText::from_markdown(&markdown(&row, lead, &colours)) {
                panic!("{:?}: {e:?}", row.text);
            }
        }
    }
}
