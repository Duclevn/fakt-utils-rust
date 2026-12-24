//! The Fakt-utils desktop app: a Tauri window over `fakt-core`.
//!
//! The window is plain HTML, CSS and JavaScript in `ui/`; every action calls one of the commands
//! below, which run the same code as the `fakt-utils` command line.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};

use fakt_core::document::{self, FacturxDocument};
use fakt_core::registry::RuleSetVersions;
use fakt_core::{ValidationProfile, ValidationReport};
use serde_json::{json, Value};

mod change_log;
mod overview;
mod actions;
mod code_lists;
mod peppol_view;
mod test_invoice_view;

const NL: &str = if cfg!(windows) { "\r\n" } else { "\n" };

/// `ValidationUiPresentation.roleLabel`: FATAL_ERROR and the like read as ERROR.
fn role_label(role: &str) -> String {
    let lower = role.to_lowercase();
    let mut out = String::new();
    let mut i = 0;
    let bytes = role.as_bytes();
    while i < role.len() {
        let rest = &lower[i..];
        let word_start = i == 0 || !bytes[i - 1].is_ascii_alphanumeric() && bytes[i - 1] != b'_';
        if word_start && rest.starts_with("fatal") {
            let mut end = i + 5;
            for tail in ["_error", "-error", " error", "error"] {
                if lower[end..].starts_with(tail) {
                    end += tail.len();
                    break;
                }
            }
            let word_end = end == role.len() || !(bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_');
            if word_end {
                out.push_str("ERROR");
                i = end;
                continue;
            }
        }
        let c = role[i..].chars().next().unwrap();
        out.push(c);
        i += c.len_utf8();
    }
    out
}

/// `ValidationUiPresentation.validationSet(...).label()`.
fn validation_set_label(layer: fakt_core::report::ValidationLayer) -> &'static str {
    use fakt_core::report::ValidationLayer::*;
    match layer {
        Input | Xml => "Input & XML structure",
        Ddd => "Invoice profile detection",
        Phive => "Invoice profile rules",
        FrCtc | FrRfeXsd | FrRfeProfile | FrRfe | FrRfeExtended | FrRfeWarning => "FR CTC",
        Kaltblut | Mustang => "Factur-X PDF container",
        Save => "Save operation",
    }
}

/// `ValidationUiPresentation.formatIssue`: one finding as Copy puts it on the clipboard.
fn format_issue(issue: &fakt_core::report::ValidationIssue) -> String {
    let severity = match issue.severity {
        fakt_core::Severity::Error | fakt_core::Severity::Fatal => "Error",
        fakt_core::Severity::Warning => "Warning",
        _ => "Info",
    };
    let mut text = format!("[{severity}] {} / {}", issue.layer.display_label(), issue.code);
    let role = role_label(&issue.details.role);
    for (label, value) in [
        ("Validation set", validation_set_label(issue.layer).to_string()),
        ("Description", issue.message.clone()),
        ("Element / context", issue.display_location()),
        ("Raw location", issue.location.clone()),
        ("Rule artefact", issue.artefact.clone()),
        ("Validator test", issue.details.test.clone()),
        ("Source document", issue.details.source_location.clone()),
        ("Validator flag / role", role),
        ("Expected / allowed values", issue.guidance.clone()),
    ] {
        if !value.trim().is_empty() {
            text.push_str(NL);
            text.push_str(label);
            text.push_str(": ");
            text.push_str(&value);
        }
    }
    text
}

/// `ValidationUiPresentation.formatValidationDetails`: the whole report as Copy report puts it.
fn format_validation_details(report: &ValidationReport) -> String {
    let mut text = format!("Summary: {}", report.summary());
    for issue in report.issues().iter().filter(|i| i.severity != fakt_core::Severity::Ok) {
        text.push_str(NL);
        text.push_str(NL);
        text.push_str(&format_issue(issue));
    }
    text
}

