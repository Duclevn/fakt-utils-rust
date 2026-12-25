//! `HybridValidator`: the BR-HYBRID rules and the PDF/A-3 layer.

use crate::context::read_xml_context;
use crate::document::HybridDocument;
use crate::model::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Information,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HybridFinding {
    pub rule_id: String,
    pub severity: Severity,
    pub message: String,
    pub location: Option<String>,
}

fn f(rule: &str, severity: Severity, message: impl Into<String>, location: Option<&str>) -> HybridFinding {
    HybridFinding { rule_id: rule.to_string(), severity, message: message.into(), location: location.map(str::to_string) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayerKind {
    BrHybrid,
    PdfA3,
}

impl LayerKind {
    pub fn display_name(self) -> &'static str {
        match self {
            LayerKind::BrHybrid => "BR-HYBRID rules",
            LayerKind::PdfA3 => "PDF/A-3 conformance",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ValidationLayer {
    pub kind: LayerKind,
    pub findings: Vec<HybridFinding>,
}

/// `EHybridRuleSet`: the BR-HYBRID rules as numbered in Factur-X 1.07.2 / ZUGFeRD 2.3.2, or as
/// reworked for Factur-X 1.10 / ZUGFeRD 2.6 from 2027-01-04.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RuleSet {
    Zugferd232,
    Zugferd26,
}

impl RuleSet {
    pub fn for_date(day: (u16, u8, u8)) -> RuleSet {
        if day >= (2027, 1, 4) { RuleSet::Zugferd26 } else { RuleSet::Zugferd232 }
    }
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub country: Country,
    pub check_pdf_a3: bool,
    pub apply_de_downgrade: bool,
    pub read_xml_context: bool,
    pub limits: HybridLimits,
    pub reference_date: (u16, u8, u8),
}

const FN_FACTUR_X: &str = "factur-x.xml";
const FN_XRECHNUNG: &str = "xrechnung.xml";
const FN_ZUGFERD_LOWER: &str = "zugferd-invoice.xml";
const FN_ZUGFERD_MIXED: &str = "ZUGFeRD-invoice.xml";
const FN_UBL: &str = "factur-xubl.xml";
const FN_EDIFACT: &str = "factur-xedifact.edi";
const LOCATION_EMBEDDED_FILES: &str = "/Names/EmbeddedFiles";
const BR_FX_DE_03_RULES: [&str; 10] = [
    "BR-HYBRID-03", "BR-HYBRID-04", "BR-HYBRID-05", "BR-HYBRID-06", "BR-HYBRID-07", "BR-HYBRID-08", "BR-HYBRID-09", "BR-HYBRID-14", "BR-HYBRID-17",
    "BR-HYBRID-21",
];

fn in_filename_codelist(n: &str) -> bool {
    matches!(n, FN_FACTUR_X | FN_XRECHNUNG | FN_ZUGFERD_LOWER | FN_ZUGFERD_MIXED)
}

/// Validates a hybrid PDF. The error is an `IOException`'s message (the PDF could not be read).
pub fn validate(bytes: &[u8], settings: &Settings) -> Result<Vec<ValidationLayer>, String> {
    let rule_set = RuleSet::for_date(settings.reference_date);
    let rules26 = rule_set >= RuleSet::Zugferd26;
    let mut br = Vec::new();
    let mut doc = HybridDocument::open(bytes, settings.limits)?;
    let meta = doc.read_metadata()?;
    let attachments = doc.list_attachments()?;
    let invoice = attachments.iter().find(|a| a.is_invoice_xml && !a.bytes.is_empty());
    let xml_extractable = invoice.is_some();
    let (country, de_cross_border, finding) = resolve_country(settings, invoice);
    if let Some(fd) = finding {
        br.push(fd);
    }
    let domestic_de = country == Country::De;
    apply_br_hybrid(&mut br, &meta, country, de_cross_border, rules26);
    if rules26 {
        apply_br_hybrid26(&mut br, &meta, &attachments, &doc);
        if settings.apply_de_downgrade && domestic_de {
            for x in br.iter_mut() {
                if x.severity == Severity::Error && BR_FX_DE_03_RULES.contains(&x.rule_id.as_str()) {
                    x.severity = Severity::Warning;
                }
            }
        }
    }
    let mut layers = vec![ValidationLayer { kind: LayerKind::BrHybrid, findings: br }];
    if settings.check_pdf_a3 {
        let error = |v: verapdf::Finding| HybridFinding { rule_id: v.code, severity: Severity::Error, message: v.message, location: v.location };
        let mut pdfa: Vec<HybridFinding> = verapdf::validate(bytes).into_iter().map(error).collect();
        if !rules26 && settings.apply_de_downgrade && domestic_de && xml_extractable {
            for x in pdfa.iter_mut() {
                if x.severity == Severity::Error {
                    x.severity = Severity::Warning;
                }
            }
        }
        layers.push(ValidationLayer { kind: LayerKind::PdfA3, findings: pdfa });
    }
    Ok(layers)
}

fn resolve_country(settings: &Settings, invoice: Option<&HybridAttachment>) -> (Country, bool, Option<HybridFinding>) {
    if settings.country != Country::Other || !settings.read_xml_context {
        return (settings.country, false, None);
    }
    let ctx = invoice.map(|a| read_xml_context(&a.bytes)).unwrap_or(HybridXmlContext::EMPTY);
    let seller = ctx.resolved_seller_country;
    let buyer = ctx.resolved_buyer_country;
    let buyer_unknown = ctx.buyer_country_code().is_none();
    let domestic = seller != Country::Other && (buyer_unknown || buyer == seller);
    let msg = if ctx.syntax.is_none() {
        "The embedded invoice XML could not be read for country auto-detection (missing, unparsable or unsupported syntax).".to_string()
    } else if seller == Country::Other {
        "No DE or FR seller country was auto-detected from the embedded invoice XML.".to_string()
    } else {
        let s = seller.id();
        let mut m = format!("Country '{s}' was auto-detected from the embedded invoice XML.");
        if buyer_unknown {
            m += &format!(" The buyer country is unknown and treated as {s}.");
        } else if !domestic {
            m += &format!(" The {s}↔{s} rules are skipped because the buyer is not in {s}.");
        }
        m
    };
    (
        if domestic { seller } else { Country::Other },
        seller == Country::De && !domestic,
        Some(f("KALTBLUT-COUNTRY-AUTO", Severity::Information, msg, None)),
    )
}

fn af_matrix(profile: Profile, rel: AfRelationship, country: Country, sev: Severity) -> Option<HybridFinding> {
    let p = profile.id();
    let r = rel.id();
    let ok3 = matches!(rel, AfRelationship::Alternative | AfRelationship::Source | AfRelationship::Data);
    if profile == Profile::Minimum || profile == Profile::BasicWl {
        return (rel != AfRelationship::Data)
            .then(|| f("BR-HYBRID-11", sev, format!("Profile {p} expects /AFRelationship 'Data' (got '{r}')."), Some("/Catalog/AF")));
    }
    match country {
        Country::De => (rel != AfRelationship::Alternative).then(|| {
            f("BR-HYBRID-11", sev, format!("Profile {p} in DE↔DE expects /AFRelationship 'Alternative' (got '{r}')."), Some("/Catalog/AF"))
        }),
        Country::Fr => {
            if profile == Profile::Xrechnung {
                return None;
            }
            (!ok3).then(|| {
                f(
                    "BR-HYBRID-11",
                    sev,
                    format!("Profile {p} in FR↔FR expects /AFRelationship 'Alternative', 'Source' or 'Data' (got '{r}')."),
                    Some("/Catalog/AF"),
                )
            })
        }
        Country::Other => (!ok3).then(|| {
            f("BR-HYBRID-11", sev, format!("Profile {p} expects /AFRelationship 'Alternative', 'Source' or 'Data' (got '{r}')."), Some("/Catalog/AF"))
        }),
    }
}

fn apply_br_hybrid(out: &mut Vec<HybridFinding>, m: &HybridMetadata, country: Country, de_cross_border: bool, rules26: bool) {
    use Severity::*;
    out.push(f("BR-HYBRID-01", Information, "Hybrid document = machine-readable XML + human-readable PDF envelope.", None));
    let Some(flavor) = m.flavor else {
        out.push(f(
            "BR-HYBRID-03",
            Error,
            "No recognised ZUGFeRD / Factur-X XMP extension schema was found. The PDF does not appear to be a hybrid invoice.",
            None,
        ));
        if rules26 && m.embedded_file_name.is_none() {
            out.push(no_af());
        }
        return;
    };
    let uri = m.namespace_uri.as_deref().unwrap_or("null");
    if flavor == Flavor::FacturxBrHybrid04 {
        if rules26 {
            out.push(f(
                "BR-HYBRID-04",
                Error,
                format!(
                    "Namespace URI '{uri}' lacks the ':invoice' segment. BR-HYBRID-04 and §6.3.1 require '{}'.",
                    Flavor::FacturxPrimary.namespace_uri()
                ),
                Some("/Metadata"),
            ));
        } else {
            out.push(f(
                "BR-HYBRID-04",
                Warning,
                format!("Namespace URI '{uri}' matches the BR-HYBRID-04 wording but disagrees with §6.3.1 (missing ':invoice' segment). Treat as a known irregularity."),
                Some("/Metadata"),
            ));
        }
    }
    match m.xmp_document_type.as_deref() {
        None => out.push(f("BR-HYBRID-06", Error, "XMP DocumentType is missing. Expected 'INVOICE'.", Some("/Metadata"))),
        Some("INVOICE") => {}
        Some(t) => out.push(f(
            "BR-HYBRID-06",
            Error,
            format!("XMP DocumentType '{t}' is not from the HybridDocumentType code list (expected 'INVOICE')."),
            Some("/Metadata"),
        )),
    }
    match (&m.raw_profile, m.profile) {
        (None, _) => out.push(f("BR-HYBRID-07", Error, "XMP ConformanceLevel is missing.", Some("/Metadata"))),
        (Some(raw), None) => out.push(f(
            "BR-HYBRID-07",
            Error,
            format!("XMP ConformanceLevel '{raw}' is not from the HybridConformanceType code list."),
            Some("/Metadata"),
        )),
        _ => {}
    }
    let xmp_name = m.xmp_document_file_name.as_deref();
    match xmp_name {
        None => out.push(f("BR-HYBRID-08", Error, "XMP DocumentFileName is missing.", Some("/Metadata"))),
        Some(n) if !in_filename_codelist(n) => out.push(f(
            "BR-HYBRID-08",
            Error,
            format!("XMP DocumentFileName '{n}' is not from the HybridDocumentFilename code list."),
            Some("/Metadata"),
        )),
        _ => {}
    }
    match m.xmp_version.as_deref() {
        None => out.push(f("BR-HYBRID-09", Error, "XMP Version is missing.", Some("/Metadata"))),
        Some("1.0") => {}
        Some(v) => {
            let applies = !rules26
                || ((flavor == Flavor::FacturxPrimary || flavor == Flavor::FacturxBrHybrid04) && m.profile != Some(Profile::Xrechnung));
            if applies {
                out.push(f("BR-HYBRID-10", Warning, format!("XMP Version '{v}' is not '1.0'."), Some("/Metadata")));
            }
        }
    }
    let sev_rel = if rules26 { Error } else { Warning };
    if m.af_relationship.is_none() && m.embedded_file_name.is_some() {
        let msg = match &m.raw_af_relationship {
            None => "/AFRelationship is missing on the embedded invoice file specification.".to_string(),
            Some(raw) => format!("/AFRelationship '{raw}' on the embedded invoice file specification is not a known value."),
        };
        out.push(f("BR-HYBRID-11", sev_rel, msg, Some("/Catalog/AF")));
    } else if let (Some(p), Some(r)) = (m.profile, m.af_relationship)
        && let Some(x) = af_matrix(p, r, country, sev_rel)
    {
        out.push(x);
    }
    if m.embedded_file_name.is_none() {
        out.push(no_af());
    }
    if let Some(emb) = m.embedded_file_name.as_deref() {
        if !in_filename_codelist(emb) {
            out.push(f(
                "BR-HYBRID-13",
                Error,
                format!("Embedded file name '{emb}' is not from the HybridDocumentFilename code list."),
                Some("/Catalog/AF"),
            ));
        }
        if let Some(x) = xmp_name
            && emb != x
        {
            out.push(f(
                "BR-HYBRID-14",
                if rules26 { Error } else { Warning },
                format!("Embedded file name '{emb}' does not match XMP DocumentFileName '{x}'."),
                Some("/Catalog/AF"),
            ));
        }
    }
    if let Some(p) = m.profile {
        out.push(f(
            "BR-HYBRID-15",
            Information,
            format!("fx:ConformanceLevel reports '{}'. XML profile cross-check is not performed.", p.id()),
            Some("/Metadata"),
        ));
    }
    if country == Country::De {
        if m.profile == Some(Profile::Minimum) {
            out.push(f("BR-HYBRID-DE-01", Error, "MINIMUM profile is not permitted for DE↔DE invoices.", None));
        }
        if m.profile == Some(Profile::BasicWl) {
            out.push(f("BR-HYBRID-DE-02", Error, "BASIC WL profile is not permitted for DE↔DE invoices.", None));
        }
    }
    if de_cross_border {
        if m.profile == Some(Profile::Minimum) {
            out.push(f(
                "KALTBLUT-DE-01",
                Warning,
                "MINIMUM profile should not be used for invoices from DE to other countries (non-standard Kaltblut check).",
                None,
            ));
        }
        if m.profile == Some(Profile::BasicWl) {
            out.push(f(
                "KALTBLUT-DE-02",
                Warning,
                "BASIC WL profile should not be used for invoices from DE to other countries (non-standard Kaltblut check).",
                None,
            ));
        }
    }
    if country == Country::Fr && m.profile == Some(Profile::Xrechnung) {
        out.push(f("BR-HYBRID-FR-01", Error, "XRECHNUNG reference profile is not permitted for FR↔FR invoices.", None));
    }
}

fn no_af() -> HybridFinding {
    f("BR-HYBRID-12", Severity::Error, "No associated invoice file was found on /Catalog/AF. The XML cannot be reliably extracted.", Some("/Catalog/AF"))
}

fn check_attachment_format(a: &HybridAttachment) -> Option<HybridFinding> {
    use crate::format::Format;
    let name = &a.name;
    let loc = Some(LOCATION_EMBEDDED_FILES);
    let Some(detected) = Format::detect(&a.bytes) else {
        return Some(f(
            "BR-HYBRID-19",
            Severity::Error,
            format!("The content of attachment '{name}' is not one of the permitted formats PDF, TXT, GIF, TIFF, JPG, CSV, XML, JSON, XLS, XLSX and ODS."),
            loc,
        ));
    };
    let Some(mime) = a.mime_type.as_deref() else {
        return Some(f("BR-HYBRID-19", Severity::Error, format!("Attachment '{name}' declares no MIME type (/Subtype)."), loc));
    };
    let Some(declared) = Format::from_mime_type(mime) else {
        return Some(f(
            "BR-HYBRID-19",
            Severity::Error,
            format!("Attachment '{name}' declares the MIME type '{mime}', which is not the MIME type of a permitted format."),
            loc,
        ));
    };
    (!declared.matches_content(detected)).then(|| {
        f(
            "BR-HYBRID-19",
            Severity::Error,
            format!(
                "Attachment '{name}' declares the MIME type '{mime}' ({}), but its content is {} ('{}').",
                declared.display_name(),
                detected.display_name(),
                detected.primary_mime_type()
            ),
            loc,
        )
    })
}

fn apply_br_hybrid26(out: &mut Vec<HybridFinding>, m: &HybridMetadata, attachments: &[HybridAttachment], doc: &HybridDocument) {
    if m.flavor.is_none() {
        return;
    }
    let primary: Vec<&str> = attachments.iter().map(|a| a.name.as_str()).filter(|n| in_filename_codelist(n)).collect();
    if primary.len() > 1 {
        let names: Vec<String> = primary.iter().map(|n| format!("'{n}'")).collect();
        out.push(f(
            "BR-HYBRID-16",
            Severity::Error,
            format!("The PDF embeds {} primary invoice XML files ({}), but exactly one is permitted.", primary.len(), names.join(", ")),
            Some(LOCATION_EMBEDDED_FILES),
        ));
    }
    for a in attachments.iter().filter(|a| !a.is_invoice_xml) {
        if let Some(x) = check_attachment_format(a) {
            out.push(x);
        }
    }
    for reserved in [FN_UBL, FN_EDIFACT] {
        if m.xmp_document_file_name.as_deref() == Some(reserved) || m.embedded_file_name.as_deref() == Some(reserved) {
            out.push(f(
                "BR-HYBRID-20",
                Severity::Error,
                format!("'{reserved}' is reserved for a complementary invoice representation and must not be identified as the primary invoice XML file."),
                Some("/Metadata"),
            ));
        }
    }
    let count = doc.page_count();
    let without = crate::text::pages_without_text(&doc.doc);
    if count > 0 && without.len() == count {
        out.push(f(
            "BR-HYBRID-21",
            Severity::Error,
            "The PDF contains no extractable text on any page. The invoice must be presented as text, not only as raster images.",
            None,
        ));
    } else if !without.is_empty() {
        let pages: Vec<String> = without.iter().map(|p| p.to_string()).collect();
        out.push(f(
            "BR-HYBRID-21",
            Severity::Warning,
            format!(
                "Page(s) {} of {count} contain no extractable text. Invoice business information must not be provided exclusively as raster images.",
                pages.join(", ")
            ),
            None,
        ));
    }
}
