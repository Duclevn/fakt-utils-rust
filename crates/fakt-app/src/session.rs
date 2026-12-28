//! What is open, and the one rule for results of work in the background: a result counts only for the
//! document, the very text and the rules it was asked for.

use crate::background::{Newest, STACK, guarded};
use crate::checks::{Facts, Rules, Snapshot};
use crate::document::{Check, Document, DocumentId, Made};
use crate::files::{self, Embed, NotSaved, OnDisk, Target};
use crate::findings::Findings;
use crate::why::Why;
use fakt_core::pdf::LoadedPdf;
use fakt_core::registry::RulesInForce;
use fakt_core::update_check::UpdateNotice;
use fakt_editor::Revision;
use fakt_views::actions::{self, AnonymizedCopy, PdfCopy, Syntax};
use fakt_views::test_invoice_view::{self, Created, Form};
use fakt_views::{Language, desktop};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Names the state of a document that work is about: its text, the PDF around it, the rules chosen, and those
/// that apply by the date. No other text of any document has the same one.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ticket {
    pub(crate) document: DocumentId,
    pub(crate) revision: Revision,
    pub(crate) container: u32,
    pub(crate) rules: Rules,
    pub(crate) in_force: RulesInForce,
}

impl Ticket {
    pub fn document(&self) -> DocumentId {
        self.document
    }
    /// Whether it is the same text, in whatever PDF and by whatever rules.
    fn is_text_of(&self, other: &Ticket) -> bool {
        self.document == other.document && self.revision == other.revision
    }
}

/// What a save writes.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    /// The invoice as it is now.
    Invoice,
    /// The PDF's container built anew around the same invoice.
    Repaired,
    /// A signed PDF without its signatures, for tests.
    Unsigned,
}

/// A save that was checked. It goes from question to question before anything is written; only
/// [`Session::prepare_save`] makes one.
#[derive(Debug)]
pub struct Save {
    /// The text the user asked to save.
    ticket: Ticket,
    kind: Kind,
    target: Target,
    /// It goes over the file that was opened, which the user has not agreed to yet.
    replaces: Option<Original>,
    errors: usize,
    warnings: usize,
    /// The user saw the findings and saves anyway.
    allow_invalid: bool,
}

/// The file a save would write over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Original {
    /// Another program wrote to it since the app read or wrote it.
    pub is_touched: bool,
}

impl Save {
    pub fn document(&self) -> DocumentId {
        self.ticket.document
    }
    pub fn path(&self) -> &Path {
        self.target.path()
    }
    /// The user agrees to write over the original.
    pub fn over_original(self) -> News {
        Save { replaces: None, ..self }.next()
    }
    /// The user saves whatever the findings are.
    pub fn despite_findings(self) -> News {
        Save { allow_invalid: true, ..self }.next()
    }
    /// The next thing to ask, or that all was.
    fn next(self) -> News {
        match self.replaces {
            Some(original) => News::Replaces(self, original),
            None if self.errors > 0 && !self.allow_invalid => {
                let (errors, warnings) = (self.errors, self.warnings);
                News::Invalid(self, errors, warnings)
            }
            None => News::MaySave(self),
        }
    }
}

/// Work the user waits for. There is one at a time.
#[derive(Clone, PartialEq, Debug)]
pub enum Task {
    Opening(PathBuf),
    CheckingSave,
    Saving(PathBuf),
    /// To the other syntax.
    Converting(Syntax),
    /// To a hybrid PDF; true for one with the XRECHNUNG profile.
    ConvertingToPdf(bool),
    Anonymizing,
    Formatting,
    CreatingTestInvoice,
    CheckingForUpdates,
}

impl Task {
    /// Whether it can be given up. What writes a file goes on to its end.
    pub fn can_stop(&self) -> bool {
        !matches!(self, Task::Saving(_))
    }
}

/// A result from another thread. Only [`Session::accept`] decides whether it still counts.
pub struct Arrived(Work);

// Few exist at a time, and each is moved a few times only.
#[allow(clippy::large_enum_variant)]
enum Work {
    Findings(Ticket, Result<Findings, Why>),
    /// Drawn in this language.
    Visual(Ticket, Language, Result<Vec<u8>, Why>),
    Facts(Ticket, Facts),
    Task(u64, Done),
}

