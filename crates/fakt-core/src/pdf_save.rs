//! Saving edited invoice XML back into a hybrid PDF: `FacturxPdfContainerSupport.overwritePdf` of
//! the Java core, with the PDF written as Mustang's `ZUGFeRDExporterFromA3` writes it (the XML as
//! `factur-x.xml`, new XMP metadata, an sRGB output intent) and the `/AF` array normalised.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use helger_kaltblut::pdf::{as_array, as_dict, dict_get, embedded_file_names, get_string, name_tree_node, name_tree_nodes, text_string};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};

use crate::identity;
use crate::pdf::{self, MAX_PDF_PAGES};
use crate::report::{ValidationLayer, ValidationReport};
use crate::validate::{self, ValidationProfile};
use crate::xml::{XmlDocument, MAX_XML_BYTES};
use crate::{FaktError, Result};

/// The ICC's sRGB profile (sRGB2014.icc), which the International Color Consortium lets anyone copy,
/// distribute and embed without restriction.
const SRGB_ICC: &[u8] = include_bytes!("../data/sRGB2014.icc");
const XML_DESCRIPTION: &str = "Invoice metadata conforming to ZUGFeRD standard (https://www.ferd-net.de/en/standards/zugferd/factur-x)";
const FACTURX_NS: &str = "urn:factur-x:pdfa:CrossIndustryDocument:invoice:1p0#";
const TOOL: &str = concat!("fakt-utils R", env!("CARGO_PKG_VERSION"));

/// The file written and the validation of what was written.
#[derive(Debug)]
pub struct SaveResult {
    pub output_path: PathBuf,
    pub report: ValidationReport,
}

/// What a save accepts in the XML's own report (`SaveOptions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveOptions {
    pub allow_invalid_xml: bool,
    pub allow_invalid_schematron: bool,
}

impl SaveOptions {
    pub const STRICT: SaveOptions = SaveOptions { allow_invalid_xml: false, allow_invalid_schematron: false };
    pub const ALLOW_INVALID_XML: SaveOptions = SaveOptions { allow_invalid_xml: true, allow_invalid_schematron: false };
    pub const ALLOW_INVALID_SCHEMATRON: SaveOptions = SaveOptions { allow_invalid_xml: false, allow_invalid_schematron: true };
}

fn message_of(e: &FaktError) -> String {
    match e {
        FaktError::Io(io) => io.to_string(),
        FaktError::Facturx(m) => m.text.clone(),
        other => other.to_string(),
    }
}

/// `FacturxService.canProceedWithXmlReport`.
pub fn can_proceed(report: &ValidationReport, options: SaveOptions) -> bool {
    if !report.has_blocking_errors() || options.allow_invalid_xml {
        return true;
    }
    options.allow_invalid_schematron && report.issues().iter().filter(|i| i.blocking()).all(is_schematron_finding)
}

/// `FacturxService.isSchematronFinding`: a failed Schematron assertion carries its test.
pub fn is_schematron_finding(issue: &crate::ValidationIssue) -> bool {
    !issue.details.test.trim().is_empty()
}

/// Saves `edited_xml` into `source_pdf` in place, as the strict save of the Java app does.
pub fn overwrite_pdf(source_pdf: &Path, edited_xml: &[u8], options: SaveOptions) -> Result<SaveResult> {
    let source = std::path::absolute(source_pdf).unwrap_or_else(|_| source_pdf.to_path_buf());
    let mut temp: Option<PathBuf> = None;
    let result = overwrite_inner(&source, edited_xml, options, &mut temp);
    if let Some(t) = temp {
        let _ = std::fs::remove_file(t);
    }
    result.map_err(|e| match e {
        FaktError::Facturx(_) | FaktError::SignedPdfSave { .. } => e,
        other => facturx!(OVERWRITE_PDF, "Could not overwrite Factur-X PDF: {}", message_of(&other)),
    })
}

fn overwrite_inner(source: &Path, edited_xml: &[u8], options: SaveOptions, temp: &mut Option<PathBuf>) -> Result<SaveResult> {
    pdf::inspect_pdf(source)?;
    let xml_report = validate::validate_xml(edited_xml, "edited.xml", ValidationProfile::Default, "");
    if !can_proceed(&xml_report, options) {
        return Err(facturx!(XML_VALIDATION, "Cannot save: XML validation failed. {}", xml_report.summary()));
    }
    let original = std::fs::read(source)?;
    let staged = new_temp(source)?;
    *temp = Some(staged.clone());

    let (bytes, exported) = match export(&original, edited_xml) {
        Ok(b) => (b, true),
        Err(failure) => (replace_embedded_xml(&original, edited_xml, &failure)?, false),
    };
    std::fs::write(&staged, &bytes)?;
    let mut post = pdf::validate_pdf(&staged, ValidationProfile::Default, "", None, None);
    if exported && has_unreadable_xml(&post) {
        let failure = facturx!(EMBEDDED_MISSING,
            "Mustang re-export produced a PDF without readable embedded Factur-X XML. {}",
            validation_details(&post)
        );
        std::fs::write(&staged, replace_embedded_xml(&original, edited_xml, &failure)?)?;
        post = pdf::validate_pdf(&staged, ValidationProfile::Default, "", None, None);
    } else if exported && post.issues().iter().any(is_repairable_container_finding) {
        std::fs::write(&staged, export(&strip_container_metadata(&original)?, edited_xml)?)?;
        post = pdf::validate_pdf(&staged, ValidationProfile::Default, "", None, None);
    }
    if has_unconditional_pdf_blockers(&post) || !can_proceed(&post, options) {
        let failure = facturx!(PDF_VALIDATION, "Cannot save: re-embedded PDF is not valid. {} {}", post.summary(), validation_details(&post));
        if can_proceed(&xml_report, SaveOptions::ALLOW_INVALID_SCHEMATRON)
            && has_pdf_digital_signature(source)?
            && is_eligible_signed_recovery(&post)
        {
            let source_pdf = normalize_path(source);
            return Err(FaktError::SignedPdfSave { source_pdf, report: Box::new(post), message: failure.to_string() });
        }
        return Err(failure);
    }
    crate::atomic::replace(&staged, source)?;
    *temp = None;
    Ok(SaveResult { output_path: source.to_path_buf(), report: post })
}

/// `FacturxPdfContainerSupport.createSaveTempPdf`: an empty temporary PDF next to `source`.
pub fn create_save_temp_pdf(source: &Path) -> Result<PathBuf> {
    new_temp(&std::path::absolute(source)?)
}

const SAVE_TEMP: &str = ".facturx-save-";
/// Whether a file name is one of [`create_save_temp_pdf`].
pub fn is_save_temp(name: &str) -> bool {
    name.starts_with(SAVE_TEMP)
}

fn new_temp(source: &Path) -> Result<PathBuf> {
    let parent = source.parent().map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let path = parent.join(format!("{SAVE_TEMP}{}-{nanos}.pdf", std::process::id()));
    create_like(source, &path)?;
    Ok(path)
}

/// Creates an empty file at `path` for a copy of `file`. Nobody reads the copy who may not read the file.
fn create_like(file: &Path, path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    if let Ok(file) = std::fs::metadata(file) {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        options.mode(file.permissions().mode() & 0o777 | 0o600);
    }
    #[cfg(not(unix))]
    let _ = file;
    options.open(path).map(drop)
}

fn has_unreadable_xml(report: &ValidationReport) -> bool {
    report.issues().iter().any(|i| i.blocking() && i.code == "PDF-XML")
}

fn signature_rule_code(code: &str, location: &str) -> bool {
    let c = code.to_uppercase();
    let l = location.to_uppercase();
    c.contains("6.4.3")
        || c.contains("SIGNATURE")
        || c.contains("DOCMDP")
        || c.contains("FIELDMDP")
        || (c.starts_with("VERAPDF-") && l.contains("ACROFORM") && l.contains("FORMFIELD"))
}

pub fn is_repairable_container_finding(issue: &crate::ValidationIssue) -> bool {
    if !issue.blocking() || issue.layer != ValidationLayer::Kaltblut || signature_rule_code(&issue.code, &issue.location) {
        return false;
    }
    let artefact = issue.artefact.to_uppercase();
    let code = issue.code.to_uppercase();
    artefact.starts_with("KALTBLUT BR-HYBRID")
        || artefact.starts_with("KALTBLUT VERAPDF PDF/A")
        || code.starts_with("BR-HYBRID-")
        || code.starts_with("VERAPDF-")
}

fn has_unconditional_pdf_blockers(report: &ValidationReport) -> bool {
    report.issues().iter().any(|i| {
        i.blocking()
            && (i.layer == ValidationLayer::Kaltblut
                || matches!(i.code.as_str(), "PDF-XML" | "XML-MALFORMED" | "XML-LIMIT")
                || i.code.starts_with("VERAPDF-"))
    })
}

