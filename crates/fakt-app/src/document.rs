//! One open invoice: its file, its text, and what was worked out about which text.

use crate::background::guarded;
use crate::checks::{Facts, Rules, Snapshot};
use crate::files::{self, Loaded, OnDisk};
use crate::findings::Findings;
use crate::session::Ticket;
use crate::why::Why;
use fakt_core::pdf::LoadedPdf;
use fakt_core::registry::rules_in_force;
use fakt_core::xml::ByteOrderMark;
use fakt_editor::{LineEnd, Revision, View};
use fakt_views::Language;
use fakt_views::actions::Syntax;
use fakt_views::findings::ValidationSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// Tells documents apart, also two of the same file.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct DocumentId(u64);

impl DocumentId {
    fn next() -> Self {
        static LAST: AtomicU64 = AtomicU64::new(0);
        DocumentId(LAST.fetch_add(1, Ordering::Relaxed) + 1)
    }
}

/// How the findings stand to the text.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Check {
    /// Not validated yet.
    Never,
    /// The findings are about the text as it is now, by the rules chosen now.
    Current,
    /// The text or the rules changed since.
    OutOfDate,
}

/// What of the document is on screen.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Showing {
    /// The PDF it was opened from.
    Pdf,
    Xml,
    /// The invoice drawn from its XML.
    Visual,
}

/// Something that was worked out, and the state of the document it is about.
struct About<T> {
    ticket: Ticket,
    what: T,
}

/// Tells one text from another without keeping it: a large invoice is in memory often enough.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Print {
    bytes: usize,
    hashes: [u64; 2],
}

impl Print {
    fn of(text: &str) -> Print {
        let hash = |salt: u8| {
            let mut hasher = DefaultHasher::new();
            (salt, text).hash(&mut hasher);
            hasher.finish()
        };
        Print { bytes: text.len(), hashes: [hash(0), hash(1)] }
    }
    fn is_of(&self, text: &str) -> bool {
        self.bytes == text.len() && *self == Print::of(text)
    }
}

/// An invoice the app converted from another.
#[derive(Clone, Debug)]
pub struct Made {
    /// What its tab is called.
    pub title: String,
    pub syntax: Syntax,
    /// Where to save it, for the user to change.
    pub suggested: PathBuf,
}

pub struct Document {
    id: DocumentId,
    pub view: View,
    pub showing: Showing,
    pub(crate) rules: Rules,
    /// The user chose them. Else they go by the kind of document.
    are_rules_chosen: bool,
    /// The file whose invoice this is: read last, or written last.
    file: Option<OnDisk>,
    /// Nothing for the opened invoice.
    made: Option<Made>,
    /// The user let this app write the file, so that Save need not ask again.
    ours: bool,
    mark: ByteOrderMark,
    pdf: Option<Arc<LoadedPdf>>,
    /// Counts the PDFs this was saved into: the findings about one are not about the next.
    container: u32,
    /// Of the text as it was a moment ago.
    facts: Arc<Facts>,
    /// The text they were made from.
    facts_of: Revision,
    saved: Revision,
    /// Of the text of `saved`, when that is known.
    saved_print: Option<Print>,
    /// The user asked for a validation, so later texts are checked too.
    pub(crate) follow: bool,
    checked: Option<About<Arc<Findings>>>,
    /// The time of day of that, such as "14:05".
    checked_at: String,
    /// Why the last validation gave no findings.
    failure: Option<About<Why>>,
    /// Whether the editor's marks are at the places the findings were made with.
    marks_moved: bool,
    selected: Option<usize>,
    /// Only the findings of this set are listed.
    filter: Option<ValidationSet>,
    visual: Option<About<Result<Arc<Vec<u8>>, Why>>>,
}