fn report_json(report: &ValidationReport) -> Value {
    let issues: Vec<Value> = report
        .issues()
        .iter()
        .map(|i| {
            json!({
                "severity": i.severity.to_string(),
                "layer": i.layer.name(),
                "validationLib": i.layer.display_label(),
                "code": i.code,
                "message": i.message,
                "location": i.location,
                "displayLocation": i.display_location(),
                "artefact": i.artefact,
                "sourceLocation": i.details.source_location,
                "guidance": i.guidance,
                "test": i.details.test,
                "role": role_label(&i.details.role),
                "blocking": i.blocking(),
                "copyText": format_issue(i),
                "set": validation_set_label(i.layer),
            })
        })
        .collect();
    let rule_set = RuleSetVersions::of(report).map(|v| {
        json!({
            "id": v.rule_set,
            "name": v.used_name(),
            "version": v.used_version,
            "latestVersion": v.latest_version(),
            "defaultVersion": v.default_version,
            "versions": v.versions,
            "names": v.names,
            "defaultUsed": v.default_used(),
            "olderThanDefault": v.older_than_default(),
            // ValidationScreen's version list: the name, and (latest) or (default).
            "options": v.versions.iter().map(|version| {
                let mark = if version == v.latest_version() { " (latest)" } else if *version == v.default_version { " (default)" } else { "" };
                json!({ "version": version, "label": format!("{}{mark}", v.name_of(version)), "name": v.name_of(version) })
            }).collect::<Vec<_>>(),
        })
    });
    json!({
        "summary": report.summary(),
        "fatalCount": report.fatal_count(),
        "errorCount": report.error_count(),
        "blockingCount": report.blocking_count(),
        "warningCount": report.warning_count(),
        "issues": issues,
        "copyText": format_validation_details(report),
        "ruleSet": rule_set,
    })
}

fn summary_json(s: &document::InvoiceSummary) -> Value {
    json!({
        "invoiceId": s.invoice_id,
        "typeCode": s.type_code,
        "issueDate": s.issue_date,
        "seller": s.seller_name,
        "buyer": s.buyer_name,
        "currency": s.currency,
        "lineCount": s.line_count,
        "taxTotal": s.tax_total,
        "grandTotal": s.grand_total,
        "duePayable": s.due_payable,
        "guideline": s.guideline_id,
        "syntax": s.syntax_id,
        "profile": s.profile_name,
        "vesId": s.ves_id,
    })
}

fn document_json(d: &FacturxDocument) -> Value {
    let s = &d.summary;
    json!({
        "source": d.source_path.display().to_string(),
        "name": d.source_path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "type": d.source_type.name(),
        "format": d.format_name(),
        "pages": d.pdf_page_count,
        "xml": d.xml_text.clone(),
        "summary": summary_json(s),
        "report": report_json(&d.validation_report),
        "cdar": fakt_core::analyze::is_cdar_syntax(d.xml_text.as_bytes()),
    })
}

/// "FRANCE_CTC" picks the France CTC rules after the document's own; anything else is Auto.
fn profile_of(profile: &Option<String>) -> ValidationProfile {
    if profile.as_deref() == Some("FRANCE_CTC") { ValidationProfile::FranceCtc } else { ValidationProfile::Default }
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())
}

/// Opens an invoice (a hybrid PDF or an XML file) without validating it, as the Java app's
/// openDocument: the window shows "Not validated yet" until the user validates.
#[tauri::command]
async fn open_invoice(path: String) -> Result<Value, String> {
    blocking(move || {
        document::open(Path::new(&path), false)
            .map(|d| {
                let mut v = document_json(&d);
                v["report"] = Value::Null;
                v
            })
            .map_err(|e| e.to_string())
    })
    .await?
}

/// Validates the file as it is on disk: a PDF with its container rules, an XML file alone.
#[tauri::command]
async fn validate_file(path: String, rule_set_version: Option<String>, profile: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let profile = profile_of(&profile);
        let p = PathBuf::from(&path);
        let version = rule_set_version.unwrap_or_default();
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let report = if name.to_lowercase().ends_with(".pdf") {
            fakt_core::pdf::validate_pdf(&p, profile, &version, None, None)
        } else {
            let xml = fakt_core::xml::read_xml_file(&p).map_err(|e| e.to_string())?;
            fakt_core::validate_xml(&xml, &name, profile, &version)
        };
        Ok(report_json(&report))
    })
    .await?
}

/// The XML indented as the Java app's Format command does it.
#[tauri::command]
async fn pretty_print(xml: String) -> Result<String, String> {
    blocking(move || fakt_core::dom::pretty_print_xml(xml.as_bytes()).map_err(|e| e.to_string())).await?
}

