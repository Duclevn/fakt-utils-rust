//! The session as a window uses it, on real files.

#[path = "../../fakt-core/tests/common/mod.rs"]
mod common;

use common::*;
use fakt_app::{Arrived, Check, Document, Kind, Made, News, NotSaved, Original, Rules, Session, Showing, Task};
use fakt_core::validate::ValidationProfile;
use fakt_editor::{Command, Measure};
use fakt_views::Language;
use fakt_views::actions::Syntax;
use std::path::{Path, PathBuf};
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
        let path = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{name}", env!("CARGO_CRATE_NAME")));
        std::fs::create_dir_all(&path).unwrap();
        Folder(path)
    }
    fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
    /// No temporary file was left behind.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.0).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A session, and what its threads deliver.
struct App {
    s: Session,
    r: Receiver<Arrived>,
}

impl App {
    fn new() -> App {
        let (send, r) = channel();
        App { s: Session::new(move |a| drop(send.send(a))), r }
    }
    fn arrived(&self) -> Arrived {
        self.r.recv_timeout(Duration::from_secs(120)).expect("no result")
    }
    fn next(&mut self) -> News {
        let arrived = self.arrived();
        self.s.accept(arrived)
    }
    fn quiet(&self) -> bool {
        self.r.recv_timeout(Duration::from_millis(300)).is_err()
    }
    /// Opens a file and waits for it.
    fn open(&mut self, path: &Path) -> Result<(), String> {
        assert!(self.s.open(path));
        match self.next() {
            News::Opened(d) => {
                self.s.show(*d);
                Ok(())
            }
            News::NotOpened { why, .. } => Err(why.to_string()),
            _ => panic!("something else arrived"),
        }
    }
    fn d(&mut self) -> &mut Document {
        self.s.document_mut().expect("nothing is open")
    }
    fn write(&mut self, text: &str) {
        self.command(Command::Type(text.into()));
    }
    fn command(&mut self, command: Command) {
        self.d().view.apply(&command, &Plain);
        self.s.text_changed();
    }
    /// Replaces the first `from` of the text.
    fn change(&mut self, from: &str, to: &str) {
        let at = self.d().view.buffer.text().find(from).expect(from);
        self.d().view.buffer.select(at..at + from.len());
        self.write(to);
    }
    /// The first thing there is to say about a save.
    fn prepare(&mut self, kind: Kind, to: Option<&Path>) -> News {
        let id = self.d().id();
        assert!(self.s.prepare_save(id, kind, to));
        self.next()
    }
    /// Why there is no save to that file.
    fn refusal(&mut self, kind: Kind, to: &Path) -> String {
        match self.prepare(kind, Some(to)) {
            News::NotSaved(_, NotSaved::Other(why)) => why.to_string(),
            _ => panic!("it was not refused"),
        }
    }
    /// Saves whatever there is to ask.
    fn save(&mut self, kind: Kind, to: Option<&Path>) -> Result<(), String> {
        let mut news = self.prepare(kind, to);
        loop {
            news = match news {
                News::Replaces(save, _) => save.over_original(),
                News::Invalid(save, ..) => save.despite_findings(),
                News::MaySave(save) => {
                    assert!(self.s.save(save));
                    self.next()
                }
                News::Saved(_) | News::NothingToSave => return Ok(()),
                News::NotSaved(_, NotSaved::Signed) => return Err("signed".into()),
                News::NotSaved(_, NotSaved::Touched) => return Err("touched".into()),
                News::NotSaved(_, NotSaved::Other(why)) => return Err(why.to_string()),
                _ => panic!("something else arrived"),
            }
        }
    }
    fn validate(&mut self) {
        self.s.validate();
        assert!(matches!(self.next(), News::Validated(_)));
    }
    fn codes(&self) -> Vec<String> {
        let findings = self.s.document().unwrap().findings().unwrap();
        (0..findings.items.len()).map(|i| findings.issue(i).code.clone()).collect()
    }
}

fn lines_invoice(lines: usize) -> Vec<u8> {
    let line = "<cac:InvoiceLine><cbc:ID>1</cbc:ID></cac:InvoiceLine>\n".repeat(lines);
    format!(
        "<Invoice xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:Invoice-2\" xmlns:cac=\"urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2\" xmlns:cbc=\"urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2\"><cbc:CustomizationID>urn:cen.eu:en16931:2017</cbc:CustomizationID><cbc:ID>1</cbc:ID>\n{line}</Invoice>"
    )
    .into_bytes()
}

/// An invoice without its type, which the schema allows and the rules do not.
fn incomplete_invoice() -> String {
    let xml = String::from_utf8(ubl("7")).unwrap();
    let from = xml.find("<cbc:InvoiceTypeCode>").unwrap();
    let to = xml.find("</cbc:InvoiceTypeCode>").unwrap() + "</cbc:InvoiceTypeCode>".len();
    xml[..from].to_string() + &xml[to..]
}

/// A hybrid PDF no rule finds fault with.
fn invoice_pdf(id: &str) -> Vec<u8> {
    fakt_core::facturx_pdf::convert_to_facturx(&ubl(id)).unwrap()
}
fn ubl(id: &str) -> Vec<u8> {
    use fakt_core::test_invoice::*;
    let (country, format) = (Country::France, Format::FacturxEn16931);
    let day = fakt_core::date::Date::new(2026, 12, 8);
    let invoice = TestInvoice::new(country, format, Process::S1, false, id, day, "", None, country.sample_lines(), vec![]).unwrap();
    invoice.to_xml()
}

fn embedded(path: &Path) -> String {
    String::from_utf8(fakt_core::pdf::extract_primary_xml(path).unwrap()).unwrap()
}

// XML files.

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
        let mut app = App::new();
        app.open(&folder.file(&format!("{i}.xml"), bytes)).unwrap();
        let copy = folder.0.join(format!("copy-{i}.xml"));
        app.save(Kind::Invoice, Some(&copy)).unwrap();
        assert_eq!(std::fs::read(&copy).unwrap(), *bytes);
        // An edit and its undo leave no trace either; and the copy reopens the same.
        app.write("x\u{e9}");
        assert!(app.d().is_changed());
        app.command(Command::Undo);
        assert!(!app.d().is_changed());
        app.save(Kind::Invoice, None).unwrap();
        app.open(&copy).unwrap();
        let again = folder.0.join(format!("again-{i}.xml"));
        app.save(Kind::Invoice, Some(&again)).unwrap();
        assert_eq!(std::fs::read(again).unwrap(), *bytes);
    }
}

