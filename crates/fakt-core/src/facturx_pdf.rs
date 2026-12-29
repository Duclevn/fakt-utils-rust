//! Factur-X and ZUGFeRD PDFs made from invoice XML: `convertToFacturx`, `convertToZugferdXRechnung`
//! and `anonymizeToFacturx` of the Java `FacturxService`, with the CII checks of
//! `FacturxConversionSupport`. The pages are the visualization of the CII.

use crate::anonymize::{Anonymized, strip};
use crate::dom::{Document, Element, Node};
use crate::visualize::Locale;
use crate::xml::XmlDocument;
use crate::{Result, ValidationIssue};
use regex::Regex;
use std::sync::LazyLock;

const EN_16931: &str = "urn:cen.eu:en16931:2017";
const CAC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";

/// The specification identifier (BT-24) of XRechnung 3.0.
pub const XRECHNUNG_3_0: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";

/// Factur-X and ZUGFeRD 2, also in the spellings of their first releases.
static FACTURX_PROFILE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:urn:cen\.eu:en16931:2017[#:](?:compliant|conformant)[#:])?(?:urn:)?(?:factur-x\.eu:1p0|zugferd\.de:2p[0-9]):(?:minimum|basicwl|basic|en16931|comfort|extended)$",
    )
    .unwrap()
});
static XRECHNUNG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^urn:cen\.eu:en16931:2017#compliant#urn:(?:xoev-de|xeinkauf\.de):kosit:(?:standard:)?xrechnung_[0-9]+\.[0-9]+$").unwrap());
static BASIC_OR_EN16931: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^.*:(?:basic|en16931|comfort)$").unwrap());

/// Java's `toLowerCase(Locale.ROOT)` for these identifiers.
fn lower(s: &str) -> String {
    s.to_lowercase()
}

/// `FacturxConversionSupport.facturxSpecification`.
pub fn facturx_specification(specification: &str) -> Result<String> {
    let value = strip(specification);
    let key = lower(value);
    if key == EN_16931 || FACTURX_PROFILE.is_match(&key) {
        return Ok(value.to_string());
    }
    if key.starts_with(&format!("{EN_16931}#")) && key.contains("#conformant#") {
        return Ok(format!("{EN_16931}#conformant#urn:factur-x.eu:1p0:extended"));
    }
    if key.starts_with(&format!("{EN_16931}#compliant#")) {
        // XRechnung is a Factur-X profile of its own.
        return Ok(if XRECHNUNG.is_match(&key) { value.to_string() } else { EN_16931.to_string() });
    }
    if value.is_empty() {
        Err(facturx!(FACTURX_PROFILE, "A Factur-X PDF needs an invoice that names its specification (BT-24)."))
    } else {
        Err(facturx!(FACTURX_PROFILE, "A Factur-X PDF needs an invoice that follows EN 16931. This one names {} (BT-24).", value))
    }
}

/// `FacturxConversionSupport.xrechnungSpecification`.
pub fn xrechnung_specification(specification: &str) -> Result<String> {
    let value = strip(specification);
    let key = lower(value);
    let restriction = XRECHNUNG.is_match(&key)
        || key == EN_16931
        || key.starts_with(&format!("{EN_16931}#compliant#")) && !key.contains("#conformant#")
        || FACTURX_PROFILE.is_match(&key) && BASIC_OR_EN16931.is_match(&key);
    if restriction {
        return Ok(XRECHNUNG_3_0.to_string());
    }
    if value.is_empty() {
        Err(facturx!(XRECHNUNG_PROFILE, "A ZUGFeRD XRECHNUNG PDF needs an invoice that names its specification (BT-24)."))
    } else {
        Err(facturx!(
            XRECHNUNG_PROFILE,
            "XRechnung takes an invoice that follows EN 16931 without extensions. This one names {} (BT-24). No ZUGFeRD XRECHNUNG PDF was made.",
            value
        ))
    }
}

/// `FacturxConversionSupport.xrechnungRefusal`: the XRechnung rules the invoice fails.
pub fn xrechnung_refusal(failures: &[&ValidationIssue]) -> String {
    let mut m = String::from(
        "This invoice does not meet XRechnung 3.0, so no ZUGFeRD XRECHNUNG PDF was made. Nothing is filled in for it: add what is missing to the invoice and convert again.",
    );
    for (shown, f) in failures.iter().enumerate() {
        if shown == 12 {
            m.push_str(&format!("\n- and {} more.", failures.len() - shown));
            break;
        }
        m.push_str("\n- ");
        if !strip(&f.code).is_empty() {
            m.push_str(&f.code);
            m.push_str(": ");
        }
        m.push_str(strip(&f.message));
    }
    m
}

