//! Opening, saving and closing: the questions that come before, and what follows. The work itself is the
//! session's.

use crate::app::App;
use crate::{Answer, Dialog, Weight, words};
use fakt_app::{Check, Document, DocumentId, Kind, News, NotSaved, Rules, Save, Session, Showing, Task, Ticket};
use fakt_views::actions::Syntax;
use slint::{ComponentHandle, SharedString};
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What goes on once nothing that is open can be lost by it.
pub enum After {
    /// Without a file the user is asked for one.
    Open(Option<PathBuf>),
    /// A file that was read already.
    Show(Box<Document>),
    /// All that is open.
    Close,
    /// One converted invoice.
    CloseOne(DocumentId),
    Quit,
}

/// What the question in the window is about. Each holds what waits for the answer.
pub enum Question {
    /// A message; there is nothing to answer.
    Told,
    /// Whether the changes of these texts can be lost.
    Leave(After, Vec<Ticket>),
    /// Whether to end the app although the user waits for something.
    Busy,
    /// A new file; whether to open it.
    Made(PathBuf),
    /// Whether to open this page of the web.
    Page(String),
    /// Whether to write over the file that was opened.
    Replace(Save),
    Invalid(Save),
    Signed(DocumentId),
    Repair(DocumentId),
}

impl App {
    /// Something the user wants, which closes what is open.
    pub fn leave(self: &Rc<Self>, after: After) {
        let is_busy = {
            let state = &mut *self.state.borrow_mut();
            if state.choosing || self.ui.get_dialog() == Dialog::Question {
                return;
            }
            state.may_go.clear();
            let is_busy = match (state.session.task(), &after) {
                (None, _) => false,
                // It takes a moment, and is not to be cut short.
                (Some(task), After::Quit) if !task.can_stop() => {
                    state.after = Some(after);
                    return;
                }
                (Some(_), After::Quit) => true,
                // A file that is still opening gives way, and so does a save that wrote nothing yet.
                (Some(Task::Opening(_) | Task::CheckingSave), _) => {
                    state.session.stop_task();
                    false
                }
                _ => return,
            };
            if !is_busy {
                state.after = None;
                // Only for the opening that follows the making.
                if !matches!((&after, &state.created), (After::Open(Some(path)), Some((created, _))) if *path == created.path) {
                    state.created = None;
                }
            }
            is_busy
        };
        if is_busy { self.ask(Question::Busy, words::busy(self.language())) } else { self.pass(after) }
    }

    /// Goes on with `after` once no text can be lost by it that the user did not give up. Whatever took time
    /// comes back here: only the very texts the user was asked about are given up.
    fn pass(self: &Rc<Self>, after: After) {
        let asked: Vec<(Ticket, String)> = {
            let state = &*self.state.borrow();
            let is_closed = |d: &&Document| if let After::CloseOne(id) = after { d.id() == id } else { true };
            let is_asked = |d: &&Document| d.is_changed() && !state.may_go.contains(&d.ticket());
            state.session.documents().iter().filter(is_closed).filter(is_asked).map(|d| (d.ticket(), d.name())).collect()
        };
        let Some((first, _)) = asked.first() else { return self.go_on(after) };
        // The user sees what the question is about.
        self.close_page();
        // Save begins with the one on screen, and writes a converted invoice over its file without another question.
        let is_shown = self.with_document(|d| asked.iter().any(|(t, _)| t.document() == d.id())) == Some(true);
        if !is_shown {
            self.switch(first.document());
        }
        let (tickets, names): (Vec<_>, Vec<_>) = asked.into_iter().unzip();
        let replaced = self.with_document(|d| (d.made().is_some() && d.path().is_some()).then(|| d.name())).flatten();
        let words = words::save_first(self.language(), &after, &names, replaced.as_deref());
        self.ask(Question::Leave(after, tickets), words);
    }

