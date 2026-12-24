//! Non-windowing helpers for opening, saving, and About.
use crate::{Language, actions, change_log, overview, peppol_view};
use fakt_core::{
    document::{self, FacturxDocument, InvoiceSourceType},
    pdf_save::{self, SaveOptions, SaveResult},
    update_check::{self, UpdateNotice},
};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InitialFile {
    Open(PathBuf),
    Missing(PathBuf),
    None,
}

/// Pass arguments after the executable name. Native OS strings preserve Unicode on Windows.
pub fn initial_file(args: impl IntoIterator<Item = impl Into<OsString>>) -> InitialFile {
    let mut missing = InitialFile::None;
    for arg in args {
        let raw = arg.into();
        let path = match raw.to_str() {
            Some(s) => PathBuf::from(s.trim()),
            None => PathBuf::from(raw),
        };
        if !is_pdf(&path)
            && !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("xml"))
        {
            continue;
        }
        if path.is_file() {
            return InitialFile::Open(path);
        }
        if missing == InitialFile::None {
            missing = InitialFile::Missing(path);
        }
    }
    missing
}

fn is_pdf(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Only accept HTTPS pages without embedded credentials. The caller handles opening a browser.
pub fn is_https_link(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https")
        || url.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '\\' | '<' | '>' | '"' | '{' | '}' | '|' | '^' | '`')
        })
    {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match authority.rsplit_once(':') {
        Some((host, port)) if !authority.ends_with(']') && port.parse::<u16>().is_ok() => host,
        _ => authority,
    };
    if let Some(ip) = host.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        return ip.parse::<std::net::Ipv6Addr>().is_ok();
    }
    host.trim_end_matches('.').split('.').all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    })
}

#[derive(Debug, Clone)]
pub struct InvoiceView {
    pub analysis: fakt_core::analyze::XmlInvoiceAnalysis,
    pub overview: overview::Overview,
    pub peppol: peppol_view::Invoice,
}

