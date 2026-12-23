//! One open invoice: its file, its text, and what the last validation said about which text.

use crate::files;
use crate::findings::Findings;
use fakt_core::xml::ByteOrderMark;
use fakt_editor::{LineEnd, Revision, View};
use std::hash::Hasher;
use std::path::{Path, PathBuf};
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
    /// The findings are about the text as it is now.
    Current,
    /// The text changed since; the findings are about what it was.
    OutOfDate,
}

/// The findings, and the text they are about.
struct Checked {
    findings: Findings,
    revision: Revision,
}

/// The copy the app wrote last, and what it wrote.
struct Written {
    path: PathBuf,
    size: u64,
    digest: u64,
}

impl Written {
    fn new(path: PathBuf, bytes: &[u8]) -> Written {
        Written { path, size: bytes.len() as u64, digest: digest(bytes) }
    }
    fn is_untouched(&self) -> bool {
        // Read, not told by its date: programs that sync or restore files can keep that.
        std::fs::metadata(&self.path).is_ok_and(|m| m.len() == self.size) && std::fs::read(&self.path).is_ok_and(|b| digest(&b) == self.digest)
    }
}

fn digest(bytes: &[u8]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    hasher.write(bytes);
    hasher.finish()
}

pub struct Document {
    id: DocumentId,
    pub view: View,
    /// The file that was opened. The app never writes to it.
    source: PathBuf,
    /// Where `source` led when it was opened: it can be a link, and that can change.
    source_file: PathBuf,
    copy: Option<Written>,
    mark: ByteOrderMark,
    saved: Revision,
    checked: Option<Checked>,
    /// Whether the editor's marks are at the places the findings were made with.
    marks_moved: bool,
    selected: Option<usize>,
}

impl Document {
    pub fn open(path: &Path) -> Result<Document, String> {
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        let source_file = path.canonicalize().unwrap_or_else(|_| path.clone());
        let files::Loaded { text, mark } = files::read(&path)?;
        let view = View::new(text, files::text_limit(mark));
        Ok(Document {
            id: DocumentId::next(),
            saved: view.buffer.revision(),
            view,
            source: path,
            source_file,
            copy: None,
            mark,
            checked: None,
            marks_moved: false,
            selected: None,
        })
    }

    pub fn id(&self) -> DocumentId {
        self.id
    }
    /// The file whose text this is: the last copy saved, else the file opened.
    pub fn path(&self) -> &Path {
        self.copy.as_ref().map_or(&self.source, |c| &c.path)
    }
    pub fn name(&self) -> String {
        self.path().file_name().unwrap_or_default().to_string_lossy().into_owned()
    }
    pub fn mark(&self) -> ByteOrderMark {
        self.mark
    }
    /// Such as "UTF-8 (BOM), CRLF".
    pub fn format(&self) -> String {
        let lines = match self.view.buffer.line_end() {
            LineEnd::Lf => "LF",
            LineEnd::CrLf => "CRLF",
        };
        format!("{}, {lines}", fakt_core::xml::encoding_name(self.view.buffer.text(), self.mark))
    }
    pub fn is_changed(&self) -> bool {
        self.view.buffer.revision() != self.saved
    }

    // Saving.

    /// The copy that Save can write again without asking: one this app wrote, and nobody changed since.
    pub fn own_copy(&self) -> Option<&Path> {
        self.copy.as_ref().filter(|c| c.is_untouched()).map(|c| c.path.as_path())
    }

    /// A name to suggest for a new copy.
    pub fn suggested_name(&self) -> String {
        match &self.copy {
            Some(_) => self.name(),
            None => format!("{}-edited.xml", self.source.file_stem().unwrap_or_default().to_string_lossy()),
        }
    }

    /// Writes the text to `path`, which becomes the document's file. The file that was opened is refused.
    pub fn save_as(&mut self, path: &Path) -> Result<(), String> {
        let target = files::target_of(path)?;
        if [&self.source, &self.source_file].into_iter().any(|s| files::same_file(&target, s)) {
            return Err("The invoice you opened is kept as it is. Choose another name for the edited one.".into());
        }
        let bytes = files::to_bytes(self.view.buffer.text(), self.mark)?;
        let path = fakt_core::document::save_xml_without_validation(&target, &bytes).map_err(|e| e.to_string())?;
        self.copy = Some(Written::new(path, &bytes));
        self.view.buffer.seal();
        self.saved = self.view.buffer.revision();
        Ok(())
    }

    // Findings.

    pub fn check(&self) -> Check {
        match &self.checked {
            None => Check::Never,
            Some(c) if c.revision == self.view.buffer.revision() => Check::Current,
            Some(_) => Check::OutOfDate,
        }
    }
    pub fn findings(&self) -> Option<&Findings> {
        self.checked.as_ref().map(|c| &c.findings)
    }

    /// Takes findings made from the text as it is now.
    pub(crate) fn set_findings(&mut self, findings: Findings) {
        // The same finding stays selected when it is still there.
        let before = self.selected.and_then(|i| self.findings()?.items.get(i).map(|f| (f.code.clone(), self.place_of(i))));
        self.view.buffer.set_marks(findings.marks());
        self.marks_moved = false;
        self.checked = Some(Checked { findings, revision: self.view.buffer.revision() });
        self.selected = before.and_then(|(code, place)| {
            let items = &self.findings()?.items;
            (0..items.len()).find(|i| items[*i].code == code && self.place_of(*i) == place)
        });
    }

    /// To be called after every change of the text. Undoing back to the text that was validated brings its
    /// findings back in force, at their first places.
    pub(crate) fn text_changed(&mut self) {
        match (&self.checked, self.check()) {
            (Some(c), Check::Current) if self.marks_moved => {
                self.view.buffer.set_marks(c.findings.marks());
                self.marks_moved = false;
            }
            (Some(_), Check::OutOfDate) => self.marks_moved = true,
            _ => {}
        }
    }

    /// The place of finding `i` in the text as it is now.
    pub fn place_of(&self, i: usize) -> Option<usize> {
        self.view.buffer.marks().iter().find(|m| m.id == i).map(|m| m.range.start)
    }

    pub fn selected(&self) -> Option<usize> {
        self.selected
    }

    /// Selects a finding, puts the caret on it and returns whether it has a place in the text.
    pub fn select(&mut self, i: Option<usize>) -> bool {
        self.selected = i.filter(|i| self.findings().is_some_and(|f| *i < f.items.len()));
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
        let count = self.findings()?.items.len();
        if count == 0 {
            return None;
        }
        Some(match (self.selected, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(i), true) => (i + 1) % count,
            (Some(i), false) => (i + count - 1) % count,
        })
    }
}
