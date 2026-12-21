//! Converting between UBL and CII: `FacturxConversionSupport` of the Java core, with ports of
//! the two Helger converters it uses (en16931-ubl2cii and en16931-cii2ubl).

pub mod codes;
pub mod jaxb;
pub mod jaxb_in;
pub mod ubl2cii;

#[allow(clippy::all)]
mod cii_d16b_order;

use std::path::{Path, PathBuf};

use crate::dom::{Document, Element, Node};
use crate::xml::XmlDocument;
use crate::{FaktError, Result};

const UBL_INVOICE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const UBL_CREDIT_NOTE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";
const CAC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const CBC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";

pub static CII_D16B: jaxb::SchemaOrder = jaxb::SchemaOrder { root: cii_d16b_order::ROOT, types: cii_d16b_order::TYPES };

fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(FaktError::Facturx(m.into()))
}

/// CII made from UBL, and the file it would be saved as.
#[derive(Debug, Clone)]
pub struct UblToCiiResult {
    pub xml: Vec<u8>,
    pub suggested_output_path: PathBuf,
}

/// Whether the root is a UBL Invoice or CreditNote (`FacturxXmlSupport.isUbl`).
pub fn is_ubl_root(doc: &roxmltree::Document) -> bool {
    let root = doc.root_element();
    let ns = root.tag_name().namespace().unwrap_or("");
    (root.tag_name().name() == "Invoice" && ns == UBL_INVOICE_NS) || (root.tag_name().name() == "CreditNote" && ns == UBL_CREDIT_NOTE_NS)
}

/// The first error of the UBL 2.1 schema of an invoice or a credit note, as phive's rule sets
/// carry it. The schema is loaded once per thread.
fn first_ubl_schema_error(credit: bool, doc: &roxmltree::Document) -> Option<fakt_xsd::XsdError> {
    thread_local! {
        static SCHEMAS: std::cell::RefCell<[Option<Option<fakt_xsd::SchemaSet>>; 2]> = const { std::cell::RefCell::new([None, None]) };
    }
    SCHEMAS.with(|cell| {
        let mut cache = cell.borrow_mut();
        let slot = &mut cache[credit as usize];
        if slot.is_none() {
            let wanted = if credit { "external/schemas/ubl21/maindoc/UBL-CreditNote-2.1.xsd" } else { "external/schemas/ubl21/maindoc/UBL-Invoice-2.1.xsd" };
            let set = helger_phive_rules::all()
                .iter()
                .flat_map(|v| v.executors.iter())
                .find(|e| e.resource().trim_start_matches('/') == wanted)
                .and_then(|executor| {
                    let sources: Vec<(String, String)> = executor.schema_sources().into_iter().map(|(p, t)| (p, t.to_string())).collect();
                    fakt_xsd::SchemaSet::from_sources(&sources).ok()
                });
            *slot = Some(set);
        }
        slot.as_ref().and_then(|s| s.as_ref()).and_then(|set| set.validate(doc).into_iter().next())
    })
}

/// How ph's `ErrorList` writes the one schema error that stops JAXB reading the UBL. The Java text
/// also names the object's identity hash, which differs on every run; here it is zeros.
fn rejection(source_text: &str, doc: &roxmltree::Document, e: &fakt_xsd::XsdError) -> String {
    let node = doc.get_node(e.node).map(|n| source_text[n.range()].to_string()).unwrap_or_default();
    format!(
        "The UBL-to-CII converter rejected this invoice. [[SingleError@0x00000000: ErrorLevel=FATAL_ERROR; ErrorFieldName={node}\n; ErrorLocation=[]; ErrorText=[Text={m}]; LinkedException=org.xml.sax.SAXParseException; {m}]]",
        m = e.message
    )
}

/// `FacturxConversionSupport.convertUblToCiiContent`.
pub fn convert_ubl_to_cii_content(source: &Path, ubl: &[u8]) -> Result<UblToCiiResult> {
    crate::document::require_xml_within_limit(ubl)?;
    let parsed = XmlDocument::parse(ubl)?;
    let doc = parsed.doc();
    if !is_ubl_root(doc) {
        return err("Cannot convert: XML is not UBL Invoice or CreditNote syntax.");
    }
    let source = std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
    let suggested = next_available_path(&ubl_to_cii_output_path(&source))?;
    let credit = doc.root_element().tag_name().name() == "CreditNote";
    if let Some(first) = first_ubl_schema_error(credit, doc) {
        let text = crate::xml::decode(ubl).unwrap_or_default();
        return err(rejection(&text, doc, &first));
    }
    let tree = Document::from_roxmltree(doc);
    let root = tree.root().expect("a root element");
    let mut cii = ubl2cii::convert(root, credit);
    restore_zero_tax_total(root, &mut cii);
    let xml = jaxb::write(&cii, ubl2cii::NAMESPACES, &CII_D16B).into_bytes();
    if xml.is_empty() {
        return err("The UBL-to-CII converter did not produce a CII XML document.");
    }
    crate::document::require_xml_within_limit(&xml)?;
    Ok(UblToCiiResult { xml, suggested_output_path: suggested })
}