/// The selected tab. A generated output retains its original tab syntax while edited.
#[derive(Debug, Clone, Copy)]
pub enum Selection<'a> {
    Opened(&'a FacturxDocument),
    Edited {
        document: &'a FacturxDocument,
        xml: &'a [u8],
    },
    Standalone(&'a [u8]),
    Output {
        syntax: actions::Syntax,
        xml: &'a [u8],
    },
}

pub fn invoice_view(lang: Language, selection: Selection<'_>) -> fakt_core::Result<InvoiceView> {
    let (source, xml, format) = match selection {
        Selection::Opened(doc) => (Some(doc), doc.original_xml.as_slice(), doc.format_name()),
        Selection::Edited { document, xml } => (Some(document), xml, document.format_name()),
        Selection::Standalone(xml) => (None, xml, "Standalone XML"),
        Selection::Output { syntax, xml } => (
            None,
            xml,
            match syntax {
                actions::Syntax::Cii => "CII XML",
                actions::Syntax::Ubl => "UBL XML",
            },
        ),
    };
    let mut analysis = fakt_core::analyze::analyze_xml(xml)?;
    if let Selection::Opened(doc) = selection {
        analysis.summary = doc.summary.clone();
    }
    let peppol = peppol_view::invoice(lang, &analysis, source)?;
    let overview = overview::overview(lang, &analysis, format);
    Ok(InvoiceView {
        analysis,
        overview,
        peppol,
    })
}

pub fn copy_target(
    lang: Language,
    source: &Path,
    chosen: &Path,
    open: &[PathBuf],
) -> fakt_core::Result<PathBuf> {
    let mut files = open.to_vec();
    files.push(source.to_owned());
    actions::new_file_target(
        lang,
        chosen,
        if is_pdf(source) { ".pdf" } else { ".xml" },
        &files,
    )
}

/// A signed save refusal remains a typed `FaktError::SignedPdfSave`.
pub fn save_invoice(
    lang: Language,
    doc: &FacturxDocument,
    xml: &[u8],
    copy: Option<&Path>,
    options: SaveOptions,
    open: &[PathBuf],
) -> fakt_core::Result<SaveResult> {
    let Some(chosen) = copy else {
        return document::save_invoice_with(doc, xml, options);
    };
    let path = copy_target(lang, &doc.source_path, chosen, open)?;
    match doc.source_type {
        InvoiceSourceType::Pdf => save_pdf_copy(&doc.source_path, &path, xml, options),
        InvoiceSourceType::Xml => document::overwrite_xml(&path, xml, options),
    }
}

/// The source PDF with the edited XML, written to `target`: the source is copied next to the target,
/// saved there and only then moved into place, so a refused save leaves no file behind.
fn save_pdf_copy(
    source: &Path,
    target: &Path,
    xml: &[u8],
    options: fakt_core::pdf_save::SaveOptions,
) -> fakt_core::Result<fakt_core::pdf_save::SaveResult> {
    let staged = fakt_core::pdf_save::create_save_temp_pdf(target)?;
    let result = std::fs::copy(source, &staged)
        .map_err(fakt_core::FaktError::from)
        .and_then(|_| fakt_core::pdf_save::overwrite_pdf(&staged, xml, options))
        .and_then(|r| {
            fakt_core::atomic::replace(&staged, target)?;
            Ok(fakt_core::pdf_save::SaveResult {
                output_path: target.to_path_buf(),
                report: r.report,
            })
        });
    if result.is_err() {
        let _ = std::fs::remove_file(&staged);
    }
    result.map_err(|error| match error {
        // The recovery dialog must reference the signed original, never the deleted staging file.
        fakt_core::FaktError::SignedPdfSave {
            message, report, ..
        } => fakt_core::FaktError::SignedPdfSave {
            source_pdf: source.to_owned(),
            message,
            report,
        },
        other => other,
    })
}

pub fn save_unsigned_copy(
    lang: Language,
    source: &Path,
    xml: &[u8],
    chosen: &Path,
    open: &[PathBuf],
) -> fakt_core::Result<SaveResult> {
    let path = copy_target(lang, source, chosen, open)?;
    pdf_save::save_unsigned_facturx_copy(source, xml, &path, SaveOptions::ALLOW_INVALID_SCHEMATRON)
}

/// Save exactly the bytes being previewed, without a process-wide cache.
pub fn save_visualization(
    lang: Language,
    bytes: &[u8],
    chosen: &Path,
    open: &[PathBuf],
) -> fakt_core::Result<PathBuf> {
    let path = actions::new_file_target(lang, chosen, ".pdf", open)?;
    Ok(actions::write_generated_file(bytes, &path)?)
}

#[derive(Debug, Clone)]
pub struct About {
    pub version: &'static str,
    pub runtime: String,
    pub libraries: Vec<String>,
    pub change_log: Vec<change_log::Release>,
}

/// Runtime and bundled dependencies belong to the final application build.
pub fn about_info(runtime: String, libraries: Vec<String>) -> About {
    About {
        version: fakt_core::DISPLAY_VERSION,
        runtime,
        libraries,
        change_log: change_log::load(),
    }
}

pub fn update_notice(
    lang: Language,
    released: &str,
    installed: &str,
    store: bool,
) -> Result<UpdateNotice, String> {
    let mut notice = UpdateNotice::of(released, installed, store)
        .map_err(|_| lang.text("invalid.version").to_owned())?;
    let known = update_check::is_version(installed.split('-').next().unwrap_or_default());
    let installed = format!("R{installed}");
    let released = format!("R{released}");
    if notice.page.is_none() {
        notice.header = lang.text("fakt.utils.is.up.to.date").into();
        notice.text = lang.format("you.have.format", &[&installed, &released]);
    } else {
        let have = if known {
            lang.format("updates.installed", &[&installed])
        } else {
            lang.text("this.is.a.development.build").into()
        };
        notice.header = lang.format("is.available.format", &[&released]);
        notice.text = lang.format(
            if store {
                "your.copy.comes.from.the.microsoft.store.format"
            } else {
                "nothing.is.downloaded.until.you.choose.a.format"
            },
            &[&have],
        );
        notice.button = lang
            .text(if store {
                "open.the.store.page"
            } else {
                "open.the.download.page"
            })
            .into();
    }
    Ok(notice)
}

/// Blocking, only when requested by the user.
pub fn check_for_updates(lang: Language) -> Result<UpdateNotice, String> {
    match update_check::newest_release()? {
        Some(released) => update_notice(
            lang,
            &released,
            fakt_core::VERSION,
            update_check::is_store_install(),
        ),
        None => Ok(no_release(lang)),
    }
}

/// There is nothing to compare this version with, which is no fault of anybody's.
fn no_release(lang: Language) -> UpdateNotice {
    let have = lang.format("updates.installed", &[fakt_core::DISPLAY_VERSION]);
    UpdateNotice {
        header: lang.text("updates.none").into(),
        text: format!("{have} {}", lang.text("updates.none.text")),
        button: String::new(),
        page: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pdf_copy_is_written_whole_or_not_at_all() {
        let dir = std::env::temp_dir().join(format!("fakt-save-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let xml = include_bytes!("../../fakt-core/tests/data/anonymize-cii.xml");
        let source = dir.join("source.pdf");
        std::fs::write(
            &source,
            fakt_core::facturx_pdf::anonymize_to_facturx(xml).unwrap().bytes,
        )
        .unwrap();
        let before = std::fs::read(&source).unwrap();
        let target = dir.join("copy.pdf");

        // Unreadable XML is refused even with "Save anyway", and no half-written file is left.
        assert!(
            save_pdf_copy(
                &source,
                &target,
                b"<not xml",
                SaveOptions::ALLOW_INVALID_XML
            )
            .is_err()
        );
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

        let saved = save_pdf_copy(&source, &target, xml, SaveOptions::ALLOW_INVALID_XML).unwrap();
        assert_eq!(saved.output_path, target);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
        assert_eq!(std::fs::read(&source).unwrap(), before);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_copy_never_replaces_its_source_or_an_open_file() {
        let source = std::env::temp_dir().join("fakt-source.pdf");
        assert!(copy_target(Language::En, &source, &source, &[]).is_err());
        let other = std::env::temp_dir().join("fakt-open.pdf");
        assert!(copy_target(Language::En, &source, &other, std::slice::from_ref(&other)).is_err());
        let chosen = std::env::temp_dir().join("fakt-new-copy-no-extension");
        assert!(
            copy_target(Language::En, &source, &chosen, &[])
                .unwrap()
                .to_string_lossy()
                .ends_with(".pdf")
        );
    }

    #[test]
    fn opens_only_https_links() {
        assert!(is_https_link(
            "https://github.com/Duclevn/fakt-utils-rust/releases/latest"
        ));
        assert!(is_https_link(
            "https://apps.microsoft.com/detail/9n5h0wng3qsj"
        ));
        assert!(!is_https_link("http://example.com/"));
        assert!(!is_https_link("file:///etc/passwd"));
        assert!(!is_https_link("https://user@host/"));
        assert!(!is_https_link("https:///path"));
        assert!(!is_https_link("https://a b/"));
    }

    #[test]
    fn command_line_skips_unrelated_files_and_remembers_missing_invoices() {
        let dir = tempfile::tempdir().unwrap();
        let other = dir.path().join("other.txt");
        let xml = dir.path().join("facturé.XML");
        std::fs::write(&other, "").unwrap();
        std::fs::write(&xml, "").unwrap();
        let missing = dir.path().join("missing.pdf");
        assert_eq!(
            initial_file([&other, &missing]),
            InitialFile::Missing(missing.clone())
        );
        assert_eq!(
            initial_file([&other, &missing, &xml]),
            InitialFile::Open(xml)
        );
    }

    #[test]
    fn edited_xml_drives_peppol() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invoice.xml");
        std::fs::write(
            &path,
            include_bytes!("../../fakt-core/tests/data/anonymize-cii.xml"),
        )
        .unwrap();
        let doc = document::open(&path, false).unwrap();
        let xml=br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2" xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2"><cbc:CustomizationID>urn:cen.eu:en16931:2017</cbc:CustomizationID><cbc:ProfileID>urn:example:new</cbc:ProfileID></Invoice>"#;
        let edited = invoice_view(
            Language::En,
            Selection::Edited {
                document: &doc,
                xml,
            },
        )
        .unwrap();
        assert!(edited.peppol.process.contains("urn:example:new"));
        assert!(edited.peppol.document_type.contains("Invoice"));
        let output = invoice_view(
            Language::En,
            Selection::Output {
                syntax: actions::Syntax::Ubl,
                xml,
            },
        )
        .unwrap();
        assert_eq!(output.overview.format[0].value, "UBL XML");
    }
    #[test]
    fn update_notice_keeps_rust_release_and_store_links() {
        for store in [true, false] {
            for installed in ["2.4.9-RC1", "2.4.9", "dev"] {
                let expected = UpdateNotice::of("2.4.9", installed, store).unwrap();
                assert_eq!(
                    update_notice(Language::En, "2.4.9", installed, store).unwrap(),
                    expected
                );
                assert_eq!(
                    update_notice(Language::Fr, "2.4.9", installed, store)
                        .unwrap()
                        .page,
                    expected.page
                );
            }
        }
    }
}