// Few exist at a time, and each is moved a few times only.
#[allow(clippy::large_enum_variant)]
enum Done {
    /// It met a fault nobody foresaw.
    Failed(Why),
    /// True when it is not there.
    Opened(PathBuf, Result<Box<Document>, Why>, bool),
    /// Nothing when there is nothing to save. The findings are there when they are new.
    SaveChecked(DocumentId, Result<Option<(Save, Option<Findings>)>, Why>),
    Saved(Save, Result<Written, NotSaved>),
    FileSaved(PathBuf, Result<(), NotSaved>),
    Converted(Ticket, Result<Box<Converted>, Why>),
    PdfMade(Result<PdfCopy, Why>),
    Anonymized(Result<AnonymizedCopy, Why>),
    Formatted(Ticket, Result<String, Why>),
    Created(Result<(Created, OnDisk), Why>),
    Updates(Result<UpdateNotice, Why>),
}

struct Converted {
    document: Document,
    lost: Lost,
    announce: &'static str,
}

/// What an invoice says that its converted copy does not.
#[derive(Clone, Debug, Default)]
pub struct Lost {
    pub title: String,
    pub text: String,
    /// Every value; the text names the first ones.
    pub values: Vec<String>,
}

struct Written {
    file: OnDisk,
    pdf: Option<Arc<LoadedPdf>>,
    facts: Facts,
    /// The check of the PDF, when it was built anew.
    findings: Option<Findings>,
}

/// What a result changed, for the window to act on.
pub enum News {
    /// It was about something that is gone.
    Nothing,
    /// What the user waited for came to nothing.
    Failed(Why),
    Validated(DocumentId),
    Visualized,
    /// The invoice says something else about itself now.
    Analyzed(DocumentId),
    /// It can be opened now with [`Session::show`], in place of what is open.
    Opened(Box<Document>),
    NotOpened {
        path: PathBuf,
        why: Why,
        is_gone: bool,
    },
    NothingToSave,
    /// The save goes over the original. The user decides.
    Replaces(Save, Original),
    /// The invoice may be saved: nothing stands against it.
    MaySave(Save),
    /// The invoice has so many errors and warnings. The user decides.
    Invalid(Save, usize, usize),
    Saved(Save),
    NotSaved(DocumentId, NotSaved),
    FileSaved(PathBuf),
    FileNotSaved(PathBuf, NotSaved),
    /// There is a new document, and it is shown. The user has to hear of what it lost.
    Converted {
        announce: &'static str,
        lost: Option<Lost>,
    },
    NotConverted(Task, Why),
    /// Files of their own; the documents are as they were.
    PdfMade(PdfCopy),
    Anonymized(AnonymizedCopy),
    /// The text is another one now, laid out anew.
    Formatted,
    /// To be opened, as long as it is still what was written.
    Created(Created, OnDisk),
    Updates(UpdateNotice),
}

type Deliver = Arc<dyn Fn(Arrived) + Send + Sync>;

pub struct Session {
    /// Of the texts the app makes.
    language: Language,
    /// The opened invoice first, then what the app made from it.
    documents: Vec<Document>,
    current: Option<DocumentId>,
    deliver: Deliver,
    validator: Newest<Snapshot>,
    visualizer: Newest<Snapshot>,
    analyzer: Newest<Snapshot>,
    /// What the validator and the visualizer work on now.
    validating: Option<Ticket>,
    visualizing: Option<Ticket>,
    task: Option<Running>,
    tasks: u64,
}

struct Running {
    number: u64,
    task: Task,
    turn: Arc<Turn>,
}

/// Settles who comes first: the user, who gives a task up, or the task, which writes its file.
#[derive(Default)]
struct Turn(AtomicU8);

impl Turn {
    const STOPPED: u8 = 1;
    const WRITING: u8 = 2;

    fn is_stopped(&self) -> bool {
        self.0.load(Ordering::Acquire) == Turn::STOPPED
    }
    /// The user gives the task up. False when it writes its file already: then its result counts.
    fn stop(&self) -> bool {
        self.0.compare_exchange(0, Turn::STOPPED, Ordering::AcqRel, Ordering::Acquire).is_ok()
    }
    /// The task is about to write its file. False when the user gave it up.
    fn may_write(&self) -> bool {
        !matches!(self.0.compare_exchange(0, Turn::WRITING, Ordering::AcqRel, Ordering::Acquire), Err(Turn::STOPPED))
    }
}

