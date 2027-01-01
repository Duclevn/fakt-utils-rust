//! What a document is and which rule set validates it: `FacturxDocumentIdentitySupport` of the
//! Java core. DDD names most documents; Factur-X/ZUGFeRD, France PPF Flux 1/10 and France CTC
//! documents are routed here first.

use roxmltree::{Document, Node};

use crate::Severity;
use crate::pint;
use crate::registry::{self, FRANCE_CTC_GROUP};
use crate::report::{ValidationLayer, ValidationReport};

const NS_CII: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const NS_RAM: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const NS_UBL_INVOICE: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const NS_UBL_CREDIT_NOTE: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";
const NS_CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";

const FRANCE_FLUX1_GROUP: &str = "fr.ctc.flux1";
const FRANCE_FLUX10_GROUP: &str = "fr.ctc.flux10";
const FRANCE_CTC_CIUS_PREFIX: &str = "urn:cen.eu:en16931:2017#compliant#urn:peppol:france:billing:cius:";
const EN16931_CIUS_PREFIX: &str = "urn:cen.eu:en16931:2017#compliant#";
const DUTCH_CIUS: &str = "urn:cen.eu:en16931:2017#compliant#urn:fdc:nen.nl:nlcius:v1.0";
const ROMANIAN_CIUS_PREFIX: &str = "urn:cen.eu:en16931:2017#compliant#urn:efactura.mfinante.ro:CIUS-RO:";
const SERBIAN_CIUS: &str = "urn:cen.eu:en16931:2017#compliant#urn:mfin.gov.rs:srbdt:2022";
/// The Serbian CIUS with its extension: one rule set covers both.
const SERBIAN_EXTENSION: &str = "urn:cen.eu:en16931:2017#compliant#urn:mfin.gov.rs:srbdt:2022#conformant#urn:mfin.gov.rs:srbdtext:2022";
/// The Croatian extension, whose published rule set runs the EN 16931 rules as they are.
const CROATIAN_EXTENSION: &str = "urn:cen.eu:en16931:2017#compliant#urn:mfin.gov.hr:cius-2025:1.0#conformant#urn:mfin.gov.hr:ext-2025:1.0";
const FRANCE_FLUX1_BASE_PROFILE: &str = "urn.cpro.gouv.fr:1p0:einvoicingextract#Base";
const FRANCE_FLUX1_FULL_PROFILE: &str = "urn.cpro.gouv.fr:1p0:einvoicingextract#Full";

/// The standard a hybrid PDF declares in its XMP metadata.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HybridStandard {
    #[default]
    None,
    FacturX,
    Zugferd,
    Xrechnung,
}

/// What a PDF's metadata says of its invoice XML; `None` for standalone XML.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HybridIdentity {
    pub standard: HybridStandard,
    /// A profile key: minimum, basicwl, basic, en16931, extended (or empty).
    pub profile: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentIdentity {
    pub syntax_id: String,
    pub profile_name: String,
    pub ves_id: String,
}

/// A rule set chosen for a document, with a label for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChosenVesid {
    pub ves_id: String,
    pub profile_name: String,
}

thread_local! {
    static DDD: helger_ddd::Determinator = helger_ddd::Determinator::new().expect("embedded DDD data");
}

pub fn determine_document_details(doc: &Document<'_>) -> Option<helger_ddd::DocumentDetails> {
    // Best-effort metadata for display. Validation uses the fallible lookup below.
    DDD.with(|d| d.find(doc)).unwrap_or_default()
}

pub fn summarize_guideline<'d>(doc: &'d Document<'d>) -> String {
    // Resolve the two fixed paths directly so a failed XPath evaluation
    // cannot turn into an empty guideline and select a fallback rule set.
    let value =
        |n: Node<'_, '_>| n.descendants().filter(|c| c.is_text()).filter_map(|c| c.text()).collect::<String>().trim_matches(|c: char| c <= ' ').to_string();
    if let Some(id) = doc
        .descendants()
        .find(|n| n.tag_name().name() == "ID" && n.parent_element().is_some_and(|p| p.tag_name().name() == "GuidelineSpecifiedDocumentContextParameter"))
    {
        let id = value(id);
        if !id.is_empty() {
            return id;
        }
    }
    let root = doc.root_element();
    if matches!(root.tag_name().name(), "Invoice" | "CreditNote") {
        return root.children().find(|c| c.tag_name().name() == "CustomizationID").map(value).unwrap_or_default();
    }
    String::new()
}

