//! Digitally signed PDFs: `FacturxPdfSupport.hasDigitalSignature` and the unsigned test copy of
//! `FacturxPdfContainerSupport.saveUnsignedFacturxCopy`.

use super::*;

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
    dict_get(doc, annotation, b"Parent").and_then(|o| as_dict(doc, o)).is_some_and(|parent| contains_signature_field(doc, parent, &mut Vec::new()))
}

/// `stripSignatureAnnotations`: the signature widgets taken off every page.
fn strip_signature_annotations(doc: &mut Document) {
    let pages: Vec<ObjectId> = doc.get_pages().values().copied().collect();
    for page in pages {
        let Some(annots) = doc.get_dictionary(page).ok().and_then(|d| dict_get(doc, d, b"Annots")).and_then(|o| as_array(doc, o)) else {
            continue;
        };
        let retained: Vec<Object> = annots.iter().filter(|item| as_dict(doc, item).is_none_or(|a| !is_signature_widget(doc, a))).cloned().collect();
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
                    let kept: Vec<Object> = co.into_iter().filter(|o| !(o.as_reference().is_ok_and(|id| signatures.contains(&Some(id))))).collect();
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
        let (staged, _) = crate::atomic::temporary_beside(&target, ".facturx-invalid-source-", ".pdf")?;
        temps.push(staged.clone());
        let (unsigned, _) = crate::atomic::temporary_beside(&target, ".facturx-invalid-unsigned-", ".pdf")?;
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
