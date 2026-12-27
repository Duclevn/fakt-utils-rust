//! Converting between UBL and CII: `FacturxConversionSupport` of the Java core, with ports of
//! the two Helger converters it uses (en16931-ubl2cii and en16931-cii2ubl).

pub mod codes;
pub mod jaxb;
pub mod jaxb_in;
pub mod ubl2cii;
pub mod cii2ubl;
pub mod loss;

#[allow(clippy::all)]
mod cii_d16b_order;
#[allow(clippy::all)]
mod ubl21_order;

use std::path::{Path, PathBuf};

use crate::dom::{Document, Element, Node};
use crate::xml::XmlDocument;
use crate::Result;

const UBL_INVOICE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const UBL_CREDIT_NOTE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";
const CAC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const CBC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";

pub static CII_D16B: jaxb::SchemaOrder = jaxb::SchemaOrder { root: cii_d16b_order::ROOT, types: cii_d16b_order::TYPES };
pub static UBL21_INVOICE: jaxb::SchemaOrder = jaxb::SchemaOrder { root: ubl21_order::ROOT, types: ubl21_order::TYPES };
pub static UBL21_CREDIT_NOTE: jaxb::SchemaOrder = jaxb::SchemaOrder { root: ("CreditNote", "CreditNoteType"), types: ubl21_order::TYPES };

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

/// The schema errors of `doc` against the XSD rule set of phive's executor at `resource`. Each
/// schema is loaded once per thread.
fn schema_errors(resource: &str, doc: &roxmltree::Document) -> Vec<fakt_xsd::XsdError> {
    thread_local! {
        static SCHEMAS: std::cell::RefCell<std::collections::HashMap<String, Option<fakt_xsd::SchemaSet>>> = std::cell::RefCell::new(std::collections::HashMap::new());
    }
    SCHEMAS.with(|cell| {
        let mut cache = cell.borrow_mut();
        let set = cache.entry(resource.to_string()).or_insert_with(|| {
            helger_phive_rules::all()
                .iter()
                .flat_map(|v| v.executors.iter())
                .find(|e| e.resource().trim_start_matches('/') == resource)
                .and_then(|executor| {
                    let sources: Vec<(String, String)> = executor.schema_sources().into_iter().map(|(p, t)| (p, t.to_string())).collect();
                    fakt_xsd::SchemaSet::from_sources(&sources).ok()
                })
        });
        set.as_ref().map(|set| set.validate(doc)).unwrap_or_default()
    })
}

/// The first error of the UBL 2.1 schema of an invoice or a credit note, as phive's rule sets
/// carry it.
fn first_ubl_schema_error(credit: bool, doc: &roxmltree::Document) -> Option<fakt_xsd::XsdError> {
    let wanted = if credit { "external/schemas/ubl21/maindoc/UBL-CreditNote-2.1.xsd" } else { "external/schemas/ubl21/maindoc/UBL-Invoice-2.1.xsd" };
    schema_errors(wanted, doc).into_iter().next()
}

const CII_D16B_XSD: &str = "external/schemas/d16b/data/standard/CrossIndustryInvoice_100pD16B.xsd";

/// How ph's `ErrorList` writes the one schema error that stops JAXB reading the UBL. The Java text
/// also names the object's identity hash, which differs on every run; here it is zeros.
fn rejection(source_text: &str, doc: &roxmltree::Document, e: &fakt_xsd::XsdError) -> String {
    let node = doc.get_node(e.node).map(|n| source_text[n.range()].to_string()).unwrap_or_default();
    format!(
        "[[SingleError@0x00000000: ErrorLevel=FATAL_ERROR; ErrorFieldName={node}\n; ErrorLocation=[]; ErrorText=[Text={m}]; LinkedException=org.xml.sax.SAXParseException; {m}]]",
        m = e.message
    )
}

