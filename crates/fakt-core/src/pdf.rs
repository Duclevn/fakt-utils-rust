//! Hybrid PDF invoices: `FacturxPdfInspectionSupport`, `BoundedPdfStream`, `KaltblutHybridSupport`
//! and `FacturxValidationSupport.validatePdf` of the Java core.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use helger_kaltblut::pdf::*;
use helger_kaltblut::{HybridLimits, LayerKind};
use lopdf::{Dictionary, Document, Object};

use crate::identity::{self, HybridIdentity, HybridStandard};
use crate::registry;
use crate::report::{IssueDetails, ValidationLayer, ValidationReport};
use crate::validate::{self, normalize_location, ValidationProfile};
use crate::xml::{self, XmlDocument, MAX_SOURCE_FILE_BYTES, MAX_XML_BYTES};
use crate::{FaktError, Result, Severity};

/// The most pages a PDF the app opens may have.
pub const MAX_PDF_PAGES: usize = 1_000;
const MAX_ATTACHMENT_COUNT: usize = 100;
const LIMITS: HybridLimits = HybridLimits {
    max_pdf_bytes: MAX_SOURCE_FILE_BYTES,
    max_attachment_bytes: MAX_SOURCE_FILE_BYTES,
    max_aggregate_attachment_bytes: MAX_SOURCE_FILE_BYTES,
    max_attachment_count: MAX_ATTACHMENT_COUNT,
};

/// The page count and hybrid identity of a PDF.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfInspection {
    pub page_count: usize,
    pub hybrid: HybridIdentity,
}

/// `requireSourceFileWithinLimit` then the bytes.
pub fn read_source(pdf: &Path) -> std::result::Result<Vec<u8>, FaktError> {
    let abs = std::path::absolute(pdf).unwrap_or_else(|_| pdf.to_path_buf());
    match std::fs::metadata(&abs) {
        Ok(m) if m.is_file() => {
            if m.len() > MAX_SOURCE_FILE_BYTES {
                return Err(facturx!(SOURCE_LIMIT, "Invoice file exceeds the {} MiB limit.", MAX_SOURCE_FILE_BYTES / (1024 * 1024)));
            }
        }
        _ => return Err(facturx!(FILE_MISSING, "Invoice file does not exist or is not a regular file: {}", abs.display())),
    }
    std::fs::read(&abs).map_err(FaktError::Io)
}

fn load(bytes: &[u8]) -> std::result::Result<Document, String> {
    let doc = Document::load_mem(bytes).map_err(|e| e.to_string())?;
    if doc.is_encrypted() {
        return Err("PDF requires a password".into());
    }
    Ok(doc)
}

pub fn inspect_pdf(pdf: &Path) -> Result<PdfInspection> {
    let bytes = read_source(pdf).map_err(|e| match e {
        FaktError::Io(io) => facturx!(PAGE_COUNT, "Could not determine PDF page count: {}", io),
        other => other,
    })?;
    inspect_bytes(&bytes)
}

fn inspect_bytes(bytes: &[u8]) -> Result<PdfInspection> {
    let doc = load(bytes).map_err(|e| facturx!(PAGE_COUNT, "Could not determine PDF page count: {}", e))?;
    let page_count = page_count(&doc);
    if page_count > MAX_PDF_PAGES {
        return Err(facturx!(PAGE_LIMIT, "PDF exceeds the {} page limit.", MAX_PDF_PAGES));
    }
    let hybrid = hybrid_identity(&doc).map_err(|e| match e {
        e @ FaktError::Facturx(_) => e,
        other => facturx!(PAGE_COUNT, "Could not determine PDF page count: {}", io_message(&other)),
    })?;
    Ok(PdfInspection { page_count, hybrid })
}

/// What the XMP metadata and the invoice attachment's name say of the hybrid standard.
pub fn detect_hybrid_identity(pdf: &Path) -> HybridIdentity {
    read_source(pdf).ok().and_then(|b| load(&b).ok()).and_then(|doc| hybrid_identity(&doc).ok()).unwrap_or_default()
}

fn hybrid_identity(doc: &Document) -> Result<HybridIdentity> {
    let xmp = pdf_xmp(doc)?;
    let mut standard = standard_from_xmp(&xmp);
    if standard == HybridStandard::None {
        standard = standard_from_filename(&hybrid_attachment_filename(doc));
    }
    Ok(HybridIdentity { standard, profile: identity::profile_key_from_guideline(&xmp_conformance_level(&xmp)).to_string() })
}