#[test]
fn the_original_is_written_over_only_when_the_user_agrees() {
    let folder = Folder::new("ours");
    let source = folder.file("in.xml", "<a/>");
    let mut app = App::new();
    app.open(&source).unwrap();
    assert!(matches!(app.prepare(Kind::Invoice, None), News::NothingToSave));
    app.write("<!-- x -->");
    let News::Replaces(save, Original { is_touched: false }) = app.prepare(Kind::Invoice, None) else { panic!("it is the original") };
    assert!(!app.s.save(save), "nobody agreed yet");
    assert!(app.refusal(Kind::Invoice, &folder.0.join(".").join("in.xml")).contains("is open in Fakt-utils"));
    assert!(app.refusal(Kind::Invoice, &folder.0.join("in")).contains("exists already"));
    assert!(app.refusal(Kind::Invoice, &folder.0.join("in.pdf")).contains(".xml"));
    app.save(Kind::Invoice, Some(&folder.0.join("out"))).unwrap();
    assert_eq!(std::fs::read(&source).unwrap(), b"<a/>");
    assert_eq!((app.d().name(), app.d().is_changed()), ("out.xml".to_string(), false));
    // The app wrote that file, so there is nothing to ask about it, but for the findings.
    app.write("y");
    assert!(matches!(app.prepare(Kind::Invoice, None), News::Invalid(..)));
    app.command(Command::Undo);
    // Another program wrote to it, as many bytes and with the same date: that is asked again.
    let path = folder.0.join("out.xml");
    let ours = std::fs::read(&path).unwrap();
    let date = std::fs::metadata(&path).unwrap().modified().unwrap();
    folder.file("out.xml", vec![b' '; ours.len()]);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(date).unwrap();
    assert!(matches!(app.prepare(Kind::Invoice, None), News::Replaces(_, Original { is_touched: true })));
    folder.file("out.xml", &ours);
    assert!(matches!(app.prepare(Kind::Invoice, None), News::NothingToSave));
    assert_eq!(folder.names(), ["in.xml", "out.xml"]);
}

#[test]
fn a_file_that_changes_while_the_user_decides_is_not_written_over() {
    let folder = Folder::new("race");
    let mut app = App::new();
    app.open(&folder.file("in.xml", "<a/>")).unwrap();
    app.write("<!-- x -->");
    let agreed = |news: News| match news {
        News::Replaces(save, _) => save.over_original(),
        news => news,
    };
    for to in [None, Some(folder.0.join("new.xml"))] {
        let news = app.prepare(Kind::Invoice, to.as_deref());
        let News::Invalid(save, ..) = agreed(news) else { panic!("<a/> is no invoice") };
        let News::MaySave(save) = save.despite_findings() else { panic!("all was asked") };
        let path = save.path().to_path_buf();
        std::fs::write(&path, "theirs").unwrap();
        assert!(app.s.save(save));
        assert!(matches!(app.next(), News::NotSaved(_, NotSaved::Touched)));
        assert_eq!(std::fs::read(path).unwrap(), b"theirs");
        assert!(app.d().is_changed());
    }
    assert_eq!(folder.names(), ["in.xml", "new.xml"]);
}