/// The Factur-X profile key named by a guideline id or conformance level, or "".
pub fn profile_key_from_guideline(guideline: &str) -> &'static str {
    let v = guideline.to_lowercase();
    if v.contains("xrechnung") {
        "xrechnung"
    } else if v.contains("minimum") {
        "minimum"
    } else if v.contains("basicwl") || v.contains("basic-wl") || v.contains("basic wl") {
        "basicwl"
    } else if v.contains("basic") {
        "basic"
    } else if v.contains("extended") {
        "extended"
    } else if v.contains("en16931") || v.contains("en 16931") || v.contains("comfort") {
        "en16931"
    } else {
        ""
    }
}

pub fn document_identity<'d>(doc: &'d Document<'d>, hybrid: &HybridIdentity) -> DocumentIdentity {
    checked_identity(doc, hybrid).unwrap_or_default()
}

pub(crate) fn checked_identity(doc: &Document<'_>, hybrid: &HybridIdentity) -> Result<DocumentIdentity, helger_ddd::DddError> {
    let details = DDD.with(|d| d.find(doc))?;
    Ok(identity_from_details(doc, hybrid, details))
}

fn identity_from_details(doc: &Document<'_>, hybrid: &HybridIdentity, details: Option<helger_ddd::DocumentDetails>) -> DocumentIdentity {
    let syntax_id = details.as_ref().map(|d| d.syntax_id.clone()).unwrap_or_default();
    let profile_name = details.as_ref().and_then(|d| d.profile_name.clone()).unwrap_or_default();
    let ddd_ves_id = details.as_ref().and_then(|d| d.vesid.clone()).unwrap_or_default();

    if let Some(format) = crate::national::NationalFormat::of(doc) {
        return format.identity(doc);
    }
    if let Some((syntax, profile, ves_id)) = france_flux_vesid(doc) {
        return DocumentIdentity { syntax_id: syntax.into(), profile_name: profile, ves_id };
    }
    if let Some(fx) = facturx_vesid(doc, &syntax_id, hybrid) {
        let syntax_id = if syntax_id.is_empty() { "cii".to_string() } else { syntax_id };
        return DocumentIdentity { syntax_id, profile_name: fx.profile_name, ves_id: fx.ves_id };
    }
    if let Some(national) = national_vesid(doc) {
        return DocumentIdentity { syntax_id, profile_name: national.profile_name, ves_id: national.ves_id };
    }
    if !ddd_ves_id.is_empty() {
        return DocumentIdentity { syntax_id, profile_name, ves_id: ddd_ves_id };
    }
    if let Some(fr) = france_ctc_fallback_vesid(doc, &syntax_id) {
        return DocumentIdentity { syntax_id, profile_name: fr.profile_name, ves_id: fr.ves_id };
    }
    DocumentIdentity { syntax_id, profile_name, ves_id: String::new() }
}

/// The document's specification (BT-24).
pub fn specification(doc: &Document<'_>) -> String {
    summarize_guideline(doc).trim_matches(java_compat::is_whitespace).to_string()
}

/// The national rule set in force for the invoice's specification (BT-24). DDD names some of these sets without a
/// version, which phive would resolve to a release that has not started yet, and not the others.
fn national_vesid(doc: &Document<'_>) -> Option<ChosenVesid> {
    let specification = specification(doc);
    if pint::is_united_arab_emirates(&specification) {
        return pint_ae_vesid(doc, pint::is_self_billing(&specification));
    }
    let (group, name) = match specification.as_str() {
        DUTCH_CIUS => ("org.simplerinvoicing", "NLCIUS"),
        CROATIAN_EXTENSION => ("hr.gov.porezna.eracun", "HR eRačun"),
        SERBIAN_CIUS | SERBIAN_EXTENSION => ("rs.gov.mfin.srbdt", "SRBDT"),
        s if s.starts_with(ROMANIAN_CIUS_PREFIX) && !s.contains("#conformant#") => ("ro.gov.mfinante.cius-ro", "CIUS-RO"),
        _ => return None,
    };
    let dutch = group == "org.simplerinvoicing";
    let (syntax, kind) = en16931_syntax(doc)?;
    let artifact = match syntax {
        "ubl" => {
            if dutch {
                "invoice"
            } else {
                "ubl-invoice"
            }
        }
        "ubl-creditnote" => {
            if dutch {
                "creditnote"
            } else {
                "ubl-creditnote"
            }
        }
        // Only the Dutch rules exist for CII.
        _ if dutch => "nlcius-cii",
        _ => return None,
    };
    let ves_id = registry::latest_ves_id(group, artifact);
    (!ves_id.is_empty()).then(|| ChosenVesid { ves_id, profile_name: format!("{name} {kind}") })
}

