//! What the app makes from the invoice on screen: the other syntax, a hybrid PDF, a copy without names, and the
//! same XML in order.

use crate::app::App;
use fakt_app::{Document, DocumentId};
use fakt_views::actions::{self, Syntax};
use slint::SharedString;
use std::path::Path;
use std::rc::Rc;

/// The name what is made from a document starts with.
fn source_name(d: &Document) -> String {
    let made = d.made().filter(|_| d.path().is_none()).and_then(|m| m.suggested.file_name());
    made.map_or_else(|| d.name(), |name| name.to_string_lossy().into_owned())
}

impl App {
    /// Says why something cannot be made now. True when it cannot.
    fn is_refused(&self, reason: String) -> bool {
        if !reason.is_empty() {
            self.ui.set_status(reason.as_str().into());
        }
        !reason.is_empty()
    }

    pub fn convert(self: &Rc<Self>, to: Syntax) {
        if self.is_refused(self.why_not(|r| if to == Syntax::Cii { &r.ubl_to_cii } else { &r.cii_to_ubl })) {
            return;
        }
        self.state.borrow_mut().session.convert(to);
        self.refresh();
    }

    pub fn convert_to_pdf(self: &Rc<Self>, xrechnung: bool) {
        let lang = self.language();
        if self.is_refused(self.why_not(|r| if xrechnung { &r.to_xrechnung } else { &r.to_facturx })) {
            return;
        }
        let Some((id, name)) = self.with_document(|d| (d.id(), actions::pdf_copy_name(&source_name(d), xrechnung))) else { return };
        let title = lang.text(if xrechnung { "convert.to.zugferd.xrechnung.pdf" } else { "convert.to.factur.x.zugferd.pdf" });
        let dialog = self.file_dialog().set_title(title).add_filter("PDF", &["pdf", "PDF"]).set_file_name(name);
        self.choose(dialog.save_file(), move |app, chosen| {
            if let Some(path) = chosen {
                app.convert_to_pdf_as(id, xrechnung, &path);
            }
        });
    }
    pub fn convert_to_pdf_as(&self, id: DocumentId, xrechnung: bool, path: &Path) {
        self.make(id, |session| session.convert_to_pdf(xrechnung, path));
    }

    /// Puts every element of the XML on a line of its own.
    pub fn format(&self) {
        self.state.borrow_mut().session.format();
        self.refresh();
    }

    pub fn anonymize(self: &Rc<Self>) {
        let lang = self.language();
        if self.is_refused(self.why_not(|r| &r.anonymize)) {
            return;
        }
        let Some((id, name, can_be_pdf, pdf)) = self.with_document(|d| {
            let can_be_pdf = d.facts().syntax() == Some(Syntax::Cii);
            let pdf = can_be_pdf && d.pdf().is_some();
            (d.id(), actions::anonymized_name(&source_name(d), pdf), can_be_pdf, pdf)
        }) else {
            return;
        };
        let mut filters = vec![("xml.invoice.xml", ["xml", "XML"])];
        if can_be_pdf {
            filters.insert(if pdf { 0 } else { 1 }, ("factur.x.pdf.pages.drawn.from.the", ["pdf", "PDF"]));
        }
        let dialog = self.file_dialog().set_title(lang.text("save.anonymized.copy")).set_file_name(name);
        let dialog = filters.into_iter().fold(dialog, |dialog, (key, extensions)| dialog.add_filter(lang.text(key), &extensions));
        self.choose(dialog.save_file(), move |app, chosen| {
            if let Some(path) = chosen {
                app.anonymize_as(id, pdf, &path);
            }
        });
    }
    pub fn anonymize_as(&self, id: DocumentId, pdf: bool, path: &Path) {
        self.make(id, |session| session.anonymize(pdf, path));
    }

    /// Makes something from document `id`, which is the one on screen as long as nothing else happened.
    fn make(&self, id: DocumentId, begin: impl FnOnce(&mut fakt_app::Session) -> bool) {
        let began = {
            let session = &mut self.state.borrow_mut().session;
            session.document().is_some_and(|d| d.id() == id) && begin(session)
        };
        if !began {
            self.ui.set_notice(self.language().text("app.changed.meanwhile").into());
        }
        self.refresh();
    }

    pub fn check_for_updates(&self) {
        self.state.borrow_mut().session.check_for_updates();
        self.refresh();
    }

    /// Opens a page of the web in the browser.
    pub fn browse(&self, page: &str) {
        if !fakt_views::desktop::is_https_link(page) {
            return;
        }
        let lang = self.language();
        self.ui.set_status(match open::that_detached(page) {
            Ok(()) => lang.format("sent.to.your.browser.format", &[page]).into(),
            Err(why) => slint::format!("{why}. {} {page}", lang.text("open.the.address.from.your.browser.instead")),
        });
    }

    /// The document a converted one shows it was made from.
    pub fn origin(&self, d: &Document) -> (SharedString, SharedString) {
        let Some(made) = d.made() else { return Default::default() };
        let name = |s: Syntax| if s == Syntax::Cii { "CII" } else { "UBL" };
        let from = name(if made.syntax == Syntax::Cii { Syntax::Ubl } else { Syntax::Cii });
        (
            self.language().format("converted.from.format", &[from]).into(),
            self.language().format("converted.from.the.current.format", &[from, name(made.syntax)]).into(),
        )
    }
}