fn pdf_xmp(doc: &Document) -> Result<String> {
    let Ok(catalog) = doc.catalog() else { return Ok(String::new()) };
    match dict_get(doc, catalog, b"Metadata").and_then(|o| as_stream(doc, o)) {
        Some(stream) => Ok(String::from_utf8_lossy(&bounded(stream, MAX_XML_BYTES as u64, "PDF XMP metadata")?).to_lowercase()),
        None => Ok(String::new()),
    }
}

fn standard_from_xmp(xmp: &str) -> HybridStandard {
    if xmp.contains("urn:factur-x:pdfa:crossindustrydocument:invoice:1p0#") || xmp.contains("factur-x.xml") {
        HybridStandard::FacturX
    } else if xmp.contains("urn:zugferd:pdfa:crossindustrydocument:invoice:1p0#") || xmp.contains("zugferd-invoice.xml") {
        HybridStandard::Zugferd
    } else if xmp.contains("xrechnung.xml") {
        HybridStandard::Xrechnung
    } else {
        HybridStandard::None
    }
}

fn standard_from_filename(name: &str) -> HybridStandard {
    match name.to_lowercase().as_str() {
        "factur-x.xml" => HybridStandard::FacturX,
        "zugferd-invoice.xml" => HybridStandard::Zugferd,
        "xrechnung.xml" => HybridStandard::Xrechnung,
        _ => HybridStandard::None,
    }
}

/// `(?is)(?:conformancelevel[^>]*>\s*|conformancelevel\s*=\s*['"])([^<'"]+)`, group 1 trimmed,
/// with the backtracking of Java's engine: the first alternative wins even when all it can capture
/// is one white-space character.
pub(crate) fn xmp_conformance_level(xmp: &str) -> String {
    const KEY: &str = "conformancelevel";
    let java_ws = |c: char| matches!(c, ' ' | '\t' | '\n' | '\u{0B}' | '\u{0C}' | '\r');
    let stop = |c: char| matches!(c, '<' | '\'' | '"');
    let run = |t: &str| -> usize { t.find(stop).unwrap_or(t.len()) };
    let mut from = 0;
    while let Some(i) = xmp[from..].find(KEY) {
        let after = &xmp[from + i + KEY.len()..];
        // First alternative.
        if let Some(gt) = after.find('>') {
            let rest = &after[gt + 1..];
            let ws: usize = rest.chars().take_while(|&c| java_ws(c)).map(char::len_utf8).sum();
            let tail = &rest[ws..];
            let n = run(tail);
            if n > 0 {
                return java_trim(&tail[..n]);
            }
            if ws > 0 {
                return String::new();
            }
        }
        // Second alternative.
        let t = after.trim_start_matches(java_ws);
        if let Some(t) = t.strip_prefix('=') {
            let t = t.trim_start_matches(java_ws);
            if let Some(v) = t.strip_prefix(['\'', '"']) {
                let n = run(v);
                if n > 0 {
                    return java_trim(&v[..n]);
                }
            }
        }
        from += i + KEY.len();
    }
    String::new()
}

fn java_trim(s: &str) -> String {
    s.trim_matches(|c: char| c <= ' ').to_string()
}

fn first_non_blank(values: &[Option<String>]) -> String {
    values.iter().flatten().find(|v| !v.trim().is_empty()).cloned().unwrap_or_default()
}

fn hybrid_attachment_filename(doc: &Document) -> String {
    let Ok(catalog) = doc.catalog() else { return String::new() };
    if let Some(af) = dict_get(doc, catalog, b"AF").and_then(|o| as_array(doc, o)) {
        for item in af {
            let Some(spec) = as_dict(doc, item) else { continue };
            let name = first_non_blank(&[get_string(doc, spec, b"F"), get_string(doc, spec, b"UF")]);
            if standard_from_filename(&name) != HybridStandard::None {
                return name;
            }
        }
    }
    embedded_files_root(doc).map(|root| tree_filename(doc, root)).unwrap_or_default()
}

fn tree_filename(doc: &Document, root: &Dictionary) -> String {
    for (key, value) in name_tree_nodes(doc, root).into_iter().flat_map(|node| name_tree_node(doc, node).0) {
        let name = match as_dict(doc, value) {
            Some(spec) => first_non_blank(&[file_spec_filename(doc, spec), get_string(doc, spec, b"UF"), Some(key.clone())]),
            None => key,
        };
        if standard_from_filename(&name) != HybridStandard::None {
            return name;
        }
    }
    String::new()
}