/// `FacturxConversionSupport.convertUblToCiiContent`.
pub fn convert_ubl_to_cii_content(source: &Path, ubl: &[u8]) -> Result<UblToCiiResult> {
    crate::document::require_xml_within_limit(ubl)?;
    let parsed = XmlDocument::parse(ubl)?;
    let doc = parsed.doc();
    if !is_ubl_root(doc) {
        return Err(facturx!(NOT_UBL, "Cannot convert: XML is not UBL Invoice or CreditNote syntax."));
    }
    let specification = crate::pint::specification(doc);
    if crate::pint::is_pint(&specification) {
        return Err(facturx!(PINT_TO_CII,
            "Peppol PINT invoices exist in UBL only, so this one was not converted to CII. It names {} (BT-24).", specification
        ));
    }
    let source = std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
    let suggested = next_available_path(&ubl_to_cii_output_path(&source))?;
    let credit = doc.root_element().tag_name().name() == "CreditNote";
    if let Some(first) = first_ubl_schema_error(credit, doc) {
        let text = crate::xml::decode(ubl).unwrap_or_default();
        return Err(facturx!(UBL_REJECTED, "The UBL-to-CII converter rejected this invoice. {}", rejection(&text, doc, &first)));
    }
    let tree = Document::from_roxmltree(doc);
    let root = tree.root().expect("a root element");
    let mut cii = ubl2cii::convert(root, credit).map_err(|m| facturx!(TO_CII, "Could not convert UBL to CII: {}", m))?;
    restore_zero_tax_total(root, &mut cii);
    let xml = jaxb::write(&cii, ubl2cii::NAMESPACES, &CII_D16B).into_bytes();
    // ph's marshaller writes nothing that its schema refuses.
    if !schema_errors(CII_D16B_XSD, XmlDocument::parse(&xml)?.doc()).is_empty() {
        return Err(facturx!(CII_MISSING, "The UBL-to-CII converter did not produce a CII XML document."));
    }
    crate::document::require_xml_within_limit(&xml)?;
    Ok(UblToCiiResult { xml, suggested_output_path: suggested })
}

/// `FacturxConversionSupport.convertUblToCii`: converts and writes the CII next to the source.
pub fn convert_ubl_to_cii(source: &Path, ubl: &[u8]) -> Result<PathBuf> {
    let result = convert_ubl_to_cii_content(source, ubl)?;
    crate::atomic::write_new(&result.suggested_output_path, &result.xml)
        .map_err(|e| facturx!(SAVE_CII, "Could not save converted CII: {}", e))?;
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
    Err(facturx!(OUTPUT_NAME, "Could not create a unique converted XML output filename."))
}

/// UBL made from CII, and the file it would be saved as.
#[derive(Debug, Clone)]
pub struct CiiToUblResult {
    pub xml: Vec<u8>,
    pub suggested_output_path: PathBuf,
}

/// The parties whose identifiers France CTC wants schemed and unique.
const FRANCE_CTC_SCHEMED_PARTY_ID_PATHS: &[&[&str]] = &[
    &["AccountingSupplierParty", "Party"],
    &["AccountingCustomerParty", "Party"],
    &["PayeeParty"],
    &["AccountingCustomerParty", "Party", "AgentParty"],
    &["PaymentMeans", "PaymentMandate", "PayerParty"],
    &["AccountingSupplierParty", "Party", "AgentParty"],
    &["AccountingCustomerParty", "Party", "ServiceProviderParty", "Party"],
    &["AccountingSupplierParty", "Party", "ServiceProviderParty", "Party"],
];

/// `FacturxXmlSupport.isCiiSyntaxDocument`.
pub fn is_cii_syntax_document(doc: &roxmltree::Document) -> bool {
    let syntax = crate::identity::determine_document_details(doc).map(|d| d.syntax_id.clone()).unwrap_or_default();
    crate::identity::is_cii(doc, &syntax)
}