/// Validates edited XML as the invoice of `path` (whose hybrid identity, for a PDF, picks the rules).
#[tauri::command]
async fn validate_text(path: String, xml: String, rule_set_version: Option<String>, profile: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let p = PathBuf::from(&path);
        let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let report = fakt_core::validate::validate_xml_with_facturx_format(
            xml.as_bytes(),
            &name,
            Some(&p),
            profile_of(&profile),
            &rule_set_version.unwrap_or_default(),
        );
        let mut out = report_json(&report);
        let hybrid = if name.to_lowercase().ends_with(".pdf") { fakt_core::pdf::detect_hybrid_identity(&p) } else { Default::default() };
        if let Ok(s) = document::summarize(xml.as_bytes(), &hybrid) {
            out["invoice"] = summary_json(&s);
        }
        out
    })
    .await
}

/// The check a save makes before it writes (`saveValidationReport`): the Default rules over the XML
/// that is about to be written. The window asks before writing XML that this report blocks.
#[tauri::command]
async fn check_save(path: String, xml: String) -> Result<Value, String> {
    blocking(move || {
        let name = if is_pdf_name(&path) {
            "edited.xml".to_string()
        } else {
            Path::new(&path).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        };
        report_json(&fakt_core::validate::validate_xml(xml.as_bytes(), &name, ValidationProfile::Default, ""))
    })
    .await
}

fn is_pdf_name(path: &str) -> bool {
    path.to_lowercase().ends_with(".pdf")
}

fn save_options(allow_invalid: bool) -> fakt_core::pdf_save::SaveOptions {
    if allow_invalid { fakt_core::pdf_save::SaveOptions::ALLOW_INVALID_XML } else { fakt_core::pdf_save::SaveOptions::STRICT }
}

/// The file a copy is written to: never one that is open, and never the source itself.
fn copy_target(source: &str, target: &str, open_files: &[String]) -> Result<PathBuf, String> {
    let mut open: Vec<PathBuf> = open_files.iter().map(PathBuf::from).collect();
    open.push(PathBuf::from(source));
    actions::new_file_target(Path::new(target), if is_pdf_name(source) { ".pdf" } else { ".xml" }, &open)
}

/// Saves edited XML: into the invoice's own file, or, with `target`, into a copy (Save as and Repair
/// PDF container). Without `allow_invalid` the XML must pass the strict checks; with it (the user's
/// "Save anyway") only what keeps the file readable is still required. A signed PDF that cannot be
/// written answers `{ "signed": message }`, for the offer of an unsigned test copy.
#[tauri::command]
async fn save_invoice(path: String, xml: String, target: Option<String>, allow_invalid: bool, open_files: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        let source = PathBuf::from(&path);
        let target = target.map(|t| copy_target(&path, &t, &open_files)).transpose()?;
        let options = save_options(allow_invalid);
        let result = match (&target, is_pdf_name(&path)) {
            (None, true) => fakt_core::pdf_save::overwrite_pdf(&source, xml.as_bytes(), options),
            (None, false) => document::overwrite_xml(&source, xml.as_bytes(), options),
            (Some(to), true) => save_pdf_copy(&source, to, xml.as_bytes(), options),
            (Some(to), false) => document::overwrite_xml(to, xml.as_bytes(), options),
        };
        match result {
            Ok(r) => Ok(json!({ "wrote": r.output_path.display().to_string(), "report": report_json(&r.report) })),
            Err(fakt_core::FaktError::SignedPdfSave { message, .. }) => Ok(json!({ "signed": message })),
            Err(e) => Err(e.to_string()),
        }
    })
    .await?
}

/// The source PDF with the edited XML, written to `target`: the source is copied next to the target,
/// saved there and only then moved into place, so a refused save leaves no file behind.
fn save_pdf_copy(source: &Path, target: &Path, xml: &[u8], options: fakt_core::pdf_save::SaveOptions) -> fakt_core::Result<fakt_core::pdf_save::SaveResult> {
    let staged = fakt_core::pdf_save::create_save_temp_pdf(target)?;
    let result = std::fs::copy(source, &staged)
        .map_err(fakt_core::FaktError::from)
        .and_then(|_| fakt_core::pdf_save::overwrite_pdf(&staged, xml, options))
        .and_then(|r| {
            fakt_core::atomic::replace(&staged, target)?;
            Ok(fakt_core::pdf_save::SaveResult { output_path: target.to_path_buf(), report: r.report })
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result
}

/// The unsigned Factur-X test copy of a signed invoice whose signature cannot survive the edit.
#[tauri::command]
async fn save_unsigned_copy(path: String, xml: String, target: String, allow_invalid: bool, open_files: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        let target = copy_target(&path, &target, &open_files)?;
        fakt_core::pdf_save::save_unsigned_facturx_copy(Path::new(&path), xml.as_bytes(), &target, save_options(allow_invalid))
            .map(|r| json!({ "wrote": r.output_path.display().to_string(), "report": report_json(&r.report) }))
            .map_err(|e| e.to_string())
    })
    .await?
}

