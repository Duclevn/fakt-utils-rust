//! Whether a PDF conforms to PDF/A-3 or PDF/A-4f: a port of veraPDF 1.30.4 (its own parser, its model and its rules)
//! as Kaltblut's `VeraPdfA3ValidatorSPI` asks it.
//!
//! The rules, the model and the tables in `data` are written by `tools/VeraPdf.java` from the Java libraries. A
//! document that is encrypted is not decrypted, and is never conforming.

mod cff;
mod charstring;
mod cmap;
mod color;
mod content;
mod cos;
mod ctx;
mod engine;
mod expr;
mod files;
mod filters;
mod font;
mod hash_order;
mod interactive;
mod model;
mod page;
mod postscript;
mod program;
mod resources;
mod signature;
mod source;
mod structure;
mod tables;
mod tokens;
mod truetype;
mod type1;
mod xmp;
mod xmp_model;
mod xmp_types;
mod xobject;
mod xpath1;

use cos::{Document, Fault};
use xmp::{Meta, NS_PDFA_ID, NS_PDFUA_ID};

/// What does not conform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// "VERAPDF-" with the clause and the number of the test, or "VERAPDF-FLAVOUR" and "VERAPDF-ERROR".
    pub code: String,
    pub message: String,
    /// The way to the object from the root of veraPDF's model.
    pub location: Option<String>,
}

/// Objects can lie within each other a few hundred levels deep.
const STACK: usize = 256 * 1024 * 1024;

/// What keeps `pdf` from being the PDF/A-3 or PDF/A-4f its metadata says it is. Nothing where it conforms.
pub fn validate(pdf: &[u8]) -> Vec<Finding> {
    run(pdf, None)
}

/// The same, but for "3a", "3b", "3u" or "4f", whatever the metadata says. For comparisons with Java.
pub fn validate_as(pdf: &[u8], flavour: &str) -> Vec<Finding> {
    run(pdf, Some(flavour))
}

fn run(pdf: &[u8], given: Option<&str>) -> Vec<Finding> {
    std::thread::scope(|scope| {
        let run = std::thread::Builder::new().stack_size(STACK).spawn_scoped(scope, || findings(pdf, given));
        run.ok().and_then(|run| run.join().ok()).unwrap_or_else(|| vec![error("java.lang.RuntimeException")])
    })
}

fn findings(pdf: &[u8], given: Option<&str>) -> Vec<Finding> {
    let doc = match open(pdf) {
        Ok(doc) => doc,
        Err(class) => return vec![error(class)],
    };
    if doc.encrypted {
        // What else there is cannot be read.
        let message = "The keyword Encrypt shall not be used in the trailer dictionary".into();
        return vec![Finding { code: "VERAPDF-6.1.3-2".into(), message, location: Some("root/trailer[0]".into()) }];
    }
    let detected = given.or_else(|| flavour(&doc));
    if let Some(why) = doc.failure() {
        return vec![error(class(Fault::Fatal(why)))];
    }
    let Some(flavour) = ["3a", "3b", "3u", "4f"].into_iter().find(|f| Some(*f) == detected) else {
        let why = match detected {
            None => "No PDF/A identification found in the XMP metadata".into(),
            Some(id) => format!("PDF/A flavor '{id}' is not acceptable for a hybrid invoice"),
        };
        let message = format!("{why}. Expected PDF/A-3 (3a, 3b or 3u) or PDF/A-4f.");
        return vec![Finding { code: "VERAPDF-FLAVOUR".into(), message, location: None }];
    };
    match engine::validate(doc, flavour) {
        Ok(failures) => failures.into_iter().map(|f| Finding { code: format!("VERAPDF-{}", f.rule), message: f.message, location: Some(f.location) }).collect(),
        Err(_) => vec![error("org.verapdf.core.ValidationException")],
    }
}

/// Only the class of an exception is told.
fn error(class: &str) -> Finding {
    let message = format!("veraPDF validation could not be completed ({class}); PDF/A-3 conformance was not confirmed.");
    Finding { code: "VERAPDF-ERROR".into(), message, location: None }
}

fn open(pdf: &[u8]) -> Result<Document, &'static str> {
    let doc = Document::open(pdf.into()).map_err(class)?;
    if doc.encrypted {
        return Ok(doc);
    }
    page::pages(&doc.trailer.key("Root").key("Pages")).map_err(class)?;
    match doc.failure() {
        Some(why) => Err(class(Fault::Fatal(why))),
        None => Ok(doc),
    }
}

fn class(fault: Fault) -> &'static str {
    match fault {
        Fault::Io(_) => "org.verapdf.core.ModelParsingException",
        Fault::Fatal(why) => match why.split(':').next() {
            Some("LoopedException") => "org.verapdf.exceptions.LoopedException",
            Some("VeraPDFParserException") => "org.verapdf.exceptions.VeraPDFParserException",
            Some("IllegalArgumentException") => "java.lang.IllegalArgumentException",
            Some("IndexOutOfBoundsException") => "java.lang.IndexOutOfBoundsException",
            Some("StackOverflowError") => "java.lang.StackOverflowError",
            _ => "java.lang.RuntimeException",
        },
    }
}

/// The first standard the metadata names: `GFModelParser.obtainFlavours`.
fn flavour(doc: &Document) -> Option<&'static str> {
    const PDFA: [&str; 11] = ["1a", "1b", "2a", "2b", "2u", "3a", "3b", "3u", "4", "4f", "4e"];
    const DECLARATIONS: &str = "http://pdfa.org/declarations/";
    let meta = xmp_model::parse(&xmp_model::main_metadata(&doc.trailer.key("Root"))?)?;
    let pdfa = |meta: &Meta| -> Option<&'static str> {
        let part = meta.part(NS_PDFA_ID).ok()??;
        let id = format!("{part}{}", meta.simple(NS_PDFA_ID, "conformance").ok()?.unwrap_or("")).to_lowercase();
        PDFA.into_iter().find(|f| *f == id)
    };
    let declares = |what: &str| {
        let declared = meta.property(DECLARATIONS, "declarations").into_iter().flat_map(|d| &d.children).flat_map(|d| &d.children);
        declared.filter(|c| c.name == "conformsTo").any(|c| c.value == format!("{DECLARATIONS}wtpdf#{what}"))
    };
    pdfa(&meta)
        .or_else(|| match meta.part(NS_PDFUA_ID) {
            Ok(Some(1)) => Some("ua1"),
            Ok(Some(2)) => Some("ua2"),
            _ => None,
        })
        .or_else(|| declares("accessibility1.0").then_some("wt1a"))
        .or_else(|| declares("reuse1.0").then_some("wt1r"))
}