/// `BoundedPdfStream.read`: the decoded stream, at most `max` bytes.
/// A plain FlateDecode stream is inflated only up to `max` bytes, so an attachment that decodes to
/// far more is refused without being held in memory.
pub fn bounded(stream: &lopdf::Stream, max: u64, what: &str) -> std::result::Result<Vec<u8>, FaktError> {
    let too_large = || facturx!(PDF_LIMIT, "{} exceeds the {} MiB limit.", what, max / (1024 * 1024));
    let flate_only = match stream.dict.get(b"Filter") {
        Ok(Object::Name(n)) => n == b"FlateDecode",
        Ok(Object::Array(a)) => a.len() == 1 && a[0].as_name().ok() == Some(b"FlateDecode".as_slice()),
        _ => false,
    };
    if flate_only && stream.dict.get(b"DecodeParms").is_err() {
        use std::io::Read;
        let mut out = Vec::new();
        let mut reader = flate2::read::ZlibDecoder::new(stream.content.as_slice()).take(max + 1);
        if reader.read_to_end(&mut out).is_ok() {
            if out.len() as u64 > max {
                return Err(too_large());
            }
            return Ok(out);
        }
    }
    let b = decoded(stream).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    if b.len() as u64 > max {
        return Err(too_large());
    }
    Ok(b)
}

/// `FacturxPdfInspectionSupport.extractPrimaryXmlFromAttachments`: the invoice XML found among the
/// PDF's attachments (the fallback after Kaltblut's reader).
pub fn extract_primary_xml_from_attachments(pdf: &Path) -> Result<Vec<u8>> {
    read_source(pdf).and_then(|bytes| extract_from_attachments(&bytes)).map_err(|e| match e {
        FaktError::Io(io) => facturx!(READ_ATTACHMENTS, "{}", io),
        other => other,
    })
}

/// `BoundedPdfStream.requireAttachmentsWithinLimits` for a PDF file.
pub fn require_pdf_attachments_within_limits(pdf: &Path) -> Result<()> {
    let bytes = read_source(pdf)?;
    match load(&bytes) {
        Ok(doc) => require_attachments_within_limits(&doc),
        Err(_) => Ok(()),
    }
}