impl Document {
    /// `stop` tells that nobody wants it any more.
    pub fn open(path: &Path, stop: &dyn Fn() -> bool) -> Result<Document, Why> {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        guarded(|| {
            let Loaded { text, mark, pdf, file } = files::read(&path, stop)?;
            if stop() {
                return Err(files::stopped());
            }
            let bytes = files::to_bytes(&text, mark)?;
            let mut document = Document::new(text, mark, None);
            document.set_facts(Facts::of(&bytes, pdf.as_deref(), None));
            document.showing = match &pdf {
                Some(_) => Showing::Pdf,
                // There is a picture only of a CII or UBL invoice.
                None if document.can_visualize() && document.facts.analysis.as_ref().is_some_and(|a| !a.summary.syntax_id.is_empty()) => Showing::Visual,
                None => Showing::Xml,
            };
            document.pdf = pdf;
            document.file = Some(file);
            Ok(document)
        })?
    }

    /// An invoice the app made, which has no file yet.
    pub fn generated(made: Made, text: String) -> Document {
        let syntax = made.syntax;
        let mut document = Document::new(text, ByteOrderMark::None, Some(made));
        document.set_facts(Facts::of(document.view.buffer.text().as_bytes(), None, Some(syntax)));
        document
    }

    fn new(text: String, mark: ByteOrderMark, made: Option<Made>) -> Document {
        let view = View::new(text, files::text_limit(mark));
        Document {
            id: DocumentId::next(),
            saved: view.buffer.revision(),
            saved_print: Some(Print::of(view.buffer.text())),
            showing: Showing::Xml,
            rules: Rules::default(),
            are_rules_chosen: false,
            file: None,
            made,
            ours: false,
            mark,
            pdf: None,
            container: 0,
            facts: Arc::default(),
            facts_of: view.buffer.revision(),
            view,
            follow: false,
            checked: None,
            checked_at: String::new(),
            failure: None,
            marks_moved: false,
            selected: None,
            filter: None,
            visual: None,
        }
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }
    /// Says all there is about it in another language.
    pub(crate) fn set_language(&mut self, language: Language) {
        // It is drawn in the language of the app.
        self.visual = None;
        if let Some(made) = &mut self.made {
            made.title = fakt_views::actions::converted_title(language, made.syntax).into();
        }
        self.set_words(language);
    }

    /// Has the findings explain what is missing in this language. They may have been asked for in another one,
    /// or be about an earlier text that the user just went back to.
    pub(crate) fn set_words(&mut self, language: Language) {
        let is_of_text = |c: &&mut About<Arc<Findings>>| c.ticket.revision == self.view.buffer.revision();
        if let Some(c) = self.checked.as_mut().filter(is_of_text).filter(|c| c.what.language != language) {
            let ghosts = c.what.ghosts_in(language, self.view.buffer.text());
            let findings = Arc::make_mut(&mut c.what);
            (findings.ghosts, findings.language) = (ghosts.clone(), language);
            findings.translate(language);
            self.view.set_ghosts(ghosts);
        }
    }

