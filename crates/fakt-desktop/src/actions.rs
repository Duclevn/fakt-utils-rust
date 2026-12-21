//! The Convert and Tools actions of the Java desktop app (`FacturxDesktopApp`): conversions between
//! CII and UBL, hybrid PDFs, the anonymized copy and the visualization, with the Java texts.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// `selectedXmlSyntax`: "CII", "UBL", or `None` (a CDAR message, or neither).
pub fn syntax_of(xml: &[u8]) -> Option<&'static str> {
    if fakt_core::analyze::is_cdar_syntax(xml) {
        None
    } else if fakt_core::analyze::is_cii_syntax(xml) {
        Some("CII")
    } else if fakt_core::analyze::is_ubl_syntax(xml) {
        Some("UBL")
    } else {
        None
    }
}

/// `refreshConversionNotes`: why each Convert item is not available now (`None`: available).
/// `output`: an output tab is selected; `pdf_source`: the opened invoice is a PDF.
pub fn conversion_reasons(xml: &[u8], output: bool, pdf_source: bool) -> Value {
    let cdar = !output && fakt_core::analyze::is_cdar_syntax(xml);
    let syntax = if cdar { None } else { syntax_of(xml) };
    let (ubl, cii) = (syntax == Some("UBL"), syntax == Some("CII"));
    let shown = if output { "this output" } else { "the open XML" };
    let cdar_note = cdar.then_some("not available for a CDAR message");
    let ubl_reason = cdar_note.map(str::to_string).or_else(|| {
        if ubl {
            None
        } else if cii {
            Some(format!("{shown} is CII; available when it is UBL"))
        } else {
            Some("available when the XML is UBL".into())
        }
    });
    let cii_reason = cdar_note.map(str::to_string).or_else(|| {
        if cii {
            None
        } else if ubl {
            Some(format!("{shown} is UBL; available when it is CII"))
        } else {
            Some("available when the XML is CII".into())
        }
    });
    let facturx_reason = cdar_note.map(str::to_string).or_else(|| {
        if !output && pdf_source {
            Some("this invoice is a hybrid PDF already".into())
        } else if ubl || cii {
            None
        } else {
            Some("available when the XML is CII or UBL".into())
        }
    });
    json!({
        "syntax": syntax,
        "cdar": cdar,
        "ublToCii": ubl_reason,
        "ciiToUbl": cii_reason,
        "toFacturx": facturx_reason,
        "toXRechnung": facturx_reason,
        "anonymize": if syntax.is_none() { Some("Available for a CII or UBL invoice") } else { None },
        "visualize": if cdar { Some("Not available for a CDAR message") } else { None },
    })
}

const LISTED_LOSSES: usize = 8;

/// `lostContentList`: the first values as a bulleted list, the rest counted.
pub fn lost_content_list(lost: &[String]) -> String {
    let shown = if lost.len() <= LISTED_LOSSES { lost.len() } else { LISTED_LOSSES - 1 };
    let mut text = format!("• {}", lost[..shown].join("\n• "));
    if shown < lost.len() {
        text.push_str(&format!("\n• and {} more", lost.len() - shown));
    }
    text
}

/// `warnAboutLostContent`'s text.
pub fn lost_content_warning(from: &str, to: &str, lost: &[String]) -> String {
    format!(
        "These values of the {from} are not in the converted {to}:\n\n{}\n\nCheck them before you use the {to}. Your invoice is not changed.",
        lost_content_list(lost)
    )
}

fn specification_name(specification: &str) -> String {
    let key = specification.to_lowercase();
    if let Some(i) = key.rfind("xrechnung_") {
        let version = &key[i + "xrechnung_".len()..];
        let mut parts = version.splitn(2, '.');
        let (major, minor) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if digits(major) && digits(minor) {
            return format!("XRechnung {version}");
        }
    }
    if key.ends_with(":extended") { "Factur-X EXTENDED".into() } else { "EN 16931".into() }
}