/// The rules of the United Arab Emirates (Peppol PINT AE), which exist for UBL only.
fn pint_ae_vesid(doc: &Document<'_>, self_billing: bool) -> Option<ChosenVesid> {
    let (artifact, kind) = match en16931_syntax(doc)?.0 {
        "ubl" => ("invoice", "Invoice"),
        "ubl-creditnote" => ("creditnote", "Credit Note"),
        _ => return None,
    };
    let (suffix, words) = if self_billing { ("-self-billing", "Self-Billing ") } else { ("", "") };
    let ves_id = registry::latest_ves_id(registry::PINT_AE_GROUP, &format!("{artifact}{suffix}"));
    (!ves_id.is_empty()).then(|| ChosenVesid { ves_id, profile_name: format!("Peppol PINT AE {words}{kind}") })
}

/// The EN 16931 rule set for a specification (BT-24) that has no rule set of its own here. A CIUS only restricts
/// EN 16931, so every EN 16931 rule holds for it. An extension may allow what EN 16931 forbids, so it is left out
/// unless its own rule set is known to run the EN 16931 rules unchanged.
pub fn en16931_base_vesid(doc: &Document<'_>, specification: &str) -> Option<String> {
    let restricted = specification.starts_with(EN16931_CIUS_PREFIX) && !specification.contains("#conformant#");
    if !restricted && specification != CROATIAN_EXTENSION {
        return None;
    }
    en16931_syntax(doc).map(|(artifact, _)| format!("eu.cen.en16931:{artifact}:latest"))
}

/// The invoice's syntax as the EN 16931 rule sets name it, and in words.
fn en16931_syntax(doc: &Document<'_>) -> Option<(&'static str, &'static str)> {
    match (doc.root_element().tag_name().name(), root_ns(doc)) {
        ("Invoice", NS_UBL_INVOICE) => Some(("ubl", "UBL Invoice")),
        ("CreditNote", NS_UBL_CREDIT_NOTE) => Some(("ubl-creditnote", "UBL Credit Note")),
        ("CrossIndustryInvoice", NS_CII) => Some(("cii", "CII")),
        _ => None,
    }
}

fn first_direct_child<'a, 'd>(parent: Option<Node<'a, 'd>>, ns: &str, local: &str) -> Option<Node<'a, 'd>> {
    parent?.children().find(|c| c.is_element() && c.tag_name().name() == local && c.tag_name().namespace().unwrap_or("") == ns)
}

pub(crate) fn text_content(n: Option<Node<'_, '_>>) -> String {
    n.map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim_matches(java_compat::is_whitespace).to_string())
        .unwrap_or_default()
}

fn root_ns<'a>(doc: &'a Document<'_>) -> &'a str {
    doc.root_element().tag_name().namespace().unwrap_or("")
}

/// Flux 1 (CII BT-24 / UBL CustomizationID trajectory) and Flux 10 (the namespace-less Report).
fn france_flux_vesid<'d>(doc: &'d Document<'d>) -> Option<(&'static str, String, String)> {
    let root = doc.root_element();
    let name = root.tag_name().name();
    if name == "Report" && root_ns(doc).is_empty() {
        return Some(("report", "France PPF Flux 10 e-reporting".into(), latest_flux(FRANCE_FLUX10_GROUP, "report")));
    }
    let profile = match name {
        "CrossIndustryInvoice" => {
            let ctx = first_direct_child(Some(root), NS_CII, "ExchangedDocumentContext");
            let gl = first_direct_child(ctx, NS_RAM, "GuidelineSpecifiedDocumentContextParameter");
            text_content(first_direct_child(gl, NS_RAM, "ID"))
        }
        "Invoice" | "CreditNote" => text_content(first_direct_child(Some(root), NS_CBC, "CustomizationID")),
        _ => String::new(),
    };
    if profile != FRANCE_FLUX1_BASE_PROFILE && profile != FRANCE_FLUX1_FULL_PROFILE {
        return None;
    }
    let (traj, label) = if profile == FRANCE_FLUX1_BASE_PROFILE { ("demarrage", "Démarrage") } else { ("cible", "Cible") };
    let ns = root_ns(doc);
    match name {
        "CrossIndustryInvoice" if ns == NS_CII => {
            Some(("cii", format!("France PPF Flux 1 CII {label}"), latest_flux(FRANCE_FLUX1_GROUP, &format!("cii-{traj}"))))
        }
        "Invoice" if ns == NS_UBL_INVOICE => {
            Some(("ubl", format!("France PPF Flux 1 UBL Invoice {label}"), latest_flux(FRANCE_FLUX1_GROUP, &format!("ubl-invoice-{traj}"))))
        }
        "CreditNote" if ns == NS_UBL_CREDIT_NOTE => {
            Some(("ubl", format!("France PPF Flux 1 UBL Credit Note {label}"), latest_flux(FRANCE_FLUX1_GROUP, &format!("ubl-creditnote-{traj}"))))
        }
        _ => None,
    }
}

