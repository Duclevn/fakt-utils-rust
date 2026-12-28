//! Ported from `FranceCtcPhiveValidationTest`, `FranceCtcRuleSetVersionTest` and
//! `FranceFluxPhiveValidationTest` of the Java core.

use fakt_core::date::Date;
use fakt_core::document::summarize;
use fakt_core::identity::HybridIdentity;
use fakt_core::registry::{RuleSetVersions, UNAVAILABLE_CODE};
use fakt_core::test_invoice::*;
use fakt_core::{Severity, ValidationLayer, ValidationProfile, ValidationReport};

fn validate(xml: &str, system_id: &str) -> ValidationReport {
    fakt_core::validate_xml(xml.as_bytes(), system_id, ValidationProfile::FranceCtc, "")
}

/// Only the latest France CTC release runs; an older one (such as 1.3.1) never adds a layer of its own.
fn assert_no_legacy_france_ctc_rule_set(report: &ValidationReport) {
    assert!(!report.issues().iter().any(|i| i.message.starts_with("fr.ctc:") && i.message.ends_with(":1.3.1")), "{:?}", report.issues());
    assert_eq!(1, report.issues().iter().filter(|i| i.code == "FR-CTC-VESID").count(), "{:?}", report.issues());
}

fn assert_route(report: &ValidationReport, layer: ValidationLayer, code: &str, prefix: &str) {
    assert!(report.issues().iter().any(|i| i.layer == layer && i.code == code && i.message.starts_with(prefix)), "{code} {prefix}: {:?}", report.issues());
}

fn cii(guideline: &str) -> String {
    format!(
        r#"<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
  <rsm:ExchangedDocumentContext>
    <ram:GuidelineSpecifiedDocumentContextParameter>
      <ram:ID>{guideline}</ram:ID>
    </ram:GuidelineSpecifiedDocumentContextParameter>
  </rsm:ExchangedDocumentContext>
</rsm:CrossIndustryInvoice>
"#
    )
}

fn ubl(root: &str, customization: &str) -> String {
    format!(
        r#"<{root}
    xmlns="urn:oasis:names:specification:ubl:schema:xsd:{root}-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:CustomizationID>{customization}</cbc:CustomizationID>
</{root}>
"#
    )
}

#[test]
fn malformed_xml_stops_before_either_phive_layer() {
    let report = validate("<broken>", "broken.xml");
    assert!(report.has_blocking_errors());
    assert!(report.issues().iter().any(|i| i.layer == ValidationLayer::Xml));
    assert!(!report.issues().iter().any(|i| i.layer == ValidationLayer::Phive));
    assert!(!report.issues().iter().any(|i| i.layer == ValidationLayer::FrCtc));
}

