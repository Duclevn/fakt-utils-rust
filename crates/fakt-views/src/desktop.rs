//! What the window shows of an invoice, which links it opens, and the news of other versions.
use crate::{Language, actions, overview, peppol_view};
use fakt_core::{
    document::FacturxDocument,
    update_check::{self, UpdateNotice},
};

/// Only accept HTTPS pages without embedded credentials. The caller handles opening a browser.
pub fn is_https_link(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https")
        || url.chars().any(|c| c.is_control() || c.is_whitespace() || matches!(c, '\\' | '<' | '>' | '"' | '{' | '}' | '|' | '^' | '`'))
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
    host.trim_end_matches('.')
        .split('.')
        .all(|label| !label.is_empty() && !label.starts_with('-') && !label.ends_with('-') && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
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
    Edited { document: &'a FacturxDocument, xml: &'a [u8] },
    Standalone(&'a [u8]),
    Output { syntax: actions::Syntax, xml: &'a [u8] },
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
    Ok(InvoiceView { analysis, overview, peppol })
}

pub fn update_notice(lang: Language, released: &str, installed: &str, store: bool) -> Result<UpdateNotice, String> {
    let mut notice = UpdateNotice::of(released, installed, store).map_err(|_| lang.text("invalid.version").to_owned())?;
    let known = update_check::is_version(installed);
    let installed = format!("R{installed}");
    let released = format!("R{released}");
    if notice.page.is_none() {
        notice.header = lang.text("fakt.utils.is.up.to.date").into();
        notice.text = lang.format("you.have.format", &[&installed, &released]);
    } else {
        let have = if known { lang.format("updates.installed", &[&installed]) } else { lang.text("this.is.a.development.build").into() };
        notice.header = lang.format("is.available.format", &[&released]);
        notice.text =
            lang.format(if store { "your.copy.comes.from.the.microsoft.store.format" } else { "nothing.is.downloaded.until.you.choose.a.format" }, &[&have]);
        notice.button = lang.text(if store { "open.the.store.page" } else { "open.the.download.page" }).into();
    }
    Ok(notice)
}

/// Blocking, only when requested by the user.
pub fn check_for_updates(lang: Language) -> Result<UpdateNotice, String> {
    match update_check::newest_release(fakt_core::VERSION)? {
        Some(released) => update_notice(lang, &released, fakt_core::VERSION, update_check::is_store_install()),
        None => Ok(no_release(lang)),
    }
}

/// There is nothing to compare this version with, which is no fault of anybody's.
fn no_release(lang: Language) -> UpdateNotice {
    let have = lang.format("updates.installed", &[fakt_core::DISPLAY_VERSION]);
    UpdateNotice { header: lang.text("updates.none").into(), text: format!("{have} {}", lang.text("updates.none.text")), button: String::new(), page: None }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opens_only_https_links() {
        assert!(is_https_link("https://github.com/Duclevn/fakt-utils-rust/releases/tag/R2.4.9"));
        assert!(is_https_link("https://apps.microsoft.com/detail/9n5h0wng3qsj"));
        assert!(!is_https_link("http://example.com/"));
        assert!(!is_https_link("file:///etc/passwd"));
        assert!(!is_https_link("https://user@host/"));
        assert!(!is_https_link("https:///path"));
        assert!(!is_https_link("https://a b/"));
    }

    #[test]
    fn edited_xml_drives_peppol() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("invoice.xml");
        std::fs::write(&path, include_bytes!("../../fakt-core/tests/data/anonymize-cii.xml")).unwrap();
        let doc = fakt_core::document::open(&path, false).unwrap();
        let xml=br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2" xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2"><cbc:CustomizationID>urn:cen.eu:en16931:2017</cbc:CustomizationID><cbc:ProfileID>urn:example:new</cbc:ProfileID></Invoice>"#;
        let edited = invoice_view(Language::En, Selection::Edited { document: &doc, xml }).unwrap();
        assert!(edited.peppol.process.contains("urn:example:new"));
        assert!(edited.peppol.document_type.contains("Invoice"));
        let output = invoice_view(Language::En, Selection::Output { syntax: actions::Syntax::Ubl, xml }).unwrap();
        assert_eq!(output.overview.format[0].value, "UBL XML");
    }
    #[test]
    fn update_notice_keeps_rust_release_and_store_links() {
        for store in [true, false] {
            for installed in ["2.4.9-RC1", "2.4.9", "dev"] {
                let expected = UpdateNotice::of("2.4.9", installed, store).unwrap();
                assert_eq!(update_notice(Language::En, "2.4.9", installed, store).unwrap(), expected);
                assert_eq!(update_notice(Language::Fr, "2.4.9", installed, store).unwrap().page, expected.page);
            }
        }
    }
}