    /// The file this is about; none for an invoice the app made and nobody saved.
    pub fn path(&self) -> Option<&Path> {
        self.file.as_ref().map(|f| f.path.as_path())
    }
    /// Whether it was read from this file with this in it.
    pub fn is_of(&self, file: &OnDisk) -> bool {
        self.file.as_ref().is_some_and(|f| f.path == file.path && f.is_same(file))
    }
    pub fn name(&self) -> String {
        self.path().map_or_else(|| self.title(), |p| p.file_name().unwrap_or_default().to_string_lossy().into_owned())
    }
    /// What its tab is called.
    pub fn title(&self) -> String {
        self.made.as_ref().map_or_else(|| self.name(), |m| m.title.clone())
    }
    /// Nothing for the opened invoice.
    pub fn made(&self) -> Option<&Made> {
        self.made.as_ref()
    }
    pub fn pdf(&self) -> Option<&Arc<LoadedPdf>> {
        self.pdf.as_ref()
    }
    /// Such as "EN 16931 (Comfort)"; empty when the XML says nothing known.
    pub fn profile(&self) -> &str {
        self.facts.analysis.as_ref().map_or("", |a| &a.summary.profile_name)
    }
    /// What the invoice says about itself. It is another one whenever that may have changed.
    pub fn facts(&self) -> &Arc<Facts> {
        &self.facts
    }
    pub(crate) fn are_facts_current(&self) -> bool {
        self.facts_of == self.view.buffer.revision()
    }
    /// Whether the app can draw such a document.
    pub fn can_visualize(&self) -> bool {
        !self.facts.is_cdar()
    }
    pub fn rules(&self) -> &Rules {
        &self.rules
    }
    /// Checks it by these from now on, whatever kind of document it becomes. The standard ones leave the
    /// choice to the app again.
    pub(crate) fn choose_rules(&mut self, rules: Rules) {
        self.are_rules_chosen = rules != Rules::default();
        self.rules = if self.are_rules_chosen { rules } else { self.facts.rules() };
        self.text_changed();
    }
    /// Those of the text as it is now.
    pub(crate) fn set_facts(&mut self, facts: Facts) {
        self.facts_of = self.view.buffer.revision();
        // Half a tag typed says nothing about the invoice: what was known of it stays.
        let facts = if facts.is_broken { Facts { is_broken: true, ..Facts::clone(&self.facts) } } else { facts };
        if !self.are_rules_chosen {
            self.rules = facts.rules();
        }
        self.facts = Arc::new(facts);
        if self.showing == Showing::Visual && !self.can_visualize() {
            self.showing = Showing::Xml;
        }
        self.text_changed();
    }
    /// Such as "UTF-8 (BOM), CRLF".
    pub fn format(&self) -> String {
        let lines = match self.view.buffer.line_end() {
            LineEnd::Lf => "LF",
            LineEnd::CrLf => "CRLF",
        };
        format!("{}, {lines}", fakt_core::xml::encoding_name(self.view.buffer.text(), self.mark))
    }
    pub fn is_edited(&self) -> bool {
        self.view.buffer.revision() != self.saved
    }
    /// Whether closing it loses something.
    pub fn is_changed(&self) -> bool {
        self.file.is_none() || self.is_edited()
    }

    /// The state the document is in now.
    pub fn ticket(&self) -> Ticket {
        Ticket { document: self.id, revision: self.view.buffer.revision(), container: self.container, rules: self.rules.clone(), in_force: rules_in_force() }
    }

    pub(crate) fn snapshot(&mut self, language: Language) -> Snapshot {
        // Undo must be able to come back to exactly this text.
        self.view.buffer.seal();
        Snapshot {
            ticket: self.ticket(),
            text: self.view.buffer.text().to_string(),
            mark: self.mark,
            name: if self.pdf.is_some() && self.is_edited() { "edited.xml".into() } else { self.name() },
            pdf: self.pdf.clone(),
            made: self.made.as_ref().map(|m| m.syntax),
            changed: self.is_edited(),
            language,
        }
    }

    /// Takes the text as it was formatted from the one there is now. One undo brings that back.
    pub(crate) fn set_formatted(&mut self, formatted: &str) -> Result<(), Why> {
        let buffer = &mut self.view.buffer;
        let new = buffer.line_end().apply(formatted);
        // The caret stays between the same letters; only the blanks around them are other ones.
        let letters = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
        let behind = letters(&buffer.text()[buffer.caret()..]);
        let mut left = letters(&new).saturating_sub(behind);
        let caret = new.char_indices().find(|(_, c)| {
            let is_there = left == 0 && !c.is_whitespace();
            left = left.saturating_sub(usize::from(!c.is_whitespace()));
            is_there
        });
        let caret = caret.map_or(new.len(), |(at, _)| at);
        // The editor's limit is a lower one for some encodings, and the line ends count too.
        if new != buffer.text() && !buffer.edit(0..buffer.text().len(), &new, false) {
            return Err(files::too_large());
        }
        buffer.set_caret(caret, false);
        Ok(())
    }