    fn go_on(self: &Rc<Self>, after: After) {
        match after {
            After::Open(Some(path)) => self.read(&path),
            After::Open(None) => self.choose_file(),
            After::Show(document) => self.show_document(*document),
            After::Close => {
                self.state.borrow_mut().session.close();
                self.ui.set_status(self.language().text("invoice.closed").into());
                self.refresh();
                fakt_app::memory::give_back();
                self.focus();
            }
            After::CloseOne(id) => {
                self.state.borrow_mut().session.close_one(id);
                self.refresh();
                fakt_app::memory::give_back();
                self.focus();
                self.validate_soon();
                self.analyze_soon();
            }
            After::Quit => {
                let _ = slint::quit_event_loop();
            }
        }
    }

    /// Ctrl+W: a converted invoice. As in Java the opened one stays, and all that was made from it.
    pub fn close_tab(self: &Rc<Self>) {
        if let Some(made) = self.with_document(|d| d.made().is_some().then(|| d.id())).flatten() {
            self.leave(After::CloseOne(made));
        }
    }

    // Questions.

    pub fn ask(&self, question: Question, words: words::Ask) {
        self.close_overlays();
        self.state.borrow_mut().question = Some(question);
        self.ui.set_question_title(words.title.into());
        self.ui.set_question_message(words.message.into());
        self.ui.set_question_details(words.details.into());
        self.ui.set_question_yes(words.yes.into());
        self.ui.set_question_no(words.no.into());
        self.ui.set_question_cancel(words.cancel.into());
        self.ui.set_question_risky(words.risky);
        self.ui.set_question_careful(words.careful);
        self.ui.set_question_weight(words.weight);
        self.ui.set_question_number(self.ui.get_question_number() + 1);
        self.ui.set_dialog(Dialog::Question);
        self.refresh();
    }

    pub fn tell(&self, words: words::Ask) {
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
            // The one on screen first; the next question is about the rest.
            (Question::Leave(after, tickets), Answer::Yes) => {
                let shown = self.with_document(|d| d.id());
                let id = tickets.iter().map(Ticket::document).find(|id| Some(*id) == shown).unwrap_or(tickets[0].document());
                self.state.borrow_mut().after = Some(after);
                self.switch(id);
                self.save(id);
            }
            (Question::Leave(after, tickets), Answer::No) => {
                self.state.borrow_mut().may_go.extend(tickets);
                self.pass(after);
            }
            (Question::Busy, Answer::No) => {
                {
                    let state = &mut *self.state.borrow_mut();
                    state.after = None;
                    state.created = None;
                    if !state.session.stop_task() && state.session.task().is_some() {
                        // It writes its file by now, which takes a moment and is not to be cut short.
                        state.after = Some(After::Quit);
                        return;
                    }
                }
                self.pass(After::Quit);
            }
            (Question::Busy, _) => self.refresh(),
            (Question::Made(path), Answer::Yes) => self.open(path),
            (Question::Page(page), Answer::Yes) => self.browse(&page),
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
        let state = &mut *self.state.borrow_mut();
        state.after = None;
        state.created = None;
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
        let path = document.path().map(Path::to_path_buf);
        self.close_page();
        // The panel is about the invoice that goes away.
        self.shut_lookup();
        let profile = {
            let state = &mut *self.state.borrow_mut();
            state.panel.active = None;
            let created = state.created.take().filter(|(created, _)| document.is_of(created));
            state.session.show(document);
            created.map(|(_, profile)| profile)
        };
        if let Some(path) = &path {
            self.remember(path);
            self.ui.set_status(self.language().format("app.opened", &[&words::name_of(path)]).into());
        }
        self.refresh();
        self.focus();
        if let Some(profile) = profile {
            self.state.borrow_mut().session.set_rules(Rules { profile, ..Rules::default() });
            self.validate(true);
        }
    }

    pub fn file_dialog(&self) -> rfd::AsyncFileDialog {
        let dialog = rfd::AsyncFileDialog::new().set_parent(&self.ui.window().window_handle());
        match self.state.borrow().settings.folder() {
            Some(folder) => dialog.set_directory(folder),
            None => dialog,
        }
    }