fn elements_named<'a>(e: &'a Element, ns: Option<&str>, local: &str, out: &mut Vec<&'a Element>) {
    for c in e.child_elements() {
        if c.local == local && ns.is_none_or(|n| c.ns == n) {
            out.push(c);
        }
        elements_named(c, ns, local, out);
    }
}

/// en16931-ubl2cii leaves this content out without a word, and the totals can still add up: groups
/// of the UBL extensions, and all but the last of several preceding invoices (BG-3).
fn refuse_lost_ubl_content(ubl: &Document) -> Result<()> {
    let root = ubl.root().expect("a root element");
    for (name, what) in [
        ("SubInvoiceLine", "sub-lines"),
        ("SubCreditNoteLine", "sub-lines"),
        ("BillingReferenceLine", "references to other lines"),
        ("PrepaidPayment", "payment details"),
    ] {
        let mut found = Vec::new();
        if root.local == name && root.ns == CAC_NS {
            found.push(root);
        }
        elements_named(root, Some(CAC_NS), name, &mut found);
        if !found.is_empty() {
            return Err(facturx!(
                CONVERSION_LOSS,
                "This invoice has {} (cac:{}), which the conversion to CII cannot keep. No Factur-X PDF was made.",
                what,
                name
            ));
        }
    }
    let mut different = std::collections::HashSet::new();
    // In document order: the ones under the root first where they come first.
    fn walk<'a>(e: &'a Element, depth: usize, out: &mut Vec<(&'a Element, bool)>) {
        for c in e.child_elements() {
            if c.local == "BillingReference" && c.ns == CAC_NS {
                out.push((c, depth == 0));
            }
            walk(c, depth + 1, out);
        }
    }
    let mut earlier = Vec::new();
    walk(root, 0, &mut earlier);
    for (e, under_root) in earlier {
        if different.len() >= 2 {
            break;
        }
        if !under_root {
            return Err(facturx!(
                LINE_REFERENCE,
                "This invoice has a line that refers to an earlier invoice (cac:BillingReference), which the conversion to CII cannot keep. No Factur-X PDF was made.",
            ));
        }
        different.insert(crate::convert::loss::text(e));
    }
    if different.len() > 1 {
        return Err(facturx!(
            MULTIPLE_REFERENCES,
            "This invoice refers to several earlier invoices (cac:BillingReference), and the conversion to CII keeps only one. No Factur-X PDF was made.",
        ));
    }
    Ok(())
}

/// The path (child indexes among all nodes) of the first element named `local` in document order.
fn find_path(e: &Element, local: &str, path: &mut Vec<usize>) -> bool {
    for (i, c) in e.children.iter().enumerate() {
        if let Node::Element(c) = c {
            path.push(i);
            if c.local == local || find_path(c, local, path) {
                return true;
            }
            path.pop();
        }
    }
    false
}

fn at_path<'a>(mut e: &'a mut Element, path: &[usize]) -> &'a mut Element {
    for &i in path {
        let Node::Element(c) = &mut e.children[i] else { unreachable!() };
        e = c;
    }
    e
}

/// `FacturxConversionSupport.ciiForPdf`: `xml` as CII whose specification (BT-24) `specification_of`
/// decides; nothing else changes.
fn cii_for_pdf(xml: &[u8], specification_of: fn(&str) -> Result<String>) -> Result<Vec<u8>> {
    let cii = {
        let parsed = XmlDocument::parse(xml)?;
        let doc = parsed.doc();
        if crate::convert::is_ubl_root(doc) {
            let specification = crate::pint::specification(doc);
            if crate::pint::is_pint(&specification) {
                // Refused here with the reason that names the PDF, not later with the one that names CII.
                specification_of(&specification)?;
            }
            refuse_lost_ubl_content(&Document::from_roxmltree(doc))?;
            Some(crate::convert::convert_ubl_to_cii_content(std::path::Path::new("invoice.xml"), xml)?.xml)
        } else if crate::document::require_xml_within_limit(xml).is_ok() && crate::convert::is_cii_syntax_document(doc) {
            None
        } else {
            return Err(facturx!(NOT_INVOICE, "A Factur-X PDF can be made from a CII invoice or a UBL invoice or credit note."));
        }
    };
    let source = cii.as_deref().unwrap_or(xml);
    let parsed = XmlDocument::parse(source)?;
    let mut document = Document::from_roxmltree(parsed.doc());
    let root = document.root_mut().expect("a root element");
    let mut ctx = Vec::new();
    let id_path = if root.local == "GuidelineSpecifiedDocumentContextParameter" || find_path(root, "GuidelineSpecifiedDocumentContextParameter", &mut ctx) {
        let c = at_path(root, &ctx);
        let mut idp = Vec::new();
        find_path(c, "ID", &mut idp).then(|| {
            let mut p = ctx.clone();
            p.extend(idp);
            p
        })
    } else {
        None
    };
    let declared = id_path.as_ref().map(|p| strip(&at_path(root, p).text_content()).to_string()).unwrap_or_default();
    let wanted = specification_of(&declared)?;
    if wanted != declared
        && let Some(p) = &id_path
    {
        at_path(root, p).set_text_content(&wanted);
    }
    // Written again even without a change: the attached file is UTF-8 whatever the source's encoding was.
    let changed = crate::dom::serialize(&document, false).into_bytes();
    crate::document::require_xml_within_limit(&changed)?;
    Ok(changed)
}