/// `FacturxPdfContainerSupport.validationDetails`: the blocking findings on one line.
pub fn validation_details(report: &ValidationReport) -> String {
    let mut out = String::new();
    for issue in report.issues().iter().filter(|i| i.blocking()) {
        if !out.is_empty() {
            out.push_str("; ");
        }
        out.push_str(&format!("{} {}: {}", issue.layer.name(), issue.code, issue.message));
        if !issue.location.trim().is_empty() {
            out.push_str(&format!(" ({})", issue.location));
        }
        if !issue.artefact.trim().is_empty() {
            out.push_str(&format!(" [{}]", issue.artefact));
        }
        if !issue.details.test.trim().is_empty() {
            out.push_str(&format!(" test={}", issue.details.test));
        }
        if !issue.details.role.trim().is_empty() {
            out.push_str(&format!(" role={}", issue.details.role));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// The XML's profile

/// The guideline of invoice XML, as `summarizeGuideline` reads it.
fn guideline(xml: &[u8]) -> Option<String> {
    let parsed = XmlDocument::parse(xml).ok()?;
    let doc = parsed.doc();
    let root = doc.root_element();
    let local = root.tag_name().name();
    let value = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "GuidelineSpecifiedDocumentContextParameter")
        .and_then(|p| p.children().find(|c| c.is_element() && c.tag_name().name() == "ID"))
        .map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>())
        .filter(|v| !v.trim().is_empty())
        .or_else(|| {
            matches!(local, "Invoice" | "CreditNote")
                .then(|| root.children().find(|c| c.is_element() && c.tag_name().name() == "CustomizationID"))
                .flatten()
                .map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>())
                .filter(|v| !v.trim().is_empty())
        });
    Some(value.unwrap_or_default())
}

fn profile_key(xml: &[u8]) -> &'static str {
    guideline(xml).map(|g| identity::profile_key_from_guideline(&g)).unwrap_or("")
}

/// Mustang's profile for the XML: its name in the XMP and whether the XML is `Data`.
struct Profile {
    xmp_name: &'static str,
    xrechnung: bool,
    data: bool,
}

fn profile_of(xml: &[u8]) -> Profile {
    let (xmp_name, data) = match profile_key(xml) {
        "xrechnung" => ("XRECHNUNG", false),
        "minimum" => ("MINIMUM", true),
        "basicwl" => ("BASIC WL", true),
        "basic" => ("BASIC", false),
        "extended" => ("EXTENDED", false),
        _ => ("EN 16931", false),
    };
    Profile { xmp_name, xrechnung: xmp_name == "XRECHNUNG", data }
}

fn relationship(xml: &[u8]) -> &'static str {
    match profile_key(xml) {
        "minimum" | "basicwl" => "Data",
        _ => "Alternative",
    }
}

/// From ZUGFeRD 2.6 (2027-01-04) the XRECHNUNG profile names the XRechnung version in fx:Version.
fn xrechnung_version(xml: &[u8]) -> Option<String> {
    if profile_key(xml) != "xrechnung" || crate::registry::reference_date() < (2027, 1, 4) {
        return None;
    }
    let g = guideline(xml)?.to_lowercase();
    let at = g.find("xrechnung_")? + "xrechnung_".len();
    let rest = &g[at..];
    let major: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    let after = rest[major.len()..].strip_prefix('.')?;
    let minor: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
    (!major.is_empty() && !minor.is_empty()).then(|| format!("{major}.{minor}"))
}

// ---------------------------------------------------------------------------------------------
// Writing the PDF

fn load(bytes: &[u8]) -> Result<Document> {
    Document::load_mem(bytes).map_err(|e| FaktError::Io(std::io::Error::other(e.to_string())))
}

fn save(doc: &mut Document) -> Result<Vec<u8>> {
    // An empty user password can open a protected file. Serializing the
    // decrypted document would silently discard its protection.
    if doc.was_encrypted() || doc.is_encrypted() {
        return Err(FaktError::Io(std::io::Error::other("Cannot rewrite an encrypted PDF")));
    }
    ensure_trailer_id(doc);
    // PDFBox writes only the objects reachable from the trailer; so does this save.
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out).map_err(FaktError::Io)?;
    Ok(out)
}

fn ensure_trailer_id(doc: &mut Document) {
    // Two strings, or a new pair as PDFBox makes it.
    if let Ok(Object::Array(id)) = doc.trailer.get(b"ID").map(|id| doc_resolve(doc, id))
        && let [Object::String(first, _), Object::String(..), ..] = &id[..]
        && !first.is_empty()
    {
        return;
    }
    let seed = format!("{:?}{}", std::time::SystemTime::now(), doc.max_id);
    let id = md5ish(seed.as_bytes());
    let s = Object::String(id.to_vec(), StringFormat::Hexadecimal);
    doc.trailer.set("ID", Object::Array(vec![s.clone(), s]));
}

