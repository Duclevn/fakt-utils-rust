//! What is open, and the one rule for results of work in the background: a result counts only for the
//! document and the very text it was asked for.

use crate::document::{Check, Document, DocumentId};
use crate::validator::{Job, Outcome, Validator};
use fakt_editor::Revision;
use std::path::Path;

/// Names the text a validation is about. No other text of any document has the same one.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Ticket {
    document: DocumentId,
    revision: Revision,
}

pub struct Session {
    document: Option<Document>,
    validator: Validator,
    /// The validation that runs or waits now.
    waiting: Option<Ticket>,
    /// The user asked for a validation of this document, so later texts are checked too.
    follow: bool,
    /// Why the last validation gave no findings, for the text it was asked for.
    failure: Option<(Ticket, String)>,
}

impl Session {
    /// `deliver` gets every finished validation, on another thread; it has to bring it to
    /// [`Session::accept`] on the session's own.
    pub fn new(deliver: impl Fn(Outcome) + Send + 'static) -> Session {
        Session { document: None, validator: Validator::new(deliver), waiting: None, follow: false, failure: None }
    }

    pub fn document(&self) -> Option<&Document> {
        self.document.as_ref()
    }
    pub fn document_mut(&mut self) -> Option<&mut Document> {
        self.document.as_mut()
    }

    /// Opens a file in place of the document open now, which stays when the file cannot be read.
    pub fn open(&mut self, path: &Path) -> Result<(), String> {
        let document = Document::open(path)?;
        self.close();
        self.document = Some(document);
        Ok(())
    }

    pub fn close(&mut self) {
        self.stop();
        self.follow = false;
        self.failure = None;
        self.document = None;
        crate::memory::give_back();
    }

    fn ticket(&self) -> Option<Ticket> {
        self.document.as_ref().map(|d| Ticket { document: d.id(), revision: d.view.buffer.revision() })
    }

    /// Validates the text as it is now, unless that is done or under way.
    pub fn validate(&mut self) {
        let (Some(ticket), Some(document)) = (self.ticket(), self.document.as_mut()) else { return };
        self.follow = true;
        if self.waiting == Some(ticket) || document.check() == Check::Current {
            return;
        }
        // Undo must be able to come back to exactly this text.
        document.view.buffer.seal();
        self.failure = None;
        self.waiting = Some(ticket);
        self.validator.submit(Job { ticket, text: document.view.buffer.text().to_string(), mark: document.mark(), name: document.name() });
    }

    /// Whether findings about the text as it is now are on their way.
    pub fn is_validating(&self) -> bool {
        self.waiting.is_some()
    }

    /// Why the text as it is now could not be validated.
    pub fn failure(&self) -> Option<&str> {
        self.failure.as_ref().filter(|(t, _)| Some(*t) == self.ticket()).map(|(_, m)| m.as_str())
    }

    fn stop(&mut self) {
        if self.waiting.take().is_some() {
            self.validator.cancel();
        }
    }

    /// Takes the result of a validation. False, and nothing changed, when it is about another document or
    /// another text than the one that is open now.
    pub fn accept(&mut self, outcome: Outcome) -> bool {
        let now = self.ticket();
        if self.waiting == Some(outcome.ticket) {
            self.waiting = None;
        }
        let Some(document) = self.document.as_mut().filter(|_| now == Some(outcome.ticket)) else { return false };
        match outcome.result {
            Ok(findings) => {
                document.set_findings(findings);
                self.failure = None;
            }
            Err(why) => self.failure = Some((outcome.ticket, why)),
        }
        true
    }

