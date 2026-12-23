//! Opening, saving and closing: the questions that come before, and what follows. The work itself is the
//! session's.

use crate::app::App;
use crate::{Answer, Dialog, words};
use fakt_app::{Check, Document, DocumentId, Kind, News, NotSaved, Rules, Save, Session, Showing, Task, Ticket};
use slint::{ComponentHandle, SharedString};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What goes on once nothing that is open can be lost by it.
pub enum After {
    /// Without a file the user is asked for one.
    Open(Option<PathBuf>),
    /// A file that was read already.
    Show(Box<Document>),
    Close,
    Quit,
}

/// What the question in the window is about. Each holds what waits for the answer.
pub enum Question {
    /// A message; there is nothing to answer.
    Told,
    /// Whether the changes of this text can be lost.
    Leave(After, Ticket),
    /// Whether to write over the file that was opened.
    Replace(Save),
    Invalid(Save),
    Signed(DocumentId),
    Repair(DocumentId),
}

impl App {
    /// Something the user wants, which closes what is open.
    pub fn leave(self: &Rc<Self>, after: After) {
        {
            let state = &mut *self.state.borrow_mut();
            if state.choosing || self.ui.get_dialog() == Dialog::Question || state.session.task().is_some_and(|t| !t.can_stop()) {
                return;
            }
            // A file that is still opening gives way, and so does a save that wrote nothing yet.
            state.session.stop_task();
            state.after = None;
            state.may_go.clear();
        }
        self.pass(after);
    }

    /// Goes on with `after` once no text can be lost by it that the user did not give up. Whatever took time
    /// comes back here: only the very texts the user was asked about are given up.
    fn pass(self: &Rc<Self>, after: After) {
        let asked = {
            let state = &*self.state.borrow();
            state.session.documents().iter().find(|d| d.is_changed() && !state.may_go.contains(&d.ticket())).map(|d| (d.ticket(), d.name()))
        };
        match asked {
            None => self.go_on(after),
            Some((ticket, name)) => {
                self.state.borrow_mut().session.switch(ticket.document());
                self.ask(Question::Leave(after, ticket), words::save_first(&name));
            }
        }
    }

    fn go_on(self: &Rc<Self>, after: After) {
        match after {
            After::Open(Some(path)) => self.read(&path),
            After::Open(None) => self.choose_file(),
            After::Show(document) => self.show_document(*document),
            After::Close => {
                self.state.borrow_mut().session.close();
                self.refresh();
                fakt_app::memory::give_back();
                self.focus();
            }
            After::Quit => {
                let _ = slint::quit_event_loop();
            }
        }
    }

    // Questions.

    pub fn ask(&self, question: Question, words: words::Ask) {
        self.state.borrow_mut().question = Some(question);
        self.ui.set_question_title(words.title.into());
        self.ui.set_question_message(words.message.into());
        self.ui.set_question_yes(words.yes.into());
        self.ui.set_question_no(words.no.into());
        self.ui.set_question_cancel(words.cancel.into());
        self.ui.set_question_risky(words.risky);
        self.ui.set_question_number(self.ui.get_question_number() + 1);
        self.ui.set_dialog(Dialog::Question);
        self.refresh();
    }

    fn tell(&self, words: words::Ask) {
        self.ask(Question::Told, words);
    }

    pub fn end_dialog(&self) {
        self.ui.set_dialog(Dialog::None);
        self.focus();
    }

    pub fn answered(self: &Rc<Self>, answer: Answer) {
        self.end_dialog();
        let Some(question) = self.state.borrow_mut().question.take() else { return };
        match (question, answer) {
            (Question::Leave(after, ticket), Answer::Yes) => {
                self.state.borrow_mut().after = Some(after);
                self.save(ticket.document());
            }
            (Question::Leave(after, ticket), Answer::No) => {
                self.state.borrow_mut().may_go.push(ticket);
                self.pass(after);
            }
            (Question::Replace(save), Answer::Yes) => self.news(save.over_original()),
            (Question::Replace(save), Answer::No) => self.choose_target(save.document(), Kind::Invoice),
            (Question::Invalid(_), Answer::Yes) => {
                self.give_up_after();
                self.show_xml();
                self.focus();
                // The check before a save goes by the standard rules, whichever were chosen. These are the
                // findings to review, and of a PDF nobody edited those about the PDF too.
                self.state.borrow_mut().session.set_rules(Rules::default());
                self.validate(true);
            }
            (Question::Invalid(save), Answer::No) => self.news(save.despite_findings()),
            (Question::Signed(id), Answer::No) => self.choose_target(id, Kind::Unsigned),
            (Question::Repair(id), Answer::Yes) => self.choose_target(id, Kind::Repaired),
            _ => self.give_up_after(),
        }
    }