/// `FacturxConversionSupport.isFranceCtcSource`.
pub fn is_france_ctc_source(doc: &roxmltree::Document) -> bool {
    let guideline = crate::identity::summarize_guideline(doc).to_lowercase();
    if guideline.contains("peppol:france") || guideline.contains("cpro.gouv.fr") || guideline.contains("ctc-fr") {
        return true;
    }
    crate::xml::count(
        doc,
        "count(//*[local-name()='SellerTradeParty' or local-name()='BuyerTradeParty' or local-name()='ShipToTradeParty' or local-name()='PayeeTradeParty' or local-name()='SellerTaxRepresentativeTradeParty']/*[local-name()='PostalTradeAddress']/*[local-name()='CountryID'][normalize-space(.)='FR'])",
    ) > 0
        || crate::xml::count(doc, "count(//*[local-name()='SpecifiedTaxRegistration']/*[local-name()='ID'][starts-with(normalize-space(.),'FR')])") > 0
        || crate::xml::count(doc, "count(//*[@schemeID='0002' or @schemeID='0009' or @schemeID='0225'])") > 0
}

/// The message `new BigDecimal` gives for a value JAXB cannot read as a number, if any.
fn big_decimal_error(value: &str) -> Option<String> {
    let v = value.trim_matches(|c: char| c <= ' ');
    let mut chars = v.chars().peekable();
    if matches!(chars.peek(), Some('+' | '-')) {
        chars.next();
    }
    let mut dot = false;
    for c in chars {
        match c {
            '0'..='9' => {}
            '.' if !dot => dot = true,
            '.' => return Some("Character array contains more than one decimal point.".into()),
            'e' | 'E' => return None,
            c => return Some(format!("Character {c} is neither a decimal digit number, decimal point, nor \"e\" notation exponential mark.")),
        }
    }
    None
}

/// A random file name part, as `Files.createTempFile` makes.
fn temp_number() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut h = std::collections::hash_map::RandomState::new().build_hasher();
    h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    h.finish() & 0x7fff_ffff_ffff_ffff
}

/// How ph's `ErrorList` writes the errors JAXB met reading the CII through its schema: the ones
/// before the first fatal one, then that one.
fn cii_read_errors(input: &str, text: &str, doc: &roxmltree::Document, errors: &[fakt_xsd::XsdError]) -> String {
    let first = &errors[0];
    let (line, column) = xerces_location(text, doc, errors);
    let location = format!("ResourceID={input}; LineNumber={line}; ColumnNumber={column}");
    let sax = format!("systemId: {input}; lineNumber: {line}; columnNumber: {column}; {}", first.message);
    let mut items = Vec::new();
    if first.message.starts_with("cvc-datatype-valid.1.2.1:") && first.message.ends_with("for 'decimal'.") {
        let value = first
            .message
            .strip_prefix("cvc-datatype-valid.1.2.1: '")
            .and_then(|m| m.rsplit_once("' is not a valid value"))
            .map(|(v, _)| v.to_string())
            .unwrap_or_default();
        if let Some(m) = big_decimal_error(&value) {
            items.push(format!("[SingleError@0x00000000: ErrorLevel=ERROR; ErrorLocation=[{location}]; ErrorText=[Text={m}]; LinkedException=java.lang.NumberFormatException: {m}]"));
        }
    }
    items.push(format!(
        "[SingleError@0x00000000: ErrorLevel=FATAL_ERROR; ErrorLocation=[{location}]; ErrorText=[Text={}]; LinkedException=org.xml.sax.SAXParseException; {sax}]",
        first.message
    ));
    format!("[{}]", items.join(", "))
}