#[cfg(unix)]
#[test]
fn a_link_stays_a_link_and_the_file_keeps_its_rights() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new("link");
    let source = folder.file("original.xml", "<a/>");
    std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o600)).unwrap();
    let link = folder.0.join("current.xml");
    std::os::unix::fs::symlink(&source, &link).unwrap();
    let mut app = App::new();
    app.open(&link).unwrap();
    app.write(" ");
    assert!(app.refusal(Kind::Invoice, &source).contains("is open in Fakt-utils"));
    app.command(Command::Undo);
    app.write("<!-- x -->");
    app.save(Kind::Invoice, None).unwrap();
    assert!(std::fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(std::fs::read(&source).unwrap(), b"<!-- x --><a/>");
    assert_eq!(std::fs::metadata(&source).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_file_that_cannot_be_read_leaves_the_open_one() {
    let folder = Folder::new("unread");
    let mut app = App::new();
    app.open(&folder.file("in.xml", "<a/>")).unwrap();
    for (name, bytes) in [("a.pdf", &b"x"[..]), ("b.xml", b"%PDF-1.7"), ("c.xml", b"<a>\xE9</a>"), ("d.xml", b"\xFF\xFE<\0a")] {
        assert!(app.open(&folder.file(name, bytes)).is_err(), "{name}");
    }
    assert!(app.open(&folder.file("no-invoice.pdf", blank_pdf(1))).is_err());
    assert!(app.open(&folder.file("e.xml", vec![b' '; 10 * 1024 * 1024 + 1])).is_err());
    assert!(app.open(&folder.0.join("missing.xml")).is_err());
    assert_eq!(app.d().name(), "in.xml");
}

#[test]
fn what_the_encoding_cannot_hold_is_not_saved() {
    let folder = Folder::new("encoding");
    let mut app = App::new();
    app.open(&folder.file("in.xml", b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?>\n<a>\xE9</a>")).unwrap();
    app.d().view.buffer.set_caret(48, false);
    app.write("€");
    let why = app.save(Kind::Invoice, Some(&folder.0.join("out.xml"))).unwrap_err();
    assert!(why.starts_with("Line 2 has the character \"€\""), "{why}");
    assert!(app.d().is_changed());
    assert_eq!(folder.names(), ["in.xml"]);
    app.s.validate();
    assert!(matches!(app.next(), News::Validated(_)));
    assert!(app.d().failure().unwrap().to_string().starts_with("Line 2"));
    app.write("x");
    assert_eq!(app.d().failure(), None, "that was about another text");
}

// Results and the text they are about.

#[test]
fn a_result_counts_only_for_the_text_it_was_asked_for() {
    let folder = Folder::new("results");
    let bytes = lines_invoice(1);
    let (first, second) = (folder.file("1.xml", &bytes), folder.file("2.xml", &bytes));
    let mut app = App::new();
    app.open(&first).unwrap();
    app.s.validate();
    assert!(app.s.is_validating());
    let late = app.arrived();
    // The same bytes in another document, even the same file opened again, are another text.
    app.open(&second).unwrap();
    assert!(!app.s.is_validating());
    assert!(matches!(app.s.accept(late), News::Nothing));
    assert_eq!(app.d().check(), Check::Never);
    app.open(&first).unwrap();
    app.s.validate();
    let old = app.arrived();
    // An edit while the result is on its way.
    app.write("x");
    assert!(app.s.is_validation_due());
    assert!(!app.s.is_validating() && matches!(app.s.accept(old), News::Nothing));
    assert_eq!(app.d().check(), Check::Never);
    app.validate();
    assert_eq!(app.d().check(), Check::Current);
    assert_eq!(app.codes()[0], "XML-MALFORMED");
}

#[test]
fn findings_go_out_of_date_and_come_back_with_undo() {
    let folder = Folder::new("undo");
    let mut app = App::new();
    app.open(&folder.file("1.xml", lines_invoice(2))).unwrap();
    app.validate();
    let d = app.d();
    assert!(d.findings().unwrap().errors > 0 && !d.view.buffer.marks().is_empty());
    let marks = d.view.buffer.marks().to_vec();
    assert_eq!(d.step(false), Some(d.findings().unwrap().items.len() - 1));
    let i = d.step(true).unwrap();
    d.select(Some(i));
    d.view.buffer.set_caret(0, false);
    // Take the marked elements out altogether, so that their marks fall together.
    d.view.buffer.select_all();
    app.write("<a/>");
    assert_eq!(app.d().check(), Check::OutOfDate);
    app.command(Command::Undo);
    assert!(!app.s.is_validation_due(), "this text was validated");
    assert_eq!(app.d().check(), Check::Current);
    assert_eq!(app.d().view.buffer.marks(), marks);
    app.s.validate();
    assert!(!app.s.is_validating());
}

#[test]
fn an_outdated_validation_stops_soon() {
    let folder = Folder::new("stop");
    let mut app = App::new();
    app.open(&folder.file("big.xml", lines_invoice(if cfg!(debug_assertions) { 20_000 } else { 100_000 }))).unwrap();
    let small = folder.file("small.xml", lines_invoice(1));
    app.s.validate();
    std::thread::sleep(Duration::from_millis(100));
    app.open(&small).unwrap();
    app.validate();
    assert_eq!(app.d().check(), Check::Current);
    assert!(app.quiet(), "the big one never delivered");
}

#[test]
fn a_result_for_other_rules_does_not_count() {
    let folder = Folder::new("rules");
    let mut app = App::new();
    app.open(&folder.file("1.xml", convertible_ubl_invoice_xml("RULES"))).unwrap();
    app.s.validate();
    let late = app.arrived();
    let france = Rules { profile: ValidationProfile::FranceCtc, ..Rules::default() };
    // Before the first validation finished.
    app.s.set_rules(france.clone());
    assert!(matches!(app.s.accept(late), News::Nothing));
    app.validate();
    assert_eq!(app.d().check(), Check::Current);
    app.s.set_rules(Rules::default());
    assert_eq!(app.d().check(), Check::OutOfDate);
    assert!(app.d().is_checked_text(), "the text is the same, the rules are not");
    app.write(" ");
    assert!(!app.d().is_checked_text());
    app.command(Command::Undo);
    assert!(app.d().is_checked_text() && app.s.is_validation_due());
    app.s.set_rules(france);
    assert_eq!(app.d().check(), Check::Current, "these findings were made by these rules");
}

fn made(title: &str) -> Made {
    Made { title: title.into(), syntax: Syntax::Ubl, suggested: title.into() }
}

#[test]
fn converting_adds_a_document_made_from_the_text_on_screen() {
    let folder = Folder::new("convert");
    let source = folder.file("in.xml", convertible_invoice_xml("FIRST"));
    let mut app = App::new();
    app.open(&source).unwrap();
    let invoice = app.d().id();
    assert_eq!(app.d().facts().syntax(), Some(Syntax::Cii));
    assert!(!app.s.convert(Syntax::Cii), "it is CII already");
    app.change("FIRST", "SECOND");
    assert!(app.s.convert(Syntax::Ubl));
    assert_eq!(app.s.task(), Some(&Task::Converting(Syntax::Ubl)));
    let News::Converted { announce, .. } = app.next() else { panic!("it can be converted") };
    assert!(announce.contains("Converted UBL"));
    let output = app.d().id();
    assert_ne!(output, invoice);
    assert!(app.d().view.buffer.text().contains("SECOND"), "with the edits nobody saved");
    assert_eq!((app.d().title().as_str(), app.d().is_changed(), app.d().facts().format), ("Converted UBL", true, "UBL XML"));
    assert_eq!(app.d().made().unwrap().suggested, folder.0.join("in.ubl.xml"));

    // Half a tag: what the invoice was stays on view, and there is nothing to convert.
    app.write("<");
    app.s.analyze();
    assert!(matches!(app.next(), News::Analyzed(_)));
    assert!(app.d().facts().is_broken && app.d().facts().analysis.is_some());
    assert!(!app.s.convert(Syntax::Cii));
    app.command(Command::Undo);
    app.s.analyze();
    app.next();
    // Saved, it is saved again to the same file without a question, and never over the opened one.
    assert!(app.refusal(Kind::Invoice, &source).contains("is open in Fakt-utils"));
    let target = folder.0.join("in.ubl.xml");
    app.save(Kind::Invoice, Some(&target)).unwrap();
    app.change("SECOND", "THIRD");
    app.save(Kind::Invoice, None).unwrap();
    assert!(std::fs::read_to_string(&target).unwrap().contains("THIRD"));
    assert!(std::fs::read_to_string(&source).unwrap().contains("FIRST"));

    // A round trip from the output, given up: nothing comes of it.
    assert!(app.s.convert(Syntax::Cii) && app.s.stop_task());
    assert!(matches!(app.next(), News::Nothing));
    assert_eq!(app.s.documents().len(), 2);
}

#[test]
fn what_is_known_of_a_text_is_brought_up_to_date_after_a_switch() {
    let folder = Folder::new("due");
    let mut app = App::new();
    app.open(&folder.file("in.xml", convertible_invoice_xml("FIRST"))).unwrap();
    let invoice = app.d().id();
    app.s.add(Document::generated(made("Copy"), "<a/>".into()));
    let copy = app.d().id();
    assert!(!app.s.is_analysis_due());
    app.s.switch(invoice);
    app.change("FIRST", "SECOND");
    assert!(app.s.is_analysis_due());
    app.s.switch(copy);
    assert!(!app.s.is_analysis_due());
    app.s.switch(invoice);
    assert!(app.s.is_analysis_due(), "it was not done meanwhile");
    app.s.analyze();
    assert!(matches!(app.next(), News::Analyzed(_)));
    assert!(!app.s.is_analysis_due());
    app.command(Command::Undo);
    assert!(app.s.is_analysis_due());
}

/// Whatever works on a document calls itself for each level of it. A thread that runs out of stack ends the app.
#[test]
fn a_very_deep_invoice_is_refused_everywhere() {
    let folder = Folder::new("deep");
    let shallow = convertible_invoice_xml("DEEP");
    let at = shallow.rfind("</").unwrap();
    for (levels, is_fine) in [(90, true), (900, false), (300_000, false)] {
        let xml = format!("{}{}{}{}", &shallow[..at], "<x>".repeat(levels), "</x>".repeat(levels), &shallow[at..]);
        let mut app = App::new();
        app.open(&folder.file("deep.xml", xml)).unwrap();
        assert_eq!(app.d().facts().syntax().is_some(), is_fine);
        app.s.visualize();
        assert!(matches!(app.next(), News::Visualized));
        app.validate();
        let target = folder.0.join(format!("{levels}.xml"));
        for number in 0..3 {
            let began = match number {
                0 => app.s.convert(Syntax::Ubl),
                1 => app.s.convert_to_pdf(false, &target.with_extension("pdf")),
                _ => app.s.anonymize(false, &target),
            };
            assert_eq!(began, is_fine);
            if began {
                app.next();
                let id = app.s.source().unwrap().id();
                app.s.switch(id);
            }
        }
    }
}

#[test]
fn a_result_is_not_saved_over_the_invoice_through_a_link() {
    let folder = Folder::new("result-link");
    let source = folder.file("in.xml", convertible_invoice_xml("SOURCE"));
    let elsewhere = folder.file("out.xml", "<a/>");
    let link = folder.0.join("link.xml");
    #[cfg(unix)]
    let set = |to: &Path| std::os::unix::fs::symlink(to, &link);
    #[cfg(windows)]
    let set = |to: &Path| std::os::windows::fs::symlink_file(to, &link);
    if set(&elsewhere).is_err() {
        return; // Windows lets only some users make links.
    }
    let mut app = App::new();
    app.open(&source).unwrap();
    app.s.add(Document::generated(made("Copy"), "<a>1</a>".into()));
    app.save(Kind::Invoice, Some(&link)).unwrap();
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "<a>1</a>");
    std::fs::remove_file(&link).unwrap();
    set(&source).unwrap();
    app.write("x");
    let id = app.d().id();
    assert!(app.s.prepare_save(id, Kind::Invoice, None));
    let News::NotSaved(_, NotSaved::Other(why)) = app.next() else { panic!("the link leads to the open invoice now") };
    assert!(why.to_string().contains("is open in Fakt-utils"), "{why}");
}

/// As when one folder is mounted at two places: no name tells that they are one file.
#[test]
fn a_result_is_not_saved_over_the_invoice_under_another_name() {
    let folder = Folder::new("result-name");
    let source = folder.file("in.xml", convertible_invoice_xml("SOURCE"));
    let other = folder.0.join("other.xml");
    std::fs::hard_link(&source, &other).unwrap();
    let mut app = App::new();
    app.open(&source).unwrap();
    app.s.add(Document::generated(made("Copy"), "<a>1</a>".into()));
    assert!(app.refusal(Kind::Invoice, &other).contains("is open in Fakt-utils"));
}

#[test]
fn copies_are_files_of_their_own() {
    let folder = Folder::new("copies");
    let source = folder.file("in.xml", convertible_invoice_xml("COPIED"));
    let mut app = App::new();
    app.open(&source).unwrap();
    assert!(app.s.convert_to_pdf(false, &folder.0.join("in-facturx.pdf")));
    let News::PdfMade(copy) = app.next() else { panic!("it can be a PDF") };
    assert!(embedded(&copy.path).contains("COPIED"));
    assert!(app.s.anonymize(false, &folder.0.join("in-anonymized")));
    let News::Anonymized(copy) = app.next() else { panic!("it can be anonymized") };
    assert!(!std::fs::read_to_string(&copy.path).unwrap().contains("COPIED"));
    // What stands beside the invoice in the file names people too.
    let secret = "Secret Name Ltd";
    let xml = convertible_invoice_xml("COPIED");
    let at = xml.rfind("</").unwrap();
    let remarks = format!("<!--{secret}-->{}<!--{secret}--><?made by {secret}?>{}<?made by {secret}?>", &xml[..at], &xml[at..]);
    app.open(&folder.file("remarks.xml", remarks.replacen(&format!("<!--{secret}--><?xml"), "<?xml", 1))).unwrap();
    assert!(app.s.anonymize(false, &folder.0.join("remarks-anonymized")));
    let News::Anonymized(copy) = app.next() else { panic!("it can be anonymized") };
    assert!(!std::fs::read_to_string(&copy.path).unwrap().contains(secret));
    app.open(&source).unwrap();
    // Not over a file that is open, and not over one the file dialog did not ask about.
    for (to, why) in [("in.xml", "is open"), ("in-facturx", "exists already")] {
        let to = folder.0.join(to);
        if to.extension().is_some() {
            app.s.anonymize(false, &to)
        } else {
            app.s.anonymize(true, &to)
        };
        let News::NotConverted(Task::Anonymizing, told) = app.next() else { panic!("{} is taken", to.display()) };
        assert!(told.to_string().contains(why), "{told}");
    }
    // Given up, it leaves nothing behind.
    let names = folder.names();
    assert!(app.s.convert_to_pdf(false, &folder.0.join("never.pdf")) && app.s.stop_task());
    assert!(matches!(app.next(), News::Nothing));
    assert_eq!(folder.names(), names);
    assert_eq!(app.s.documents().len(), 1);
}

#[test]
fn a_test_invoice_is_written_beside_what_is_open() {
    let folder = Folder::new("test-invoice");
    let mut app = App::new();
    assert!(app.s.create_test_invoice(Default::default(), &folder.0.join("test")));
    let News::Created(created, file) = app.next() else { panic!("the form is complete as it is") };
    assert!(app.s.documents().is_empty());
    // Given up, it writes nothing; or it was too late for that, and then it is told.
    let names = folder.names();
    assert!(app.s.create_test_invoice(Default::default(), &folder.0.join("never.pdf")) && app.s.stop_task());
    assert!(matches!(app.next(), News::Nothing));
    assert_eq!(folder.names(), names);
    app.open(&created.path).unwrap();
    assert!(app.d().pdf().is_some(), "France's first format is Factur-X");
    assert!(app.d().is_of(&file));
    // Another file under its name has nothing to do with the rules it is checked by.
    std::fs::write(&created.path, invoice_pdf("OTHER")).unwrap();
    app.open(&created.path).unwrap();
    assert!(!app.d().is_of(&file));
}

#[test]
fn each_open_document_keeps_its_own_results_and_file() {
    let folder = Folder::new("tabs");
    let source = folder.file("in.xml", convertible_invoice_xml("SOURCE"));
    let mut app = App::new();
    app.open(&source).unwrap();
    let invoice = app.d().id();
    app.s.add(Document::generated(made("in-ubl.xml"), "<broken>".into()));
    let output = app.d().id();
    assert!(app.d().is_changed(), "it is nowhere yet");
    // A validation that ends after another tab came to the front belongs to the tab it was started in.
    app.s.validate();
    app.s.switch(invoice);
    assert!(!app.s.is_validating());
    assert!(matches!(app.next(), News::Validated(_)));
    assert_eq!(app.d().check(), Check::Never);
    app.s.switch(output);
    assert_eq!(app.codes(), ["XML-MALFORMED"]);
    // So does a save, whatever is in front when it ends.
    assert!(!app.s.prepare_save(output, Kind::Invoice, None), "it has no file");
    assert!(app.refusal(Kind::Invoice, &source).contains("is open in Fakt-utils"));
    let target = folder.0.join("in-ubl.xml");
    // It is saved as it is, broken or not.
    let News::MaySave(save) = app.prepare(Kind::Invoice, Some(&target)) else { panic!("there is nothing to ask") };
    app.s.save(save);
    app.s.switch(invoice);
    assert!(matches!(app.next(), News::Saved(_)));
    assert_eq!((app.d().name(), app.d().path()), ("in.xml".to_string(), Some(source.as_path())));
    app.s.switch(output);
    let d = app.d();
    assert_eq!((d.path(), d.is_changed()), (Some(target.as_path()), false));
    app.s.close_one(output);
    assert_eq!(app.d().id(), invoice);
    // The one before a closed one comes, and not always the invoice.
    let others = ["x.xml", "y.xml"].map(|name| {
        app.s.add(Document::generated(made(name), "<a/>".into()));
        app.d().id()
    });
    app.s.close_one(others[1]);
    assert_eq!(app.d().id(), others[0]);
    app.s.switch(invoice);
    app.s.close_one(others[0]);
    assert_eq!(app.d().id(), invoice);
    app.s.add(Document::generated(made("x.xml"), "<a/>".into()));
    app.s.close_one(invoice);
    assert!(app.s.documents().is_empty());
}

#[test]
fn work_the_user_waits_for_is_one_at_a_time_and_can_be_given_up() {
    let folder = Folder::new("task");
    let (first, second) = (folder.file("1.xml", "<a/>"), folder.file("2.xml", "<b/>"));
    let mut app = App::new();
    app.open(&first).unwrap();
    let target = folder.0.join("3.xml");
    let ready = |app: &mut App| {
        let News::Invalid(save, ..) = app.prepare(Kind::Invoice, Some(&target)) else { panic!("it has findings") };
        let News::MaySave(save) = save.despite_findings() else { panic!("all was asked") };
        save
    };
    let (one, two, three) = (ready(&mut app), ready(&mut app), ready(&mut app));
    assert!(app.s.open(&second));
    let id = app.d().id();
    assert!(!app.s.open(&first) && !app.s.save(one) && !app.s.prepare_save(id, Kind::Invoice, None), "one at a time");
    assert!(app.s.stop_task());
    assert!(matches!(app.next(), News::Nothing), "it was given up");
    assert_eq!(app.d().name(), "1.xml");
    assert!(app.quiet() && !target.exists());
    assert!(app.s.save(two));
    assert!(!app.s.stop_task(), "a file is written to its end");
    assert!(matches!(app.next(), News::Saved(_)));
    // The text the user asked to save is not there any more.
    app.write("x");
    assert!(!app.s.save(three));
    assert!(app.s.task().is_none());
}

// Hybrid PDFs.

#[test]
fn an_edited_pdf_is_saved_with_the_new_invoice_in_it() {
    let folder = Folder::new("pdf");
    let source = folder.file("in.pdf", invoice_pdf("PDF-1"));
    let before = std::fs::read(&source).unwrap();
    let mut app = App::new();
    app.open(&source).unwrap();
    assert_eq!(app.d().showing, Showing::Pdf);
    assert!(!app.d().profile().is_empty());
    app.change("PDF-1", "PDF-2");
    // The copy.
    let copy = folder.0.join("copy.pdf");
    assert!(app.refusal(Kind::Invoice, &folder.0.join("copy.xml")).contains(".pdf"));
    let save = match app.prepare(Kind::Invoice, Some(&copy)) {
        News::MaySave(save) => save,
        News::Invalid(..) => panic!("{:?}", app.codes()),
        _ => panic!("something else arrived"),
    };
    app.s.save(save);
    assert!(matches!(app.next(), News::Saved(_)));
    assert!(embedded(&copy).contains("PDF-2"));
    assert_eq!(std::fs::read(&source).unwrap(), before);
    let d = app.d();
    assert_eq!((d.path(), d.is_changed(), d.check()), (Some(copy.as_path()), false, Check::Current));
    assert_eq!(*d.pdf().unwrap().bytes, std::fs::read(&copy).unwrap(), "what is shown is what was written");
    // In place, and undo still knows the text before.
    app.command(Command::Undo);
    assert!(app.d().is_changed());
    app.save(Kind::Invoice, None).unwrap();
    assert!(embedded(&copy).contains("PDF-1"));
    assert_eq!(folder.names(), ["copy.pdf", "in.pdf"]);
}

#[test]
fn a_pdf_nobody_edited_is_validated_whole_and_copied_whole() {
    let folder = Folder::new("whole");
    let pdf = non_compliant_facturx_pdf(&folder.0, &mustang_invoice_xml("WHOLE"));
    let mut app = App::new();
    app.open(&pdf).unwrap();
    // The file may change; what was opened is what is checked and copied.
    let bytes = std::fs::read(&pdf).unwrap();
    std::fs::write(&pdf, b"gone").unwrap();
    app.validate();
    assert!(app.codes().iter().any(|c| c.starts_with("VERAPDF-")), "{:?}", app.codes());
    app.save(Kind::Invoice, Some(&folder.0.join("same.pdf"))).unwrap();
    assert_eq!(std::fs::read(folder.0.join("same.pdf")).unwrap(), bytes);
    assert_eq!(app.d().check(), Check::Current);
    assert!(app.codes().iter().any(|c| c.starts_with("VERAPDF-")), "the check of its text took nothing away");
    // Edited, it is its text that is checked; saving checks the whole again.
    app.write(" ");
    app.validate();
    assert!(!app.codes().iter().any(|c| c.starts_with("VERAPDF-")), "{:?}", app.codes());
}

#[test]
fn typing_back_to_the_saved_text_leaves_nothing_unsaved() {
    let folder = Folder::new("back");
    let mut app = App::new();
    app.open(&folder.file("in.pdf", invoice_pdf("BACK"))).unwrap();
    app.validate();
    app.write("x");
    assert!(app.d().is_edited() && app.d().check() == Check::OutOfDate);
    app.command(Command::Backspace { word: false });
    let d = app.d();
    assert!(!d.is_edited() && !d.is_changed(), "the text is the file's again");
    assert_eq!(d.check(), Check::Current, "and the findings about the whole PDF count again");
    assert!(!app.s.is_validation_due());
    // As long as the saved one, and another.
    app.change("BACK", "BACH");
    assert!(app.d().is_edited());
    app.change("BACH", "BACK");
    assert!(!app.d().is_edited());
    app.command(Command::Undo);
    assert!(app.d().is_edited() && app.d().view.buffer.text().contains("BACH"));
    app.command(Command::Redo);
    assert!(!app.d().is_edited());
    // What counts is the text that was saved last.
    app.change("BACK", "NEXT");
    app.save(Kind::Invoice, Some(&folder.0.join("out.pdf"))).unwrap();
    app.change("NEXT", "BACK");
    assert!(app.d().is_edited());
    app.change("BACK", "NEXT");
    assert!(!app.d().is_edited());
}

#[test]
fn repair_builds_the_container_anew() {
    let folder = Folder::new("repair");
    let pdf = non_compliant_facturx_pdf(&folder.0, &embedded(&folder.file("good.pdf", invoice_pdf("REPAIR"))));
    let mut app = App::new();
    app.open(&pdf).unwrap();
    app.validate();
    let container = |app: &App| app.codes().iter().filter(|c| c.starts_with("VERAPDF-") || c.starts_with("BR-HYBRID")).count();
    assert!(container(&app) > 0);
    let id = app.d().id();
    assert!(!app.s.prepare_save(id, Kind::Repaired, None), "never into the original");
    app.write(" ");
    assert!(!app.s.prepare_save(id, Kind::Repaired, Some(&folder.0.join("repaired.pdf"))), "it is not the invoice in the PDF any more");
    app.command(Command::Undo);
    let News::MaySave(save) = app.prepare(Kind::Repaired, Some(&folder.0.join("repaired.pdf"))) else {
        panic!("the container's faults do not count against its repair")
    };
    // A check of the damaged PDF that is still under way says nothing about the new one.
    app.s.set_rules(Rules { profile: ValidationProfile::FranceCtc, ..Rules::default() });
    app.s.validate();
    let late = app.arrived();
    let source = app.d().path().unwrap().to_path_buf();
    let News::MaySave(old) = app.prepare(Kind::Invoice, Some(&folder.0.join("old.pdf"))) else { panic!("there is nothing to ask") };
    app.s.save(save);
    assert!(matches!(app.next(), News::Saved(_)));
    assert!(!app.s.save(old), "that was checked in the PDF before");
    assert!(source.exists());
    assert!(matches!(app.s.accept(late), News::Nothing));
    app.s.set_rules(Rules::default());
    assert_ne!(app.d().check(), Check::Current, "it was saved while other rules were chosen");
    app.validate();
    assert_eq!(app.d().name(), "repaired.pdf");
    assert_eq!(app.d().check(), Check::Current);
    assert_eq!(container(&app), 0, "{:?}", app.codes());
}

#[test]
fn a_pdf_that_cannot_be_written_leaves_everything_as_it_was() {
    let folder = Folder::new("refused");
    let source = folder.file("in.pdf", invoice_pdf("REFUSED"));
    let target = folder.file("other.pdf", "there before");
    let mut app = App::new();
    app.open(&source).unwrap();
    app.write("<broken");
    let why = app.save(Kind::Invoice, Some(&target)).unwrap_err();
    assert!(why.contains("Cannot save") || why.contains("Could not"), "{why}");
    assert_eq!(std::fs::read(&target).unwrap(), b"there before");
    let d = app.d();
    assert!(d.is_changed() && d.path() == Some(&source));
    assert_eq!(folder.names(), ["in.pdf", "other.pdf"]);
}

#[test]
fn an_invoice_deep_in_the_name_tree_is_replaced_too() {
    let folder = Folder::new("deep-name-tree");
    let source = folder.file("in.pdf", invoice_pdf("DEEP-1"));
    edit_pdf(&source, &source, |doc| {
        let names = doc.get_dictionary(catalog_id(doc)).unwrap().get(b"Names").unwrap().clone();
        let names = names.as_reference().map(|id| doc.get_dictionary(id).unwrap().clone()).unwrap_or_else(|_| names.as_dict().unwrap().clone());
        let leaf = names.get(b"EmbeddedFiles").unwrap().clone();
        let leaf = if leaf.as_reference().is_ok() { leaf } else { doc.add_object(leaf).into() };
        let mut tree = lopdf::Dictionary::new();
        tree.set("Kids", vec![leaf]);
        let tree = doc.add_object(tree);
        let mut names = names;
        names.set("EmbeddedFiles", tree);
        let root = catalog_id(doc);
        doc.get_dictionary_mut(root).unwrap().set("Names", names);
    });
    let mut app = App::new();
    app.open(&source).unwrap();
    app.change("DEEP-1", "DEEP-2");
    app.save(Kind::Invoice, None).unwrap();
    assert!(embedded(&source).contains("DEEP-2"));
}

#[test]
fn a_signed_pdf_is_only_saved_unsigned_and_elsewhere() {
    let folder = Folder::new("signed");
    let signed = add_placeholder_signature(&non_compliant_facturx_pdf(&folder.0, &mustang_invoice_xml("SIGNED")));
    edit_pdf(&signed.clone(), &signed, |doc| {
        let page = *doc.get_pages().values().next().unwrap();
        let widget = doc.get_dictionary(page).unwrap().get(b"Annots").unwrap().as_array().unwrap()[0].as_reference().unwrap();
        let w = doc.get_dictionary_mut(widget).unwrap();
        w.set("F", 4);
        w.set("Rect", vec![0.into(), 0.into(), 0.into(), 0.into()]);
    });
    let before = std::fs::read(&signed).unwrap();
    let mut app = App::new();
    app.open(&signed).unwrap();
    app.change("SIGNED", "SIGNED-2");
    assert_eq!(app.save(Kind::Invoice, None).unwrap_err(), "signed");
    assert!(app.d().is_changed());
    let copy = folder.0.join("unsigned.pdf");
    let id = app.d().id();
    assert!(!app.s.prepare_save(id, Kind::Unsigned, None), "never into the original");
    assert!(app.refusal(Kind::Unsigned, &signed).contains("is open in Fakt-utils"));
    app.save(Kind::Unsigned, Some(&copy)).unwrap();
    assert!(embedded(&copy).contains("SIGNED-2"));
    assert!(!fakt_core::pdf_save::has_pdf_digital_signature(&copy).unwrap());
    assert_eq!(std::fs::read(&signed).unwrap(), before);
    assert_eq!(app.d().name(), "unsigned.pdf");
}

// The picture drawn from the XML.

#[test]
fn the_picture_is_of_the_text_as_it_is_now() {
    let folder = Folder::new("visual");
    let mut app = App::new();
    app.open(&folder.file("in.xml", convertible_invoice_xml("VISUAL"))).unwrap();
    assert_eq!(app.d().showing, Showing::Visual);
    assert!(!app.s.save_visual(&folder.0.join("v.pdf")), "nothing is drawn yet");
    app.s.visualize();
    let late = app.arrived();
    app.write(" ");
    assert!(matches!(app.s.accept(late), News::Nothing));
    assert!(app.d().visual().is_none());
    app.s.visualize();
    assert!(matches!(app.next(), News::Visualized));
    // That blank stands before the XML declaration.
    assert!(app.d().visual().unwrap().is_err());
    app.command(Command::Undo);
    assert!(app.d().visual().is_none());
    app.s.visualize();
    assert!(matches!(app.next(), News::Visualized));
    let pdf = app.d().visual().unwrap().unwrap().clone();
    assert!(pdf.starts_with(b"%PDF-"));
    let target = folder.0.join("v.pdf");
    let source = folder.0.join("in.xml");
    assert!(app.s.save_visual(&source.with_extension("")));
    assert!(matches!(app.next(), News::FileSaved(_)), "in.pdf is free");
    assert!(app.s.save_visual(&target) && !app.s.save_visual(&target), "one at a time");
    assert!(matches!(app.next(), News::FileSaved(_)));
    assert_eq!(std::fs::read(&target).unwrap(), *pdf);
    assert_eq!(app.d().name(), "in.xml", "the invoice is still its own file");
}

#[test]
fn another_language_draws_the_picture_anew() {
    let folder = Folder::new("language");
    let mut app = App::new();
    app.open(&folder.file("in.xml", convertible_invoice_xml("LANGUAGE"))).unwrap();
    app.s.visualize();
    assert!(matches!(app.next(), News::Visualized));
    let english = app.d().visual().unwrap().unwrap().clone();
    app.s.set_language(Language::De);
    assert!(app.d().visual().is_none(), "the English one is gone");
    app.s.visualize();
    let late = app.arrived();
    app.s.set_language(Language::Fr);
    assert!(matches!(app.s.accept(late), News::Nothing), "a German one that comes now is not wanted");
    assert!(app.d().visual().is_none());
    app.s.visualize();
    assert!(matches!(app.next(), News::Visualized));
    assert_ne!(*app.d().visual().unwrap().unwrap(), english);
}

#[test]
fn a_life_cycle_message_has_its_own_rules_and_no_picture() {
    let folder = Folder::new("cdar");
    let mut app = App::new();
    app.open(&folder.file("in.xml", cdar_xml())).unwrap();
    assert_eq!((app.d().showing, app.d().rules().profile), (Showing::Xml, ValidationProfile::FranceCtc));
    assert!(!app.d().can_visualize());
    // An invoice that becomes one follows, and what the window says of it.
    app.open(&folder.file("2.xml", convertible_invoice_xml("CDAR"))).unwrap();
    assert!(app.d().showing == Showing::Visual && !app.d().profile().is_empty());
    app.command(Command::SelectAll);
    app.write(&cdar_xml());
    app.s.analyze();
    assert!(matches!(app.next(), News::Analyzed(_)));
    assert_eq!((app.d().showing, app.d().rules().profile, app.d().profile()), (Showing::Xml, ValidationProfile::FranceCtc, "France CTC CDAR"));
    // "Auto" is no choice that would stay when the invoice becomes such a message.
    app.s.set_rules(Rules::default());
    assert_eq!(app.d().rules().profile, ValidationProfile::FranceCtc);
    app.s.analyze();
    assert!(matches!(app.next(), News::Analyzed(_)));
    assert_eq!(app.d().rules().profile, ValidationProfile::FranceCtc);
    // What the user chose stays, whatever comes to light about the text.
    app.open(&folder.file("3.xml", convertible_invoice_xml("CHOSEN"))).unwrap();
    app.s.set_rules(Rules { profile: ValidationProfile::FranceCtc, ..Rules::default() });
    app.s.analyze();
    assert!(matches!(app.next(), News::Analyzed(_)));
    assert_eq!(app.d().rules().profile, ValidationProfile::FranceCtc);
}

#[test]
fn an_austrian_invoice_is_validated_and_drawn() {
    use fakt_core::test_invoice::{Country, Format, Process, TestInvoice};
    let folder = Folder::new("ebinterface");
    let mut app = App::new();
    let (country, format) = (Country::Austria, Format::EbInterface);
    let day = fakt_core::date::Date::new(2027, 1, 1);
    let invoice = TestInvoice::new(country, format, Process::None, false, "AT-1", day, "", None, country.sample_lines(), vec![]).unwrap();
    app.open(&folder.file("in.xml", invoice.to_xml())).unwrap();
    assert_eq!((app.d().showing, app.d().rules().profile, app.d().profile()), (Showing::Visual, ValidationProfile::Default, "ebInterface 6.1"));
    assert!(app.d().can_visualize());
    app.validate();
    let report = &app.d().findings().unwrap().report;
    assert!(!report.issues().iter().any(|i| i.blocking() || i.warning()), "{:?}", report.issues());
    // A version without rules has no picture, nor does one that an invoice on the page of the picture becomes.
    let unknown = String::from_utf8(invoice.to_xml()).unwrap().replace("schema/6p1/", "schema/6p2/");
    app.open(&folder.file("2.xml", convertible_invoice_xml("EB"))).unwrap();
    assert_eq!(app.d().showing, Showing::Visual);
    app.command(Command::SelectAll);
    app.write(&unknown);
    app.s.analyze();
    assert!(matches!(app.next(), News::Analyzed(_)));
    assert_eq!((app.d().showing, app.d().can_visualize()), (Showing::Xml, false));
}

// Formatting.

#[test]
fn formatting_is_one_step_and_keeps_the_caret_and_the_line_ends() {
    let folder = Folder::new("format");
    let source = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n<a><b>1</b><c x=\"1\"><d>two words</d></c></a>";
    let mut app = App::new();
    app.open(&folder.file("in.xml", source)).unwrap();
    let at = source.find("words").unwrap();
    app.d().view.buffer.set_caret(at, false);
    assert!(app.s.format());
    assert!(!app.s.format(), "one at a time");
    assert!(matches!(app.next(), News::Formatted));
    let d = app.d();
    let text = d.view.buffer.text().to_string();
    assert!(text.contains("\r\n   <b>1</b>\r\n   <c x=\"1\">\r\n      <d>two words</d>"), "{text}");
    assert!(!text.replace("\r\n", "").contains('\n'));
    assert!(text[d.view.buffer.caret()..].starts_with("words"));
    assert!(d.is_changed());
    app.command(Command::Undo);
    assert_eq!(app.d().view.buffer.text(), source);
    assert!(!app.d().is_changed());
    // What is not well-formed stays as it is, and the user hears why.
    app.write("<");
    app.s.format();
    let News::NotConverted(Task::Formatting, why) = app.next() else { panic!("it is broken") };
    assert!(why.to_string().starts_with("Could not format XML"), "{why}");
    assert!(why.say(fakt_views::Language::De) != why.to_string());
}

#[test]
fn a_formatted_text_goes_nowhere_but_to_the_one_it_was_made_from() {
    let folder = Folder::new("format-late");
    let mut app = App::new();
    let first = folder.file("1.xml", "<a><b/></a>");
    app.open(&first).unwrap();
    app.s.format();
    let late = app.arrived();
    assert!(app.s.stop_task());
    app.write("x");
    assert!(matches!(app.s.accept(late), News::Nothing));
    assert_eq!(app.d().view.buffer.text(), "x<a><b/></a>");
    app.command(Command::Undo);
    app.s.format();
    let late = app.arrived();
    app.s.stop_task();
    app.open(&first).unwrap();
    assert!(matches!(app.s.accept(late), News::Nothing));
    assert_eq!(app.d().view.buffer.text(), "<a><b/></a>");
}

#[test]
fn a_formatted_utf_16_file_still_says_what_it_is() {
    let folder = Folder::new("format-16");
    let source: Vec<u8> = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-16\"?><a><b>\u{e9}</b></a>".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut app = App::new();
    app.open(&folder.file("in.xml", source)).unwrap();
    app.s.format();
    assert!(matches!(app.next(), News::Formatted));
    let out = folder.0.join("out.xml");
    app.save(Kind::Invoice, Some(&out)).unwrap();
    app.open(&out).unwrap();
    assert!(app.d().view.buffer.text().contains("encoding=\"UTF-16\"?>\n<a>\n   <b>\u{e9}</b>"), "{}", app.d().view.buffer.text());
}

// Missing elements, and one set at a time.

#[test]
fn a_missing_element_has_its_place_until_the_text_changes() {
    let folder = Folder::new("missing");
    let mut app = App::new();
    app.open(&folder.file("in.xml", incomplete_invoice())).unwrap();
    app.validate();
    let missing = |d: &Document| d.findings().unwrap().items.iter().position(|f| f.missing.is_some());
    let Some(i) = missing(app.d()) else { panic!("{:?}", app.codes()) };
    assert!(!app.d().view.ghosts().is_empty());
    assert!(app.d().select(Some(i)));
    app.write("\n");
    assert!(app.d().view.ghosts().is_empty() && app.d().place_of(i).is_none());
    app.command(Command::Undo);
    assert!(app.d().place_of(i).is_some() && !app.d().view.ghosts().is_empty());
    let english = app.d().view.ghosts()[0].reason.clone();
    app.s.set_language(fakt_views::Language::Nl);
    let dutch = app.d().view.ghosts()[0].reason.clone();
    assert_ne!(dutch, english);

    // The language changes while the findings are of an earlier text, which then comes back.
    app.write("\n");
    app.s.set_language(fakt_views::Language::En);
    app.command(Command::Undo);
    assert_eq!(app.d().view.ghosts()[0].reason, english);
    // It changes while the validation is under way.
    app.s.set_rules(Rules { profile: ValidationProfile::FranceCtc, version: String::new() });
    app.s.validate();
    app.s.set_language(fakt_views::Language::Nl);
    assert!(matches!(app.next(), News::Validated(_)));
    assert!(app.d().view.ghosts().iter().any(|g| g.reason == dutch));
}

#[test]
fn a_report_names_the_file_as_it_is_called_after_the_save() {
    let folder = Folder::new("report-name");
    let mut app = App::new();
    let named = |app: &mut App| {
        let report = &app.d().findings().unwrap().report;
        report.issues().iter().map(|i| i.details.source_location.clone()).filter(|s| !s.is_empty()).collect::<Vec<_>>()
    };
    app.open(&folder.file("A.xml", incomplete_invoice())).unwrap();
    app.validate();
    assert!(named(&mut app).iter().any(|name| name == "A.xml"), "{:?}", named(&mut app));
    app.save(Kind::Invoice, Some(&folder.0.join("B.xml"))).unwrap();
    assert!(app.d().check() == Check::Current && named(&mut app).iter().all(|name| name == "B.xml"), "{:?}", named(&mut app));

    app.open(&folder.file("in.pdf", invoice_pdf("7"))).unwrap();
    app.change(">7<", ">8<");
    app.save(Kind::Invoice, Some(&folder.0.join("out.pdf"))).unwrap();
    assert!(named(&mut app).iter().all(|name| !name.contains(".facturx-save-")), "{:?}", named(&mut app));
}

#[test]
fn a_formatted_text_too_large_for_the_editor_is_refused() {
    let folder = Folder::new("format-large");
    // Two bytes a letter, and three blanks before every element.
    let source: Vec<u8> = format!("\u{feff}<a>{}</a>", "<b/>".repeat(1_100_000)).encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut app = App::new();
    app.open(&folder.file("in.xml", source)).unwrap();
    let before = app.d().view.buffer.text().len();
    app.s.format();
    assert!(matches!(app.next(), News::NotConverted(Task::Formatting, _)));
    assert_eq!((app.d().view.buffer.text().len(), app.d().is_changed()), (before, false));
}

#[test]
fn a_filter_lists_one_set() {
    let folder = Folder::new("filter");
    let mut app = App::new();
    let long = format!("<cbc:ID>{}</cbc:ID>", "x".repeat(60));
    app.open(&folder.file("in.xml", incomplete_invoice().replacen("<cbc:ID>7</cbc:ID>", &long, 1))).unwrap();
    app.s.set_rules(Rules { profile: ValidationProfile::FranceCtc, version: String::new() });
    app.validate();
    let d = app.d();
    let sets: Vec<_> = d.findings().unwrap().sets.iter().map(|s| (s.group.set, s.items.clone())).collect();
    assert!(sets.len() > 1, "{sets:?}");
    let (set, items) = sets[1].clone();
    d.set_filter(Some(set));
    assert_eq!((d.listed(), d.step(true), d.step(false)), (items.clone(), Some(items.start), Some(items.end - 1)));
    d.select(Some(items.end - 1));
    assert_eq!(d.step(true), Some(items.start), "around its end");
    // A finding of another set is not hidden when it is asked for.
    d.select(Some(sets[0].1.start));
    assert_eq!(d.filter(), None);
}