/// Writes XML text to a new file (Save XML as).
#[tauri::command]
async fn save_xml_as(path: String, xml: String) -> Result<String, String> {
    blocking(move || {
        document::save_xml_without_validation(Path::new(&path), xml.as_bytes())
            .map(|p| p.display().to_string())
            .map_err(|e| e.to_string())
    })
    .await?
}

/// The line and column (1-based) of the element a finding's location names.
#[tauri::command]
fn locate(xml: String, location: String) -> Option<(usize, usize)> {
    locate_in(&xml, &location)
}

/// The line and column of each location, for the findings list and the editor's gutter; the XML is
/// parsed once.
#[tauri::command]
async fn locate_many(xml: String, locations: Vec<String>) -> Result<Vec<Option<(usize, usize)>>, String> {
    blocking(move || {
        let Ok(doc) = roxmltree::Document::parse_with_options(&xml, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() }) else {
            return locations.iter().map(|_| None).collect();
        };
        locations.iter().map(|l| if l.starts_with('/') { locate_doc(&doc, l) } else { None }).collect()
    })
    .await
}

/// The participants the open invoice names, and its Peppol document type and process.
#[tauri::command]
async fn peppol_invoice(path: String, xml: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let p = PathBuf::from(&path);
        let text = match xml {
            Some(x) => x.into_bytes(),
            None => document::open(&p, false).map_err(|e| e.to_string())?.xml_text.into_bytes(),
        };
        let candidates = fakt_core::peppol::find_endpoints(&text).map_err(|e| e.to_string())?;
        let (document_type, process) = match document::open(&p, false) {
            Ok(d) => (
                fakt_core::peppol::determine_document_type_for(&d).unwrap_or_default(),
                fakt_core::peppol::determine_process_for(&d).unwrap_or_default(),
            ),
            Err(_) => (String::new(), String::new()),
        };
        let summary = document::summarize(&text, &Default::default()).ok();
        let (seller, buyer) = summary.as_ref().map(|s| (s.seller_name.as_str(), s.buyer_name.as_str())).unwrap_or(("", ""));
        Ok(json!({
            "parties": peppol_view::parties_json(&candidates, seller, buyer),
            "candidates": peppol_view::candidates_json(&candidates),
            "documentType": document_type,
            "documentTypeName": if document_type.is_empty() { String::new() } else { fakt_core::peppol::format_document_type(&document_type) },
            "process": process,
        }))
    })
    .await?
}

/// Looks a participant up in Production and Test, live; with the invoice's document type and
/// process, also whether the participant can take it.
#[tauri::command]
async fn peppol_lookup(participant: String, document_type: Option<String>, process: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let id = fakt_core::peppol::parse_participant_id(&participant).map_err(|e| e.to_string())?;
        let service = fakt_core::peppol::Service::new(fakt_core::peppol_network::HelgerNetworkClient::default());
        let results = service.lookup_both(&id);
        let document_type = document_type.unwrap_or_default();
        let process = process.unwrap_or_default();
        let environments: Vec<Value> = fakt_core::peppol::Environment::ALL
            .iter()
            .filter_map(|env| results.get(env))
            .map(|r| {
                let compatibility = fakt_core::peppol::compatibility(&document_type, &process, &[Some(r.clone())], false);
                peppol_view::lookup_json(r, Some(&compatibility))
            })
            .collect();
        Ok(json!({ "participant": id.display_value(), "environments": environments }))
    })
    .await?
}

/// The Directory's country filter: every country, by name.
#[tauri::command]
fn country_list() -> Value {
    json!(code_lists::countries_by_name().into_iter().map(|(c, n)| json!([c, n])).collect::<Vec<_>>())
}