impl Session {
    /// `deliver` gets every result, on another thread; it has to bring it to [`Session::accept`] on the
    /// session's own.
    pub fn new(deliver: impl Fn(Arrived) + Send + Sync + 'static) -> Session {
        let deliver: Deliver = Arc::new(deliver);
        let (findings, visual, facts) = (deliver.clone(), deliver.clone(), deliver.clone());
        Session {
            language: Language::default(),
            documents: vec![],
            current: None,
            deliver,
            validator: Newest::new("validation", move |job: Snapshot, stop| {
                if let Some(result) = job.validate(&job.ticket.rules, stop) {
                    findings(Arrived(Work::Findings(job.ticket, result)));
                }
            }),
            visualizer: Newest::new("visualization", move |job: Snapshot, stop| {
                let result = job.visualize();
                if !stop() {
                    visual(Arrived(Work::Visual(job.ticket, job.language, result)));
                }
            }),
            analyzer: Newest::new("analysis", move |job: Snapshot, stop| {
                let result = job.facts();
                if !stop() {
                    facts(Arrived(Work::Facts(job.ticket, result)));
                }
            }),
            validating: None,
            visualizing: None,
            task: None,
            tasks: 0,
        }
    }

    /// The app speaks another language from now on.
    pub fn set_language(&mut self, language: Language) {
        // A picture under way is in the old one.
        self.visualizing = None;
        self.language = language;
        self.documents.iter_mut().for_each(|d| d.set_language(language));
    }

    // Documents.

    pub fn documents(&self) -> &[Document] {
        &self.documents
    }
    pub fn document(&self) -> Option<&Document> {
        self.documents.iter().find(|d| Some(d.id()) == self.current)
    }
    /// The opened invoice, whatever is shown.
    pub fn source(&self) -> Option<&Document> {
        self.documents.first()
    }
    pub fn document_mut(&mut self) -> Option<&mut Document> {
        let current = self.current;
        self.documents.iter_mut().find(|d| Some(d.id()) == current)
    }
    fn get(&mut self, id: DocumentId) -> Option<&mut Document> {
        self.documents.iter_mut().find(|d| d.id() == id)
    }

    /// Shows an opened invoice in place of all that is open.
    pub fn show(&mut self, document: Document) {
        self.close();
        self.add(document);
    }

    /// Adds something the app made from the invoice, and shows it.
    pub fn add(&mut self, document: Document) {
        self.current = Some(document.id());
        self.documents.push(document);
    }

    /// Shows another of the open documents. True when that is one.
    pub fn switch(&mut self, id: DocumentId) -> bool {
        let is_open = self.get(id).is_some();
        if is_open {
            self.current = Some(id);
        }
        is_open
    }

    /// Closes one document: the invoice with all that was made from it, or one of those.
    pub fn close_one(&mut self, id: DocumentId) {
        if self.documents.first().is_some_and(|d| d.id() == id) {
            return self.close();
        }
        let Some(i) = self.documents.iter().position(|d| d.id() == id) else { return };
        self.stop_for(|t| t.document == id);
        self.documents.remove(i);
        if self.current == Some(id) {
            // The one before it; the invoice itself is always there.
            self.current = Some(self.documents[i - 1].id());
        }
    }

    /// Closes all there is. A file still on its way does not come after that.
    pub fn close(&mut self) {
        self.stop_task();
        self.stop_for(|_| true);
        self.documents.clear();
        self.current = None;
        crate::memory::give_back();
    }

    fn stop_for(&mut self, which: impl Fn(&Ticket) -> bool) {
        if self.validating.take_if(|t| which(t)).is_some() {
            self.validator.cancel();
        }
        if self.visualizing.take_if(|t| which(t)).is_some() {
            self.visualizer.cancel();
        }
    }

    // Findings and pictures.

    /// Whether what is known of the current document is about another text than it has now.
    pub fn is_analysis_due(&self) -> bool {
        self.document().is_some_and(|d| !d.are_facts_current())
    }

