//! Ported from `PintAeTest` of the Java core: invoices of the United Arab Emirates (Peppol PINT AE), their rules,
//! rendering, conversions and anonymized copy.

use fakt_core::anonymize::{Anonymized, anonymize_xml};
use fakt_core::facturx_pdf::{convert_to_facturx, convert_to_zugferd_xrechnung};
use fakt_core::registry::{REFERENCE_DATE_ENV, RuleSetVersions};
use fakt_core::{MessageCode, ValidationProfile, ValidationReport};
use std::path::Path;
use std::sync::Once;

const BILLING: &str = "urn:peppol:pint:billing-1@ae-1";
const EN16931: &str = "urn:cen.eu:en16931:2017";

fn invoice() -> String {
    include_str!("data/pint-ae-invoice.xml").replace("\r\n", "\n")
}

fn credit_note() -> String {
    invoice()
        .replace("xsd:Invoice-2", "xsd:CreditNote-2")
        .replace("<Invoice ", "<CreditNote ")
        .replace("</Invoice>", "</CreditNote>")
        .replace("<cbc:DueDate>2027-02-10</cbc:DueDate>", "")
        .replace("<cbc:InvoiceTypeCode>380</cbc:InvoiceTypeCode>", "<cbc:CreditNoteTypeCode>381</cbc:CreditNoteTypeCode>")
        .replace("cac:InvoiceLine>", "cac:CreditNoteLine>")
        .replace("cbc:InvoicedQuantity", "cbc:CreditedQuantity")
}

fn self_billing(xml: &str) -> String {
    xml.replace("pint:billing-1@", "pint:selfbilling-1@")
}

/// `xml` with one change, which has to be one.
fn with(xml: &str, old: &str, new: &str) -> String {
    assert!(xml.contains(old), "{old}");
    xml.replace(old, new)
}

fn validate_by(xml: &str, version: &str) -> ValidationReport {
    static DAY: Once = Once::new();
    // SAFETY: every test of this file validates through here, and the day is the same for all.
    DAY.call_once(|| unsafe { std::env::set_var(REFERENCE_DATE_ENV, "2026-12-27") });
    fakt_core::validate_xml(xml.as_bytes(), "invoice.xml", ValidationProfile::Default, version)
}

fn findings(report: &ValidationReport) -> Vec<String> {
    report.issues().iter().filter(|i| i.blocking() || i.warning()).map(|i| format!("{} {}", i.code, i.message)).collect()
}

fn assert_clean(report: &ValidationReport) {
    assert!(RuleSetVersions::of(report).is_some(), "{:?}", report.issues());
    assert_eq!(findings(report), Vec::<String>::new());
}

fn copy_of(xml: &str) -> String {
    let Anonymized { bytes, review } = anonymize_xml(xml.as_bytes()).unwrap();
    assert!(review.is_empty(), "{review:?}");
    String::from_utf8(bytes).unwrap()
}

#[test]
fn a_correct_invoice_passes_the_rules_in_force_and_the_previous_ones() {
    let report = validate_by(&invoice(), "");
    assert_clean(&report);
    let v = RuleSetVersions::of(&report).unwrap();
    assert_eq!((v.rule_set.as_str(), v.default_version.as_str()), ("org.peppol.pint.ae:invoice", "2026.11"));
    assert_eq!(v.versions, ["2026.11", "2026.5"]);

    let previous = validate_by(&invoice(), "2026.5");
    assert_clean(&previous);
    assert_eq!(RuleSetVersions::of(&previous).unwrap().used_version, "2026.5");
}

#[test]
fn reports_broken_rules() {
    for (rule, old, new) in [
        ("ibr-co-16", ">1050.00</cbc:PayableAmount>", ">999.00</cbc:PayableAmount>"),
        ("ibr-132-ae", "199999999100003", "123"),
        ("ibr-154-ae", "<cbc:ProfileExecutionID>00001010</cbc:ProfileExecutionID>", ""),
        ("ibr-128-ae", ">SHJ<", ">Sharjah<"),
    ] {
        for version in ["2026.11", "2026.5"] {
            let report = validate_by(&with(&invoice(), old, new), version);
            // Version 2026.5 asks a seller or a buyer only whether an emirate is there.
            let is_reported = rule != "ibr-128-ae" || version != "2026.5";
            assert_eq!(report.issues().iter().any(|i| i.blocking() && i.code == rule), is_reported, "{rule} {version} {:?}", findings(&report));
        }
    }
}