/// Searches the Peppol Directory (`directory.peppol.eu` or its test twin).
#[tauri::command]
async fn directory_search(text: String, country: Option<String>, billing_only: bool, page: i64, environment: String) -> Result<Value, String> {
    blocking(move || {
        let query = fakt_core::peppol_directory::DirectoryQuery::new(&text, &country.unwrap_or_default(), billing_only, page).map_err(|e| e.to_string())?;
        let env = if environment == "Test" { fakt_core::peppol::Environment::Test } else { fakt_core::peppol::Environment::Production };
        let result = fakt_core::peppol_directory::DirectoryService::default().search(&query, env);
        Ok(peppol_view::directory_json(&result))
    })
    .await?
}

/// Why each Convert and Tools item is not available for the shown XML (null: available).
#[tauri::command]
async fn conversion_state(xml: String, output: bool, pdf_source: bool) -> Result<Value, String> {
    blocking(move || actions::conversion_reasons(xml.as_bytes(), output, pdf_source)).await
}

/// The default names of the Save dialogs, as the Java app makes them.
#[tauri::command]
fn default_names(source_name: String) -> Value {
    json!({
        "facturx": actions::pdf_copy_name(&source_name, false),
        "xrechnung": actions::pdf_copy_name(&source_name, true),
        "anonymizedPdf": actions::anonymized_name(&source_name, true),
        "anonymizedXml": actions::anonymized_name(&source_name, false),
    })
}

/// Convert > To Factur-X / ZUGFeRD PDF and To ZUGFeRD XRECHNUNG PDF.
#[tauri::command]
async fn convert_to_pdf(xml: String, target: String, xrechnung: bool, open_files: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        let open: Vec<PathBuf> = open_files.iter().map(PathBuf::from).collect();
        let target = actions::new_file_target(Path::new(&target), ".pdf", &open)?;
        actions::convert_to_pdf(xml.as_bytes(), &target, xrechnung)
    })
    .await?
}

/// Convert > UBL to CII and CII to UBL: the result for a new tab.
#[tauri::command]
async fn convert_syntax(xml: String, source: String, to: String) -> Result<Value, String> {
    blocking(move || actions::convert_syntax(xml.as_bytes(), Path::new(&source), &to)).await?
}

/// Tools > Save anonymized copy.
#[tauri::command]
async fn anonymized_copy(xml: String, target: String, pdf: bool, open_files: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        let open: Vec<PathBuf> = open_files.iter().map(PathBuf::from).collect();
        let lower = target.to_lowercase();
        let pdf = lower.ends_with(".pdf") || (!lower.ends_with(".xml") && pdf);
        let target = actions::new_file_target(Path::new(&target), if pdf { ".pdf" } else { ".xml" }, &open)?;
        actions::anonymized_copy(xml.as_bytes(), &target, pdf)
    })
    .await?
}