    /// To be called after every change of the text. Returns whether a new validation is due once the user
    /// pauses: the document was validated before and this text was not.
    pub fn text_changed(&mut self) -> bool {
        let now = self.ticket();
        if self.waiting.is_some() && self.waiting != now {
            self.stop();
        }
        let Some(document) = self.document.as_mut() else { return false };
        document.text_changed();
        self.follow && document.check() != Check::Current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_editor::{Command, Measure};
    use std::path::PathBuf;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;

    struct Plain;
    impl Measure for Plain {
        fn width(&self, shown: &str) -> f32 {
            shown.chars().count() as f32 * 7.
        }
    }

    /// A folder of the test's own, gone at its end.
    struct Folder(PathBuf);
    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("fakt-app-{}-{name}", std::process::id()));
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }
        fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
            let path = self.0.join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        }
    }
    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn session() -> (Session, Receiver<Outcome>) {
        let (send, receive) = channel();
        (Session::new(move |o| drop(send.send(o))), receive)
    }
    fn next(receive: &Receiver<Outcome>) -> Outcome {
        receive.recv_timeout(Duration::from_secs(60)).expect("no result")
    }
    fn type_text(s: &mut Session, text: &str) -> bool {
        s.document_mut().unwrap().view.apply(&Command::Type(text.into()), &Plain);
        s.text_changed()
    }
    fn lines_invoice(lines: usize) -> Vec<u8> {
        let line = "<cac:InvoiceLine><cbc:ID>1</cbc:ID></cac:InvoiceLine>\n".repeat(lines);
        format!(
            "<Invoice xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:Invoice-2\" xmlns:cac=\"urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2\" xmlns:cbc=\"urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2\"><cbc:CustomizationID>urn:cen.eu:en16931:2017</cbc:CustomizationID><cbc:ID>1</cbc:ID>\n{line}</Invoice>"
        )
        .into_bytes()
    }

    #[test]
    fn save_and_reopen_keep_every_byte() {
        let folder = Folder::new("bytes");
        let utf16: Vec<u8> = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n<a>é</a>".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let files: [&[u8]; 6] = [
            b"<a>\r\n  <b/>\r\n</a>\r\n",
            b"\xEF\xBB\xBF<a>\n\t<b/>\r\n</a>",
            b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<a>\xE9\xE8</a>\n\n",
            &utf16,
            b"<a>\r<b>\r\r\n</a",
            b"",
        ];
        for (i, bytes) in files.iter().enumerate() {
            let (mut s, _r) = session();
            let source = folder.file(&format!("{i}.xml"), bytes);
            s.open(&source).unwrap();
            let copy = folder.0.join(format!("copy-{i}.xml"));
            s.document_mut().unwrap().save_as(&copy).unwrap();
            assert_eq!(std::fs::read(&copy).unwrap(), *bytes);
            // An edit and its undo leave no trace either; and the copy reopens the same.
            type_text(&mut s, "x\u{e9}");
            assert!(s.document().unwrap().is_changed());
            s.document_mut().unwrap().view.apply(&Command::Undo, &Plain);
            assert!(!s.document().unwrap().is_changed());
            s.document_mut().unwrap().save_as(&copy).unwrap();
            s.open(&copy).unwrap();
            s.document_mut().unwrap().save_as(&folder.0.join(format!("again-{i}.xml"))).unwrap();
            assert_eq!(std::fs::read(folder.0.join(format!("again-{i}.xml"))).unwrap(), *bytes);
        }
    }

    #[test]
    fn the_opened_file_is_never_written() {
        let folder = Folder::new("source");
        let source = folder.file("in.xml", b"<a/>");
        let (mut s, _r) = session();
        s.open(&source).unwrap();
        type_text(&mut s, "<!-- x -->");
        let d = s.document_mut().unwrap();
        assert_eq!(d.own_copy(), None, "the first save asks for a name");
        assert!(d.save_as(&folder.0.join(".").join("in.xml")).is_err());
        assert!(d.save_as(&folder.0.join("in")).is_err(), "in.xml exists");
        assert_eq!(std::fs::read(&source).unwrap(), b"<a/>");
        d.save_as(&folder.0.join("out")).unwrap();
        assert_eq!((d.name(), d.is_changed()), ("out.xml".to_string(), false));
        assert_eq!(d.own_copy(), Some(d.path()));
        // Another program wrote to the copy, as many bytes and with the same date: Save asks again.
        let ours = std::fs::read(d.path()).unwrap();
        let date = std::fs::metadata(d.path()).unwrap().modified().unwrap();
        folder.file("out.xml", &vec![b' '; ours.len()]);
        std::fs::File::options().write(true).open(d.path()).unwrap().set_modified(date).unwrap();
        assert_eq!(d.own_copy(), None);
        folder.file("out.xml", &ours);
        assert_eq!(d.own_copy(), Some(d.path()));
        folder.file("out.xml", b"<other/>");
        assert_eq!(d.own_copy(), None);
        assert!(d.save_as(&source).is_err(), "still not the opened one");
    }

    #[cfg(unix)]
    #[test]
    fn a_file_opened_through_a_link_is_never_written() {
        let folder = Folder::new("link");
        let source = folder.file("original.xml", b"<a/>");
        let link = folder.0.join("current.xml");
        std::os::unix::fs::symlink(&source, &link).unwrap();
        let (mut s, _r) = session();
        s.open(&link).unwrap();
        type_text(&mut s, "<!-- x -->");
        std::fs::remove_file(&link).unwrap();
        assert!(s.document_mut().unwrap().save_as(&source).is_err());
        assert_eq!(std::fs::read(&source).unwrap(), b"<a/>");
    }

    #[test]
    fn a_file_that_cannot_be_read_leaves_the_open_one() {
        let folder = Folder::new("unread");
        let (mut s, _r) = session();
        s.open(&folder.file("in.xml", b"<a/>")).unwrap();
        for (name, bytes) in [("a.pdf", &b"x"[..]), ("b.xml", b"%PDF-1.7"), ("c.xml", b"<a>\xE9</a>"), ("d.xml", b"\xFF\xFE<\0a")] {
            assert!(s.open(&folder.file(name, bytes)).is_err(), "{name}");
        }
        assert!(s.open(&folder.file("e.xml", &vec![b' '; 10 * 1024 * 1024 + 1])).is_err());
        assert!(s.open(&folder.0.join("missing.xml")).is_err());
        assert_eq!(s.document().unwrap().name(), "in.xml");
    }

    #[test]
    fn what_the_encoding_cannot_hold_is_not_saved() {
        let folder = Folder::new("encoding");
        let (mut s, r) = session();
        s.open(&folder.file("in.xml", b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<a>\xE9</a>")).unwrap();
        s.document_mut().unwrap().view.buffer.set_caret(48, false);
        type_text(&mut s, "€");
        let why = s.document_mut().unwrap().save_as(&folder.0.join("out.xml")).unwrap_err();
        assert!(why.starts_with("Line 2 has the character \"€\""), "{why}");
        assert!(!folder.0.join("out.xml").exists());
        s.validate();
        assert!(s.accept(next(&r)));
        assert!(s.failure().unwrap().starts_with("Line 2"));
        type_text(&mut s, "x");
        assert_eq!(s.failure(), None, "that was about another text");
    }

    #[test]
    fn a_result_counts_only_for_the_text_it_was_asked_for() {
        let folder = Folder::new("results");
        let bytes = lines_invoice(1);
        let (first, second) = (folder.file("1.xml", &bytes), folder.file("2.xml", &bytes));
        let (mut s, r) = session();
        s.open(&first).unwrap();
        s.validate();
        assert!(s.is_validating());
        let late = next(&r);
        // The same bytes in another document, even the same file opened again, are another text.
        s.open(&second).unwrap();
        assert!(!s.is_validating());
        assert!(!s.accept(late));
        assert_eq!(s.document().unwrap().check(), Check::Never);
        s.open(&first).unwrap();
        s.validate();
        let old = next(&r);
        // An edit while the result is on its way.
        assert!(type_text(&mut s, "x"), "the new text is to be validated");
        assert!(!s.is_validating() && !s.accept(old));
        assert_eq!(s.document().unwrap().check(), Check::Never);
        s.validate();
        assert!(s.accept(next(&r)));
        assert_eq!(s.document().unwrap().check(), Check::Current);
        assert_eq!(&*s.document().unwrap().findings().unwrap().items[0].code, "XML-MALFORMED");
    }

    #[test]
    fn findings_go_out_of_date_and_come_back_with_undo() {
        let folder = Folder::new("undo");
        let (mut s, r) = session();
        s.open(&folder.file("1.xml", &lines_invoice(2))).unwrap();
        s.validate();
        assert!(s.accept(next(&r)));
        let d = s.document_mut().unwrap();
        assert!(d.findings().unwrap().errors > 0 && d.view.buffer.marks().len() > 0);
        let marks = d.view.buffer.marks().to_vec();
        assert_eq!(d.step(false), Some(d.findings().unwrap().items.len() - 1));
        let i = d.step(true).unwrap();
        d.select(Some(i));
        d.view.buffer.set_caret(0, false);
        // Take the marked elements out altogether, so that their marks fall together.
        let end = d.view.buffer.text().len();
        d.view.buffer.select(0..end);
        assert!(type_text(&mut s, "<a/>"));
        assert_eq!(s.document().unwrap().check(), Check::OutOfDate);
        s.document_mut().unwrap().view.apply(&Command::Undo, &Plain);
        assert!(!s.text_changed(), "nothing to validate: this text was");
        assert_eq!(s.document().unwrap().check(), Check::Current);
        assert_eq!(s.document().unwrap().view.buffer.marks(), marks);
        s.validate();
        assert!(!s.is_validating());
    }

    #[test]
    fn an_outdated_validation_stops_soon() {
        let folder = Folder::new("stop");
        let (mut s, r) = session();
        s.open(&folder.file("big.xml", &lines_invoice(if cfg!(debug_assertions) { 20_000 } else { 100_000 }))).unwrap();
        let small = folder.file("small.xml", &lines_invoice(1));
        s.validate();
        std::thread::sleep(Duration::from_millis(100));
        s.open(&small).unwrap();
        s.validate();
        let o = next(&r);
        assert!(s.accept(o), "the first result is the small file's: the big one never delivered");
        assert_eq!(s.document().unwrap().check(), Check::Current);
        assert!(r.recv_timeout(Duration::from_millis(200)).is_err());
    }
}