    /// Runs a file dialog. What the user chose goes to `then`.
    pub fn choose(self: &Rc<Self>, dialog: impl Future<Output = Option<rfd::FileHandle>> + 'static, then: impl FnOnce(&Rc<App>, Option<PathBuf>) + 'static) {
        self.state.borrow_mut().choosing = true;
        let app = self.clone();
        let running = slint::spawn_local(async move {
            let chosen = dialog.await.map(|f| f.path().to_path_buf());
            app.state.borrow_mut().choosing = false;
            app.guarded(|| then(&app, chosen));
        });
        if running.is_err() {
            self.state.borrow_mut().choosing = false;
        }
    }

    fn choose_file(self: &Rc<Self>) {
        let lang = self.language();
        let dialog = self
            .file_dialog()
            .set_title(lang.text("open.invoice"))
            .add_filter(lang.text("app.files.invoices"), &["pdf", "xml", "PDF", "XML"])
            .add_filter(lang.text("app.files.pdf"), &["pdf", "PDF"])
            .add_filter(lang.text("app.files.xml"), &["xml", "XML"])
            .add_filter(lang.text("app.files.all"), &["*"]);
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
            self.ask(Question::Repair(id), words::repair(self.language()));
        }
    }

    /// Asks for a file to save document `id` to.
    fn choose_target(self: &Rc<Self>, id: DocumentId, kind: Kind) {
        let lang = self.language();
        let Some((name, extension)) = self.with_document(|d| {
            debug_assert_eq!(d.id(), id, "the user sees what is saved");
            let suffix = match kind {
                Kind::Invoice => "app.name.copy",
                Kind::Repaired => "app.name.repaired",
                Kind::Unsigned => "app.name.unsigned",
            };
            (if d.path().is_some() { d.suggested_name(lang.text(suffix), d.extension()) } else { d.name() }, d.extension())
        }) else {
            return;
        };
        // An invoice the app made has no file yet: its name comes from the one it was made from.
        let made = self
            .with_document(|d| d.made().filter(|_| d.path().is_none()).map(|m| (m.syntax, m.suggested.file_name().map(|n| n.to_string_lossy().into_owned()))))
            .flatten();
        let name = made.as_ref().and_then(|m| m.1.clone()).unwrap_or(name);
        let title = match (kind, made) {
            (Kind::Invoice, Some((syntax, _))) => self.language().format("save.converted.format", &[if syntax == Syntax::Cii { "CII" } else { "UBL" }]),
            (Kind::Invoice, None) => lang.text("app.save.copy").into(),
            (Kind::Repaired, _) => lang.text("save.repaired.factur.x.pdf").into(),
            (Kind::Unsigned, _) => lang.text("save.unsigned.factur.x.test.copy").into(),
        };
        let filter = if extension == "pdf" { ("app.files.pdf", ["pdf", "PDF"]) } else { ("app.files.xml", ["xml", "XML"]) };
        let dialog = self.file_dialog().set_title(title).add_filter(lang.text(filter.0), &filter.1).set_file_name(name);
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
            self.ui.set_notice(self.language().text("app.changed.meanwhile").into());
        }
        self.refresh();
    }

    pub fn save_visual(self: &Rc<Self>) {
        let Some((id, name)) = self.with_document(|d| (d.id(), d.suggested_name(self.language().text("app.name.visualization"), "pdf"))) else { return };
        let dialog = self.file_dialog().set_title(self.language().text("save.pdf.visualization")).add_filter("PDF", &["pdf", "PDF"]).set_file_name(name);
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
            self.ui.set_notice(self.language().text("app.changed.meanwhile").into());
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
            Ok(()) => self.ui.set_status(self.language().text("app.in.viewer").into()),
            Err(why) => self.ui.set_notice(self.language().format("app.no.viewer", &[&why.to_string()]).into()),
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
    pub fn waiting_for(&self, session: &Session) -> SharedString {
        let text = |key: &str| self.language().text(key).trim_end_matches(['.', '…']).to_string() + "…";
        match session.task() {
            None => SharedString::default(),
            Some(Task::Opening(path)) => self.language().format("app.opening", &[&words::name_of(path)]).into(),
            Some(Task::CheckingSave) => text("app.checking.before.save").into(),
            Some(Task::Saving(path)) => self.language().format("app.saving", &[&words::name_of(path)]).into(),
            Some(Task::Formatting) => text("pretty.printing.xml").into(),
            Some(Task::Converting(Syntax::Cii)) => text("converting.ubl.to.cii").into(),
            Some(Task::Converting(Syntax::Ubl)) => text("converting.cii.to.ubl").into(),
            Some(Task::ConvertingToPdf(true)) => text("converting.to.a.zugferd.xrechnung.pdf").into(),
            Some(Task::ConvertingToPdf(false)) => text("converting.to.a.factur.x.zugferd.pdf").into(),
            Some(Task::Anonymizing) => text("anonymizing.invoice").into(),
            Some(Task::CreatingTestInvoice) => text("creating.the.test.invoice").into(),
            Some(Task::CheckingForUpdates) => text("checking.for.updates").into(),
        }
    }

    pub fn news(self: &Rc<Self>, news: News) {
        let lang = self.language();
        // What the user would have waited for came: there is nothing left to ask about it. Nobody said yes to
        // leaving, so the app stays.
        let is_over = {
            let state = &mut *self.state.borrow_mut();
            state.session.task().is_none() && state.question.take_if(|q| matches!(q, Question::Busy)).is_some()
        };
        if is_over {
            self.end_dialog();
        }
        // A file that was made is there; one that was opened, or an update, is of no use any more.
        let is_leaving = matches!(self.state.borrow().after, Some(After::Quit));
        // Not without a word about what a copy may still tell.
        let is_silent = matches!(&news, News::Anonymized(copy) if copy.check.is_none());
        if is_leaving && (is_silent || matches!(news, News::PdfMade(_) | News::Created(..) | News::Opened(_) | News::Updates(_))) {
            return self.then();
        }
        match news {
            News::Nothing => self.refresh(),
            News::Failed(why) => {
                self.give_up_after();
                self.tell(words::failed(lang, why.say(lang)));
            }
            News::Validated(id) => self.validated(id),
            News::Visualized => self.refresh(),
            News::Analyzed(id) => {
                let told = {
                    let state = &mut *self.state.borrow_mut();
                    // Of one in another tab nothing is said; its own state is looked at when it is shown.
                    let is_broken = state.session.document().filter(|d| d.id() == id).map(|d| d.facts().is_broken);
                    is_broken.filter(|now| std::mem::replace(&mut state.was_broken, *now) != *now)
                };
                if let Some(is_broken) = told {
                    self.ui.set_status(lang.text(if is_broken { "xml.is.not.currently.well.formed" } else { "xml.is.well.formed.again" }).into());
                }
                // It may have brought other rules.
                self.refresh();
                self.validate_soon();
            }
            News::Opened(document) => self.pass(After::Show(document)),
            News::NotOpened { path, is_gone: true, .. } if self.state.borrow().settings.recent().contains(&path) => {
                self.give_up_after();
                self.forget_gone(&path);
                self.refresh();
                self.focus();
            }
            News::NotOpened { path, why, .. } => {
                self.give_up_after();
                self.tell(words::not_opened(lang, &path, &why));
            }
            News::NothingToSave => {
                self.ui.set_status(lang.text("there.are.no.unsaved.changes").into());
                self.refresh();
                self.focus();
                self.then();
            }
            News::Replaces(save, original) => {
                self.show_findings();
                let words = words::replace(lang, &words::name_of(save.path()), original.is_touched, self.with_document(|d| d.pdf().is_some()) == Some(true));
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
                self.ask(Question::Invalid(save), words::invalid(lang, errors, warnings, is_pdf));
            }
            News::Saved(save) => {
                let found = self.with_document(|d| d.findings().filter(|_| d.check() == Check::Current).map(|f| (f.errors, f.warnings))).flatten();
                self.ui.set_status(words::saved(lang, save.path(), found).into());
                self.remember(save.path());
                self.ui.set_notice(SharedString::default());
                self.show_findings();
                self.refresh();
                self.focus();
                self.validate_soon();
                self.then();
            }
            // What waits for the save goes on after the unsigned copy.
            News::NotSaved(id, NotSaved::Signed) => {
                self.ask(Question::Signed(id), words::signed(lang));
            }
            News::NotSaved(_, why) => {
                self.give_up_after();
                self.show_findings();
                self.tell(words::not_saved(lang, why));
            }
            News::FileSaved(path) => {
                self.ui.set_status(words::saved(lang, &path, None).into());
                self.refresh();
                self.focus();
                self.then();
            }
            News::FileNotSaved(path, why) => {
                self.give_up_after();
                self.tell(words::file_not_saved(lang, &path, why));
            }
            News::Converted { announce, lost } => {
                self.ui.set_status(announce.into());
                self.ui.set_notice(SharedString::default());
                self.refresh();
                self.focus();
                if is_leaving {
                    // It asks what is to become of the result.
                    self.then();
                } else if let Some(lost) = lost {
                    self.tell(words::Ask {
                        title: lost.title,
                        message: lost.text,
                        details: words::all(&lost.values),
                        cancel: self.language().text("close").into(),
                        weight: Weight::Warning,
                        ..words::Ask::default()
                    });
                }
            }
            News::NotConverted(task, why) => {
                self.give_up_after();
                self.tell(words::not_made(lang, &task, &why));
            }
            News::Formatted => {
                self.ui.set_status(lang.text("pretty.printed.the.xml").into());
                self.ui.set_notice(SharedString::default());
                // It is an edit like the user's own.
                self.edited(fakt_editor::view::Applied::Edited);
                self.act(|d, font| d.view.show_caret(font));
                self.focus();
                // The user may have closed the window meanwhile.
                self.then();
            }
            News::PdfMade(copy) => {
                self.remember(&copy.path);
                self.ui.set_status(copy.announce.into());
                let words = words::Ask {
                    title: copy.title.into(),
                    message: format!("{}\n\n{}", lang.format("saved.target", &[&words::name_of(&copy.path)]), copy.text),
                    yes: lang.text("open.the.pdf").into(),
                    cancel: lang.text("close").into(),
                    details: words::all(&copy.lost),
                    weight: if copy.lost.is_empty() { Weight::News } else { Weight::Warning },
                    ..words::Ask::default()
                };
                self.ask(Question::Made(copy.path), words);
            }
            News::Anonymized(copy) => {
                self.remember(&copy.path);
                self.ui.set_status(copy.announce.into());
                let Some(check) = copy.check else {
                    self.refresh();
                    return self.focus();
                };
                let words = words::Ask {
                    title: check.title.into(),
                    message: check.text,
                    yes: lang.text("open.the.copy").into(),
                    cancel: lang.text("close").into(),
                    details: check.places,
                    weight: Weight::Warning,
                    ..words::Ask::default()
                };
                self.ask(Question::Made(copy.path), words);
            }
            News::Created(created, file) => {
                self.remember(&created.path);
                self.number_test_invoice();
                self.close_page();
                self.ui.set_status(created.announce.into());
                self.state.borrow_mut().created = Some((file, created.profile));
                self.leave(After::Open(Some(created.path)));
            }
            News::Updates(notice) => {
                self.ui.set_status(slint::format!("{}.", notice.header));
                let words = words::Ask {
                    title: notice.header,
                    message: notice.text,
                    cancel: lang.text(if notice.page.is_some() { "not.now" } else { "close" }).into(),
                    ..words::Ask::default()
                };
                match notice.page {
                    Some(page) => self.ask(Question::Page(page), words::Ask { yes: notice.button, ..words }),
                    None => self.tell(words),
                }
            }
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