/// Where Xerces reports the first error: just after the start tag of the element it is about, or
/// after its end tag where the element's content is checked (its value, or content that ends too
/// early).
fn xerces_location(text: &str, doc: &roxmltree::Document, errors: &[fakt_xsd::XsdError]) -> (usize, usize) {
    let first = &errors[0];
    let Some(node) = doc.get_node(first.node) else { return (first.line as usize, first.column as usize) };
    let m = &first.message;
    let on_attribute = errors.get(1).is_some_and(|e| e.message.starts_with("cvc-attribute.3"));
    let at_end = !on_attribute
        && (m.starts_with("cvc-datatype-valid")
            || m.starts_with("cvc-type.3.1.3")
            || m.starts_with("cvc-complex-type.2.4.b")
            || m.starts_with("cvc-complex-type.2.1")
            || m.starts_with("cvc-complex-type.2.2")
            || m.starts_with("cvc-complex-type.2.3")
            || m.starts_with("cvc-enumeration-valid")
            || m.starts_with("cvc-pattern-valid")
            || m.starts_with("cvc-length-valid")
            || m.starts_with("cvc-minLength-valid")
            || m.starts_with("cvc-maxLength-valid")
            || m.starts_with("cvc-fractionDigits-valid")
            || m.starts_with("cvc-totalDigits-valid")
            || m.starts_with("cvc-minInclusive-valid")
            || m.starts_with("cvc-maxInclusive-valid")
            || m.starts_with("cvc-minExclusive-valid")
            || m.starts_with("cvc-maxExclusive-valid"));
    let range = node.range();
    let end = if at_end {
        range.end
    } else {
        // The end of the start tag: the first '>' outside quotes.
        let bytes = text.as_bytes();
        let mut quote = 0u8;
        let mut i = range.start;
        while i < range.end {
            let b = bytes[i];
            if quote != 0 {
                if b == quote {
                    quote = 0;
                }
            } else if b == b'"' || b == b'\'' {
                quote = b;
            } else if b == b'>' {
                break;
            }
            i += 1;
        }
        (i + 1).min(range.end)
    };
    let before = &text[..end];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map(|p| p + 1).unwrap_or(0);
    let column = before[line_start..].chars().count() + 1;
    (line, column)
}

/// `FacturxConversionSupport.convertCiiToUblContent`.
pub fn convert_cii_to_ubl_content(source: &Path, cii: &[u8]) -> Result<CiiToUblResult> {
    crate::document::require_xml_within_limit(cii)?;
    let parsed = XmlDocument::parse(cii)?;
    let doc = parsed.doc();
    if !is_cii_syntax_document(doc) {
        return Err(facturx!(NOT_CII, "Cannot convert: XML is not CII syntax."));
    }
    let source = std::path::absolute(source).unwrap_or_else(|_| source.to_path_buf());
    let suggested = next_available_path(&cii_to_ubl_output_path(&source))?;
    let france = is_france_ctc_source(doc);
    let schema = schema_errors(CII_D16B_XSD, doc);
    if !schema.is_empty() {
        let dir = source.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
        let input = format!("file:{dir}/.facturx-cii2ubl-input-{}.xml", temp_number());
        return Err(facturx!(UBL_ERRORS, "The CII-to-UBL converter reported errors. {}", cii_read_errors(&input, doc.input_text(), doc, &schema)));
    }
    let tree = Document::from_roxmltree(doc);
    let root = tree.root().expect("a root element");
    let mut errors = cii2ubl::Errors::default();
    let converted = cii2ubl::convert(root, &mut errors).map_err(|m| facturx!(TO_UBL, "Could not convert CII to UBL: {}", m))?;
    if errors.has_error() {
        return Err(facturx!(UBL_ERRORS, "The CII-to-UBL converter reported errors. {}", errors.render()));
    }
    let Some((ubl, credit)) = converted else {
        let details = if errors.0.is_empty() { String::new() } else { format!(" {}", errors.render()) };
        return Err(facturx!(UNSUPPORTED_UBL, "The CII-to-UBL converter did not produce a supported UBL invoice or credit note.{}", details));
    };
    let line_name = if credit { "CreditNoteLine" } else { "InvoiceLine" };
    if !ubl.child_elements().any(|c| c.local == line_name) {
        return Err(facturx!(NO_LINES, "UBL needs at least one invoice line, and this CII has none (as in Factur-X MINIMUM and BASIC WL). No UBL was made."));
    }
    let order = if credit { &UBL21_CREDIT_NOTE } else { &UBL21_INVOICE };
    let mut xml = jaxb::write(&ubl, &cii2ubl::namespaces(credit), order).into_bytes();
    {
        let written = XmlDocument::parse(&xml)?;
        if first_ubl_schema_error(credit, written.doc()).is_some() {
            return Err(facturx!(UBL_SCHEMA, "The converted invoice does not fit the UBL schema. No UBL was made."));
        }
        if france {
            let mut tree = Document::from_roxmltree(written.doc());
            if remove_france_ctc_unschemed_ids(tree.root_mut().expect("a root element")) {
                xml = crate::dom::serialize(&tree, true).into_bytes();
            }
        }
    }
    if xml.len() > crate::xml::MAX_XML_BYTES {
        return Err(facturx!(XML_LIMIT, "Converted UBL exceeds the {} MiB limit.", crate::xml::MAX_XML_BYTES / (1024 * 1024)));
    }
    Ok(CiiToUblResult { xml, suggested_output_path: suggested })
}