    // Saving.

    /// The document's file, and whether the user let the app write it before.
    pub(crate) fn file(&self) -> Option<(&OnDisk, bool)> {
        self.file.as_ref().map(|f| (f, self.ours))
    }
    pub fn extension(&self) -> &'static str {
        if self.pdf.is_some() { "pdf" } else { "xml" }
    }
    /// A name to suggest for a new file, such as `invoice-copy.xml` for "copy".
    pub fn suggested_name(&self, suffix: &str, extension: &str) -> String {
        let name = PathBuf::from(self.name());
        format!("{}-{suffix}.{extension}", name.file_stem().unwrap_or_default().to_string_lossy())
    }

    /// The document is about this file from now on.
    pub(crate) fn set_saved(&mut self, file: OnDisk, pdf: Option<Arc<LoadedPdf>>, ticket: &Ticket) {
        let is_same = match (&self.pdf, &pdf) {
            (Some(before), Some(now)) => Arc::ptr_eq(&before.bytes, &now.bytes),
            (before, now) => before.is_none() && now.is_none(),
        };
        self.container += u32::from(!is_same);
        let before = self.name();
        self.file = Some(file);
        let now = self.name();
        if let Some(c) = self.checked.as_mut().filter(|_| now != before) {
            Arc::make_mut(&mut c.what).report.rename_source(|name| name == before, &now);
        }
        self.ours = true;
        self.pdf = pdf;
        self.saved_print = (self.view.buffer.revision() == ticket.revision).then(|| Print::of(self.view.buffer.text()));
        self.saved = ticket.revision;
    }

    // Findings.

    /// Whether a check of the text says all there is. A PDF nobody edited is checked as a whole.
    pub(crate) fn is_checked_by_text(&self) -> bool {
        self.pdf.is_none() || self.is_edited()
    }

    pub fn check(&self) -> Check {
        match &self.checked {
            None => Check::Never,
            Some(c) if c.ticket == self.ticket() => Check::Current,
            Some(_) => Check::OutOfDate,
        }
    }
    /// Whether the findings are about this very text, by whichever rules.
    pub fn is_checked_text(&self) -> bool {
        self.checked.as_ref().is_some_and(|c| c.ticket.revision == self.view.buffer.revision())
    }
    pub fn findings(&self) -> Option<&Arc<Findings>> {
        self.checked.as_ref().map(|c| &c.what)
    }
    /// The findings with the rules they were found by, and the time of day.
    pub fn last_run(&self) -> Option<(&Findings, &Rules, &str)> {
        self.checked.as_ref().map(|c| (&*c.what, &c.ticket.rules, self.checked_at.as_str()))
    }
    /// Why the text as it is now could not be validated.
    pub fn failure(&self) -> Option<&Why> {
        self.failure.as_ref().filter(|f| f.ticket == self.ticket()).map(|f| &f.what)
    }

    /// Takes findings made from the text as it is now, or why there are none.
    pub(crate) fn set_findings(&mut self, result: Result<Findings, Why>) {
        let findings = match result {
            Ok(findings) => findings,
            Err(what) => {
                self.failure = Some(About { ticket: self.ticket(), what });
                return;
            }
        };
        self.failure = None;
        // The same finding stays selected when it is still there.
        let before = self.selected.and_then(|i| self.findings().filter(|f| i < f.items.len()).map(|f| (f.issue(i).code.clone(), self.place_of(i))));
        self.view.buffer.set_marks(findings.marks());
        self.marks_moved = false;
        self.view.set_ghosts(findings.ghosts.clone());
        self.filter = self.filter.filter(|set| findings.sets.iter().any(|s| s.group.set == *set));
        self.checked = Some(About { ticket: self.ticket(), what: Arc::new(findings) });
        self.checked_at = fakt_views::time_of_day();
        self.selected = before.and_then(|(code, place)| {
            let findings = self.findings()?;
            self.listed().find(|i| findings.issue(*i).code == code && self.place_of(*i) == place)
        });
    }

    /// To be called after every change of the text. Undoing back to the text that was validated brings its
    /// findings back in force, at their first places. Typing back to the saved text is as good as undoing: nothing
    /// is unsaved then.
    pub(crate) fn text_changed(&mut self) {
        if self.is_edited() && self.saved_print.is_some_and(|p| p.is_of(self.view.buffer.text())) {
            self.view.buffer.is_again(self.saved);
        }
        match (&self.checked, self.check()) {
            (Some(c), Check::Current) if self.marks_moved => {
                self.view.buffer.set_marks(c.what.marks());
                self.marks_moved = false;
            }
            (Some(_), Check::OutOfDate) => self.marks_moved = true,
            _ => {}
        }
    }

    /// The place of finding `i` in the text as it is now.
    pub fn place_of(&self, i: usize) -> Option<usize> {
        let missing = self.findings()?.items.get(i).filter(|f| f.missing.is_some());
        if let Some(f) = missing {
            // It is known as long as the text is what it was missing from.
            let is_there = self.checked.as_ref()?.ticket.revision == self.view.buffer.revision();
            return f.range.as_ref().filter(|_| is_there).map(|r| r.start.min(self.view.buffer.text().len()));
        }
        self.view.buffer.marks().iter().find(|m| m.id == i).map(|m| m.range.start)
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Whose findings are listed; nothing for all.
    pub fn filter(&self) -> Option<ValidationSet> {
        self.filter
    }
    /// Lists only one set's findings, or all.
    pub fn set_filter(&mut self, filter: Option<ValidationSet>) {
        self.filter = filter;
        if self.selected.is_some_and(|i| !self.listed().contains(&i)) {
            self.selected = None;
        }
    }
    /// The findings that are listed: those of a set lie together.
    pub fn listed(&self) -> Range<usize> {
        let Some(findings) = self.findings() else { return 0..0 };
        let set = self.filter.and_then(|set| findings.sets.iter().find(|s| s.group.set == set));
        set.map_or(0..findings.items.len(), |s| s.items.clone())
    }

    /// Selects a finding, puts the caret on it and returns whether it has a place in the text.
    pub fn select(&mut self, i: Option<usize>) -> bool {
        self.selected = i.filter(|i| self.findings().is_some_and(|f| *i < f.items.len()));
        if self.selected.is_some_and(|i| !self.listed().contains(&i)) {
            self.filter = None;
        }
        match self.selected.and_then(|i| self.place_of(i)) {
            Some(at) => {
                self.view.buffer.set_caret(at, false);
                true
            }
            None => false,
        }
    }

    /// The finding after or before the selected one, around the ends; the first or the last without one.
    pub fn step(&self, forward: bool) -> Option<usize> {
        let listed = self.listed();
        let (first, count) = (listed.start, listed.len());
        if count == 0 {
            return None;
        }
        Some(match (self.selected, forward) {
            (None, true) => first,
            (None, false) => first + count - 1,
            (Some(i), true) => first + (i - first + 1) % count,
            (Some(i), false) => first + (i - first + count - 1) % count,
        })
    }

    // The picture drawn from the XML.

    /// The PDF drawn from the text as it is now, or why there is none; nothing when it was not drawn yet.
    pub fn visual(&self) -> Option<Result<&Arc<Vec<u8>>, &Why>> {
        self.visual.as_ref().filter(|v| v.ticket.revision == self.view.buffer.revision()).map(|v| v.what.as_ref())
    }
    pub(crate) fn set_visual(&mut self, result: Result<Vec<u8>, Why>) {
        self.visual = Some(About { ticket: self.ticket(), what: result.map(Arc::new) });
    }
}