    /// Validates the text as it is now, unless that is done or under way.
    pub fn validate(&mut self) {
        let Some(document) = self.document_mut() else { return };
        document.follow = true;
        let ticket = document.ticket();
        if document.check() == Check::Current {
            return;
        }
        if self.validating.as_ref() != Some(&ticket) {
            let language = self.language;
            let job = self.document_mut().expect("it is open").snapshot(language);
            self.validating = Some(ticket);
            self.validator.submit(job);
        }
    }

    /// Whether findings about the text as it is now are on their way.
    pub fn is_validating(&self) -> bool {
        self.validating.is_some() && self.validating == self.document().map(Document::ticket)
    }

    /// Whether the text as it is now is to be validated without being asked: the document was before.
    pub fn is_validation_due(&self) -> bool {
        self.document().is_some_and(|d| d.follow && d.check() != Check::Current && d.failure().is_none())
    }

    /// Checks the current document by other rules from now on.
    pub fn set_rules(&mut self, rules: Rules) {
        if let Some(d) = self.document_mut() {
            d.choose_rules(rules);
        }
    }

    /// Draws the invoice from the text as it is now, unless that is done or under way.
    pub fn visualize(&mut self) {
        let Some(document) = self.document_mut().filter(|d| d.visual().is_none()) else { return };
        let ticket = document.ticket();
        if self.visualizing.as_ref().is_none_or(|t| !t.is_text_of(&ticket)) {
            let language = self.language;
            let job = self.document_mut().expect("it is open").snapshot(language);
            self.visualizing = Some(ticket);
            self.visualizer.submit(job);
        }
    }

    /// To be called after every change of the current document's text.
    pub fn text_changed(&mut self) {
        let language = self.language;
        let Some(document) = self.document_mut() else { return };
        document.text_changed();
        document.set_words(language);
        let now = document.ticket();
        self.stop_for(|t| t.document == now.document && !t.is_text_of(&now));
    }

    /// Finds out what the text as it is now says about itself; [`News::Analyzed`] follows. To be called when
    /// the user pauses.
    pub fn analyze(&mut self) {
        let language = self.language;
        if let Some(document) = self.document_mut() {
            let job = document.snapshot(language);
            self.analyzer.submit(job);
        }
    }

    // Work the user waits for.

    /// What the user waits for now. Nothing else can start meanwhile, and the documents are not to change.
    pub fn task(&self) -> Option<&Task> {
        self.task.as_ref().map(|r| &r.task)
    }

    /// Gives up what the user waits for, if that can be. Its result will not count.
    pub fn stop_task(&mut self) -> bool {
        self.task.take_if(|r| r.task.can_stop() && r.turn.stop()).is_some()
    }

    /// Does `work`, unless the user waits for something else: then it is false, and nothing happens.
    fn start(&mut self, task: Task, work: impl FnOnce(&Turn) -> Done + Send + 'static) -> bool {
        if self.task.is_some() {
            return false;
        }
        self.tasks += 1;
        let (number, deliver, turn) = (self.tasks, self.deliver.clone(), Arc::new(Turn::default()));
        self.task = Some(Running { number, task, turn: turn.clone() });
        // One thread for each: one that hangs on a lost network drive holds up no other.
        let began = std::thread::Builder::new().name("task".into()).stack_size(STACK).spawn(move || {
            let done = guarded(|| work(&turn)).unwrap_or_else(Done::Failed);
            crate::memory::give_back();
            deliver(Arrived(Work::Task(number, done)));
        });
        if let Err(why) = began {
            (self.deliver)(Arrived(Work::Task(number, Done::Failed(Why::told(why)))));
        }
        true
    }

    /// Reads a file; [`News::Opened`] follows. False when the user waits for something else.
    pub fn open(&mut self, path: &Path) -> bool {
        let path = path.to_path_buf();
        self.start(Task::Opening(path.clone()), move |turn| {
            let opened = Document::open(&path, &|| turn.is_stopped()).map(Box::new);
            let is_gone = opened.is_err() && matches!(path.try_exists(), Ok(false));
            Done::Opened(path, opened, is_gone)
        })
    }