/// `FacturxConversionSupport.convertCiiToUbl`: converts and writes the UBL next to the source.
pub fn convert_cii_to_ubl(source: &Path, cii: &[u8]) -> Result<PathBuf> {
    let result = convert_cii_to_ubl_content(source, cii)?;
    crate::atomic::write_new(&result.suggested_output_path, &result.xml)
        .map_err(|e| facturx!(SAVE_UBL, "Could not save converted UBL: {}", e))?;
    Ok(result.suggested_output_path)
}

fn is_cac(e: &Element, local: &str) -> bool {
    e.ns == CAC_NS && e.local == local
}

fn remove_france_ctc_unschemed_ids(root: &mut Element) -> bool {
    fn walk(e: &mut Element, path: &[&str], changed: &mut bool) {
        match path.split_first() {
            None => *changed |= remove_party_ids(e),
            Some((first, rest)) => {
                for c in e.child_elements_mut().filter(|c| is_cac(c, first)) {
                    walk(c, rest, changed);
                }
            }
        }
    }
    let mut changed = false;
    for path in FRANCE_CTC_SCHEMED_PARTY_ID_PATHS {
        walk(root, path, &mut changed);
    }
    fn locations(e: &mut Element, changed: &mut bool) {
        if is_cac(e, "DeliveryLocation") {
            *changed |= remove_location_ids(e);
        }
        for c in e.child_elements_mut() {
            locations(c, changed);
        }
    }
    locations(root, &mut changed);
    // An emptied DeliveryLocation is marked by `remove_location_ids` and taken out here.
    fn drop_marked(e: &mut Element) {
        e.children.retain(|n| !matches!(n, Node::Element(c) if c.ns == "\u{0}"));
        for c in e.child_elements_mut() {
            drop_marked(c);
        }
    }
    drop_marked(root);
    changed
}

fn scheme_of(id: &Element) -> String {
    id.attribute("schemeID").unwrap_or("").trim_matches(|c: char| c <= ' ').to_string()
}

fn remove_party_ids(party: &mut Element) -> bool {
    let mut seen = std::collections::HashSet::new();
    let before = party.children.len();
    party.children.retain(|n| {
        let Node::Element(pi) = n else { return true };
        if !is_cac(pi, "PartyIdentification") {
            return true;
        }
        let Some(id) = pi.child_elements().find(|c| c.ns == CBC_NS && c.local == "ID") else { return true };
        let scheme = scheme_of(id);
        !(scheme.trim().is_empty() || !seen.insert(scheme))
    });
    party.children.len() != before
}

fn remove_location_ids(location: &mut Element) -> bool {
    let mut seen = std::collections::HashSet::new();
    let before = location.children.len();
    location.children.retain(|n| {
        let Node::Element(id) = n else { return true };
        if !(id.ns == CBC_NS && id.local == "ID") {
            return true;
        }
        let scheme = scheme_of(id);
        !(scheme.trim().is_empty() || !seen.insert(scheme))
    });
    let changed = location.children.len() != before;
    if changed && location.child_elements().next().is_none() && location.text_content().trim().is_empty() {
        location.ns = "\u{0}".into();
    }
    changed
}