/// A 16-byte identifier for the trailer (not a cryptographic hash; PDF needs only uniqueness).
fn md5ish(data: &[u8]) -> [u8; 16] {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0x6c62_272e_07bb_0142;
    for &b in data {
        h1 = (h1 ^ b as u64).wrapping_mul(0x100_0000_01b3);
        h2 = (h2 ^ b as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(7);
    }
    let mut out = [0u8; 16];
    out[..8].copy_from_slice(&h1.to_be_bytes());
    out[8..].copy_from_slice(&h2.to_be_bytes());
    out
}

fn catalog_id(doc: &Document) -> Result<ObjectId> {
    doc.trailer
        .get(b"Root")
        .and_then(Object::as_reference)
        .map_err(|e| FaktError::Io(std::io::Error::other(e.to_string())))
}

/// The dictionary under `key` of the dictionary `owner`, made an object of its own when it was
/// direct or missing, so that it can be changed through its id.
fn sub_dictionary_id(doc: &mut Document, owner: ObjectId, key: &[u8]) -> Result<ObjectId> {
    let current = doc.get_dictionary(owner).ok().and_then(|d| d.get(key).ok()).cloned();
    match current {
        Some(Object::Reference(id)) if doc.get_dictionary(id).is_ok() => Ok(id),
        Some(Object::Dictionary(d)) => {
            let id = doc.add_object(Object::Dictionary(d));
            doc.get_dictionary_mut(owner).map_err(lopdf_err)?.set(key.to_vec(), Object::Reference(id));
            Ok(id)
        }
        _ => {
            let id = doc.add_object(Object::Dictionary(Dictionary::new()));
            doc.get_dictionary_mut(owner).map_err(lopdf_err)?.set(key.to_vec(), Object::Reference(id));
            Ok(id)
        }
    }
}

fn lopdf_err(e: lopdf::Error) -> FaktError {
    FaktError::Io(std::io::Error::other(e.to_string()))
}

/// `java.lang.String` from PDF text, as PDFBox decodes a name-tree key.
fn key_text(o: &Object) -> Option<String> {
    match o {
        Object::String(b, _) => Some(text_string(b)),
        _ => None,
    }
}

fn pdf_text(s: &str) -> Object {
    if s.chars().all(|c| (c as u32) < 0x80) {
        Object::String(s.as_bytes().to_vec(), StringFormat::Literal)
    } else {
        let mut b = vec![0xFE, 0xFF];
        for u in s.encode_utf16() {
            b.extend_from_slice(&u.to_be_bytes());
        }
        Object::String(b, StringFormat::Literal)
    }
}

/// A new embedded-file stream for `xml`, as PDFBox's `PDEmbeddedFile` with Mustang's params.
fn embedded_file_stream(doc: &mut Document, xml: &[u8], now: &Now) -> ObjectId {
    let mut params = Dictionary::new();
    params.set("Size", Object::Integer(xml.len() as i64));
    params.set("CreationDate", Object::String(now.pdf().into_bytes(), StringFormat::Literal));
    params.set("ModDate", Object::String(now.pdf().into_bytes(), StringFormat::Literal));
    let mut dict = Dictionary::new();
    dict.set("Type", Object::Name(b"EmbeddedFile".to_vec()));
    dict.set("Subtype", Object::Name(b"text/xml".to_vec()));
    dict.set("Params", Object::Dictionary(params));
    doc.add_object(Object::Stream(Stream::new(dict, xml.to_vec())))
}

/// Mustang's `ZUGFeRDExporterFromA3`: `load`, `setProfile`, `setXML` and `export`, followed by the
/// app's `normalizeAssociatedFacturxFiles`. On failure Mustang is retried, as the app does, from
/// a copy without the container metadata.
fn export(pdf_bytes: &[u8], xml: &[u8]) -> Result<Vec<u8>> {
    match export_once(pdf_bytes, xml) {
        Ok(b) => Ok(b),
        Err(_) => export_once(&strip_container_metadata(pdf_bytes)?, xml),
    }
}

/// `FacturxPdfContainerSupport.createFacturxFromRenderedPdf`: the visualized pages with `xml`
/// attached, as Mustang's `ZUGFeRDExporterFromA3` makes them (no retry).
pub(crate) fn create_facturx_from_rendered_pdf(pdf_bytes: &[u8], xml: &[u8]) -> Result<Vec<u8>> {
    export_once(pdf_bytes, xml).map_err(|e| facturx!(BUILD_PDF, "Could not build the Factur-X PDF: {}", message_of(&e)))
}

fn export_once(pdf_bytes: &[u8], xml: &[u8]) -> Result<Vec<u8>> {
    let text = String::from_utf8_lossy(xml);
    if !text.contains("rsm:CrossIndustry") && !text.contains("rsm:SCRDMCCBDACIOMessageStructure") && !text.contains("SCRDMCCBDACIDAMessageStructure") {
        return Err(facturx!(BUILD_PDF,
            "ZUGFeRD XML does not contain <rsm:CrossIndustry, <rsm:SCRDMCCBDACIOMessageStructure or SCRDMCCBDACIDAMessageStructure and can thus not be valid",
        ));
    }
    let mut doc = load(pdf_bytes)?;
    let now = Now::get();
    let profile = profile_of(xml);
    let filename = if profile.xrechnung { "xrechnung.xml" } else { "factur-x.xml" };
    let root = catalog_id(&doc)?;

    // prepareDocument
    let input = read_input_metadata(&doc)?;
    remove_cid_sets(&mut doc);
    write_document_information(&mut doc, &input, &now)?;
    add_srgb_output_intent(&mut doc, root)?;
    set_marked(&mut doc, root)?;
    add_structure_tree_root(&mut doc, root)?;
    let xmp = build_xmp(&input, &now, &profile, filename, xrechnung_version(xml).as_deref());
    let mut meta = Dictionary::new();
    meta.set("Type", Object::Name(b"Metadata".to_vec()));
    meta.set("Subtype", Object::Name(b"XML".to_vec()));
    let meta_id = doc.add_object(Object::Stream(Stream::new(meta, xmp.into_bytes())));
    doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("Metadata", Object::Reference(meta_id));

    // prepare: PDFAttachGenericFile
    let rel = if profile.data { "Data" } else { "Alternative" };
    attach_file(&mut doc, root, filename, rel, xml, &now)?;
    normalize_associated_files(&mut doc, root)?;
    save(&mut doc)
}

struct InputMetadata {
    title: Option<String>,
    subject: Option<String>,
    keywords: Option<String>,
}

fn blank(s: &Option<String>) -> bool {
    s.as_deref().is_none_or(|v| v.trim().is_empty())
}

/// The catalog's XMP, if any, as text; an error when Mustang's XMP parser would refuse it.
fn catalog_xmp(doc: &Document) -> Result<Option<String>> {
    let Ok(catalog) = doc.catalog() else { return Ok(None) };
    let Some(stream) = dict_get(doc, catalog, b"Metadata").and_then(|o| helger_kaltblut::pdf::as_stream(doc, o)) else {
        return Ok(None);
    };
    let bytes = helger_kaltblut::pdf::decoded(stream).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    if bytes.is_empty() {
        return Ok(None);
    }
    let text = String::from_utf8_lossy(&bytes).trim_start_matches('\u{FEFF}').to_string();
    roxmltree::Document::parse(&text).map_err(|e| FaktError::Io(std::io::Error::other(e.to_string())))?;
    Ok(Some(text))
}

const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const DC: &str = "http://purl.org/dc/elements/1.1/";
const PDF_NS: &str = "http://ns.adobe.com/pdf/1.3/";

/// A property of the XMP: an element `ns:local` (its x-default `rdf:li` for Alt) or an
/// attribute of the same name on an `rdf:Description`.
fn xmp_property(text: &str, ns: &str, local: &str) -> Option<String> {
    let doc = roxmltree::Document::parse(text).ok()?;
    for d in doc.descendants().filter(|n| n.has_tag_name((RDF, "Description"))) {
        if let Some(v) = d.attribute((ns, local)) {
            return Some(v.to_string());
        }
        if let Some(p) = d.children().find(|c| c.has_tag_name((ns, local))) {
            let items: Vec<_> = p.descendants().filter(|n| n.has_tag_name((RDF, "li"))).collect();
            if items.is_empty() {
                return Some(p.text().unwrap_or("").to_string());
            }
            // Without a default language XMPBox has no value, whatever the others are.
            let default = items.iter().find(|li| li.attribute(("http://www.w3.org/XML/1998/namespace", "lang")) == Some("x-default"));
            return default.map(|li| li.text().unwrap_or("").to_string());
        }
    }
    None
}

fn info_string(doc: &Document, key: &[u8]) -> Option<String> {
    let info = doc.trailer.get(b"Info").ok().and_then(|o| as_dict(doc, o))?;
    get_string(doc, info, key)
}

fn read_input_metadata(doc: &Document) -> Result<InputMetadata> {
    let xmp = catalog_xmp(doc)?;
    let mut title = xmp.as_deref().and_then(|x| xmp_property(x, DC, "title"));
    let mut subject = xmp.as_deref().and_then(|x| xmp_property(x, DC, "description"));
    let mut keywords = xmp.as_deref().and_then(|x| xmp_property(x, PDF_NS, "Keywords"));
    if blank(&title) || title.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("untitled")) {
        let t = info_string(doc, b"Title");
        title = if t.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("untitled")) { None } else { t };
    }
    if blank(&subject) {
        subject = info_string(doc, b"Subject");
    }
    if blank(&keywords) {
        keywords = info_string(doc, b"Keywords");
    }
    let keep = |v: Option<String>| v.filter(|s| !s.trim().is_empty());
    Ok(InputMetadata { title: keep(title), subject: keep(subject), keywords: keep(keywords) })
}