/// `facturxCopyText`: what the new PDF holds, its profile when that is XRECHNUNG, and the
/// specification it names when that is not the invoice's own.
pub fn facturx_copy_text(declared: &str, specification: &str, lost: &[String], xrechnung_checked: bool) -> String {
    let xrechnung = specification.to_lowercase().contains("xrechnung");
    let mut text = String::from("Its pages are drawn from the CII XML it carries. ");
    text.push_str(if xrechnung_checked {
        "That XML meets the XRechnung rules; the PDF has not been validated yet."
    } else {
        "It has not been validated yet."
    });
    if xrechnung {
        text.push_str("\n\nIt has the ZUGFeRD profile XRECHNUNG, for Germany; France does not take that profile.");
    }
    if !lost.is_empty() {
        text.push_str("\n\nThese values of the UBL are not in the PDF:\n\n");
        text.push_str(&lost_content_list(lost));
    }
    if specification == declared {
        return text;
    }
    format!("{text}\n\nThe PDF names {} as its specification (BT-24). The invoice names {declared}.", specification_name(specification))
}

/// The stem a default file name is made of: the name without its last extension.
pub fn stem(name: &str) -> String {
    match name.rfind('.') {
        Some(d) if d > 0 => name[..d].to_string(),
        _ => name.to_string(),
    }
}

/// `convertToPdf`'s default file name.
pub fn pdf_copy_name(source_name: &str, xrechnung: bool) -> String {
    // Java: sourceName.replaceFirst("\\.[^.]*$", "") also strips a leading-dot name.
    let base = match source_name.rfind('.') {
        Some(d) if !source_name[d + 1..].contains('.') => &source_name[..d],
        _ => source_name,
    };
    format!("{base}{}", if xrechnung { "-xrechnung.pdf" } else { "-facturx.pdf" })
}

/// `chooseAnonymizedTarget`'s default file name.
pub fn anonymized_name(source_name: &str, prefer_pdf: bool) -> String {
    format!("{}-anonymized{}", stem(source_name), if prefer_pdf { ".pdf" } else { ".xml" })
}

/// `newFileTarget`: the chosen name with `extension` added when it has none, refused when that
/// added name exists already or the file is open in the app.
pub fn new_file_target(chosen: &Path, extension: &str, open_files: &[PathBuf]) -> Result<PathBuf, String> {
    let mut chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_path_buf());
    let name = chosen.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    if !name.to_lowercase().ends_with(extension) {
        chosen = chosen.with_file_name(format!("{name}{extension}"));
        if chosen.exists() {
            return Err(format!(
                "Choose another file name: {} exists already.",
                chosen.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            ));
        }
    }
    let same = |a: &Path, b: &Path| match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(x), Ok(y)) => x == y,
        _ => std::path::absolute(a).ok() == std::path::absolute(b).ok(),
    };
    if open_files.iter().any(|f| same(f, &chosen)) {
        return Err("Choose another file name: that file is open in Fakt-utils, and a copy is never saved over it.".into());
    }
    Ok(chosen)
}

/// `writeGeneratedFile`: the bytes written to a staged file beside the target, then moved onto it.
pub fn write_generated_file(bytes: &[u8], target: &Path, suffix: &str) -> std::io::Result<PathBuf> {
    let target = std::path::absolute(target)?;
    let parent = target
        .parent()
        .ok_or_else(|| std::io::Error::other("The selected output path has no parent directory."))?;
    let staged = staged_file(parent, suffix)?;
    let result = std::fs::write(&staged, bytes).and_then(|_| std::fs::rename(&staged, &target));
    let _ = std::fs::remove_file(&staged);
    result.map(|_| target)
}

fn staged_file(parent: &Path, suffix: &str) -> std::io::Result<PathBuf> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let seed = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    for n in 0..100u128 {
        let p = parent.join(format!(".peppol-utils-output-{}{suffix}", seed.wrapping_add(n * 7919) % 10_000_000_000_000));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(_) => return Ok(p),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("Could not create a staged output file."))
}