/// `FacturxConversionSupport.ciiForFacturx`.
pub fn cii_for_facturx(xml: &[u8]) -> Result<Vec<u8>> {
    cii_for_pdf(xml, facturx_specification)
}

/// `FacturxConversionSupport.ciiForXRechnungPdf`.
pub fn cii_for_xrechnung_pdf(xml: &[u8]) -> Result<Vec<u8>> {
    cii_for_pdf(xml, xrechnung_specification)
}

/// `FacturxService.convertToFacturx`: a Factur-X PDF built from a CII invoice or a UBL invoice or
/// credit note. The pages are the visualization of the CII, which is attached.
pub fn convert_to_facturx(xml: &[u8]) -> Result<Vec<u8>> {
    convert_to_facturx_in(xml, Locale::EnGb)
}

/// The same with the pages in another language.
pub fn convert_to_facturx_in(xml: &[u8], locale: Locale) -> Result<Vec<u8>> {
    crate::document::require_xml_within_limit(xml)?;
    let cii = cii_for_facturx(xml)?;
    crate::pdf_save::create_facturx_from_rendered_pdf(&crate::visualize::invoice_pages_in(&cii, locale)?, &cii)
}

/// `FacturxService.convertToZugferdXRechnung`: a ZUGFeRD PDF with the profile XRECHNUNG; the CII
/// must pass the XRechnung rules in force.
pub fn convert_to_zugferd_xrechnung(xml: &[u8]) -> Result<Vec<u8>> {
    convert_to_zugferd_xrechnung_in(xml, Locale::EnGb)
}

/// The same with the pages in another language.
pub fn convert_to_zugferd_xrechnung_in(xml: &[u8], locale: Locale) -> Result<Vec<u8>> {
    crate::document::require_xml_within_limit(xml)?;
    let cii = cii_for_xrechnung_pdf(xml)?;
    let report = crate::validate_xml(&cii, "xrechnung.xml", crate::ValidationProfile::Default, "");
    let failures: Vec<&ValidationIssue> = report.issues().iter().filter(|i| i.fatal() || i.error()).collect();
    if !failures.is_empty() {
        return Err(facturx!(XRECHNUNG_VALIDATION, "{}", xrechnung_refusal(&failures)));
    }
    crate::pdf_save::create_facturx_from_rendered_pdf(&crate::visualize::invoice_pages_in(&cii, locale)?, &cii)
}

/// `FacturxService.anonymizeToFacturx`: a new Factur-X PDF whose pages are drawn from the anonymized
/// CII; nothing of an original PDF is reused.
pub fn anonymize_to_facturx(cii_xml: &[u8]) -> Result<Anonymized> {
    anonymize_to_facturx_in(cii_xml, Locale::EnGb)
}

/// The same with the pages in another language.
pub fn anonymize_to_facturx_in(cii_xml: &[u8], locale: Locale) -> Result<Anonymized> {
    crate::document::require_xml_within_limit(cii_xml)?;
    let Anonymized { bytes: anonymized, review } = crate::anonymize::anonymize(cii_xml)?;
    if !crate::analyze::is_cii_syntax(&anonymized) {
        return Err(facturx!(ANONYMIZE_UBL, "A Factur-X PDF carries CII XML; save the anonymized copy of a UBL invoice as XML."));
    }
    let pages = crate::visualize::invoice_pages_in(&anonymized, locale)?;
    Ok(Anonymized { bytes: crate::pdf_save::create_facturx_from_rendered_pdf(&pages, &anonymized)?, review })
}