/// Mustang removes `/CIDSet` from the descriptors of CIDFontType2 fonts in page resources.
fn remove_cid_sets(doc: &mut Document) {
    let mut descriptors: Vec<ObjectId> = Vec::new();
    let mut inline: Vec<(ObjectId, Vec<Vec<u8>>)> = Vec::new();
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page in pages {
        let mut resource_dicts: Vec<&Dictionary> = Vec::new();
        if let Ok(p) = doc.get_dictionary(page) {
            if let Some(r) = inherited(doc, p, b"Resources").and_then(|o| as_dict(doc, o)) {
                resource_dicts.push(r);
                if let Some(xobjects) = dict_get(doc, r, b"XObject").and_then(|o| as_dict(doc, o)) {
                    for (_, x) in xobjects.iter() {
                        if let Some(s) = helger_kaltblut::pdf::as_stream(doc, x)
                            && let Some(xr) = dict_get(doc, &s.dict, b"Resources").and_then(|o| as_dict(doc, o))
                        {
                            resource_dicts.push(xr);
                        }
                    }
                }
            }
        }
        for r in resource_dicts {
            let Some(fonts) = dict_get(doc, r, b"Font").and_then(|o| as_dict(doc, o)) else { continue };
            for (_, f) in fonts.iter() {
                let Some(font) = as_dict(doc, f) else { continue };
                if dict_get(doc, font, b"Subtype").and_then(|o| o.as_name().ok()) != Some(b"Type0") {
                    continue;
                }
                let Some(desc) = dict_get(doc, font, b"DescendantFonts").and_then(|o| as_array(doc, o)).and_then(|a| a.first()) else {
                    continue;
                };
                let Some(cid) = as_dict(doc, desc) else { continue };
                if dict_get(doc, cid, b"Subtype").and_then(|o| o.as_name().ok()) != Some(b"CIDFontType2") {
                    continue;
                }
                match cid.get(b"FontDescriptor") {
                    Ok(Object::Reference(id)) => descriptors.push(*id),
                    Ok(Object::Dictionary(_)) => {
                        if let Object::Reference(cid_id) = desc {
                            inline.push((*cid_id, vec![b"FontDescriptor".to_vec()]));
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    for id in descriptors {
        if let Ok(d) = doc.get_dictionary_mut(id) {
            d.remove(b"CIDSet");
        }
    }
    for (id, _) in inline {
        if let Ok(d) = doc.get_dictionary_mut(id)
            && let Ok(Object::Dictionary(fd)) = d.get_mut(b"FontDescriptor")
        {
            fd.remove(b"CIDSet");
        }
    }
}

fn inherited<'a>(doc: &'a Document, page: &'a Dictionary, key: &[u8]) -> Option<&'a Object> {
    let mut node = page;
    for _ in 0..32 {
        if let Ok(v) = node.get(key) {
            return Some(v);
        }
        node = dict_get(doc, node, b"Parent").and_then(|o| as_dict(doc, o))?;
    }
    None
}

fn info_id(doc: &mut Document) -> ObjectId {
    match doc.trailer.get(b"Info") {
        Ok(Object::Reference(id)) if doc.get_dictionary(*id).is_ok() => *id,
        Ok(Object::Dictionary(d)) => {
            let d = d.clone();
            let id = doc.add_object(Object::Dictionary(d));
            doc.trailer.set("Info", Object::Reference(id));
            id
        }
        _ => {
            let id = doc.add_object(Object::Dictionary(Dictionary::new()));
            doc.trailer.set("Info", Object::Reference(id));
            id
        }
    }
}

fn write_document_information(doc: &mut Document, input: &InputMetadata, now: &Now) -> Result<()> {
    let id = info_id(doc);
    let info = doc.get_dictionary_mut(id).map_err(lopdf_err)?;
    let date = Object::String(now.pdf().into_bytes(), StringFormat::Literal);
    info.set("CreationDate", date.clone());
    info.set("ModDate", date);
    info.set("Producer", pdf_text(TOOL));
    info.set("Creator", pdf_text(TOOL));
    for (key, value) in [("Title", &input.title), ("Subject", &input.subject), ("Keywords", &input.keywords)] {
        match value {
            Some(v) => info.set(key, pdf_text(v)),
            None => {
                info.remove(key.as_bytes());
            }
        }
    }
    Ok(())
}

fn add_srgb_output_intent(doc: &mut Document, root: ObjectId) -> Result<()> {
    let has = {
        let catalog = doc.get_dictionary(root).map_err(lopdf_err)?;
        dict_get(doc, catalog, b"OutputIntents").and_then(|o| as_array(doc, o)).is_some_and(|a| !a.is_empty())
    };
    if has {
        return Ok(());
    }
    let mut icc = Dictionary::new();
    icc.set("N", Object::Integer(3));
    let mut icc_stream = Stream::new(icc, SRGB_ICC.to_vec());
    let _ = icc_stream.compress();
    let icc_id = doc.add_object(Object::Stream(icc_stream));
    let mut intent = Dictionary::new();
    intent.set("Type", Object::Name(b"OutputIntent".to_vec()));
    intent.set("S", Object::Name(b"GTS_PDFA1".to_vec()));
    intent.set("DestOutputProfile", Object::Reference(icc_id));
    for key in ["Info", "OutputCondition", "OutputConditionIdentifier"] {
        intent.set(key, pdf_text("sRGB IEC61966-2.1"));
    }
    intent.set("RegistryName", pdf_text("http://www.color.org"));
    let intent_id = doc.add_object(Object::Dictionary(intent));
    let catalog = doc.get_dictionary_mut(root).map_err(lopdf_err)?;
    catalog.set("OutputIntents", Object::Array(vec![Object::Reference(intent_id)]));
    Ok(())
}

fn set_marked(doc: &mut Document, root: ObjectId) -> Result<()> {
    let id = sub_dictionary_id(doc, root, b"MarkInfo")?;
    doc.get_dictionary_mut(id).map_err(lopdf_err)?.set("Marked", Object::Boolean(true));
    Ok(())
}

fn add_structure_tree_root(doc: &mut Document, root: ObjectId) -> Result<()> {
    let present = {
        let catalog = doc.get_dictionary(root).map_err(lopdf_err)?;
        dict_get(doc, catalog, b"StructTreeRoot").and_then(|o| as_dict(doc, o)).is_some()
    };
    if !present {
        let mut d = Dictionary::new();
        d.set("Type", Object::Name(b"StructTreeRoot".to_vec()));
        let id = doc.add_object(Object::Dictionary(d));
        doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("StructTreeRoot", Object::Reference(id));
    }
    Ok(())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The XMP packet Mustang writes: Adobe PDF, PDF/A identification, Dublin Core, XMP basic, the
/// Factur-X schema and its PDF/A extension schema description.
fn build_xmp(input: &InputMetadata, now: &Now, profile: &Profile, filename: &str, version: Option<&str>) -> String {
    let date = now.xmp();
    let mut x = String::new();
    // As XmpBox serializes it for Mustang: the namespaces of the PDF/A schemas on rdf:RDF.
    x.push_str("<?xpacket begin=\"\u{FEFF}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n");
    x.push_str("   <rdf:RDF xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n");
    x.push_str("            xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n");
    x.push_str("            xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\"\n");
    x.push_str("            xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\"\n");
    x.push_str("            xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"\n");
    x.push_str("            xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n");
    x.push_str("      <rdf:Description rdf:about=\"\">\n");
    x.push_str(&format!("         <pdf:Producer>{}</pdf:Producer>\n", esc(TOOL)));
    if let Some(k) = &input.keywords {
        x.push_str(&format!("         <pdf:Keywords>{}</pdf:Keywords>\n", esc(k)));
    }
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description rdf:about=\"\">\n");
    x.push_str("         <pdfaid:conformance>U</pdfaid:conformance>\n         <pdfaid:part>3</pdfaid:part>\n");
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description rdf:about=\"\">\n");
    x.push_str("         <dc:format>application/pdf</dc:format>\n");
    x.push_str(&format!("         <dc:creator>\n            <rdf:Seq>\n               <rdf:li>{}</rdf:li>\n            </rdf:Seq>\n         </dc:creator>\n", esc(TOOL)));
    x.push_str(&format!("         <dc:date>\n            <rdf:Seq>\n               <rdf:li>{date}</rdf:li>\n            </rdf:Seq>\n         </dc:date>\n"));
    for (name, value) in [("title", &input.title), ("description", &input.subject)] {
        if let Some(v) = value {
            x.push_str(&format!(
                "         <dc:{name}>\n            <rdf:Alt>\n               <rdf:li xml:lang=\"x-default\">{}</rdf:li>\n            </rdf:Alt>\n         </dc:{name}>\n",
                esc(v)
            ));
        }
    }
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" rdf:about=\"\">\n");
    x.push_str(&format!("         <xmp:CreatorTool>{}</xmp:CreatorTool>\n", esc(TOOL)));
    x.push_str(&format!("         <xmp:CreateDate>{date}</xmp:CreateDate>\n"));
    x.push_str("      </rdf:Description>\n");
    x.push_str(&format!("      <rdf:Description xmlns:fx=\"{FACTURX_NS}\"\n                       rdf:about=\"\">\n"));
    x.push_str(&format!("         <fx:ConformanceLevel>{}</fx:ConformanceLevel>\n", profile.xmp_name));
    x.push_str("         <fx:DocumentType>INVOICE</fx:DocumentType>\n");
    x.push_str(&format!("         <fx:DocumentFileName>{filename}</fx:DocumentFileName>\n"));
    x.push_str(&format!("         <fx:Version>{}</fx:Version>\n", esc(version.unwrap_or("1.0"))));
    x.push_str("      </rdf:Description>\n");
    x.push_str("      <rdf:Description xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\" rdf:about=\"\">\n");
    x.push_str("         <pdfaExtension:schemas>\n            <rdf:Bag>\n               <rdf:li rdf:parseType=\"Resource\">\n");
    x.push_str("                  <pdfaSchema:schema>Factur-X PDFA Extension Schema</pdfaSchema:schema>\n");
    x.push_str(&format!("                  <pdfaSchema:namespaceURI>{FACTURX_NS}</pdfaSchema:namespaceURI>\n"));
    x.push_str("                  <pdfaSchema:prefix>fx</pdfaSchema:prefix>\n");
    x.push_str("                  <pdfaSchema:property>\n                     <rdf:Seq>\n");
    for (name, description) in [
        ("DocumentFileName", "name of the embedded XML invoice file"),
        ("DocumentType", "INVOICE"),
        ("Version", "The actual version of the ZUGFeRD XML schema"),
        ("ConformanceLevel", "The selected ZUGFeRD profile completeness"),
    ] {
        x.push_str(&format!(
            "                        <rdf:li rdf:parseType=\"Resource\">\n                           <pdfaProperty:name>{name}</pdfaProperty:name>\n                           <pdfaProperty:valueType>Text</pdfaProperty:valueType>\n                           <pdfaProperty:category>external</pdfaProperty:category>\n                           <pdfaProperty:description>{description}</pdfaProperty:description>\n                        </rdf:li>\n"
        ));
    }
    x.push_str("                     </rdf:Seq>\n                  </pdfaSchema:property>\n               </rdf:li>\n            </rdf:Bag>\n         </pdfaExtension:schemas>\n");
    x.push_str("      </rdf:Description>\n   </rdf:RDF>\n</x:xmpmeta>\n<?xpacket end=\"w\"?>\n");
    x
}

/// Mustang's `PDFAttachGenericFile`: a new file specification under `filename` in the embedded
/// files (replacing an entry of that name) and at the end of `/AF`.
fn attach_file(doc: &mut Document, root: ObjectId, filename: &str, rel: &str, xml: &[u8], now: &Now) -> Result<()> {
    let ef_id = embedded_file_stream(doc, xml, now);
    let mut ef = Dictionary::new();
    ef.set("F", Object::Reference(ef_id));
    ef.set("UF", Object::Reference(ef_id));
    let mut fs = Dictionary::new();
    fs.set("Type", Object::Name(b"Filespec".to_vec()));
    fs.set("F", pdf_text(filename));
    fs.set("AFRelationship", Object::Name(rel.as_bytes().to_vec()));
    fs.set("UF", pdf_text(filename));
    fs.set("Desc", pdf_text(XML_DESCRIPTION));
    fs.set("EF", Object::Dictionary(ef));
    let fs_id = doc.add_object(Object::Dictionary(fs));

    // The embedded-files tree: the root node's names, this one added, sorted.
    let names_id = sub_dictionary_id(doc, root, b"Names")?;
    let tree_id = sub_dictionary_id(doc, names_id, b"EmbeddedFiles")?;
    embedded_file_names(doc, doc.get_dictionary(tree_id).map_err(lopdf_err)?).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    // An invoice further down would stay in the PDF beside the new one, and readers could take it.
    let kids: Vec<ObjectId> = {
        let tree = doc.get_dictionary(tree_id).map_err(lopdf_err)?;
        dict_get(doc, tree, b"Kids").and_then(|o| as_array(doc, o)).into_iter().flatten().filter_map(|k| k.as_reference().ok()).collect()
    };
    let mut done = HashMap::new();
    for kid in kids {
        prune_tree(doc, kid, 1, &mut done)?;
    }
    let mut entries: Vec<(String, Object, Object)> = Vec::new();
    if let Ok(tree) = doc.get_dictionary(tree_id)
        && let Some(arr) = dict_get(doc, tree, b"Names").and_then(|o| as_array(doc, o))
    {
        for pair in arr.chunks(2) {
            if let [k, v] = pair
                && let Some(text) = key_text(doc_resolve(doc, k))
            {
                entries.retain(|(t, _, _)| *t != text);
                entries.push((text, k.clone(), v.clone()));
            }
        }
    }
    entries.retain(|(t, _, _)| t != filename);
    entries.push((filename.to_string(), pdf_text(filename), Object::Reference(fs_id)));
    // Java's String order: by UTF-16 code unit.
    entries.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
    let names: Vec<Object> = entries.into_iter().flat_map(|(_, k, v)| [k, v]).collect();
    let tree = doc.get_dictionary_mut(tree_id).map_err(lopdf_err)?;
    tree.set("Names", Object::Array(names));
    tree.remove(b"Limits");

    // /AF
    let af = doc.get_dictionary(root).map_err(lopdf_err)?.get(b"AF").ok().cloned();
    match af {
        None => {
            doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("AF", Object::Array(vec![Object::Reference(fs_id)]));
        }
        Some(Object::Array(mut a)) => {
            a.push(Object::Reference(fs_id));
            doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("AF", Object::Array(a));
        }
        Some(Object::Reference(id)) if matches!(doc.get_object(id), Ok(Object::Array(_))) => {
            if let Ok(Object::Array(a)) = doc.get_object_mut(id) {
                a.push(Object::Reference(fs_id));
            }
        }
        Some(_) => return Err(FaktError::Io(std::io::Error::other("Unexpected object type for PDFDocument/Catalog/COSDictionary/Item(AF)"))),
    }
    Ok(())
}

fn doc_resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    helger_kaltblut::pdf::resolve(doc, o)
}

fn is_facturx_filename(name: &str) -> bool {
    matches!(name.to_lowercase().as_str(), "factur-x.xml" | "zugferd-invoice.xml" | "xrechnung.xml")
}

fn first_non_blank(values: &[Option<String>]) -> String {
    values.iter().flatten().find(|v| !v.trim().is_empty()).cloned().unwrap_or_default()
}

fn is_facturx_spec(doc: &Document, spec: &Dictionary) -> bool {
    is_facturx_filename(&first_non_blank(&[get_string(doc, spec, b"F"), get_string(doc, spec, b"UF")]))
}

/// `FacturxPdfInspectionSupport.normalizeAssociatedFacturxFiles`: `/AF` keeps its other entries
/// and only the current Factur-X file specification.
/// `FacturxPdfInspectionSupport.normalizeAssociatedFacturxFiles` on a file: rewrites `pdf` with
/// its invoice XML listed in /AF, with the relationship its profile needs.
pub fn normalize_associated_facturx_files(pdf: &std::path::Path) -> Result<()> {
    let normalize = || {
        let mut doc = load(&std::fs::read(pdf)?)?;
        let root = catalog_id(&doc)?;
        normalize_associated_files(&mut doc, root)?;
        save(&mut doc)
    };
    let bytes = normalize().map_err(|e| facturx!(NORMALIZE_ATTACHMENTS, "{}", e))?;
    std::fs::write(pdf, bytes).map_err(|e| facturx!(REPLACE_PDF, "{}", e))
}

fn normalize_associated_files(doc: &mut Document, root: ObjectId) -> Result<()> {
    let (existing, current) = {
        let catalog = doc.get_dictionary(root).map_err(lopdf_err)?;
        let existing = dict_get(doc, catalog, b"AF").and_then(|o| as_array(doc, o)).cloned();
        let mut current: Option<Object> = None;
        for item in existing.iter().flatten() {
            if let Some(spec) = as_dict(doc, item)
                && is_facturx_spec(doc, spec)
                && dict_get(doc, spec, b"AFRelationship").is_some()
            {
                current = Some(item.clone());
            }
        }
        (existing, current)
    };
    let current: Vec<Object> = match current {
        Some(c) => vec![c],
        None => {
            // From the embedded-files tree, with the relationship the XMP's profile needs.
            let xmp = pdf_xmp_lower(doc);
            let rel = match identity::profile_key_from_guideline(&xmp_conformance_level(&xmp)) {
                "minimum" | "basicwl" => "Data",
                _ => "Alternative",
            };
            let mut found: Vec<Object> = Vec::new();
            if let Ok(catalog) = doc.get_dictionary(root)
                && let Some(names) = dict_get(doc, catalog, b"Names").and_then(|o| as_dict(doc, o))
                && let Some(tree) = dict_get(doc, names, b"EmbeddedFiles").and_then(|o| as_dict(doc, o))
            {
                collect_tree_specs(doc, tree, &mut found);
            }
            if found.is_empty() {
                return Ok(());
            }
            for o in &found {
                if let Object::Reference(id) = o
                    && let Ok(d) = doc.get_dictionary_mut(*id)
                {
                    d.set("AFRelationship", Object::Name(rel.as_bytes().to_vec()));
                }
            }
            found
        }
    };
    let mut normalized: Vec<Object> = Vec::new();
    for item in existing.into_iter().flatten() {
        let keep = as_dict(doc, &item).is_none_or(|spec| !is_facturx_spec(doc, spec));
        if keep {
            normalized.push(item);
        }
    }
    normalized.extend(current);
    doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("AF", Object::Array(normalized));
    Ok(())
}

fn collect_tree_specs(doc: &Document, root: &Dictionary, out: &mut Vec<Object>) {
    for (key, value) in name_tree_nodes(doc, root).into_iter().flat_map(|node| name_tree_node(doc, node).0) {
        if let Some(spec) = as_dict(doc, value) {
            let name = first_non_blank(&[helger_kaltblut::pdf::file_spec_filename(doc, spec), get_string(doc, spec, b"UF"), Some(key)]);
            if is_facturx_filename(&name) {
                out.push(value.clone());
            }
        }
    }
}

fn pdf_xmp_lower(doc: &Document) -> String {
    catalog_xmp(doc).ok().flatten().map(|s| s.to_lowercase()).unwrap_or_default()
}

fn xmp_conformance_level(xmp: &str) -> String {
    crate::pdf::xmp_conformance_level(xmp)
}

/// `stripContainerMetadata`: the PDF without its XMP and output intents, its Factur-X attachment
/// references and an empty form.
fn strip_container_metadata(pdf_bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc = load(pdf_bytes)?;
    let root = catalog_id(&doc)?;
    {
        let catalog = doc.get_dictionary_mut(root).map_err(lopdf_err)?;
        catalog.remove(b"Metadata");
        catalog.remove(b"OutputIntents");
    }
    crate::pdf_repair::sanitize_pdf_for_reembedding(&mut doc)?;
    save(&mut doc)
}

pub(crate) fn remove_facturx_attachment_references(doc: &mut Document, root: ObjectId) -> Result<()> {
    let af = {
        let catalog = doc.get_dictionary(root).map_err(lopdf_err)?;
        dict_get(doc, catalog, b"AF").and_then(|o| as_array(doc, o)).cloned()
    };
    if let Some(items) = af {
        let retained: Vec<Object> = items.iter().filter(|i| as_dict(doc, i).is_none_or(|s| !is_facturx_spec(doc, s))).cloned().collect();
        if retained.len() != items.len() {
            let catalog = doc.get_dictionary_mut(root).map_err(lopdf_err)?;
            if retained.is_empty() {
                catalog.remove(b"AF");
            } else {
                catalog.set("AF", Object::Array(retained));
            }
        }
    }
    let names_id = match doc.get_dictionary(root).map_err(lopdf_err)?.get(b"Names") {
        Ok(Object::Reference(id)) => Some(*id),
        Ok(Object::Dictionary(_)) => Some(sub_dictionary_id(doc, root, b"Names")?),
        _ => None,
    };
    let Some(names_id) = names_id else { return Ok(()) };
    let has_tree = doc.get_dictionary(names_id).is_ok_and(|n| n.get(b"EmbeddedFiles").is_ok());
    if !has_tree {
        return Ok(());
    }
    let tree_id = sub_dictionary_id(doc, names_id, b"EmbeddedFiles")?;
    if !prune_tree(doc, tree_id, 0, &mut HashMap::new())? {
        doc.get_dictionary_mut(names_id).map_err(lopdf_err)?.remove(b"EmbeddedFiles");
    }
    Ok(())
}

/// Removes the Factur-X entries of a names node and its kids; false when nothing is left.
fn prune_tree(doc: &mut Document, node_id: ObjectId, depth: usize, done: &mut HashMap<ObjectId, bool>) -> Result<bool> {
    if depth > 32 {
        return Ok(true);
    }
    // One that is the kid of many is pruned once, and one that is its own kid stays.
    if let Some(is_left) = done.insert(node_id, true) {
        done.insert(node_id, is_left);
        return Ok(is_left);
    }
    let (names, kids) = {
        let node = doc.get_dictionary(node_id).map_err(lopdf_err)?;
        (
            dict_get(doc, node, b"Names").and_then(|o| as_array(doc, o)).cloned(),
            dict_get(doc, node, b"Kids").and_then(|o| as_array(doc, o)).cloned(),
        )
    };
    embedded_file_names(doc, doc.get_dictionary(node_id).map_err(lopdf_err)?).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
    let mut kept_names: Vec<Object> = Vec::new();
    if let Some(arr) = &names {
        for pair in arr.chunks(2) {
            if let [k, v] = pair {
                let key = key_text(doc_resolve(doc, k)).unwrap_or_default();
                let facturx = as_dict(doc, v)
                    .map(|spec| {
                        is_facturx_filename(&first_non_blank(&[
                            helger_kaltblut::pdf::file_spec_filename(doc, spec),
                            get_string(doc, spec, b"UF"),
                            Some(key.clone()),
                        ]))
                    })
                    .unwrap_or(false);
                if !facturx {
                    kept_names.push(k.clone());
                    kept_names.push(v.clone());
                }
            }
        }
    }
    let mut kept_kids: Vec<Object> = Vec::new();
    for kid in kids.iter().flatten() {
        if let Object::Reference(id) = kid {
            if prune_tree(doc, *id, depth + 1, done)? {
                kept_kids.push(kid.clone());
            }
        } else {
            kept_kids.push(kid.clone());
        }
    }
    let node = doc.get_dictionary_mut(node_id).map_err(lopdf_err)?;
    if names.is_some() {
        if kept_names.is_empty() {
            node.remove(b"Names");
        } else {
            node.set("Names", Object::Array(kept_names.clone()));
        }
    }
    if kids.is_some() {
        if kept_kids.is_empty() {
            node.remove(b"Kids");
        } else {
            node.set("Kids", Object::Array(kept_kids.clone()));
        }
    }
    let is_left = !kept_names.is_empty() || !kept_kids.is_empty();
    done.insert(node_id, is_left);
    Ok(is_left)
}

pub(crate) fn remove_empty_acro_form(doc: &mut Document, root: ObjectId) -> Result<()> {
    let remove = {
        let catalog = doc.get_dictionary(root).map_err(lopdf_err)?;
        match dict_get(doc, catalog, b"AcroForm").and_then(|o| as_dict(doc, o)) {
            None => false,
            Some(form) => {
                let empty = dict_get(doc, form, b"Fields").and_then(|o| as_array(doc, o)).is_some_and(|a| a.is_empty());
                empty && !has_widget_annotations(doc) && !has_digital_signature(doc)
            }
        }
    };
    if remove {
        doc.get_dictionary_mut(root).map_err(lopdf_err)?.remove(b"AcroForm");
    }
    Ok(())
}

fn has_widget_annotations(doc: &Document) -> bool {
    doc.get_pages().values().any(|&p| {
        doc.get_dictionary(p).ok().and_then(|d| dict_get(doc, d, b"Annots")).and_then(|o| as_array(doc, o)).is_some_and(|a| {
            a.iter().any(|x| as_dict(doc, x).and_then(|d| dict_get(doc, d, b"Subtype")).and_then(|o| o.as_name().ok()) == Some(b"Widget"))
        })
    })
}

/// `replaceEmbeddedFacturxXml`: the PDF with the XML of each Factur-X file specification in
/// `/AF` and the embedded files replaced, and nothing else changed.
fn replace_embedded_xml(pdf_bytes: &[u8], xml: &[u8], export_failure: &FaktError) -> Result<Vec<u8>> {
    let run = || -> Result<Vec<u8>> {
        let mut doc = load(pdf_bytes)?;
        let root = catalog_id(&doc)?;
        let now = Now::get();
        let mut specs: Vec<ObjectId> = Vec::new();
        let mut direct_af: Vec<usize> = Vec::new();
        {
            let catalog = doc.get_dictionary(root).map_err(lopdf_err)?;
            if let Some(af) = dict_get(&doc, catalog, b"AF").and_then(|o| as_array(&doc, o)) {
                for (i, item) in af.iter().enumerate() {
                    match item {
                        Object::Reference(id) => {
                            if let Ok(spec) = doc.get_dictionary(*id)
                                && is_facturx_spec(&doc, spec)
                                && !specs.contains(id)
                            {
                                specs.push(*id);
                            }
                        }
                        Object::Dictionary(spec) if is_facturx_spec(&doc, spec) => direct_af.push(i),
                        _ => {}
                    }
                }
            }
            if let Some(names) = dict_get(&doc, catalog, b"Names").and_then(|o| as_dict(&doc, o))
                && let Some(tree) = dict_get(&doc, names, b"EmbeddedFiles").and_then(|o| as_dict(&doc, o))
            {
                for node in name_tree_nodes(&doc, tree) {
                    embedded_file_names(&doc, node).map_err(|e| FaktError::Io(std::io::Error::other(e)))?;
                }
                collect_tree_spec_ids(&doc, tree, &mut specs);
            }
        }
        if specs.is_empty() && direct_af.is_empty() {
            return Err(facturx!(NO_ATTACHMENT, "No replaceable Factur-X XML attachment was found in the PDF."));
        }
        let rel = relationship(xml);
        let ef_id = embedded_file_stream(&mut doc, xml, &now);
        let fix = |doc: &Document, spec: &mut Dictionary| {
            let filename = first_non_blank(&[
                helger_kaltblut::pdf::file_spec_filename(doc, spec),
                get_string(doc, spec, b"UF"),
                get_string(doc, spec, b"F"),
                Some("factur-x.xml".into()),
            ]);
            if get_string(doc, spec, b"F").is_none_or(|v| v.trim().is_empty()) {
                spec.set("F", pdf_text(&filename));
            }
            if get_string(doc, spec, b"UF").is_none_or(|v| v.trim().is_empty()) {
                spec.set("UF", pdf_text(&filename));
            }
            spec.set("AFRelationship", Object::Name(rel.as_bytes().to_vec()));
            let mut ef = Dictionary::new();
            ef.set("F", Object::Reference(ef_id));
            ef.set("UF", Object::Reference(ef_id));
            spec.set("EF", Object::Dictionary(ef));
        };
        for id in specs {
            let mut spec = doc.get_dictionary(id).map_err(lopdf_err)?.clone();
            fix(&doc, &mut spec);
            *doc.get_dictionary_mut(id).map_err(lopdf_err)? = spec;
        }
        if !direct_af.is_empty() {
            let af_obj = doc.get_dictionary(root).map_err(lopdf_err)?.get(b"AF").ok().cloned();
            if let Some(Object::Array(mut a)) = af_obj {
                for i in direct_af {
                    if let Object::Dictionary(spec) = &mut a[i] {
                        let mut s = spec.clone();
                        fix(&doc, &mut s);
                        *spec = s;
                    }
                }
                doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("AF", Object::Array(a));
            }
        }
        save(&mut doc)
    };
    run().map_err(|e| match e {
        FaktError::Facturx(_) => e,
        other => facturx!(REEXPORT,
            "Mustang re-export failed ({}), and direct XML attachment replacement also failed: {}",
            message_of(export_failure),
            message_of(&other)
        ),
    })
}

fn collect_tree_spec_ids(doc: &Document, root: &Dictionary, out: &mut Vec<ObjectId>) {
    for arr in name_tree_nodes(doc, root).into_iter().filter_map(|node| dict_get(doc, node, b"Names").and_then(|o| as_array(doc, o))) {
        for pair in arr.chunks(2) {
            if let [k, Object::Reference(id)] = pair {
                let key = key_text(doc_resolve(doc, k));
                if let Ok(spec) = doc.get_dictionary(*id) {
                    let name = first_non_blank(&[helger_kaltblut::pdf::file_spec_filename(doc, spec), get_string(doc, spec, b"UF"), key]);
                    if is_facturx_filename(&name) && !out.contains(id) {
                        out.push(*id);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Time

/// The current time in UTC, as XMP and PDF dates.
struct Now {
    y: i64,
    mo: u32,
    d: u32,
    h: u32,
    mi: u32,
    s: u32,
}

impl Now {
    fn get() -> Now {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        // Howard Hinnant's civil_from_days.
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let mo = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = yoe + era * 400 + i64::from(mo <= 2);
        Now { y, mo, d, h: (rem / 3600) as u32, mi: (rem % 3600 / 60) as u32, s: (rem % 60) as u32 }
    }

    fn xmp(&self) -> String {
        format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}+00:00", self.y, self.mo, self.d, self.h, self.mi, self.s)
    }

    fn pdf(&self) -> String {
        format!("D:{:04}{:02}{:02}{:02}{:02}{:02}+00'00'", self.y, self.mo, self.d, self.h, self.mi, self.s)
    }
}

/// The page limit applies to the PDF a save writes as to the one it reads.
pub const _PAGE_LIMIT: usize = MAX_PDF_PAGES;
const _: usize = MAX_XML_BYTES;

// ---------------------------------------------------------------------------------------------
// Digitally signed PDFs: `FacturxPdfSupport.hasDigitalSignature` and the unsigned test copy of
// `FacturxPdfContainerSupport.saveUnsignedFacturxCopy`.

/// `FacturxPdfContainerSupport.isEligibleSignedRecovery`: at least one recognised PDF signature
/// failure, and otherwise only failed Schematron assertions.
pub fn is_eligible_signed_recovery(report: &ValidationReport) -> bool {
    let mut signature_failure = false;
    for issue in report.issues().iter().filter(|i| i.blocking()) {
        if issue.layer == ValidationLayer::Kaltblut && signature_rule_code(&issue.code, &issue.location) {
            signature_failure = true;
        } else if !is_schematron_finding(issue) {
            return false;
        }
    }
    signature_failure
}

/// Whether the PDF has a signature field, a signature annotation or signature permissions.
pub fn has_pdf_digital_signature(pdf: &Path) -> Result<bool> {
    let inspect = || -> std::result::Result<bool, String> {
        let bytes = std::fs::read(pdf).map_err(|e| e.to_string())?;
        let doc = Document::load_mem(&bytes).map_err(|e| e.to_string())?;
        Ok(has_digital_signature(&doc))
    };
    inspect().map_err(|m| facturx!(INSPECT_SIGNATURES, "Could not inspect PDF signatures: {}", m))
}

/// Whether somebody signed it: a signature is there, and not only a place for one.
pub fn is_signed(pdf: &[u8]) -> Result<bool> {
    let doc = load(pdf).map_err(|e| facturx!(INSPECT_SIGNATURES, "{}", e))?;
    let has_value = |o: &Object| !matches!(resolve(&doc, o), Object::Null);
    let is_filled = |id: &Option<ObjectId>| id.and_then(|id| doc.get_dictionary(id).ok()).and_then(|f| f.get(b"V").ok()).is_some_and(has_value);
    let perms = catalog_dict(&doc).and_then(|c| dict_get(&doc, c, b"Perms")).and_then(|o| as_dict(&doc, o));
    Ok(signature_fields(&doc).iter().any(is_filled) || perms.is_some_and(|p| p.get(b"DocMDP").is_ok_and(has_value)))
}

fn catalog_dict(doc: &Document) -> Option<&Dictionary> {
    doc.catalog().ok()
}

fn is_name(doc: &Document, o: Option<&Object>, expected: &[u8]) -> bool {
    let resolved = match o {
        Some(Object::Reference(id)) => doc.get_object(*id).ok(),
        other => other,
    };
    matches!(resolved, Some(Object::Name(n)) if n == expected)
}

/// `isSignatureField`: `/FT /Sig`, or a value whose `/Type` is `/Sig` (no inheritance).
fn is_signature_field(doc: &Document, field: &Dictionary) -> bool {
    if is_name(doc, dict_get(doc, field, b"FT"), b"Sig") {
        return true;
    }
    dict_get(doc, field, b"V").and_then(|o| as_dict(doc, o)).is_some_and(|v| is_name(doc, dict_get(doc, v, b"Type"), b"Sig"))
}

/// `collectSignatureFields`: the signature fields of an AcroForm field tree, by the identity of
/// their objects (`Some(id)` for an indirect field, `None` for a direct one).
fn collect_signature_fields(doc: &Document, base: &Object, out: &mut Vec<Option<ObjectId>>, visited: &mut Vec<*const Dictionary>) {
    let resolved = match base {
        Object::Reference(id) => match doc.get_object(*id) {
            Ok(o) => o,
            Err(_) => return,
        },
        o => o,
    };
    if let Object::Array(items) = resolved {
        for item in items {
            collect_signature_fields(doc, item, out, visited);
        }
        return;
    }
    let Object::Dictionary(field) = resolved else { return };
    let key = field as *const Dictionary;
    if visited.contains(&key) {
        return;
    }
    visited.push(key);
    if is_signature_field(doc, field) {
        out.push(match base {
            Object::Reference(id) => Some(*id),
            _ => None,
        });
        return;
    }
    if let Some(Object::Array(kids)) = field.get(b"Kids").ok().map(|k| resolve(doc, k)) {
        for kid in kids {
            collect_signature_fields(doc, kid, out, visited);
        }
    }
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(id) => doc.get_object(*id).unwrap_or(&Object::Null),
        other => other,
    }
}

fn signature_fields(doc: &Document) -> Vec<Option<ObjectId>> {
    let mut out = Vec::new();
    if let Some(form) = catalog_dict(doc).and_then(|c| dict_get(doc, c, b"AcroForm")).and_then(|o| as_dict(doc, o)) {
        if let Ok(fields) = form.get(b"Fields") {
            collect_signature_fields(doc, fields, &mut out, &mut Vec::new());
        }
    }
    out
}

/// `FacturxPdfSupport.hasDigitalSignature`.
pub(crate) fn has_digital_signature(doc: &Document) -> bool {
    if !signature_fields(doc).is_empty() {
        return true;
    }
    for &page in doc.get_pages().values() {
        let annots = doc.get_dictionary(page).ok().and_then(|d| dict_get(doc, d, b"Annots")).and_then(|o| as_array(doc, o));
        if annots.is_some_and(|a| a.iter().any(|x| as_dict(doc, x).is_some_and(|d| is_signature_field(doc, d)))) {
            return true;
        }
    }
    let Some(perms) = catalog_dict(doc).and_then(|c| dict_get(doc, c, b"Perms")).and_then(|o| as_dict(doc, o)) else {
        return false;
    };
    [&b"DocMDP"[..], b"UR", b"UR3"].iter().any(|k| dict_get(doc, perms, k).is_some_and(|o| !matches!(resolve(doc, o), Object::Null)))
}

/// `containsSignatureField`: the field or one of its descendants is a signature field.
fn contains_signature_field(doc: &Document, field: &Dictionary, visited: &mut Vec<*const Dictionary>) -> bool {
    let key = field as *const Dictionary;
    if visited.contains(&key) {
        return false;
    }
    visited.push(key);
    if is_signature_field(doc, field) {
        return true;
    }
    match field.get(b"Kids").ok().map(|k| resolve(doc, k)) {
        Some(Object::Array(kids)) => kids.iter().any(|k| as_dict(doc, k).is_some_and(|d| contains_signature_field(doc, d, visited))),
        _ => false,
    }
}

/// `isSignatureWidget`.
fn is_signature_widget(doc: &Document, annotation: &Dictionary) -> bool {
    if is_signature_field(doc, annotation) {
        return true;
    }
    dict_get(doc, annotation, b"Parent")
        .and_then(|o| as_dict(doc, o))
        .is_some_and(|parent| contains_signature_field(doc, parent, &mut Vec::new()))
}

/// `stripSignatureAnnotations`: the signature widgets taken off every page.
fn strip_signature_annotations(doc: &mut Document) {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page in pages {
        let Some(annots) = doc.get_dictionary(page).ok().and_then(|d| dict_get(doc, d, b"Annots")).and_then(|o| as_array(doc, o)) else {
            continue;
        };
        let retained: Vec<Object> =
            annots.iter().filter(|item| as_dict(doc, item).is_none_or(|a| !is_signature_widget(doc, a))).cloned().collect();
        if let Ok(dict) = doc.get_dictionary_mut(page) {
            if retained.is_empty() {
                dict.remove(b"Annots");
            } else {
                dict.set("Annots", Object::Array(retained));
            }
        }
    }
}

/// `filterSignatureFields`: the field tree without its signature fields, and without the
/// parents that held only signature fields.
fn filter_signature_fields(doc: &mut Document, fields: Vec<Object>, visited: &mut Vec<ObjectId>) -> Vec<Object> {
    let mut retained = Vec::new();
    for item in fields {
        let id = item.as_reference().ok();
        if let Some(id) = id {
            if visited.contains(&id) {
                continue;
            }
            visited.push(id);
        }
        let Some(mut field) = as_dict(doc, &item).cloned() else { continue };
        if is_signature_field(doc, &field) {
            continue;
        }
        if let Some(kids) = field.get(b"Kids").ok().map(|k| resolve(doc, k)).and_then(|k| k.as_array().ok()).cloned() {
            let filtered = filter_signature_fields(doc, kids, visited);
            if filtered.is_empty() {
                let absent = |key: &[u8]| dict_get(doc, &field, key).is_none_or(|o| matches!(resolve(doc, o), Object::Null));
                if absent(b"FT") && absent(b"V") {
                    continue;
                }
                field.remove(b"Kids");
            } else {
                field.set("Kids", Object::Array(filtered));
            }
        }
        match id {
            Some(id) => {
                doc.objects.insert(id, Object::Dictionary(field));
                retained.push(Object::Reference(id));
            }
            None => retained.push(Object::Dictionary(field)),
        }
    }
    retained
}

/// `stripPdfSignatures`: the PDF without its signature fields, widgets and permissions.
pub(crate) fn strip_pdf_signatures(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc = load(bytes)?;
    let root = catalog_id(&doc)?;
    let signatures = signature_fields(&doc);
    // Widgets first, while the parent/kids graph is intact: a widget can inherit /FT and /V.
    strip_signature_annotations(&mut doc);
    let form_ref = doc.get_dictionary(root).ok().and_then(|c| c.get(b"AcroForm").ok()).cloned();
    let form_id = match form_ref {
        Some(Object::Reference(id)) if doc.get_dictionary(id).is_ok() => Some(id),
        _ => None,
    };
    let form = match &form_ref {
        Some(o) => as_dict(&doc, o).cloned(),
        None => None,
    };
    if let (Some(mut form), false) = (form, signatures.is_empty()) {
        let fields = form.get(b"Fields").ok().map(|f| resolve(&doc, f)).and_then(|f| f.as_array().ok()).cloned();
        let fields = fields.map(|f| filter_signature_fields(&mut doc, f, &mut Vec::new()));
        match fields {
            Some(fields) if !fields.is_empty() => {
                form.set("Fields", Object::Array(fields));
                form.remove(b"SigFlags");
                let co = form.get(b"CO").ok().map(|c| resolve(&doc, c)).and_then(|c| c.as_array().ok()).cloned();
                if let Some(co) = co {
                    let kept: Vec<Object> = co
                        .into_iter()
                        .filter(|o| !(o.as_reference().is_ok_and(|id| signatures.contains(&Some(id)))))
                        .collect();
                    if kept.is_empty() {
                        form.remove(b"CO");
                    } else {
                        form.set("CO", Object::Array(kept));
                    }
                }
                match form_id {
                    Some(id) => {
                        doc.objects.insert(id, Object::Dictionary(form));
                    }
                    None => doc.get_dictionary_mut(root).map_err(lopdf_err)?.set("AcroForm", Object::Dictionary(form)),
                }
            }
            _ => {
                doc.get_dictionary_mut(root).map_err(lopdf_err)?.remove(b"AcroForm");
            }
        }
    }
    let has_perms = doc.get_dictionary(root).ok().and_then(|c| dict_get(&doc, c, b"Perms")).and_then(|o| as_dict(&doc, o)).is_some();
    if has_perms {
        doc.get_dictionary_mut(root).map_err(lopdf_err)?.remove(b"Perms");
    }
    let out = save(&mut doc)?;
    if has_digital_signature(&load(&out)?) {
        return Err(facturx!(REMOVE_SIGNATURES, "Could not remove all PDF signature fields from the unsigned Factur-X test copy."));
    }
    Ok(out)
}

/// `Path.toAbsolutePath().normalize()`: `.` and `..` resolved by name.
pub fn normalize_path(path: &Path) -> PathBuf {
    let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let mut out = PathBuf::new();
    for c in abs.components() {
        match c {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                if !out.pop() {
                    out.push(c);
                }
            }
            other => out.push(other),
        }
    }
    out
}

fn same_path(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(_), Ok(_)) => match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(x), Ok(y)) => x == y,
            _ => false,
        },
        _ => false,
    }
}

fn temp_in(parent: &Path, prefix: &str, target: &Path) -> Result<PathBuf> {
    for attempt in 0u32..100 {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let path = parent.join(format!("{prefix}{}-{nanos}-{attempt}.pdf", std::process::id()));
        match create_like(target, &path) {
            Ok(_) => return Ok(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(FaktError::Io(std::io::Error::other("could not create a temporary file")))
}

/// `FacturxService.saveUnsignedFacturxCopy`: a separate, unsigned Factur-X PDF at `output_pdf`
/// with `edited_xml`, for tests or diagnostics. The signed source is never changed. An option
/// that allows any invalid XML is narrowed to failed Schematron assertions.
pub fn save_unsigned_facturx_copy(source_pdf: &Path, edited_xml: &[u8], output_pdf: &Path, options: SaveOptions) -> Result<SaveResult> {
    let source = normalize_path(source_pdf);
    let target = normalize_path(output_pdf);
    if !crate::document::has_extension(&source, ".pdf") {
        return Err(facturx!(RECOVERY_SOURCE, "Unsigned test-copy recovery requires a Factur-X PDF source."));
    }
    pdf::read_source(&source).map_err(|e| match e {
        FaktError::Io(io) => facturx!(READ_SIGNED, "Could not read the signed PDF: {}", io),
        other => other,
    })?;
    if pdf::detect_hybrid_identity(&source).standard != crate::identity::HybridStandard::FacturX {
        return Err(facturx!(RECOVERY_FORMAT, "Unsigned test-copy recovery is available only for a Factur-X hybrid PDF."));
    }
    if same_path(&source, &target) {
        return Err(facturx!(RECOVERY_TARGET, "Unsigned test-copy recovery writes a separate PDF and cannot overwrite the signed source."));
    }
    let mut temps: Vec<PathBuf> = Vec::new();
    let result = (|| -> Result<SaveResult> {
        let original = pdf::read_source(&source)?;
        if !has_digital_signature(&load(&original).map_err(|e| facturx!(INSPECT_SIGNATURES, "Could not inspect PDF signatures: {}", message_of(&e)))?) {
            return Err(facturx!(RECOVERY_UNSIGNED, "Unsigned test-copy recovery is available only for a digitally signed Factur-X PDF."));
        }
        let parent = target.parent().ok_or_else(|| facturx!(NO_PARENT, "The selected output path has no parent directory."))?;
        std::fs::create_dir_all(parent)?;
        let effective = if options.allow_invalid_xml { SaveOptions::ALLOW_INVALID_SCHEMATRON } else { options };
        let staged = temp_in(parent, ".facturx-invalid-source-", &target)?;
        temps.push(staged.clone());
        let unsigned = temp_in(parent, ".facturx-invalid-unsigned-", &target)?;
        temps.push(unsigned.clone());
        std::fs::write(&unsigned, strip_pdf_signatures(&original)?)?;
        crate::atomic::replace(&unsigned, &staged)?;
        let staged_result = overwrite_pdf(&staged, edited_xml, effective)?;
        crate::atomic::replace(&staged, &target)?;
        Ok(SaveResult { output_path: target.clone(), report: staged_result.report })
    })();
    for t in temps {
        let _ = std::fs::remove_file(t);
    }
    result.map_err(|e| match e {
        FaktError::Facturx(_) | FaktError::SignedPdfSave { .. } => e,
        other => facturx!(SAVE_UNSIGNED, "Could not save unsigned Factur-X test copy: {}", message_of(&other)),
    })
}