fn latest_flux(group: &str, artifact: &str) -> String {
    let id = registry::latest_ves_id(group, artifact);
    if id.is_empty() { format!("{group}:{artifact}") } else { id }
}

pub fn is_france_flux_ves_id(ves_id: &str) -> bool {
    ves_id.starts_with(&format!("{FRANCE_FLUX1_GROUP}:")) || ves_id.starts_with(&format!("{FRANCE_FLUX10_GROUP}:"))
}

pub fn is_france_composite_profile(artifact_id: &str) -> bool {
    artifact_id.starts_with("extended-") || artifact_id == "facturx-extended" || artifact_id == "cdar"
}

fn france_ctc_fallback_vesid<'d>(doc: &'d Document<'d>, syntax_id: &str) -> Option<ChosenVesid> {
    let extended = is_extended_profile(&summarize_guideline(doc));
    if !extended && !is_cdar(doc, syntax_id) {
        return None;
    }
    let artifact = france_ctc_artifact_id_for(doc, extended);
    let ves_id = registry::latest_ves_id(FRANCE_CTC_GROUP, &artifact);
    if ves_id.is_empty() {
        return None;
    }
    let label = match artifact.as_str() {
        "extended-cii" => "France CTC Extended CII",
        "extended-ubl-invoice" => "France CTC Extended UBL Invoice",
        "extended-ubl-creditnote" => "France CTC Extended UBL Credit Note",
        "cdar" => "France CTC CDAR",
        _ => "France CTC",
    };
    Some(ChosenVesid { ves_id, profile_name: label.into() })
}

pub fn france_ctc_cius_compliance_vesid(doc: &Document<'_>, guideline: &str) -> Option<ChosenVesid> {
    if !guideline.to_lowercase().starts_with(FRANCE_CTC_CIUS_PREFIX) {
        return None;
    }
    let (artifact, words) = en16931_syntax(doc)?;
    Some(ChosenVesid { ves_id: format!("eu.cen.en16931:{artifact}:latest"), profile_name: format!("France CTC {words}") })
}

pub fn add_ddd_profile_info(report: &mut ValidationReport, identity: &DocumentIdentity, system_id: &str) {
    let context = if !identity.profile_name.is_empty() {
        identity.profile_name.as_str()
    } else if !identity.syntax_id.is_empty() {
        identity.syntax_id.as_str()
    } else {
        system_id
    };
    if !identity.ves_id.is_empty() {
        report.add(Severity::Info, ValidationLayer::Ddd, "VESID", &identity.ves_id, context);
        return;
    }
    if identity.syntax_id.is_empty() && identity.profile_name.is_empty() {
        return;
    }
    let message = if identity.profile_name.is_empty() {
        identity.syntax_id.clone()
    } else if identity.syntax_id.is_empty() {
        identity.profile_name.clone()
    } else {
        format!("{} / {}", identity.syntax_id, identity.profile_name)
    };
    report.add(Severity::Info, ValidationLayer::Ddd, "DOCUMENT-DETAILS", &message, context);
}