#[test]
fn every_kind_of_document_has_its_own_rule_set_and_name() {
    for (xml, artifact, name) in [
        (invoice(), "invoice", "Invoice"),
        (credit_note(), "creditnote", "Credit Note"),
        (self_billing(&invoice()), "invoice-self-billing", "Self-Billing Invoice"),
        (self_billing(&credit_note()), "creditnote-self-billing", "Self-Billing Credit Note"),
        // The space around it does not count.
        (with(&invoice(), BILLING, &format!(" {BILLING}\n")), "invoice", "Invoice"),
    ] {
        for version in ["2026.11", "2026.5"] {
            let report = validate_by(&xml, version);
            let v = RuleSetVersions::of(&report).unwrap_or_else(|| panic!("{artifact} {:?}", report.issues()));
            assert_eq!(v.rule_set, format!("org.peppol.pint.ae:{artifact}"));
            assert_eq!((v.used_version.as_str(), &v.versions[..]), (version, &["2026.11".to_string(), "2026.5".to_string()][..]));
        }
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let identity = fakt_core::identity::document_identity(&doc, &Default::default());
        assert_eq!(identity.profile_name, format!("Peppol PINT AE {name}"));
    }
}

#[test]
fn runs_the_schema_and_the_two_rule_files_and_nothing_of_en16931() {
    let sets: Vec<_> = helger_phive_rules::all().iter().filter(|v| v.group.starts_with("org.peppol.pint")).collect();
    assert_eq!(sets.len(), 8);
    for set in sets {
        let folder = if set.artifact.ends_with("-self-billing") { "selfbilling" } else { "billing" };
        let kind = if set.artifact.starts_with("credit") { "CreditNote" } else { "Invoice" };
        let rules = format!("external/schematron/pint-ae/{}/{folder}", set.version);
        let resources: Vec<_> = set.executors.iter().map(|e| e.resource().trim_start_matches('/')).collect();
        assert_eq!(
            resources,
            [
                format!("external/schemas/ubl21/maindoc/UBL-{kind}-2.1.xsd"),
                format!("{rules}/PINT-UBL-validation-preprocessed.xslt"),
                format!("{rules}/PINT-jurisdiction-aligned-rules.xslt"),
            ]
        );
    }
}

#[test]
fn pint_of_other_countries_still_has_no_rules() {
    for country in ["sg-1", "aunz-1", "jp-1", "my-1", "eu-1", "om-1", "ae-2"] {
        let report = validate_by(&with(&invoice(), "@ae-1", &format!("@{country}")), "");
        assert!(report.issues().iter().any(|i| i.fatal()), "{country} {:?}", report.issues());
    }
}