    /// Finds out whether anything stands against saving a document to `chosen`, or to its own file: the next
    /// thing to ask follows, or [`News::MaySave`]. Only the invoice itself goes into its own file. False
    /// when this cannot begin.
    pub fn prepare_save(&mut self, id: DocumentId, kind: Kind, chosen: Option<&Path>) -> bool {
        // An invoice the app made is saved again to the file the user chose for it before.
        let open = self.open_files(self.documents.iter().find(|d| d.id() == id && (d.made().is_some() || chosen.is_none())).map(Document::id));
        let language = self.language;
        let Some(document) = self.get(id) else { return false };
        let to = match (chosen, document.file()) {
            // It promises to keep the invoice, and makes a new container around it.
            _ if kind == Kind::Repaired && (document.pdf().is_none() || document.is_edited()) => return false,
            (Some(chosen), _) => To::Chosen { path: chosen.to_path_buf(), extension: document.extension(), open },
            (None, Some((file, ours))) if kind == Kind::Invoice => To::Own { file: file.clone(), ours, open },
            (None, _) => return false,
        };
        let is_known = document.check() == Check::Current && document.rules == Rules::default() && document.is_checked_by_text();
        let known = document.findings().filter(|_| is_known).map(|f| (f.errors, f.warnings));
        let job = document.snapshot(language);
        self.start(Task::CheckingSave, move |turn| Done::SaveChecked(id, prepare(&job, kind, to, known, &|| turn.is_stopped())))
    }

    /// Writes the invoice; [`News::Saved`] or [`News::NotSaved`] follows. False when the document
    /// is not what was checked any more, or not all was asked.
    pub fn save(&mut self, save: Save) -> bool {
        let is_ready = save.replaces.is_none() && (save.errors == 0 || save.allow_invalid);
        // A question can stay open until other rules apply.
        let is_same = |d: &&mut Document| {
            let now = d.ticket();
            now.is_text_of(&save.ticket) && now.container == save.ticket.container && now.in_force == save.ticket.in_force
        };
        let language = self.language;
        let Some(document) = self.get(save.ticket.document).filter(is_same).filter(|_| is_ready) else { return false };
        let job = document.snapshot(language);
        self.start(Task::Saving(save.path().to_path_buf()), move |_| {
            let written = guarded(|| write(&job, &save)).unwrap_or_else(|why| Err(NotSaved::Other(why)));
            Done::Saved(save, written)
        })
    }

    /// Writes the picture of the current document's text as it is now; [`News::FileSaved`] or
    /// [`News::FileNotSaved`] follows. False when there is none.
    pub fn save_visual(&mut self, chosen: &Path) -> bool {
        let Some(Ok(pdf)) = self.document().and_then(Document::visual) else { return false };
        let (pdf, chosen) = (pdf.clone(), chosen.to_path_buf());
        let open = self.open_files(None);
        self.start(Task::Saving(chosen.clone()), move |_| {
            let written = chosen_target(&chosen, "pdf", &open).map_err(NotSaved::Other).and_then(|target| {
                files::write(&target, &pdf)?;
                Ok(target.path().to_path_buf())
            });
            match written {
                Ok(path) => Done::FileSaved(path, Ok(())),
                Err(why) => Done::FileSaved(chosen, Err(why)),
            }
        })
    }

    // What the app makes from an invoice.

    /// The files a new one must not go over.
    fn open_files(&self, but: Option<DocumentId>) -> Vec<PathBuf> {
        self.documents.iter().filter(|d| Some(d.id()) != but).filter_map(Document::path).map(Path::to_path_buf).collect()
    }

    /// Converts the current document's text as it is now to the other syntax; [`News::Converted`] or
    /// [`News::NotConverted`] follows. False when this cannot begin.
    pub fn convert(&mut self, to: Syntax) -> bool {
        // The name comes from the opened invoice, also when a converted one goes back.
        let Some(source) = self.source().and_then(Document::path).map(Path::to_path_buf) else { return false };
        let is_other = |d: &&mut Document| d.facts().syntax().is_some_and(|s| s != to);
        let language = self.language;
        let Some(job) = self.document_mut().filter(is_other).map(|d| d.snapshot(language)) else { return false };
        let language = self.language;
        self.start(Task::Converting(to), move |_| {
            let converted = job.bytes().and_then(|xml| actions::convert_syntax(language, &xml, &source, to).map_err(Why::from));
            let converted = converted.map(|c| {
                let made = Made { title: c.title.into(), syntax: to, suggested: c.suggested_path };
                let lost = Lost { title: c.lost_title, text: c.lost_text.unwrap_or_default(), values: c.lost };
                Box::new(Converted { document: Document::generated(made, c.xml), lost, announce: c.announce })
            });
            Done::Converted(job.ticket, converted)
        })
    }