/// `convertToPdf`: a Factur-X (or ZUGFeRD XRECHNUNG) PDF made from the XML, written to `target`.
pub fn convert_to_pdf(xml: &[u8], target: &Path, xrechnung: bool) -> Result<Value, String> {
    let pdf = if xrechnung {
        fakt_core::facturx_pdf::convert_to_zugferd_xrechnung(xml)
    } else {
        fakt_core::facturx_pdf::convert_to_facturx(xml)
    }
    .map_err(|e| e.to_string())?;
    let declared = fakt_core::document::summarize(xml, &Default::default()).map_err(|e| e.to_string())?.guideline_id;
    let lost = if fakt_core::analyze::is_ubl_syntax(xml) { lost_in_facturx(xml, &pdf, target)? } else { Vec::new() };
    let specification = if xrechnung {
        fakt_core::facturx_pdf::xrechnung_specification(&declared)
    } else {
        fakt_core::facturx_pdf::facturx_specification(&declared)
    }
    .map_err(|e| e.to_string())?;
    let path = write_generated_file(&pdf, target, ".pdf").map_err(|e| e.to_string())?;
    Ok(json!({
        "path": path.display().to_string(),
        "name": path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        "title": if xrechnung { "Convert to ZUGFeRD XRECHNUNG PDF" } else { "Convert to Factur-X / ZUGFeRD PDF" },
        "text": facturx_copy_text(&declared, &specification, &lost, xrechnung),
        "lost": lost,
    }))
}

/// `lostInFacturx`: what of the UBL is not in the CII the PDF carries (BT-24 has its own sentence).
fn lost_in_facturx(ubl: &[u8], pdf: &[u8], target: &Path) -> Result<Vec<String>, String> {
    let target = std::path::absolute(target).map_err(|e| e.to_string())?;
    let folder = target.parent().unwrap_or(Path::new("."));
    // Not named .pdf: a program that watches the folder must not take it for the result.
    let staged = staged_file(folder, ".tmp").map_err(|e| e.to_string())?;
    let result = (|| {
        std::fs::write(&staged, pdf).map_err(|e| e.to_string())?;
        let cii = fakt_core::pdf::extract_primary_xml(&staged).map_err(|e| e.to_string())?;
        fakt_core::convert::loss::content_lost_by_conversion(ubl, &cii).map_err(|e| e.to_string())
    })();
    let _ = std::fs::remove_file(&staged);
    Ok(result?.into_iter().filter(|v| !v.starts_with("CustomizationID: ")).collect())
}

/// `convertUblToCii` / `convertCiiToUbl`: the converted XML for a new tab, its suggested file and
/// what the conversion left out.
pub fn convert_syntax(xml: &[u8], source: &Path, to: &str) -> Result<Value, String> {
    let (converted, suggested) = match to {
        "CII" => {
            let r = fakt_core::convert::convert_ubl_to_cii_content(source, xml).map_err(|e| e.to_string())?;
            (r.xml, r.suggested_output_path)
        }
        "UBL" => {
            let r = fakt_core::convert::convert_cii_to_ubl_content(source, xml).map_err(|e| e.to_string())?;
            (r.xml, r.suggested_output_path)
        }
        other => return Err(format!("Unknown conversion target {other}.")),
    };
    let lost = fakt_core::convert::loss::content_lost_by_conversion(xml, &converted).map_err(|e| e.to_string())?;
    let from = if to == "CII" { "UBL" } else { "CII" };
    Ok(json!({
        "xml": String::from_utf8_lossy(&converted),
        "suggestedPath": suggested.display().to_string(),
        "title": format!("Converted {to}"),
        "syntax": to,
        "lost": lost,
        "lostTitle": format!("The {to} leaves out part of the invoice"),
        "lostText": if lost.is_empty() { String::new() } else { lost_content_warning(from, to, &lost) },
        "announce": format!("Converted {from} to {to}. Review or save the result from the Converted {to} tab."),
    }))
}

