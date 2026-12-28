//! Saving edited invoice XML back into a hybrid PDF: `FacturxPdfContainerSupport.overwritePdf` of
//! the Java core, with the PDF written as Mustang's `ZUGFeRDExporterFromA3` writes it (the XML as
//! `factur-x.xml`, new XMP metadata, an sRGB output intent) and the `/AF` array normalised.

mod metadata;
mod signatures;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use helger_kaltblut::pdf::{as_array, as_dict, dict_get, embedded_file_names, get_string, name_tree_node, name_tree_nodes, text_string};
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, StringFormat};

use crate::identity;
use crate::pdf;
use crate::report::{ValidationLayer, ValidationReport};
use crate::validate::{self, ValidationProfile};
use crate::xml::XmlDocument;
use crate::{FaktError, Result};
use metadata::*;
pub use signatures::*;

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
        let failure = facturx!(EMBEDDED_MISSING, "Mustang re-export produced a PDF without readable embedded Factur-X XML. {}", validation_details(&post));
        std::fs::write(&staged, replace_embedded_xml(&original, edited_xml, &failure)?)?;
        post = pdf::validate_pdf(&staged, ValidationProfile::Default, "", None, None);
    } else if exported && post.issues().iter().any(is_repairable_container_finding) {
        std::fs::write(&staged, export(&strip_container_metadata(&original)?, edited_xml)?)?;
        post = pdf::validate_pdf(&staged, ValidationProfile::Default, "", None, None);
    }
    if has_unconditional_pdf_blockers(&post) || !can_proceed(&post, options) {
        let failure = facturx!(PDF_VALIDATION, "Cannot save: re-embedded PDF is not valid. {} {}", post.summary(), validation_details(&post));
        if can_proceed(&xml_report, SaveOptions::ALLOW_INVALID_SCHEMATRON) && has_pdf_digital_signature(source)? && is_eligible_signed_recovery(&post) {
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
    new_temp(source)
}

const SAVE_TEMP: &str = ".facturx-save-";
/// Whether a file name is one of [`create_save_temp_pdf`].
pub fn is_save_temp(name: &str) -> bool {
    name.starts_with(SAVE_TEMP)
}

fn new_temp(source: &Path) -> Result<PathBuf> {
    Ok(crate::atomic::temporary_beside(source, SAVE_TEMP, ".pdf")?.0)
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
            && (i.layer == ValidationLayer::Kaltblut || matches!(i.code.as_str(), "PDF-XML" | "XML-MALFORMED" | "XML-LIMIT") || i.code.starts_with("VERAPDF-"))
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
    doc.trailer.get(b"Root").and_then(Object::as_reference).map_err(|e| FaktError::Io(std::io::Error::other(e.to_string())))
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
        return Err(facturx!(
            BUILD_PDF,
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
        (dict_get(doc, node, b"Names").and_then(|o| as_array(doc, o)).cloned(), dict_get(doc, node, b"Kids").and_then(|o| as_array(doc, o)).cloned())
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
        doc.get_dictionary(p)
            .ok()
            .and_then(|d| dict_get(doc, d, b"Annots"))
            .and_then(|o| as_array(doc, o))
            .is_some_and(|a| a.iter().any(|x| as_dict(doc, x).and_then(|d| dict_get(doc, d, b"Subtype")).and_then(|o| o.as_name().ok()) == Some(b"Widget")))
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
        other => facturx!(
            REEXPORT,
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