    /// Writes the current document's text as it is now as a new hybrid PDF; [`News::PdfMade`] follows.
    pub fn convert_to_pdf(&mut self, xrechnung: bool, chosen: &Path) -> bool {
        let language = self.language;
        let Some(job) = self.document_mut().filter(|d| d.facts().syntax().is_some()).map(|d| d.snapshot(language)) else { return false };
        let (open, chosen) = (self.open_files(None), chosen.to_path_buf());
        self.start(Task::ConvertingToPdf(xrechnung), move |turn| {
            Done::PdfMade(
                job.bytes().and_then(|xml| actions::convert_to_pdf_if(language, &xml, &chosen, xrechnung, &open, &|| turn.may_write()).map_err(Why::from)),
            )
        })
    }

    /// Writes the current document's text as it is now without what names people and firms;
    /// [`News::Anonymized`] follows. `pdf`: what it becomes when the chosen name does not say.
    pub fn anonymize(&mut self, pdf: bool, chosen: &Path) -> bool {
        let language = self.language;
        let Some(job) = self.document_mut().filter(|d| d.facts().syntax().is_some()).map(|d| d.snapshot(language)) else { return false };
        let (open, chosen) = (self.open_files(None), chosen.to_path_buf());
        self.start(Task::Anonymizing, move |turn| {
            Done::Anonymized(
                job.bytes().and_then(|xml| actions::anonymized_copy_if(language, &xml, &chosen, pdf, &open, &|| turn.may_write()).map_err(Why::from)),
            )
        })
    }

    /// Lays the current document's text as it is now out anew; [`News::Formatted`] or [`News::NotConverted`]
    /// follows.
    pub fn format(&mut self) -> bool {
        let language = self.language;
        let Some(job) = self.document_mut().map(|d| d.snapshot(language)) else { return false };
        self.start(Task::Formatting, move |_| Done::Formatted(job.ticket.clone(), job.format()))
    }

    /// Writes a test invoice; [`News::Created`] follows. What is open stays.
    pub fn create_test_invoice(&mut self, form: Form, chosen: &Path) -> bool {
        let (language, open, chosen) = (self.language, self.open_files(None), chosen.to_path_buf());
        self.start(Task::CreatingTestInvoice, move |turn| {
            let created = test_invoice_view::create_if(language, &form, &chosen, &open, &|| turn.may_write()).map_err(Why::from);
            Done::Created(created.map(|mut created| {
                let file = OnDisk::new(created.path.clone(), &std::mem::take(&mut created.bytes));
                (created, file)
            }))
        })
    }

    /// Asks which version is the newest; [`News::Updates`] follows.
    pub fn check_for_updates(&mut self) -> bool {
        let language = self.language;
        self.start(Task::CheckingForUpdates, move |_| Done::Updates(desktop::check_for_updates(language).map_err(Why::told)))
    }

    // Results.