/// `BoundedPdfStream.requireAttachmentsWithinLimits`: no embedded XML over 10 MiB and no other
/// attachment over 100 MiB. A PDF this cannot read is left to the readers after it.
fn require_attachments_within_limits(doc: &Document) -> Result<()> {
    let mut seen: Vec<*const lopdf::Stream> = Vec::new();
    let mut check = |name: Option<String>, spec: &Dictionary| -> Result<()> {
        let Some(ef) = dict_get(doc, spec, b"EF").and_then(|o| match o {
            Object::Dictionary(d) => Some(d),
            _ => None,
        }) else {
            return Ok(());
        };
        let filename = first_non_blank(&[get_string(doc, spec, b"UF"), get_string(doc, spec, b"F"), name]);
        for key in [b"F".as_slice(), b"UF"] {
            let Some(stream) = dict_get(doc, ef, key).and_then(|o| as_stream(doc, o)) else { continue };
            if seen.contains(&(stream as *const _)) {
                continue;
            }
            seen.push(stream);
            let xml = filename.to_lowercase().ends_with(".xml")
                || get_name_as_string(doc, &stream.dict, b"Subtype").unwrap_or_else(|| "null".into()).to_lowercase().contains("xml");
            let Ok(b) = decoded(stream) else { continue };
            let (max, what) = if xml { (MAX_XML_BYTES as u64, "embedded XML attachment") } else { (MAX_SOURCE_FILE_BYTES, "embedded attachment") };
            if b.len() as u64 > max {
                return Err(facturx!(PDF_LIMIT, "{} exceeds the {} MiB limit.", what, max / (1024 * 1024)));
            }
        }
        Ok(())
    };
    if let Ok(catalog) = doc.catalog() {
        if let Some(af) = dict_get(doc, catalog, b"AF").and_then(|o| as_array(doc, o)) {
            for item in af {
                if let Some(spec) = as_dict(doc, item) {
                    check(None, spec)?;
                }
            }
        }
        if let Some(root) = embedded_files_root(doc) {
            for node in name_tree_nodes(doc, root) {
                for (k, v) in name_tree_node(doc, node).0 {
                    if let Some(spec) = as_dict(doc, v) {
                        check(Some(k), spec)?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn parses(xml: &[u8]) -> bool {
    XmlDocument::parse(xml).is_ok()
}

/// `XmlSupport.decodePrefix(bytes, 512)` in lower case: the start of the XML as the JDK serializer
/// writes it when it parses, otherwise the raw start as UTF-8.
fn head(bytes: &[u8]) -> String {
    let text = match (parses(bytes), xml::decode(bytes)) {
        (true, Ok(t)) => {
            let body = t.trim_start_matches('\u{FEFF}');
            let body = match body.strip_prefix("<?xml") {
                Some(r) => r.split_once("?>").map(|(_, r)| r).unwrap_or(r),
                None => body,
            };
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"no\"?>{}", body.trim_start())
        }
        _ => String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).into_owned(),
    };
    text.chars().take(512).collect::<String>().to_lowercase()
}

fn looks_like_xml(bytes: &[u8]) -> bool {
    let h = head(bytes);
    h.contains("<?xml") || h.contains("<rsm:crossindustryinvoice") || h.contains("<invoice") || h.contains("<creditnote")
}

/// The invoice XML of a hybrid PDF: Kaltblut's choice, else the first Factur-X attachment.
pub fn extract_primary_xml(pdf: &Path) -> Result<Vec<u8>> {
    primary_xml_of(&read_source(pdf)?)
}

fn primary_xml_of(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut kaltblut_failure: Option<String> = None;
    if let Ok(doc) = load(bytes) {
        require_attachments_within_limits(&doc)?;
    }
    match helger_kaltblut::extract_invoice_xml(bytes, LIMITS) {
        Ok(Some(xml)) => {
            if xml.len() > MAX_XML_BYTES {
                return Err(facturx!(XML_LIMIT, "XML content exceeds the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024)));
            }
            if !xml.is_empty() && parses(&xml) {
                return Ok(xml);
            }
        }
        Ok(None) => {}
        Err(e) => kaltblut_failure = Some(e),
    }
    let fallback = match extract_from_attachments(bytes) {
        Ok(xml) => return Ok(xml),
        Err(e @ FaktError::Facturx(_)) => e,
        Err(other) => facturx!(READ_ATTACHMENTS, "Could not read embedded PDF attachments: {}", io_message(&other)),
    };
    match kaltblut_failure {
        None => Err(fallback),
        Some(k) => Err(facturx!(EXTRACT_XML, "Could not extract embedded XML with Kaltblut ({}); PDFBox fallback also failed: {}", k, fallback)),
    }
}

fn extract_from_attachments(bytes: &[u8]) -> Result<Vec<u8>> {
    let doc = load(bytes).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    let catalog = doc.catalog().map_err(|e| FaktError::Io(std::io::Error::other(e.to_string())))?;
    if let Some(af) = dict_get(&doc, catalog, b"AF").and_then(|o| as_array(&doc, o)) {
        for item in af {
            let Some(spec) = as_dict(&doc, item) else { continue };
            let name = first_non_blank(&[get_string(&doc, spec, b"F"), get_string(&doc, spec, b"UF")]);
            if standard_from_filename(&name) == HybridStandard::None {
                continue;
            }
            let stream = match dict_get(&doc, spec, b"EF") {
                Some(Object::Dictionary(ef)) => {
                    dict_get(&doc, ef, b"F").and_then(|o| as_stream(&doc, o)).or_else(|| dict_get(&doc, ef, b"UF").and_then(|o| as_stream(&doc, o)))
                }
                Some(o) => as_stream(&doc, o),
                None => None,
            };
            let Some(stream) = stream else { continue };
            let b = bounded(stream, MAX_XML_BYTES as u64, "embedded XML attachment")?;
            if looks_like_xml(&b) && parses(&b) {
                return Ok(b);
            }
        }
    }
    if let Some(root) = embedded_files_root(&doc)
        && let Some(xml) = xml_from_tree(&doc, root)?
    {
        return Ok(xml);
    }
    Err(facturx!(EMBEDDED_MISSING, "No embedded Factur-X XML was found in the PDF."))
}

fn xml_from_tree(doc: &Document, root: &Dictionary) -> Result<Option<Vec<u8>>> {
    for node in name_tree_nodes(doc, root) {
        let names = embedded_file_names(doc, node).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
        if let Some(xml) = xml_from_names(doc, names)? {
            return Ok(Some(xml));
        }
    }
    Ok(None)
}

fn xml_from_names(doc: &Document, names: Vec<(String, &lopdf::Object)>) -> Result<Option<Vec<u8>>> {
    for (key, value) in names {
        let Some(spec) = as_dict(doc, value) else { continue };
        let filename = first_non_blank(&[file_spec_filename(doc, spec), get_string(doc, spec, b"UF"), Some(key)]);
        let Some(stream) = embedded_file(doc, spec, &[b"UF", b"F"]) else { continue };
        let subtype = get_name_as_string(doc, &stream.dict, b"Subtype").unwrap_or_default().to_lowercase();
        let b = match bounded(stream, MAX_XML_BYTES as u64, "embedded XML attachment") {
            Ok(b) => b,
            Err(e @ FaktError::Facturx(_)) => {
                if filename.to_lowercase().ends_with(".xml") || subtype.contains("xml") {
                    return Err(e);
                }
                continue;
            }
            Err(e) => return Err(e),
        };
        let lower = filename.to_lowercase();
        let h = head(&b);
        let xml_attachment = lower.ends_with(".xml")
            || subtype.contains("xml")
            || h.contains("<?xml")
            || h.contains("<rsm:crossindustryinvoice")
            || h.contains("<invoice")
            || h.contains("<creditnote");
        let invoice_attachment = matches!(lower.as_str(), "factur-x.xml" | "zugferd-invoice.xml" | "xrechnung.xml")
            || h.contains("crossindustryinvoice")
            || h.contains("urn:factur-x")
            || h.contains("urn:zugferd")
            || h.contains("invoice");
        if xml_attachment && invoice_attachment && parses(&b) {
            return Ok(Some(b));
        }
    }
    Ok(None)
}

/// `KaltblutHybridSupport.validate`: the hybrid container rules. `german_relaxation` false holds a
/// German domestic invoice to every rule, as the PDFs this application makes are tested.
pub fn kaltblut_validate(pdf: &Path, german_relaxation: bool) -> Result<ValidationReport> {
    kaltblut_validate_bytes(&read_source(pdf)?, pdf, german_relaxation)
}

fn kaltblut_validate_bytes(bytes: &[u8], pdf: &Path, german_relaxation: bool) -> Result<ValidationReport> {
    if let Ok(doc) = load(bytes) {
        require_attachments_within_limits(&doc)?;
    }
    let settings = helger_kaltblut::Settings {
        country: helger_kaltblut::Country::Other,
        check_pdf_a3: true,
        apply_de_downgrade: german_relaxation,
        read_xml_context: true,
        limits: LIMITS,
        reference_date: registry::reference_date(),
    };
    let layers = helger_kaltblut::validate(bytes, &settings).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    let mut report = ValidationReport::new();
    for layer in layers {
        let artefact = match layer.kind {
            LayerKind::BrHybrid => "Kaltblut BR-HYBRID",
            LayerKind::PdfA3 => "Kaltblut veraPDF PDF/A",
        };
        for f in layer.findings {
            let severity = match f.severity {
                helger_kaltblut::Severity::Error => Severity::Error,
                helger_kaltblut::Severity::Warning => Severity::Warning,
                helger_kaltblut::Severity::Information => Severity::Info,
            };
            let details = IssueDetails {
                source_location: pdf.display().to_string(),
                test: String::new(),
                role: layer.kind.display_name().to_string(),
            };
            let location = f.location.as_deref().map(normalize_location).unwrap_or_default();
            report.add_full(severity, ValidationLayer::Kaltblut, &f.rule_id, &f.message, &location, artefact, details);
        }
    }
    Ok(report)
}

fn io_message(e: &FaktError) -> String {
    match e {
        FaktError::Io(io) => io.to_string(),
        other => other.to_string(),
    }
}

/// Validates a hybrid PDF: its invoice XML, then the Kaltblut container rules as the invoice's recipient
/// applies them.
pub fn validate_pdf(
    pdf: &Path,
    profile: ValidationProfile,
    rule_set_version: &str,
    known_inspection: Option<&PdfInspection>,
    known_xml: Option<&[u8]>,
) -> ValidationReport {
    let inspection = match known_inspection {
        Some(i) => i.clone(),
        None => match inspect_pdf(pdf) {
            Ok(i) => i,
            Err(e) => {
                let mut report = ValidationReport::new();
                add_failure(&mut report, pdf, "PDF-XML", "Could not validate PDF with Kaltblut", &e);
                return report;
            }
        },
    };
    let xml = match known_xml {
        Some(x) => Ok(x.to_vec()),
        None => extract_primary_xml(pdf),
    };
    validate_parts(pdf, &inspection, xml, || kaltblut_validate(pdf, true), profile, rule_set_version, &|| false).expect("nothing told it to stop")
}

/// A check of the PDF that could not be made.
fn add_failure(report: &mut ValidationReport, pdf: &Path, code: &str, what: &str, e: &FaktError) {
    let (code, message) = match e {
        FaktError::Facturx(m) => (code, m.text.clone()),
        other => ("KALTBLUT-ERROR", format!("{what}: {}", io_message(other))),
    };
    report.add(Severity::Fatal, ValidationLayer::Kaltblut, code, &message, &pdf.display().to_string());
}

/// `None` soon after `stop` says so.
fn validate_parts(
    pdf: &Path,
    inspection: &PdfInspection,
    xml: Result<Vec<u8>>,
    container: impl FnOnce() -> Result<ValidationReport>,
    profile: ValidationProfile,
    rule_set_version: &str,
    stop: &dyn Fn() -> bool,
) -> Option<ValidationReport> {
    let mut report = ValidationReport::new();
    match xml {
        Ok(xml) => {
            let name = pdf.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            report.add_all(validate::validate_checked(&xml, &name, profile, &inspection.hybrid, rule_set_version, stop).ok()?);
        }
        Err(e) => add_failure(&mut report, pdf, "PDF-XML", "Could not validate embedded XML", &e),
    }
    if stop() {
        return None;
    }
    match container() {
        Ok(r) => report.add_all(r),
        Err(e) => add_failure(&mut report, pdf, "KALTBLUT-ERROR", "Could not validate PDF with Kaltblut", &e),
    }
    report.add_ok_if_empty();
    Some(report)
}

/// A hybrid PDF as it was read. What is done with it later is about these bytes, whatever happened to the
/// file meanwhile.
#[derive(Debug)]
pub struct LoadedPdf {
    /// Where it was read from.
    pub path: PathBuf,
    pub bytes: Arc<Vec<u8>>,
    pub inspection: PdfInspection,
    /// The invoice in it.
    pub xml: Vec<u8>,
}

impl LoadedPdf {
    pub fn read(pdf: &Path) -> Result<LoadedPdf> {
        let bytes = read_source(pdf).map_err(|e| match e {
            FaktError::Io(io) => facturx!(READ_PDF, "{}", io),
            other => other,
        })?;
        Self::new(pdf.to_path_buf(), bytes)
    }

    pub fn new(path: PathBuf, bytes: Vec<u8>) -> Result<LoadedPdf> {
        Ok(LoadedPdf { path, inspection: inspect_bytes(&bytes)?, xml: primary_xml_of(&bytes)?, bytes: Arc::new(bytes) })
    }

    /// [`validate_pdf`] of these bytes; `None` soon after `stop` says so.
    pub fn validate_until(&self, profile: ValidationProfile, rule_set_version: &str, stop: &dyn Fn() -> bool) -> Option<ValidationReport> {
        let container = || kaltblut_validate_bytes(&self.bytes, &self.path, true);
        validate_parts(&self.path, &self.inspection, Ok(self.xml.clone()), container, profile, rule_set_version, stop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conformance_level_follows_java_regex_backtracking() {
        // Element form: the text after the tag.
        assert_eq!(xmp_conformance_level("<fx:conformancelevel>en 16931</fx:conformancelevel>"), "en 16931");
        // Attribute form followed by white space: Java's first alternative captures one space.
        assert_eq!(xmp_conformance_level("<rdf:description fx:conformancelevel=\"basic\">\n <x/>"), "");
        // Attribute form with no white space after the tag: the second alternative.
        assert_eq!(xmp_conformance_level("<d fx:conformancelevel=\"basic\"><x/>"), "basic");
        assert_eq!(xmp_conformance_level("no level here"), "");
    }

    #[test]
    fn standards_from_names() {
        assert_eq!(standard_from_filename("ZUGFeRD-invoice.xml"), HybridStandard::Zugferd);
        assert_eq!(standard_from_filename("factur-x.xml"), HybridStandard::FacturX);
        assert_eq!(standard_from_xmp("…xrechnung.xml…"), HybridStandard::Xrechnung);
        assert_eq!(standard_from_filename("invoice.xml"), HybridStandard::None);
    }
}