    /// The save did not come to its end, so what was to follow it does not.
    fn give_up_after(&self) {
        self.state.borrow_mut().after = None;
    }

    // Opening.

    pub fn open(self: &Rc<Self>, path: PathBuf) {
        self.leave(After::Open(Some(path)));
    }

    fn read(self: &Rc<Self>, path: &Path) {
        self.state.borrow_mut().session.open(path);
        self.ui.set_notice(SharedString::default());
        self.refresh();
    }

    fn show_document(self: &Rc<Self>, document: Document) {
        self.ui.set_status(document.path().map(words::opened).unwrap_or_default());
        self.state.borrow_mut().session.show(document);
        self.refresh();
        self.focus();
    }

    fn file_dialog(&self) -> rfd::AsyncFileDialog {
        let dialog = rfd::AsyncFileDialog::new().set_parent(&self.ui.window().window_handle());
        match self.state.borrow().session.document().and_then(|d| d.path()?.parent()) {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
    }

    /// Runs a file dialog. What the user chose goes to `then`.
    fn choose(self: &Rc<Self>, dialog: impl Future<Output = Option<rfd::FileHandle>> + 'static, then: impl FnOnce(&Rc<App>, Option<PathBuf>) + 'static) {
        self.state.borrow_mut().choosing = true;
        let app = self.clone();
        let running = slint::spawn_local(async move {
            let chosen = dialog.await.map(|f| f.path().to_path_buf());
            app.state.borrow_mut().choosing = false;
            then(&app, chosen);
        });
        if running.is_err() {
            self.state.borrow_mut().choosing = false;
        }
    }

    fn choose_file(self: &Rc<Self>) {
        let dialog = self
            .file_dialog()
            .set_title("Open invoice")
            .add_filter("Invoice files", &["pdf", "xml", "PDF", "XML"])
            .add_filter("PDF invoices", &["pdf", "PDF"])
            .add_filter("XML invoices", &["xml", "XML"])
            .add_filter("All files", &["*"]);
        self.choose(dialog.pick_file(), move |app, chosen| {
            if let Some(path) = chosen {
                app.pass(After::Open(Some(path)));
            }
        });
    }

    // Saving.

    /// Saves document `id` to its own file.
    pub fn save(self: &Rc<Self>, id: DocumentId) {
        if self.with_document(|d| d.path().is_some()) == Some(true) { self.prepare(id, Kind::Invoice, None) } else { self.choose_target(id, Kind::Invoice) }
    }

    pub fn save_as(self: &Rc<Self>) {
        if let Some(id) = self.with_document(|d| d.id()) {
            self.choose_target(id, Kind::Invoice);
        }
    }

    pub fn repair(self: &Rc<Self>) {
        if let Some(id) = self.with_document(|d| (d.pdf().is_some() && !d.is_edited()).then(|| d.id())).flatten() {
            self.ask(Question::Repair(id), words::repair());
        }
    }

    /// Asks for a file to save document `id` to.
    fn choose_target(self: &Rc<Self>, id: DocumentId, kind: Kind) {
        let Some((name, extension)) = self.with_document(|d| {
            debug_assert_eq!(d.id(), id, "the user sees what is saved");
            let suffix = match kind {
                Kind::Invoice => "copy",
                Kind::Repaired => "repaired",
                Kind::Unsigned => "unsigned",
            };
            (if d.path().is_some() { d.suggested_name(suffix, d.extension()) } else { d.name() }, d.extension())
        }) else {
            return;
        };
        let title = match kind {
            Kind::Invoice => "Save invoice copy",
            Kind::Repaired => "Save repaired Factur-X PDF",
            Kind::Unsigned => "Save unsigned Factur-X test copy",
        };
        let filter = if extension == "pdf" { ("PDF invoice", ["pdf", "PDF"]) } else { ("XML invoice", ["xml", "XML"]) };
        let dialog = self.file_dialog().set_title(title).add_filter(filter.0, &filter.1).set_file_name(name);
        self.choose(dialog.save_file(), move |app, chosen| match chosen {
            Some(path) => app.prepare(id, kind, Some(&path)),
            None => app.give_up_after(),
        });
    }

    /// Goes on to save document `id`: finds out what there is to ask first.
    pub fn prepare(self: &Rc<Self>, id: DocumentId, kind: Kind, target: Option<&Path>) {
        let began = self.state.borrow_mut().session.prepare_save(id, kind, target);
        self.went_on(began);
    }

    /// A save the session did not take on is about a text that is no longer there.
    fn went_on(&self, began: bool) {
        if !began {
            self.give_up_after();
            self.ui.set_notice(words::CHANGED_MEANWHILE.into());
        }
        self.refresh();
    }

    pub fn save_visual(self: &Rc<Self>) {
        let Some((id, name)) = self.with_document(|d| (d.id(), d.suggested_name("visualization", "pdf"))) else { return };
        let dialog = self.file_dialog().set_title("Save PDF visualization").add_filter("PDF", &["pdf", "PDF"]).set_file_name(name);
        self.choose(dialog.save_file(), move |app, chosen| {
            if let Some(path) = chosen
                && app.with_document(|d| d.id()) == Some(id)
            {
                app.save_visual_to(&path);
            }
        });
    }

    pub fn save_visual_to(self: &Rc<Self>, path: &Path) {
        if !self.state.borrow_mut().session.save_visual(path) {
            self.ui.set_notice(words::CHANGED_MEANWHILE.into());
        }
        self.refresh();
    }

    /// Hands the PDF on screen to the system's viewer, which can print it.
    pub fn print(&self) {
        let opened = {
            let state = &mut *self.state.borrow_mut();
            let Some(d) = state.session.document() else { return };
            let stem = d.suggested_name("", "pdf").replace("-.pdf", ".pdf");
            let pdf = match d.showing {
                Showing::Pdf => d.pdf().map(|p| p.bytes.clone()),
                Showing::Visual => d.visual().and_then(Result::ok).cloned(),
                Showing::Xml => None,
            };
            let Some(pdf) = pdf else { return };
            state.viewer.get_or_insert_with(crate::viewer::Viewer::new).open(&pdf, &stem)
        };
        match opened {
            Ok(()) => self.ui.set_status(words::IN_VIEWER.into()),
            Err(why) => self.ui.set_notice(words::no_viewer(&why.to_string())),
        }
    }

    // What came of it.

    pub fn stop_task(&self) {
        self.state.borrow_mut().session.stop_task();
        self.give_up_after();
        self.refresh();
        self.focus();
    }

    /// What the user waits for, in words; empty when that is nothing.
    pub fn waiting_for(session: &Session) -> SharedString {
        match session.task() {
            None => SharedString::default(),
            Some(Task::Opening(path)) => words::opening(path),
            Some(Task::CheckingSave) => words::CHECKING_SAVE.into(),
            Some(Task::Saving(path)) => words::saving(path),
        }
    }

    pub fn news(self: &Rc<Self>, news: News) {
        match news {
            News::Nothing => self.refresh(),
            News::Failed(why) => {
                self.give_up_after();
                self.tell(words::failed(why));
            }
            News::Validated => self.validated(),
            News::Visualized => self.refresh(),
            News::Analyzed => {
                // It may have brought other rules.
                self.refresh();
                self.validate_soon();
            }
            News::Opened(document) => self.pass(After::Show(document)),
            News::NotOpened(path, why) => self.tell(words::not_opened(&path, why)),
            News::NothingToSave => {
                self.ui.set_status(words::NOTHING_TO_SAVE.into());
                self.refresh();
                self.focus();
                self.then();
            }
            News::Replaces(save, original) => {
                self.show_findings();
                let words = words::replace(&words::name_of(save.path()), original.is_touched, self.with_document(|d| d.pdf().is_some()) == Some(true));
                self.ask(Question::Replace(save), words);
            }
            News::MaySave(save) => {
                self.show_findings();
                let began = self.state.borrow_mut().session.save(save);
                self.went_on(began);
            }
            News::Invalid(save, errors, warnings) => {
                self.show_findings();
                let is_pdf = self.with_document(|d| d.pdf().is_some()).unwrap_or(false);
                self.ask(Question::Invalid(save), words::invalid(errors, warnings, is_pdf));
            }
            News::Saved(save) => {
                let counts = self.with_document(|d| d.findings().filter(|_| d.check() == Check::Current).map(|f| words::counts(f.errors, f.warnings))).flatten();
                self.ui.set_status(words::saved(save.path(), counts));
                self.ui.set_notice(SharedString::default());
                self.show_findings();
                self.refresh();
                self.focus();
                self.validate_soon();
                self.then();
            }
            // What waits for the save goes on after the unsigned copy.
            News::NotSaved(id, NotSaved::Signed) => {
                self.ask(Question::Signed(id), words::signed());
            }
            News::NotSaved(_, why) => {
                self.give_up_after();
                self.show_findings();
                self.tell(words::not_saved(words::why_not_saved(why)));
            }
            News::FileSaved(path) => {
                self.ui.set_status(words::saved(&path, None));
                self.refresh();
                self.focus();
            }
            News::FileNotSaved(path, why) => self.tell(words::file_not_saved(&path, words::why_not_saved(why))),
        }
    }

    /// Goes on with what waited for the save.
    fn then(self: &Rc<Self>) {
        let after = self.state.borrow_mut().after.take();
        if let Some(after) = after {
            self.pass(after);
        }
    }
}