/// `saveAnonymizedCopy`: the anonymized XML, or a Factur-X PDF drawn from it, written to `target`.
pub fn anonymized_copy(xml: &[u8], target: &Path, pdf: bool) -> Result<Value, String> {
    if pdf && syntax_of(xml) != Some("CII") {
        return Err("A Factur-X PDF carries CII XML; save the anonymized copy of a UBL invoice as .xml.".into());
    }
    let bytes = if pdf {
        fakt_core::facturx_pdf::anonymize_to_facturx(xml)
    } else {
        fakt_core::anonymize::anonymize_xml(xml)
    }
    .map_err(|e| e.to_string())?;
    let path = write_generated_file(&bytes, target, if pdf { ".pdf" } else { ".xml" }).map_err(|e| e.to_string())?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(json!({
        "path": path.display().to_string(),
        "announce": format!("Saved an anonymized copy as {name}{}", if pdf { " (Factur-X PDF drawn from the anonymized XML)." } else { "." }),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn lists_at_most_eight_lost_values() {
        assert_eq!(lost_content_list(&s(&["a", "b"])), "• a\n• b");
        let eight = s(&["1", "2", "3", "4", "5", "6", "7", "8"]);
        assert_eq!(lost_content_list(&eight).lines().count(), 8);
        let nine = s(&["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        assert!(lost_content_list(&nine).ends_with("• 7\n• and 2 more"));
    }

    #[test]
    fn copy_text_names_another_specification() {
        let en = "urn:cen.eu:en16931:2017";
        assert_eq!(facturx_copy_text(en, en, &[], false), "Its pages are drawn from the CII XML it carries. It has not been validated yet.");
        let peppol = "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0";
        assert!(facturx_copy_text(peppol, en, &[], false)
            .ends_with("The PDF names EN 16931 as its specification (BT-24). The invoice names urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0."));
        let xr = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
        let text = facturx_copy_text(xr, xr, &s(&["Note: a"]), true);
        assert!(text.contains("That XML meets the XRechnung rules; the PDF has not been validated yet."));
        assert!(text.contains("It has the ZUGFeRD profile XRECHNUNG, for Germany"));
        assert!(text.ends_with("These values of the UBL are not in the PDF:\n\n• Note: a"));
        assert!(facturx_copy_text(en, xr, &[], true).ends_with("The PDF names XRechnung 3.0 as its specification (BT-24). The invoice names urn:cen.eu:en16931:2017."));
        let ext = "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended";
        assert!(facturx_copy_text(en, ext, &[], false).contains("The PDF names Factur-X EXTENDED"));
    }

    #[test]
    fn default_names_follow_the_java_app() {
        assert_eq!(pdf_copy_name("invoice.ubl.xml", false), "invoice.ubl-facturx.pdf");
        assert_eq!(pdf_copy_name("invoice", true), "invoice-xrechnung.pdf");
        assert_eq!(anonymized_name("a.pdf", true), "a-anonymized.pdf");
        assert_eq!(anonymized_name("a.b.xml", false), "a.b-anonymized.xml");
        assert_eq!(anonymized_name(".hidden", false), ".hidden-anonymized.xml");
    }

    #[test]
    fn new_file_target_adds_the_extension_and_spares_open_files() {
        let dir = std::env::temp_dir().join(format!("fakt-actions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("taken.pdf"), b"x").unwrap();
        assert_eq!(new_file_target(&dir.join("new"), ".pdf", &[]).unwrap(), dir.join("new.pdf"));
        assert!(new_file_target(&dir.join("taken"), ".pdf", &[]).unwrap_err().contains("taken.pdf exists already"));
        assert!(new_file_target(&dir.join("taken.pdf"), ".pdf", &[dir.join("taken.pdf")]).unwrap_err().contains("open in Fakt-utils"));
        let written = write_generated_file(b"abc", &dir.join("taken.pdf"), ".pdf").unwrap();
        assert_eq!(std::fs::read(written).unwrap(), b"abc");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn conversion_reasons_follow_the_selected_syntax() {
        let cii = br#"<rsm:CrossIndustryInvoice xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"/>"#;
        let r = conversion_reasons(cii, false, true);
        assert_eq!(r["syntax"], "CII");
        assert_eq!(r["ublToCii"], "the open XML is CII; available when it is UBL");
        assert!(r["ciiToUbl"].is_null());
        assert_eq!(r["toFacturx"], "this invoice is a hybrid PDF already");
        let r = conversion_reasons(cii, true, true);
        assert!(r["toFacturx"].is_null());
        assert_eq!(r["ublToCii"], "this output is CII; available when it is UBL");
        let r = conversion_reasons(b"<x/>", false, false);
        assert_eq!(r["toFacturx"], "available when the XML is CII or UBL");
        assert_eq!(r["anonymize"], "Available for a CII or UBL invoice");
    }

    fn test_ubl(country: fakt_core::test_invoice::Country, format: fakt_core::test_invoice::Format) -> Vec<u8> {
        use fakt_core::test_invoice::*;
        let date = fakt_core::date::Date::new(2026, 12, 8);
        TestInvoice::new(country, format, processes(country, format, false)[0], false, "TEST-1", date, "TEST-0", date, country.sample_lines(), vec![])
            .unwrap()
            .to_ubl()
    }

    fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fakt-desktop-actions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn converts_ubl_to_a_facturx_pdf_and_back_to_ubl_through_cii() {
        use fakt_core::test_invoice::{Country, Format};
        let dir = folder("convert");
        let ubl = test_ubl(Country::France, Format::FacturxEn16931);
        let source = dir.join("invoice.xml");
        std::fs::write(&source, &ubl).unwrap();

        let copy = convert_to_pdf(&ubl, &dir.join("invoice-facturx.pdf"), false).unwrap();
        assert_eq!(copy["name"], "invoice-facturx.pdf");
        assert!(copy["text"].as_str().unwrap().starts_with("Its pages are drawn from the CII XML it carries. It has not been validated yet."));
        let pdf = dir.join("invoice-facturx.pdf");
        let carried = fakt_core::pdf::extract_primary_xml(&pdf).unwrap();
        assert_eq!(syntax_of(&carried), Some("CII"));
        // Only the PDF is left in the folder: no staged file stays behind.
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        names.sort();
        assert_eq!(names, ["invoice-facturx.pdf", "invoice.xml"]);

        let cii = convert_syntax(&ubl, &source, "CII").unwrap();
        assert_eq!(cii["title"], "Converted CII");
        assert_eq!(cii["suggestedPath"], dir.join("invoice.cii.xml").display().to_string());
        let back = convert_syntax(cii["xml"].as_str().unwrap().as_bytes(), &source, "UBL").unwrap();
        assert_eq!(back["suggestedPath"], dir.join("invoice.ubl.xml").display().to_string());
        assert_eq!(syntax_of(back["xml"].as_str().unwrap().as_bytes()), Some("UBL"));
        assert_eq!(back["announce"], "Converted CII to UBL. Review or save the result from the Converted UBL tab.");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn makes_a_zugferd_xrechnung_pdf() {
        use fakt_core::test_invoice::{Country, Format};
        let dir = folder("xrechnung");
        let ubl = test_ubl(Country::Germany, Format::XrechnungUbl);
        let copy = convert_to_pdf(&ubl, &dir.join("x-xrechnung.pdf"), true).unwrap();
        assert_eq!(copy["title"], "Convert to ZUGFeRD XRECHNUNG PDF");
        assert!(copy["text"].as_str().unwrap().contains("It has the ZUGFeRD profile XRECHNUNG, for Germany"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn anonymized_copies_as_xml_and_as_facturx_pdf() {
        use fakt_core::test_invoice::{Country, Format};
        let dir = folder("anonymize");
        let ubl = test_ubl(Country::France, Format::FacturxEn16931);
        let xml = anonymized_copy(&ubl, &dir.join("a-anonymized.xml"), false).unwrap();
        assert_eq!(xml["announce"], "Saved an anonymized copy as a-anonymized.xml.");
        assert_ne!(std::fs::read(dir.join("a-anonymized.xml")).unwrap(), ubl);
        assert_eq!(
            anonymized_copy(&ubl, &dir.join("b.pdf"), true).unwrap_err(),
            "A Factur-X PDF carries CII XML; save the anonymized copy of a UBL invoice as .xml."
        );
        let cii = fakt_core::convert::convert_ubl_to_cii_content(Path::new("a.xml"), &ubl).unwrap().xml;
        let pdf = anonymized_copy(&cii, &dir.join("a-anonymized.pdf"), true).unwrap();
        assert_eq!(pdf["announce"], "Saved an anonymized copy as a-anonymized.pdf (Factur-X PDF drawn from the anonymized XML).");
        assert_eq!(syntax_of(&fakt_core::pdf::extract_primary_xml(&dir.join("a-anonymized.pdf")).unwrap()), Some("CII"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