#[test]
fn cii_en16931_uses_detected_compliance_vesid_then_france_ctc_cii_vesid() {
    let report = validate(&cii("urn:cen.eu:en16931:2017"), "en16931.cii.xml");
    assert_route(&report, ValidationLayer::Phive, "COMPLIANCE-VESID", "eu.cen.en16931:cii:");
    assert_route(&report, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:cii:");
    assert_no_legacy_france_ctc_rule_set(&report);
    assert!(report.issues().iter().any(|i| i.layer == ValidationLayer::Phive && i.blocking()), "{:?}", report.issues());
}

#[test]
fn extended_cii_uses_one_composite_vesid_split_across_two_layers() {
    let xml = cii("urn:france:ctc:extended-ctc-fr");
    let summary = summarize(xml.as_bytes(), &HybridIdentity::default()).unwrap();
    let report = fakt_core::validate_xml(xml.as_bytes(), "extended.cii.xml", ValidationProfile::FranceCtc, "");
    assert_eq!("France CTC Extended CII", summary.profile_name);
    assert!(summary.ves_id.starts_with("fr.ctc:extended-cii:"), "{}", summary.ves_id);
    assert_route(&report, ValidationLayer::Phive, "COMPLIANCE-VESID", "fr.ctc:extended-cii:");
    assert_route(&report, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:extended-cii:");
    assert_no_legacy_france_ctc_rule_set(&report);
}

#[test]
fn ubl_invoice_credit_note_and_cdar_select_their_own_france_rule_sets() {
    assert_route(&validate(&ubl("Invoice", "urn:cen.eu:en16931:2017"), "invoice.ubl.xml"), ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:ubl-invoice:");
    assert_route(
        &validate(&ubl("CreditNote", "urn:cen.eu:en16931:2017"), "credit-note.ubl.xml"),
        ValidationLayer::FrCtc,
        "FR-CTC-VESID",
        "fr.ctc:ubl-creditnote:",
    );
    let cdar =
        "<rsm:CrossDomainAcknowledgementAndResponse\n    xmlns:rsm=\"urn:un:unece:uncefact:data:standard:CrossDomainAcknowledgementAndResponse:100\"/>\n";
    let report = validate(cdar, "response.cdar.xml");
    assert_route(&report, ValidationLayer::Phive, "COMPLIANCE-VESID", "fr.ctc:cdar:");
    assert_route(&report, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:cdar:");
}

#[test]
fn france_cius_ubl_invoice_keeps_ddd_identity_and_falls_back_only_for_france_validation() {
    let xml = ubl("Invoice", "urn:cen.eu:en16931:2017#compliant#urn:peppol:france:billing:cius:1.0");
    let summary = summarize(xml.as_bytes(), &HybridIdentity::default()).unwrap();
    let report = fakt_core::validate_xml(xml.as_bytes(), "france-cius.ubl.xml", ValidationProfile::FranceCtc, "");
    assert!(summary.profile_name.trim().is_empty(), "{}", summary.profile_name);
    assert!(summary.ves_id.trim().is_empty(), "{}", summary.ves_id);
    assert_route(&report, ValidationLayer::Phive, "COMPLIANCE-VESID-FALLBACK", "France CIUS fallback");
    assert_route(&report, ValidationLayer::Phive, "COMPLIANCE-VESID", "eu.cen.en16931:ubl:");
    assert_no_legacy_france_ctc_rule_set(&report);
    assert_route(&report, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:ubl-invoice:");
    assert!(!report.issues().iter().any(|i| i.code == "COMPLIANCE-VESID-NOT-REGISTERED"), "{:?}", report.issues());
}

#[test]
fn facturx_profiles_use_the_dedicated_france_ctc_facturx_rule_sets() {
    let en16931 = validate(&cii("urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:en16931"), "en16931.fx.xml");
    assert_route(&en16931, ValidationLayer::Phive, "COMPLIANCE-VESID", "fr.factur-x:en16931:");
    assert_route(&en16931, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:facturx-en16931:");
    assert_no_legacy_france_ctc_rule_set(&en16931);
    let basic_wl = validate(&cii("urn:factur-x.eu:1p0:basicwl"), "basicwl.fx.xml");
    assert_route(&basic_wl, ValidationLayer::Phive, "COMPLIANCE-VESID", "fr.factur-x:basicwl:");
    assert_route(&basic_wl, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:facturx-basicwl:");
    assert_no_legacy_france_ctc_rule_set(&basic_wl);
    let extended = validate(&cii("urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended"), "extended.fx.xml");
    assert_route(&extended, ValidationLayer::Phive, "COMPLIANCE-VESID", "fr.ctc:facturx-extended:");
    assert_route(&extended, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:facturx-extended:");
    assert_no_legacy_france_ctc_rule_set(&extended);
    let basic = validate(&cii("urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic"), "basic.fx.xml");
    assert_route(&basic, ValidationLayer::FrCtc, "FR-CTC-VESID", "fr.ctc:cii:");
}

#[test]
fn selects_the_latest_france_rules_independently_of_validity_dates() {
    assert_eq!("fr.ctc:cii:1.4-04", fakt_core::registry::latest_ves_id(fakt_core::registry::FRANCE_CTC_GROUP, "cii"));
}

// --- Validate > France CTC offers the France CTC releases under Select version.

fn test_xml(format: Format) -> Vec<u8> {
    let country = if format == Format::PeppolBis { Country::Belgium } else { Country::France };
    let date = Date::new(2026, 12, 8);
    let invoice = TestInvoice::new(
        country,
        format,
        processes(country, format, false)[0],
        false,
        "TEST-1",
        date,
        "TEST-0",
        date,
        country.sample_lines(),
        vec![Adjustment::new(false, 0, "50.00".parse().unwrap(), None).unwrap()],
    )
    .unwrap();
    let ubl = invoice.to_ubl();
    if format.container() == Container::Ubl {
        ubl
    } else {
        fakt_core::convert::convert_ubl_to_cii_content(std::path::Path::new("invoice.xml"), &ubl).unwrap().xml
    }
}

fn validate_version(xml: &[u8], version: &str) -> ValidationReport {
    fakt_core::validate_xml(xml, "invoice.xml", ValidationProfile::FranceCtc, version)
}

fn artefact(report: &ValidationReport, code: &str) -> String {
    report.issues().iter().find(|i| i.code == code).map(|i| i.artefact.clone()).unwrap_or_default()
}

fn message(report: &ValidationReport, code: &str) -> String {
    report.issues().iter().find(|i| i.code == code).map(|i| i.message.clone()).unwrap_or_default()
}

fn has_error(report: &ValidationReport, code: &str) -> bool {
    report.issues().iter().any(|i| i.code == code && matches!(i.severity, Severity::Error | Severity::Fatal))
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{name}", env!("CARGO_CRATE_NAME")));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn the_france_ctc_layer_runs_the_chosen_release_and_the_first_layer_keeps_its_default() {
    let mut offered_several = Vec::new();
    for format in [Format::ExtendedCtcFr, Format::FacturxEn16931, Format::PeppolBis] {
        let xml = test_xml(format);
        let report = validate_version(&xml, "");
        let versions = RuleSetVersions::of(&report).unwrap_or_else(|| panic!("{format:?} states no versions: {:?}", report.issues()));
        assert!(versions.rule_set.starts_with("fr.ctc:"), "{format:?} {}", versions.rule_set);
        assert!(versions.default_used(), "{format:?}");
        assert_eq!(versions.used_vesid(), artefact(&report, "FR-CTC-VESID"), "{format:?}");
        let compliance = artefact(&report, "COMPLIANCE-VESID");
        if versions.versions.len() > 1 {
            offered_several.push(versions.rule_set.clone());
        }
        for version in &versions.versions {
            let chosen = validate_version(&xml, version);
            let used = RuleSetVersions::of(&chosen).unwrap();
            assert_eq!(*version, used.used_version, "{format:?} {version}");
            assert_eq!(versions.default_version, used.default_version, "{format:?} {version}");
            assert_eq!(used.used_vesid(), artefact(&chosen, "FR-CTC-VESID"), "{format:?} {version}");
            // A composite profile (EXTENDED-CTC-FR) is its own first layer; otherwise layer 1 is unchanged.
            let expected = if compliance == versions.used_vesid() { used.used_vesid() } else { compliance.clone() };
            assert_eq!(expected, artefact(&chosen, "COMPLIANCE-VESID"), "{format:?} {version}");
            assert!(!chosen.issues().iter().any(|i| i.code == UNAVAILABLE_CODE), "{format:?} {version}");
        }
    }
    assert!(!offered_several.is_empty(), "no France CTC rule set offers an older release");
}

/// An older release that stands in for the Factur-X EXTENDED set keeps today's Factur-X EXTENDED
/// rules as the first layer.
#[test]
fn an_older_release_keeps_todays_factur_x_extended_rules() {
    let cii = String::from_utf8(test_xml(Format::FacturxExtended)).unwrap();
    let with_note =
        cii.replace("</rsm:ExchangedDocument>", "<ram:IncludedNote><ram:SubjectCode>AAI</ram:SubjectCode></ram:IncludedNote></rsm:ExchangedDocument>");
    assert_ne!(cii, with_note);
    let dir = temp("older-extended");
    let pdf = dir.join("extended-note.pdf");
    std::fs::write(&pdf, fakt_core::facturx_pdf::convert_to_facturx(with_note.as_bytes()).unwrap()).unwrap();
    let current = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::FranceCtc, "", None, None);
    let older = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::FranceCtc, "1.3.1", None, None);
    assert!(has_error(&current, "BR-FXEXT-01"), "{:?}", current.issues());
    assert!(has_error(&older, "BR-FXEXT-01"), "{:?}", older.issues());
    assert_eq!("fr.ctc:extended-cii:1.3.1", message(&older, "FR-CTC-VESID"));
    assert!(!message(&older, "COMPLIANCE-VESID").starts_with("fr.ctc:"), "{}", message(&older, "COMPLIANCE-VESID"));
    assert!(
        older.issues().iter().filter(|i| i.layer == ValidationLayer::FrCtc && i.severity != Severity::Info).all(|i| !i.code.starts_with("BR-FX")),
        "{:?}",
        older.issues()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A Factur-X profile has its own France CTC set from 1.4-04 on; an older release runs on the CII set.
#[test]
fn a_factur_x_pdf_offers_the_older_releases_on_the_cii_set() {
    let dir = temp("older-cii");
    for format in [Format::FacturxEn16931, Format::FacturxExtended] {
        let pdf = dir.join(format!("{format:?}.pdf"));
        std::fs::write(&pdf, fakt_core::facturx_pdf::convert_to_facturx(&test_xml(format)).unwrap()).unwrap();
        let offered = RuleSetVersions::of(&fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::FranceCtc, "", None, None)).unwrap();
        assert!(offered.rule_set.starts_with("fr.ctc:facturx-"), "{format:?} {}", offered.rule_set);
        assert!(offered.versions.iter().any(|v| v == "1.3.1"), "{format:?} {:?}", offered.versions);
        let older = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::FranceCtc, "1.3.1", None, None);
        let used = RuleSetVersions::of(&older).unwrap();
        let cii = if format == Format::FacturxExtended { "fr.ctc:extended-cii:1.3.1" } else { "fr.ctc:cii:1.3.1" };
        assert_eq!(cii, used.used_vesid(), "{format:?}");
        assert_eq!(cii, artefact(&older, "FR-CTC-VESID"), "{format:?}");
        assert_eq!(offered.versions, used.versions, "{format:?}");
        assert_eq!(offered.default_version, used.default_version, "{format:?}");
        assert!(used.older_than_default(), "{format:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_release_france_ctc_does_not_register_is_a_fatal_finding() {
    let report = validate_version(&test_xml(Format::ExtendedCtcFr), "1999.1");
    assert!(report.issues().iter().any(|i| i.fatal() && i.code == UNAVAILABLE_CODE), "{:?}", report.issues());
    assert!(RuleSetVersions::of(&report).is_none());
}

// --- France flux 1 and flux 10

fn assert_vesid(report: &ValidationReport, expected: &str) {
    assert!(report.issues().iter().any(|i| i.layer == ValidationLayer::Ddd && i.code == "VESID" && i.message == expected), "{:?}", report.issues());
}

fn flux1_cii(trajectory: &str) -> String {
    cii(&format!("urn.cpro.gouv.fr:1p0:einvoicingextract#{trajectory}"))
}

fn flux1_ubl(trajectory: &str) -> String {
    format!(
        r#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cbc:CustomizationID>urn.cpro.gouv.fr:1p0:einvoicingextract#{trajectory}</cbc:CustomizationID>
</Invoice>
"#
    )
}

#[test]
fn routes_flux1_cii_base_to_the_registered_phive_vesid() {
    let report = fakt_core::validate_xml(flux1_cii("Base").as_bytes(), "flux1.xml", ValidationProfile::Default, "");
    assert_vesid(&report, "fr.ctc.flux1:cii-demarrage:1.2");
    assert!(!report.issues().iter().any(|i| i.code == "VESID-NOT-REGISTERED"), "{:?}", report.issues());
    assert!(!report.issues().iter().any(|i| i.layer == ValidationLayer::FrCtc));
}

#[test]
fn routes_flux1_ubl_full_to_the_registered_phive_vesid() {
    let report = fakt_core::validate_xml(flux1_ubl("Full").as_bytes(), "flux1.xml", ValidationProfile::FranceCtc, "");
    assert_vesid(&report, "fr.ctc.flux1:ubl-invoice-cible:1.2");
    assert!(!report.issues().iter().any(|i| i.code == "VESID-NOT-REGISTERED"), "{:?}", report.issues());
    assert!(!report.issues().iter().any(|i| i.layer == ValidationLayer::FrCtc));
}

#[test]
fn routes_namespace_less_flux10_report_and_can_open_it() {
    let xml = "<Report><ReportDocument><Id>TX-1</Id><IssueDateTime><DateTimeString>2026-01-01T00:00:00Z</DateTimeString></IssueDateTime>\
<TypeCode>10</TypeCode><Sender><Id schemeId=\"0002\">SENDER</Id><Name>Sender</Name><RoleCode>EMITTER</RoleCode></Sender>\
<Issuer><Id schemeId=\"0002\">ISSUER</Id><Name>Issuer</Name><RoleCode>DECLARANT</RoleCode></Issuer></ReportDocument></Report>";
    let report = fakt_core::validate_xml(xml.as_bytes(), "flux10.xml", ValidationProfile::Default, "");
    assert_vesid(&report, "fr.ctc.flux10:report:1.2");
    assert!(report.issues().iter().any(|i| i.layer == ValidationLayer::Phive && i.artefact.contains("PPF_Flux10_v1_2.xslt")), "{:?}", report.issues());
    assert!(!report.issues().iter().any(|i| i.code == "VESID-NOT-REGISTERED"));
    let dir = temp("flux10");
    let input = dir.join("flux10.xml");
    std::fs::write(&input, xml).unwrap();
    let document = fakt_core::document::open(&input, true).unwrap();
    assert_eq!("fr.ctc.flux10:report:1.2", document.summary.ves_id);
    assert!(!document.validation_report.issues().iter().any(|i| i.code == "VESID-NOT-DETERMINED"));
    let _ = std::fs::remove_dir_all(&dir);
}