    /// Takes a result. It changes nothing when it is about another document, another text or other rules
    /// than there are now.
    pub fn accept(&mut self, arrived: Arrived) -> News {
        match arrived.0 {
            Work::Findings(ticket, result) => {
                self.validating.take_if(|t| *t == ticket);
                let language = self.language;
                match self.get(ticket.document).filter(|d| d.ticket() == ticket) {
                    Some(document) => {
                        document.set_findings(result);
                        document.set_words(language);
                        News::Validated(ticket.document)
                    }
                    None => {
                        // Other rules apply since it began. The user still waits for the findings.
                        if self
                            .document()
                            .map(Document::ticket)
                            .is_some_and(|now| now.in_force != ticket.in_force && Ticket { in_force: now.in_force, ..ticket } == now)
                        {
                            self.validate();
                        }
                        News::Nothing
                    }
                }
            }
            Work::Visual(ticket, language, result) if language == self.language => {
                self.visualizing.take_if(|t| *t == ticket);
                match self.get(ticket.document).filter(|d| d.ticket().is_text_of(&ticket)) {
                    Some(document) => {
                        document.set_visual(result);
                        News::Visualized
                    }
                    None => News::Nothing,
                }
            }
            Work::Visual(..) => News::Nothing,
            // They tell of the PDF too.
            Work::Facts(ticket, facts) => {
                match self.get(ticket.document).filter(|d| d.ticket().is_text_of(&ticket) && d.ticket().container == ticket.container) {
                    Some(document) => {
                        document.set_facts(facts);
                        News::Analyzed(ticket.document)
                    }
                    None => News::Nothing,
                }
            }
            Work::Task(number, done) => match self.task.take_if(|r| r.number == number) {
                Some(running) => self.done(running.task, done),
                None => News::Nothing,
            },
        }
    }

    fn done(&mut self, task: Task, done: Done) -> News {
        match done {
            Done::Failed(why) => News::Failed(why),
            Done::Opened(_, Ok(document), _) => News::Opened(document),
            Done::Opened(path, Err(why), is_gone) => News::NotOpened { path, why, is_gone },
            Done::SaveChecked(_, Ok(None)) => News::NothingToSave,
            Done::SaveChecked(id, Err(why)) => News::NotSaved(id, NotSaved::Other(why)),
            Done::SaveChecked(id, Ok(Some((save, findings)))) => {
                let Some(document) = self.get(id).filter(|d| d.ticket().is_text_of(&save.ticket)) else { return News::Nothing };
                // Of a PDF nobody edited they are only a part: they say nothing about the PDF.
                if document.rules == Rules::default()
                    && document.ticket().in_force == save.ticket.in_force
                    && document.is_checked_by_text()
                    && let Some(findings) = findings
                {
                    document.set_findings(Ok(findings));
                }
                save.next()
            }
            Done::Saved(save, Ok(written)) => {
                let Some(document) = self.get(save.ticket.document) else { return News::Nothing };
                document.set_saved(written.file, written.pdf, &save.ticket);
                if document.ticket().is_text_of(&save.ticket) {
                    document.set_facts(written.facts);
                    if let Some(findings) = written.findings.filter(|_| document.rules == Rules::default()) {
                        document.set_findings(Ok(findings));
                    }
                }
                // What is under way may be about the PDF before it.
                let now = document.ticket();
                if self.validating.take_if(|t| t.document == now.document && *t != now).is_some() {
                    self.validator.cancel();
                }
                News::Saved(save)
            }
            Done::Saved(save, Err(why)) => News::NotSaved(save.ticket.document, why),
            Done::FileSaved(path, Ok(())) => News::FileSaved(path),
            Done::FileSaved(path, Err(why)) => News::FileNotSaved(path, why),
            Done::Converted(ticket, Ok(converted)) => {
                // The text was held meanwhile. A tab beside another invoice would be the worst that can happen.
                if self.get(ticket.document).is_none_or(|d| !d.ticket().is_text_of(&ticket)) {
                    return News::Nothing;
                }
                let Converted { document, lost, announce } = *converted;
                self.add(document);
                News::Converted { announce, lost: (!lost.values.is_empty()).then_some(lost) }
            }
            Done::Formatted(ticket, Ok(text)) => {
                let Some(document) = self.get(ticket.document).filter(|d| d.ticket().is_text_of(&ticket)) else { return News::Nothing };
                if let Err(why) = document.set_formatted(&text) {
                    return News::NotConverted(task, why);
                }
                self.text_changed();
                News::Formatted
            }
            Done::PdfMade(Ok(copy)) => News::PdfMade(copy),
            Done::Anonymized(Ok(copy)) => News::Anonymized(copy),
            Done::Created(Ok((created, file))) => News::Created(created, file),
            Done::Updates(Ok(notice)) => News::Updates(notice),
            Done::Converted(_, Err(why))
            | Done::Formatted(_, Err(why))
            | Done::PdfMade(Err(why))
            | Done::Anonymized(Err(why))
            | Done::Created(Err(why))
            | Done::Updates(Err(why)) => News::NotConverted(task, why),
        }
    }
}

