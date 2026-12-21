//! A subset of veraPDF's PDF/A-3 checks, reported as Kaltblut's veraPDF layer reports them.
//!
//! Kaltblut runs the full veraPDF engine. This port checks the PDF/A identification (the most
//! common finding on hybrid invoices) and a few document-level rules; the rules about content
//! streams, fonts and colour spaces are not ported yet, so a PDF that breaks only those passes here.

use lopdf::Object;

use crate::document::{xml_text, HybridDocument};
use crate::pdf::*;
use crate::validator::{HybridFinding, Severity};

const PDFAID: &str = "http://www.aiim.org/pdfa/ns/id/";

fn err(rule: &str, message: &str, location: Option<String>) -> HybridFinding {
    HybridFinding { rule_id: rule.to_string(), severity: Severity::Error, message: message.to_string(), location }
}

/// The PDF/A identification of the XMP: (part, conformance) as written.
fn identification(doc: &HybridDocument) -> Option<(String, Option<String>, Option<(u32, u16)>)> {
    let d = &doc.doc;
    let catalog = d.catalog().ok()?;
    let md_ref = catalog.get(b"Metadata").ok().and_then(|o| o.as_reference().ok());
    let stream = dict_get(d, catalog, b"Metadata").and_then(|o| as_stream(d, o))?;
    let bytes = decoded(stream).ok()?;
    let text = xml_text(&bytes)?;
    let x = roxmltree::Document::parse(&text).ok()?;
    let mut part = None;
    let mut conformance = None;
    for n in x.descendants().filter(|n| n.is_element()) {
        for a in n.attributes().filter(|a| a.namespace() == Some(PDFAID)) {
            match a.name() {
                "part" => part = part.or(Some(a.value().trim().to_string())),
                "conformance" => conformance = conformance.or(Some(a.value().trim().to_string())),
                _ => {}
            }
        }
        if n.tag_name().namespace() == Some(PDFAID) {
            let v: String = n.descendants().filter(|t| t.is_text()).filter_map(|t| t.text()).collect();
            match n.tag_name().name() {
                "part" => part = part.or(Some(v.trim().to_string())),
                "conformance" => conformance = conformance.or(Some(v.trim().to_string())),
                _ => {}
            }
        }
    }
    Some((part?, conformance, md_ref))
}

pub fn validate_pdf_a3(doc: &HybridDocument) -> Vec<HybridFinding> {
    let mut out = Vec::new();
    let id = identification(doc).filter(|(p, _, _)| matches!(p.as_str(), "1" | "2" | "3" | "4"));
    let Some((part, conformance, md_ref)) = id else {
        out.push(err(
            "VERAPDF-FLAVOUR",
            "No PDF/A identification found in the XMP metadata. Expected PDF/A-3 (3a, 3b or 3u) or PDF/A-4f.",
            None,
        ));
        return out;
    };
    let level = conformance.clone().unwrap_or_default().to_lowercase();
    let flavour = format!("{part}{level}");
    let acceptable = part == "3" && matches!(level.as_str(), "a" | "b" | "u") || flavour == "4f";
    if !acceptable {
        out.push(err(
            "VERAPDF-FLAVOUR",
            &format!("PDF/A flavor '{flavour}' is not acceptable for a hybrid invoice. Expected PDF/A-3 (3a, 3b or 3u) or PDF/A-4f."),
            None,
        ));
        return out;
    }
    let bytes = &doc.bytes;
    // 6.1.2-2: the header line is followed by a comment of at least four bytes above 127.
    if let Some(eol) = bytes.iter().position(|&b| b == b'\n' || b == b'\r') {
        let mut i = eol + 1;
        if bytes[eol] == b'\r' && bytes.get(i) == Some(&b'\n') {
            i += 1;
        }
        let ok = bytes.get(i) == Some(&b'%') && bytes.get(i + 1..i + 5).is_some_and(|s| s.iter().all(|&b| b > 127));
        if !ok {
            out.push(err(
                "VERAPDF-6.1.2-2",
                "The aforementioned EOL marker shall be immediately followed by a % (25h) character followed by at least four bytes, each of whose encoded byte values shall have a decimal value greater than 127",
                Some("root".into()),
            ));
        }
    }
    // 6.1.3-1: the trailer has an ID.
    if !matches!(doc.doc.trailer.get(b"ID"), Ok(Object::Array(_))) {
        out.push(err(
            "VERAPDF-6.1.3-1",
            "The file trailer dictionary shall contain the ID keyword whose value shall be File Identifiers as defined in ISO 32000-1:2008, 14.4",
            Some("root".into()),
        ));
    }
    // 6.6.4-3: pdfaid:conformance is A, B or U as written.
    if part == "3" && !matches!(conformance.as_deref(), Some("A" | "B" | "U")) {
        let obj = md_ref.map(|(n, g)| format!("({n} {g} obj PDMetadata)")).unwrap_or_default();
        out.push(err(
            "VERAPDF-6.6.4-3",
            "A Level A conforming file shall specify the value of \"pdfaid:conformance\" as A. A Level B conforming file shall specify the value of \"pdfaid:conformance\" as B. A Level U conforming file shall specify the value of \"pdfaid:conformance\" as U",
            Some(format!("root/document[0]/metadata[0]{obj}/XMPPackage[0]/PDFAIdentification[0]")),
        ));
    }
    out
}