fn pages(xml: &str) -> String {
    let pdf = fakt_core::visualize::visualize_xml_into_pdf(xml.as_bytes()).unwrap();
    let doc = lopdf::Document::load_mem(&pdf).unwrap();
    let numbers: Vec<u32> = doc.get_pages().keys().copied().collect();
    doc.extract_text(&numbers).unwrap().split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_rendering_names_a_tax_invoice_its_transaction_types_and_the_registrations() {
    let shown = pages(&invoice());
    for text in [
        "TAX INVOICE",
        "Transaction type Continuous supply, E-commerce",
        "Legal ID type Commercial/Trade license · Example Licensing Office",
        "Legal ID type Passport · GB",
    ] {
        assert!(shown.contains(text), "{text}: {shown}");
    }
    assert!(pages(&credit_note()).contains("TAX CREDIT NOTE"));
    assert!(!pages(&with(&invoice(), "00001010", "00000000")).contains("Transaction type"));

    let european = pages(&with(&invoice(), BILLING, EN16931));
    assert!(european.contains("COMMERCIAL INVOICE"), "{european}");
    assert!(!european.contains("Legal ID type") && !european.contains("Transaction type"), "{european}");
}

#[test]
fn refuses_conversions_to_formats_that_pint_does_not_have() {
    for specification in [BILLING, "urn:peppol:pint:billing-1@jp-1"] {
        let xml = with(&invoice(), BILLING, specification);
        let cii = fakt_core::convert::convert_ubl_to_cii_content(Path::new("invoice.xml"), xml.as_bytes()).unwrap_err();
        assert_eq!(cii.code(), Some(MessageCode::PINT_TO_CII));
        assert_eq!(cii.to_string(), format!("Peppol PINT invoices exist in UBL only, so this one was not converted to CII. It names {specification} (BT-24)."));
        assert_eq!(convert_to_facturx(xml.as_bytes()).unwrap_err().code(), Some(MessageCode::FACTURX_PROFILE));
        assert_eq!(convert_to_zugferd_xrechnung(xml.as_bytes()).unwrap_err().code(), Some(MessageCode::XRECHNUNG_PROFILE));
    }
}

#[test]
fn an_anonymized_copy_stays_valid_and_can_be_anonymized_again() {
    let copy = copy_of(&invoice());
    for secret in [
        "Sample Dune",
        "Sample Palm",
        "Sample Oasis",
        "19999999",
        "EX-00000",
        "UAE-2027-0001",
        "Example Street",
        "SHJ",
        "DXB",
        // Java keeps the name of the authority.
        "Example Licensing Office",
    ] {
        assert!(!copy.contains(secret), "{secret}");
    }
    for kept in [r#"schemeAgencyID="TL""#, r#"schemeAgencyID="PAS" schemeAgencyName="GB""#, ">00001010<", ">AUH<"] {
        assert!(copy.contains(kept), "{kept} {copy}");
    }
    let again = copy_of(&copy);
    assert_eq!(copy, again);
    for version in ["2026.11", "2026.5"] {
        assert_clean(&validate_by(&copy, version));
    }
}

#[test]
fn an_anonymized_copy_keeps_the_forms_the_rules_ask_for() {
    let party =
        |id: &str| format!("<cac:PartyIdentification><cbc:ID>{id}</cbc:ID></cac:PartyIdentification>\n      <cac:PartyName><cbc:Name>Sample Dune Trading<");
    let xml = with(&invoice(), "<cac:PartyName><cbc:Name>Sample Dune Trading<", &party("199999999300003"));
    let xml = with(&xml, ">199999999200003<", ">1999999992<");
    let xml = with(&xml, r#""0235">1999999992<"#, r#""0235">9900000098<"#);
    let copy = copy_of(&xml);
    for kept in [
        "<cbc:CompanyID>100000000000003<",
        "<cbc:CompanyID>1000000000<",
        "<cbc:ID>100000000000103<",
        r#"schemeID="0235">1000000000<"#,
        r#"schemeID="0235">9900000098<"#,
        ">Anonymized Payee<",
        ">ANONYMIZED-PAYEE-COMPANY-ID<",
    ] {
        assert!(copy.contains(kept), "{kept} {copy}");
    }
    // OpenPeppol's samples of version 2026.5 have this code for a passport.
    assert!(copy_of(&with(&xml, r#""PAS""#, r#""PASS""#)).contains(r#"schemeAgencyID="PASS" schemeAgencyName="GB""#));
    // Any other form is replaced as in other invoices.
    let copy = copy_of(&with(&with(&xml, ">199999999100003<", ">GB123456789<"), ">1999999991<", ">19999-1<"));
    assert!(copy.contains(">GBANONYMIZED-TAX-ID<") && copy.contains(">ANONYMIZED-ENDPOINT<"), "{copy}");
}

#[test]
fn the_uae_placeholders_are_not_used_for_other_invoices() {
    for specification in [EN16931, "urn:peppol:pint:billing-1@sg-1"] {
        let copy = copy_of(&with(&invoice(), BILLING, specification));
        assert!(copy.contains(">ANONYMIZED-ENDPOINT<") && copy.contains(">ANONYMIZED-TAX-ID<") && copy.contains(">Anonymized Region<"), "{copy}");
        assert!(!copy.contains("10000000") && !copy.contains("schemeAgency"), "{copy}");
    }
}