fn facturx_vesid<'d>(doc: &'d Document<'d>, syntax_id: &str, hybrid: &HybridIdentity) -> Option<ChosenVesid> {
    if !is_cii(doc, syntax_id) {
        return None;
    }
    let guideline = summarize_guideline(doc).to_lowercase();
    let mut profile = match profile_key_from_guideline(&guideline) {
        p @ ("minimum" | "basicwl" | "basic" | "extended" | "en16931") => p.to_string(),
        _ => String::new(),
    };
    if profile.is_empty() {
        profile = hybrid.profile.clone();
    }
    if profile.is_empty() {
        return None;
    }
    let explicit_facturx = guideline.contains("factur-x");
    let explicit_zugferd = guideline.contains("zugferd");
    if !explicit_facturx && !explicit_zugferd && hybrid.standard != HybridStandard::FacturX && hybrid.standard != HybridStandard::Zugferd {
        return None;
    }
    let zugferd = hybrid.standard == HybridStandard::Zugferd || (hybrid.standard == HybridStandard::None && explicit_zugferd);
    let group = if zugferd { "de.zugferd" } else { "fr.factur-x" };
    let ves_id = registry::latest_ves_id(group, &profile);
    if ves_id.is_empty() {
        return None;
    }
    let label = if zugferd { "ZUGFeRD" } else { "Factur-X" };
    let profile_label = match profile.as_str() {
        "minimum" => "Minimum",
        "basicwl" => "Basic WL",
        "basic" => "Basic",
        "extended" => "Extended",
        _ => "EN 16931",
    };
    Some(ChosenVesid { ves_id, profile_name: format!("{label} {profile_label}") })
}

pub fn france_ctc_artifact_id<'d>(doc: &'d Document<'d>, identity: &DocumentIdentity) -> String {
    let facturx = france_ctc_facturx_artifact_id(&identity.ves_id);
    if !facturx.is_empty() && !registry::latest_ves_id(FRANCE_CTC_GROUP, &facturx).is_empty() {
        return facturx;
    }
    let extended = is_extended_profile(&identity.profile_name) || is_extended_profile(&summarize_guideline(doc));
    france_ctc_artifact_id_for(doc, extended)
}

/// The France CTC set that releases older than a Factur-X profile's own set run on its XML.
pub fn france_ctc_older_release_artifact_id(doc: &Document<'_>, france_artifact_id: &str) -> String {
    if !france_artifact_id.starts_with("facturx-") {
        return String::new();
    }
    france_ctc_artifact_id_for(doc, france_artifact_id == "facturx-extended")
}

fn france_ctc_facturx_artifact_id(ves_id: &str) -> String {
    let Some((g, a, _)) = registry::split_vesid(ves_id) else { return String::new() };
    if g != "fr.factur-x" && g != "de.zugferd" {
        return String::new();
    }
    match a {
        "basicwl" | "en16931" | "extended" => format!("facturx-{a}"),
        _ => String::new(),
    }
}

pub fn france_ctc_artifact_id_for(doc: &Document<'_>, extended: bool) -> String {
    let name = doc.root_element().tag_name().name();
    let id = match name {
        "CrossIndustryInvoice" => {
            if extended {
                "extended-cii"
            } else {
                "cii"
            }
        }
        "Invoice" => {
            if extended {
                "extended-ubl-invoice"
            } else {
                "ubl-invoice"
            }
        }
        "CreditNote" => {
            if extended {
                "extended-ubl-creditnote"
            } else {
                "ubl-creditnote"
            }
        }
        _ if is_cdar(doc, "") => "cdar",
        _ => "",
    };
    id.to_string()
}

fn is_extended_profile(v: &str) -> bool {
    let v = v.to_lowercase();
    // Java takes any "extended" for a French one, and so sends Norway's EHF 2.0 ("urn:www.cenbii.eu:...:extended:
    // ...:urn:www.difi.no:ehf:...") to the French CTC rules. Here the identifiers of CEN BII are left out.
    v.contains("extended") && !v.contains("urn:www.cenbii.eu")
}

pub fn is_cii(doc: &Document<'_>, syntax_id: &str) -> bool {
    syntax_id == "cii" || doc.root_element().tag_name().name() == "CrossIndustryInvoice"
}

pub fn is_cdar(doc: &Document<'_>, syntax_id: &str) -> bool {
    let name = doc.root_element().tag_name().name();
    syntax_id.eq_ignore_ascii_case("cdar") || name == "CrossDomainAcknowledgementAndResponse" || name.to_uppercase().contains("CDAR")
}

#[cfg(test)]
mod extended_profile {
    use super::is_extended_profile;

    #[test]
    fn a_cen_bii_identifier_that_says_extended_is_not_a_french_one() {
        assert!(!is_extended_profile(
            "urn:www.cenbii.eu:transaction:biitrns010:ver2.0:extended:urn:www.peppol.eu:bis:peppol4a:ver2.0:extended:urn:www.difi.no:ehf:faktura:ver2.0"
        ));
        assert!(is_extended_profile("urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended"));
        assert!(is_extended_profile("urn:cen.eu:en16931:2017#conformant#urn.cpro.gouv.fr:1p0:extended-ctc-fr"));
    }
}
