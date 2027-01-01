//! Reading a CII or UBL document into the model, as `XmlVisualizationSupport.read` of the app does:
//! the EN 16931 edition comes from BT-24, and anything that is not the 2026 edition is read with
//! the 2017 syntax.

use roxmltree::{Document, Node};

use crate::model::Obj;
use crate::{cii, ubl};

/// A reader stopped where the Java reader throws.
#[derive(Debug, Clone)]
pub struct ReadError(pub String);

impl ReadError {
    pub fn npe() -> ReadError {
        ReadError("java.lang.NullPointerException".to_string())
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The warnings a reader collects (phlox adds them to the error list; they do not stop the
/// rendering).
#[derive(Debug, Default)]
pub struct Warnings(pub Vec<String>);

impl Warnings {
    pub fn warn(&mut self, s: String) {
        self.0.push(s);
    }
}

const CII_NS: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const RAM_NS: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const UBL_INVOICE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const UBL_CREDIT_NOTE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";
const CBC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";

/// `EEN16931Edition.getSpecificationIdentifier`: BT-24 as `SpecificationIdentifierReader` finds it
/// (the first `GuidelineSpecifiedDocumentContextParameter/ID` of the context in CII, the first
/// `CustomizationID` child of the root in UBL).
pub fn specification_identifier(doc: &Document) -> Option<String> {
    let root = doc.root_element();
    let name = root.tag_name();
    let ns = name.namespace().unwrap_or("");
    let is_cii = ns == CII_NS && name.name() == "CrossIndustryInvoice";
    let is_ubl = (ns == UBL_INVOICE_NS && name.name() == "Invoice") || (ns == UBL_CREDIT_NOTE_NS && name.name() == "CreditNote");
    let text = |n: Node| n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect::<String>();
    let is = |n: &Node, ns: &str, local: &str| n.is_element() && n.tag_name().name() == local && n.tag_name().namespace().unwrap_or("") == ns;
    if is_cii {
        for ctx in root.children().filter(|c| c.is_element()) {
            if !is(&ctx, CII_NS, "ExchangedDocumentContext") {
                continue;
            }
            for g in ctx.children().filter(|c| is(c, RAM_NS, "GuidelineSpecifiedDocumentContextParameter")) {
                if let Some(id) = g.children().find(|c| is(c, RAM_NS, "ID")) {
                    return Some(text(id).trim_matches(|c: char| c <= ' ').to_string());
                }
            }
            // the reader stops at the end of the first context
            return None;
        }
        None
    } else if is_ubl {
        root.children().find(|c| is(c, CBC_NS, "CustomizationID")).map(|c| text(c).trim_matches(|c: char| c <= ' ').to_string())
    } else {
        None
    }
}

/// Whether BT-24 names EN 16931:2026.
pub fn is_edition_2026(doc: &Document) -> bool {
    specification_identifier(doc)
        .map(|s| s.trim_matches(|c: char| c <= ' ').to_string())
        .is_some_and(|s| !s.is_empty() && s.starts_with("urn:cen.eu:en16931:2026"))
}

/// What reading gave.
pub enum ReadResult {
    /// Not an invoice the visualization reads.
    NoOutput,
    Invoice(Obj, Warnings),
    Failed(ReadError),
}

/// `XmlVisualizationSupport.read` for a parsed document.
pub fn read_document(doc: &Document) -> ReadResult {
    let root = doc.root_element();
    let local = root.tag_name().name();
    let edition2026 = is_edition_2026(doc);
    let mut w = Warnings::default();
    let r = match local {
        "CrossIndustryInvoice" => cii::read(root, edition2026, &mut w),
        // ebInterface names its root Invoice too, and its values would be missing from an empty page.
        "Invoice" if root.tag_name().namespace() == Some(UBL_INVOICE_NS) => ubl::read(root, false, edition2026, &mut w),
        "CreditNote" if root.tag_name().namespace() == Some(UBL_CREDIT_NOTE_NS) => ubl::read(root, true, edition2026, &mut w),
        _ => return ReadResult::NoOutput,
    };
    match r {
        Ok(o) => ReadResult::Invoice(o, w),
        Err(e) => ReadResult::Failed(e),
    }
}