/// Where a save goes.
enum To {
    Chosen { path: PathBuf, extension: &'static str, open: Vec<PathBuf> },
    Own { file: OnDisk, ours: bool, open: Vec<PathBuf> },
}

/// The file a chosen name stands for. None of those open in the app.
fn chosen_target(chosen: &Path, extension: &str, open: &[PathBuf]) -> Result<Target, Why> {
    let path = files::target_of(chosen, extension)?;
    let target = free_target(&path, open)?;
    // It may have come since.
    if path.extension() != chosen.extension() && !target.is_new() { Err(files::taken(&path)) } else { Ok(target) }
}

/// None of the files open in the app: a link may lead to one, also one that led elsewhere before.
fn free_target(path: &Path, open: &[PathBuf]) -> Result<Target, Why> {
    // The target first: should a link lead elsewhere from here on, the file is not written.
    let target = Target::look(path).map_err(Why::from)?;
    if open.iter().any(|open| files::same_file(path, open) || target.leads_to(open)) {
        return Err(Why::said("app.file.is.open", &[]));
    }
    Ok(target)
}

/// Looks at the file and at the invoice, away from the window: a network drive can take its time.
fn prepare(job: &Snapshot, kind: Kind, to: To, known: Option<(usize, usize)>, stop: &dyn Fn() -> bool) -> Result<Option<(Save, Option<Findings>)>, Why> {
    let (target, replaces) = match to {
        To::Chosen { path, extension, open } => (chosen_target(&path, extension, &open)?, None),
        To::Own { file, ours, open } => {
            let target = free_target(&file.path, &open)?;
            let is_touched = !target.is_still(&file);
            if !job.changed && !is_touched {
                return Ok(None);
            }
            (target, (is_touched || !ours).then_some(Original { is_touched }))
        }
    };
    let mut save = Save { ticket: job.ticket.clone(), kind, target, replaces, errors: 0, warnings: 0, allow_invalid: false };
    if kind == Kind::Unsigned || job.made.is_some() {
        // A copy for tests, whose findings the user has seen by now; or a converted invoice, which is to be
        // looked at first and saved as it is.
        save.allow_invalid = true;
        return Ok(Some((save, None)));
    }
    let findings = match known {
        Some((errors, warnings)) => {
            (save.errors, save.warnings) = (errors, warnings);
            None
        }
        None => {
            // An invoice whose text cannot be written cannot be saved either.
            let findings = job.validate_for_save(stop).ok_or_else(files::stopped)??;
            (save.errors, save.warnings) = (findings.errors, findings.warnings);
            Some(findings)
        }
    };
    Ok(Some((save, findings)))
}

fn write(job: &Snapshot, save: &Save) -> Result<Written, NotSaved> {
    let xml = job.bytes().map_err(NotSaved::Other)?;
    let path = save.path().to_path_buf();
    let Some(pdf) = &job.pdf else {
        files::write(&save.target, &xml)?;
        return Ok(Written { file: OnDisk::new(path, &xml), pdf: None, facts: Facts::of(&xml, None, job.made), findings: None });
    };
    if !job.changed && save.kind == Kind::Invoice {
        // Nothing to put in: the copy is the same file, with any signature in it.
        files::write(&save.target, &pdf.bytes)?;
        let copy = LoadedPdf { path: path.clone(), bytes: pdf.bytes.clone(), inspection: pdf.inspection.clone(), xml: pdf.xml.clone() };
        return Ok(Written { file: OnDisk::new(path, &pdf.bytes), facts: Facts::of(&xml, Some(pdf), None), pdf: Some(Arc::new(copy)), findings: None });
    }
    let embed = if save.kind == Kind::Unsigned { Embed::Unsigned } else { Embed::Keep };
    let (written, report) = files::write_pdf(pdf, &xml, &save.target, embed, save.allow_invalid)?;
    Ok(Written {
        file: OnDisk::new(path, &written.bytes),
        facts: Facts::of(&xml, Some(&written), None),
        findings: Findings::new(report, &job.text, job.language, &|| false),
        pdf: Some(Arc::new(written)),
    })
}