/// Visualize from XML: the PDF whose pages are drawn from the XML, as bytes for the viewer.
#[tauri::command]
async fn visualize(xml: String) -> Result<tauri::ipc::Response, String> {
    blocking(move || {
        let bytes = fakt_core::visualize::visualize_xml_into_pdf(xml.as_bytes()).map_err(|e| e.to_string())?;
        *LAST_VISUALIZATION.lock().unwrap_or_else(|p| p.into_inner()) = Some((xml, bytes.clone()));
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await?
}

/// The last visualization and the XML it was drawn from, for Save PDF as.
static LAST_VISUALIZATION: std::sync::Mutex<Option<(String, Vec<u8>)>> = std::sync::Mutex::new(None);

/// The invoice was closed: its rendering is not kept.
#[tauri::command]
fn forget_visualization() {
    *LAST_VISUALIZATION.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

/// Save PDF as on the Visualize tab (FacturxDesktopApp.saveVisualizationPdf): the generated bytes, as the
/// viewer shows them, staged beside the target and moved over it. Returns the file's name.
#[tauri::command]
async fn save_visualization(path: String, xml: String) -> Result<String, String> {
    blocking(move || {
        let cached = LAST_VISUALIZATION.lock().unwrap_or_else(|p| p.into_inner()).as_ref().filter(|(x, _)| *x == xml).map(|(_, b)| b.clone());
        let bytes = match cached {
            Some(b) => b,
            None => fakt_core::visualize::visualize_xml_into_pdf(xml.as_bytes()).map_err(|e| e.to_string())?,
        };
        let target = std::path::absolute(&path).map_err(|e| e.to_string())?;
        let parent = target.parent().ok_or_else(|| "The selected output path has no parent directory.".to_string())?;
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
        let staged = parent.join(format!(".peppol-utils-visualization-{}-{nanos}.pdf", std::process::id()));
        let result = std::fs::write(&staged, &bytes).and_then(|_| std::fs::rename(&staged, &target));
        if result.is_err() {
            let _ = std::fs::remove_file(&staged);
        }
        result.map_err(|e| e.to_string())?;
        Ok(target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
    })
    .await?
}

/// The original PDF's bytes, for the viewer.
#[tauri::command]
async fn read_pdf(path: String) -> Result<tauri::ipc::Response, String> {
    blocking(move || std::fs::read(&path).map(tauri::ipc::Response::new).map_err(|e| e.to_string())).await?
}

/// New test invoice: what the form shows for what was typed.
#[tauri::command]
fn test_invoice_view(form: test_invoice_view::Form) -> Value {
    test_invoice_view::view(&form)
}

/// New test invoice: what a country sets, and a fresh number and dates.
#[tauri::command]
fn test_invoice_defaults(country: String) -> Value {
    let mut v = test_invoice_view::country_defaults(&country);
    let (today, month_before) = test_invoice_view::today_and_month_before();
    v["number"] = json!(test_invoice_view::new_number());
    v["issueDate"] = json!(today);
    v["precedingDate"] = json!(month_before);
    v
}

/// New test invoice: Create and open.
#[tauri::command]
async fn create_test_invoice(form: test_invoice_view::Form, target: String, open_files: Vec<String>) -> Result<Value, String> {
    blocking(move || {
        let format = fakt_core::test_invoice::Format::from_java_name(&form.format);
        let extension = format.map(|f| f.container().extension()).unwrap_or(".xml");
        let open: Vec<PathBuf> = open_files.iter().map(PathBuf::from).collect();
        let target = actions::new_file_target(Path::new(&target), extension, &open)?;
        test_invoice_view::create(&form, &target)
    })
    .await?
}

/// Tools > Peppol code lists: the bundled OpenPeppol lists, as rows.
#[tauri::command]
async fn code_lists() -> Result<Value, String> {
    blocking(code_lists::load).await?
}

/// About: the version, the runtime and the crates this build is made of.
#[tauri::command]
fn about_info() -> Value {
    let libraries: Vec<&str> = include_str!(concat!(env!("OUT_DIR"), "/libraries.txt")).lines().filter(|l| !l.is_empty()).collect();
    json!({
        "version": fakt_core::DISPLAY_VERSION,
        "runtime": format!("Native executable, Tauri {} ({})", tauri::VERSION, std::env::consts::OS),
        "libraries": libraries,
        "changeLog": change_log::load(),
    })
}

/// About > Check for updates: one HEAD request to GitHub, only now; the download stays the user's own step.
#[tauri::command]
async fn check_for_updates() -> Result<Value, String> {
    blocking(|| {
        let released = fakt_core::update_check::newest_release()?.ok_or("The releases of this app are not public yet, so there is nothing newer to report.")?;
        let notice = fakt_core::update_check::UpdateNotice::of(&released, fakt_core::VERSION, fakt_core::update_check::is_store_install())?;
        Ok(json!({ "header": notice.header, "text": notice.text, "button": notice.button, "page": notice.page }))
    })
    .await?
}

/// `InvoiceOverview`: the Overview column of the XML being shown (the invoice's or an output's).
#[tauri::command]
async fn invoice_overview(xml: String, format: String, path: Option<String>) -> Result<Value, String> {
    blocking(move || {
        let a = fakt_core::analyze::analyze_xml(xml.as_bytes()).map_err(|e| e.to_string())?;
        // The opened PDF's own XML keeps the PDF's profile (Factur-X EN 16931), as Java's currentSummary;
        // a converted output is read as the XML it is.
        let summary = match path.as_deref().map(Path::new).filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))) {
            Some(pdf) => document::summarize(xml.as_bytes(), &hybrid_identity_of(pdf)).unwrap_or(a.summary),
            None => a.summary,
        };
        let mut out = overview::overview(&summary, &format, &a.peppol_endpoints, &a.parties);
        out["profile"] = json!(summary.profile_name);
        Ok(out)
    })
    .await?
}

/// The hybrid identity of an opened PDF, read once per file version: the Overview asks again after every edit.
fn hybrid_identity_of(pdf: &Path) -> fakt_core::identity::HybridIdentity {
    use std::sync::{Mutex, OnceLock};
    type Key = (PathBuf, Option<std::time::SystemTime>, u64);
    static CACHE: OnceLock<Mutex<Option<(Key, fakt_core::identity::HybridIdentity)>>> = OnceLock::new();
    let meta = std::fs::metadata(pdf).ok();
    let key: Key = (pdf.to_path_buf(), meta.as_ref().and_then(|m| m.modified().ok()), meta.as_ref().map(|m| m.len()).unwrap_or(0));
    let cache = CACHE.get_or_init(|| Mutex::new(None));
    if let Some((k, id)) = cache.lock().ok().and_then(|c| c.clone()) {
        if k == key {
            return id;
        }
    }
    let id = fakt_core::pdf::detect_hybrid_identity(pdf);
    if let Ok(mut c) = cache.lock() {
        *c = Some((key, id.clone()));
    }
    id
}

/// Print: opens the system print dialog for the window, whose print style shows only the pages that
/// the page prepared (`PdfPrinter`). The dialog is the user's own step; nothing prints without it.
#[tauri::command]
fn print_window(window: tauri::WebviewWindow) -> Result<(), String> {
    window.print().map_err(|e| e.to_string())
}

/// Opens one of the app's own https links in the browser, only when the user clicks it.
#[tauri::command]
fn open_link(app: tauri::AppHandle, url: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;
    if !is_https_link(&url) {
        return Err("Only https links can be opened.".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// `FacturxDesktopApp.isHttpsLink`: an https address with a host and nothing that could run.
fn is_https_link(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && !host.contains('@') && url.chars().all(|c| c.is_ascii_graphic())
}

/// The invoice named on the command line (as "Open with" passes it), if any.
#[tauri::command]
fn initial_file() -> Option<String> {
    std::env::args_os().skip(1).map(PathBuf::from).find(|p| p.is_file()).map(|p| p.display().to_string())
}

#[tauri::command]
fn app_version() -> String {
    fakt_core::DISPLAY_VERSION.to_string()
}

/// Follows a location such as `/rsm:CrossIndustryInvoice[1]/ram:X[2]/@schemeID` or
/// `/:Invoice[1]/cac:Y[1]` (`:` for the default namespace) to its element.
pub fn locate_in(xml: &str, location: &str) -> Option<(usize, usize)> {
    let doc = roxmltree::Document::parse_with_options(xml, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() }).ok()?;
    locate_doc(&doc, location)
}

fn locate_doc(doc: &roxmltree::Document<'_>, location: &str) -> Option<(usize, usize)> {
    let mut node = doc.root();
    let mut found = None;
    for step in location.split('/').filter(|s| !s.is_empty()) {
        if step.starts_with('@') || step.starts_with("text()") || step.starts_with("namespace::") {
            break;
        }
        let (name, index) = match step.find('[') {
            Some(i) => (&step[..i], step[i + 1..].trim_end_matches(']').parse::<usize>().unwrap_or(1)),
            None => (step, 1),
        };
        let (prefix, local) = match name.split_once(':') {
            Some((p, l)) => (Some(p), l),
            None => (None, name),
        };
        let ns: Option<String> = match prefix {
            Some("") => node.lookup_namespace_uri(None).map(str::to_string).or_else(|| doc.root_element().tag_name().namespace().map(str::to_string)),
            Some(p) => {
                let scope = if node.is_root() { doc.root_element() } else { node };
                scope.lookup_namespace_uri(Some(p)).map(str::to_string)
            }
            None => None,
        };
        let next = node
            .children()
            .filter(|c| {
                c.is_element()
                    && c.tag_name().name() == local
                    && (local == "*" || prefix.is_none() || c.tag_name().namespace().map(str::to_string) == ns)
            })
            .nth(index.saturating_sub(1))
            .or_else(|| node.children().filter(|c| c.is_element() && c.tag_name().name() == local).nth(index.saturating_sub(1)))?;
        node = next;
        found = Some(next);
    }
    let n = found?;
    let pos = doc.text_pos_at(n.range().start);
    Some((pos.row as usize, pos.col as usize))
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            open_invoice,
            pretty_print,
            validate_file,
            validate_text,
            save_invoice,
            check_save,
            save_unsigned_copy,
            save_visualization,
            forget_visualization,
            save_xml_as,
            locate,
            locate_many,
            app_version,
            initial_file,
            peppol_invoice,
            peppol_lookup,
            directory_search,
            country_list,
            conversion_state,
            default_names,
            convert_to_pdf,
            convert_syntax,
            anonymized_copy,
            visualize,
            read_pdf,
            test_invoice_view,
            test_invoice_defaults,
            create_test_invoice,
            code_lists,
            about_info,
            check_for_updates,
            open_link,
            print_window,
            invoice_overview
        ])
        .run(tauri::generate_context!())
        .expect("the window could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fatal_roles_as_error() {
        assert_eq!(role_label("FATAL_ERROR"), "ERROR");
        assert_eq!(role_label("fatal"), "ERROR");
        assert_eq!(role_label("Fatal error"), "ERROR");
        assert_eq!(role_label("warning"), "warning");
        assert_eq!(role_label("fatality"), "fatality");
        assert_eq!(role_label(""), "");
    }

    #[test]
    fn formats_a_finding_with_its_fields() {
        let mut issue = fakt_core::report::ValidationIssue::new(fakt_core::Severity::Fatal, fakt_core::report::ValidationLayer::Phive, "BR-01", "An invoice shall have a specification identifier.", "/rsm:CrossIndustryInvoice[1]");
        issue.details.role = "FATAL_ERROR".into();
        let text = format_issue(&issue);
        let lines: Vec<&str> = text.split(NL).collect();
        assert_eq!(lines, [
            "[Error] PHIVE / BR-01",
            "Validation set: Invoice profile rules",
            "Description: An invoice shall have a specification identifier.",
            "Element / context: /rsm:CrossIndustryInvoice[1]",
            "Raw location: /rsm:CrossIndustryInvoice[1]",
            "Validator flag / role: ERROR",
        ]);
    }

    #[test]
    fn a_pdf_copy_is_written_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("fakt-save-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let xml = include_bytes!("../../fakt-core/tests/data/anonymize-cii.xml");
        let source = dir.join("source.pdf");
        std::fs::write(&source, fakt_core::facturx_pdf::anonymize_to_facturx(xml).unwrap()).unwrap();
        let before = std::fs::read(&source).unwrap();
        let target = dir.join("copy.pdf");

        // Unreadable XML is refused even with "Save anyway", and no half-written file is left.
        assert!(save_pdf_copy(&source, &target, b"<not xml", save_options(true)).is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

        let saved = save_pdf_copy(&source, &target, xml, save_options(true)).unwrap();
        assert_eq!(saved.output_path, target);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert_eq!(std::fs::read(&source).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_never_replaces_its_source_or_an_open_file() {
        let source = std::env::temp_dir().join("fakt-source.pdf");
        let source = source.to_str().unwrap();
        assert!(copy_target(source, source, &[]).is_err());
        let other = std::env::temp_dir().join("fakt-open.pdf");
        let other = other.to_str().unwrap().to_string();
        assert!(copy_target(source, &other, std::slice::from_ref(&other)).is_err());
        let chosen = std::env::temp_dir().join("fakt-new-copy-no-extension");
        assert!(copy_target(source, chosen.to_str().unwrap(), &[]).unwrap().to_string_lossy().ends_with(".pdf"));
    }

    #[test]
    fn opens_only_https_links() {
        assert!(is_https_link("https://github.com/Duclevn/fakt-utils-rust/releases/latest"));
        assert!(is_https_link("https://apps.microsoft.com/detail/9n5h0wng3qsj"));
        assert!(!is_https_link("http://example.com/"));
        assert!(!is_https_link("file:///etc/passwd"));
        assert!(!is_https_link("https://user@host/"));
        assert!(!is_https_link("https:///path"));
        assert!(!is_https_link("https://a b/"));
    }

    #[test]
    fn locates_elements_by_prefixed_and_default_namespace_paths() {
        let xml = "<Invoice xmlns=\"urn:i\" xmlns:cbc=\"urn:c\">\n  <cbc:ID>1</cbc:ID>\n  <cbc:Note>a</cbc:Note>\n  <cbc:Note>b</cbc:Note>\n</Invoice>";
        assert_eq!(locate_in(xml, "/:Invoice[1]/cbc:Note[2]"), Some((4, 3)));
        assert_eq!(locate_in(xml, "/:Invoice[1]/cbc:ID[1]/@schemeID"), Some((2, 3)));
        assert_eq!(locate_in(xml, "/:Invoice[1]/cbc:Missing[1]"), None);
    }
}