/// `FacturxConversionSupport.convertUblToCii`: converts and writes the CII next to the source.
pub fn convert_ubl_to_cii(source: &Path, ubl: &[u8]) -> Result<PathBuf> {
    let result = convert_ubl_to_cii_content(source, ubl)?;
    crate::atomic::write_new(&result.suggested_output_path, &result.xml)
        .map_err(|e| FaktError::Facturx(format!("Could not save converted CII: {e}")))?;
    Ok(result.suggested_output_path)
}

/// en16931-ubl2cii leaves a zero invoice total VAT amount (BT-110) out; the Java app puts the
/// source's back, in the invoice currency.
fn restore_zero_tax_total(ubl: &Element, cii: &mut Element) {
    let Some(summation) = child_mut(cii, "SupplyChainTradeTransaction")
        .and_then(|t| child_mut(t, "ApplicableHeaderTradeSettlement"))
        .and_then(|s| child_mut(s, "SpecifiedTradeSettlementHeaderMonetarySummation"))
    else {
        return;
    };
    let mut currency = String::new();
    for c in ubl.child_elements() {
        if c.ns == CBC_NS && c.local == "DocumentCurrencyCode" {
            currency = c.text_content().trim_matches(|c: char| c <= ' ').to_string();
        }
    }
    let mut total: Option<&Element> = None;
    for tt in ubl.child_elements().filter(|c| c.ns == CAC_NS && c.local == "TaxTotal") {
        for part in tt.child_elements() {
            if part.ns == CBC_NS && part.local == "TaxAmount"
                && ((total.is_none() && currency.is_empty()) || part.attribute("currencyID").unwrap_or("") == currency)
            {
                total = Some(part);
            }
        }
    }
    let Some(total) = total else { return };
    let Some(value) = jaxb_in::parse_decimal(total.text_content().trim_matches(|c: char| c <= ' ')) else { return };
    let has_total = summation.child_elements().filter(|c| c.local == "TaxTotalAmount").any(|a| match a.attribute("currencyID") {
        None => true,
        Some(c) => c.trim().is_empty() || c == currency,
    });
    if value.signum() != 0 || has_total {
        return;
    }
    let mut restored = jaxb::text_element(ubl2cii::RAM, "ram:TaxTotalAmount", &value.to_plain_string());
    if !currency.is_empty() {
        restored.set_attribute("currencyID", &currency);
    }
    summation.children.push(Node::Element(restored));
}

fn child_mut<'e>(e: &'e mut Element, local: &str) -> Option<&'e mut Element> {
    e.child_elements_mut().find(|c| c.local == local)
}

/// The name a CII made from `source` gets: `x.ubl.xml` and `x.xml` become `x.cii.xml`.
pub fn ubl_to_cii_output_path(source: &Path) -> PathBuf {
    let name = source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "invoice".into());
    let lower = name.to_lowercase();
    let base = if lower.ends_with(".ubl.xml") {
        name[..name.len() - ".ubl.xml".len()].to_string()
    } else {
        match name.rfind('.') {
            Some(d) if d > 0 => name[..d].to_string(),
            _ => name.clone(),
        }
    };
    source.with_file_name(format!("{base}.cii.xml"))
}

/// The name a UBL made from `source` gets: `x.xml` becomes `x.ubl.xml`.
pub fn cii_to_ubl_output_path(source: &Path) -> PathBuf {
    let name = source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "invoice".into());
    let base = match name.rfind('.') {
        Some(d) if d > 0 => name[..d].to_string(),
        _ => name.clone(),
    };
    source.with_file_name(format!("{base}.ubl.xml"))
}

/// `preferred`, or the first `name-2.ext`, `name-3.ext`… that does not exist.
pub fn next_available_path(preferred: &Path) -> Result<PathBuf> {
    if !preferred.exists() {
        return Ok(preferred.to_path_buf());
    }
    let name = preferred.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let (stem, ext) = match name.rfind('.') {
        Some(d) if d > 0 => (name[..d].to_string(), name[d..].to_string()),
        _ => (name.clone(), String::new()),
    };
    for suffix in 2..i32::MAX {
        let candidate = preferred.with_file_name(format!("{stem}-{suffix}{ext}"));
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    err("Could not create a unique converted XML output filename.")
}
