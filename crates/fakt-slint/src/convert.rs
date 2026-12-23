//! What the app makes from the invoice on screen: the other syntax, a hybrid PDF, a copy without names. And
//! the menus that offer it.

use crate::app::App;
use crate::rows::fill;
use crate::{Action, Menu, MenuEntry, lookup, words};
use fakt_app::{Document, DocumentId};
use fakt_core::peppol_directory::MAX_TEXT_LENGTH;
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
    /// Fills a menu whose entries depend on the document.
    pub fn fill_menu(&self, menu: Menu) {
        let lang = self.language;
        let entry = |text: String, keys: &str, action, reason: String, apart| MenuEntry { text: text.into(), keys: keys.into(), action, enabled: reason.is_empty(), apart, reason: reason.into() };
        match menu {
            Menu::Convert => {
                let of = |key: &str, action, reason, apart| entry(lang.text(key).into(), "", action, reason, apart);
                let entries = vec![
                    of("convert.ubl.to.cii", Action::ConvertToCii, self.why_not(|r| &r.ubl_to_cii), false),
                    of("convert.cii.to.ubl", Action::ConvertToUbl, self.why_not(|r| &r.cii_to_ubl), false),
                    of("convert.to.factur.x.zugferd.pdf", Action::ConvertToFacturx, self.why_not(|r| &r.to_facturx), true),
                    of("convert.to.zugferd.xrechnung.pdf", Action::ConvertToXrechnung, self.why_not(|r| &r.to_xrechnung), false),
                ];
                fill(self.ui.get_convert_entries(), entries, |m| self.ui.set_convert_entries(m));
            }
            Menu::Text => {
                let has_selection = self.with_document(|d| !d.view.buffer.selection().is_empty()) == Some(true);
                let look_up = match self.selection_to_look_up() {
                    Some(text) => {
                        let short = if text.chars().count() > 40 { text.chars().take(39).collect::<String>() + "…" } else { text.clone() };
                        let key = if fakt_app::peppol::is_search_text(&text) { "search.peppol.directory.for.format" } else { "lookup.selection" };
                        entry(lang.format(key, &[&short]), "", Action::LookUpSelection, String::new(), true)
                    }
                    None => MenuEntry { text: lang.format("peppol.lookup.select.one.line.up.to.format", &[&MAX_TEXT_LENGTH.to_string()]).into(), action: Action::LookUpSelection, apart: true, ..MenuEntry::default() },
                };
                let copy = MenuEntry { text: lang.text("copy.action").into(), keys: "Ctrl+C".into(), action: Action::Copy, enabled: has_selection, ..MenuEntry::default() };
                let entries = vec![copy, entry(lang.text("paste").into(), "Ctrl+V", Action::Paste, String::new(), false), look_up];
                fill(self.ui.get_text_entries(), entries, |m| self.ui.set_text_entries(m));
            }
            _ => {}
        }
    }

    /// The selected text as a Peppol lookup takes it; nothing when it cannot be used.
    pub fn selection_to_look_up(&self) -> Option<String> {
        self.with_document(|d| {
            let (text, selected) = (d.view.buffer.text(), d.view.buffer.selection());
            // Longer than any name; and a line can be the whole invoice.
            if selected.is_empty() || selected.len() > 2000 {
                return None;
            }
            let start = text[..selected.start].rfind('\n').map_or(0, |i| i + 1);
            let end = text[selected.end..].find('\n').map_or(text.len(), |i| selected.end + i);
            lookup::text_to_look_up(&text[selected.clone()], &text[start..end], selected.start - start)
        })
        .flatten()
    }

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
        let lang = self.language;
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

    pub fn anonymize(self: &Rc<Self>) {
        let lang = self.language;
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
            self.ui.set_notice(words::CHANGED_MEANWHILE.into());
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
        let lang = self.language;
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
        (self.language.format("converted.from.format", &[from]).into(), self.language.format("converted.from.the.current.format", &[from, name(made.syntax)]).into())
    }
}
