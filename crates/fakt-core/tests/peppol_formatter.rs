//! Ported from `PeppolDocumentTypeFormatterTest` of the Java core.

use std::collections::{HashMap, HashSet};

use fakt_core::peppol::format_document_type as format;
use helger_peppol::codelists::DOCUMENT_TYPES;

const UBL_INVOICE: &str = "busdox-docid-qns::urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##";
const UBL_CREDIT_NOTE: &str = "busdox-docid-qns::urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2::CreditNote##";
const CII_INVOICE: &str = "busdox-docid-qns::urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100::CrossIndustryInvoice##";
const XRECHNUNG_3: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";

#[test]
fn names_xrechnung_like_the_peppol_directory() {
    assert_eq!("XRechnung UBL Invoice V3.0", format(&format!("{UBL_INVOICE}{XRECHNUNG_3}::2.1")));
    assert_eq!("XRechnung UBL Credit Note V3.0", format(&format!("{UBL_CREDIT_NOTE}{XRECHNUNG_3}::2.1")));
    assert_eq!("XRechnung CII Invoice V3.0", format(&format!("{CII_INVOICE}{XRECHNUNG_3}::D16B")));
}

#[test]
fn names_peppol_billing_and_self_billing_like_the_peppol_directory() {
    assert_eq!(
        "Peppol BIS Billing UBL Invoice V3",
        format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1"))
    );
    assert_eq!(
        "Peppol BIS Self-Billing UBL Invoice V3",
        format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:selfbilling:3.0::2.1"))
    );
    assert_eq!("EN 16931 UBL Invoice", format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017::2.1")));
}

#[test]
fn names_french_documents_like_the_peppol_directory() {
    assert_eq!("France UBL Credit Note CIUS", format(&format!("{UBL_CREDIT_NOTE}urn:cen.eu:en16931:2017#compliant#urn:peppol:france:billing:cius:1.0::2.1")));
    assert_eq!(
        "France UBL Credit Note Extension",
        format(&format!("{UBL_CREDIT_NOTE}urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:extended:1.0::2.1"))
    );
    assert_eq!(
        "France Factur-X",
        format("busdox-docid-qns::urn:peppol:doctype:pdf+xml##urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:Factur-X:1.0::D22B")
    );
    assert_eq!(
        "France CDAR",
        format(
            "busdox-docid-qns::urn:un:unece:uncefact:data:standard:CrossDomainAcknowledgementAndResponse:100::CrossDomainAcknowledgementAndResponse##urn:peppol:france:billing:cdv:1.0::D22B"
        )
    );
}

#[test]
fn uses_official_peppol_names_for_registered_application_responses() {
    let response = "busdox-docid-qns::urn:oasis:names:specification:ubl:schema:xsd:ApplicationResponse-2::ApplicationResponse##urn:fdc:peppol.eu:poacc:trns:";
    assert_eq!("Peppol Invoice Response transaction 3.0", format(&format!("{response}invoice_response:3::2.1")));
    assert_eq!("Peppol Message Level Response transaction 3.0", format(&format!("{response}mlr:3::2.1")));
}

#[test]
fn every_predefined_document_type_gets_its_official_name() {
    for d in DOCUMENT_TYPES {
        assert_eq!(d.1, format(d.0), "{}", d.0);
    }
}

#[test]
fn predefined_document_types_share_a_name_only_where_the_peppol_code_list_does() {
    let mut by_label: HashMap<String, HashSet<&str>> = HashMap::new();
    for d in DOCUMENT_TYPES {
        by_label.entry(format(d.0)).or_default().insert(d.1);
    }
    let merged: Vec<String> = by_label.iter().filter(|(_, n)| n.len() > 1).map(|(l, n)| format!("{l} <= {n:?}")).collect();
    assert!(merged.is_empty(), "distinct document types share a label: {merged:?}");
}

#[test]
fn names_an_unlisted_cius_by_its_own_specification_instead_of_en16931() {
    assert_eq!(
        "UBL Invoice — urn:example:cius:9.9 · EN 16931 compliant",
        format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017#compliant#urn:example:cius:9.9::2.1"))
    );
    assert_eq!(
        "UBL Invoice — urn:example:extension:1 · EN 16931 conformant",
        format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0#conformant#urn:example:extension:1::2.1"))
    );
}

#[test]
fn names_unlisted_releases_of_known_profiles() {
    assert_eq!(
        "UBL Invoice — Peppol BIS Billing 3.0 · EN 16931 compliant",
        format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.2"))
    );
    assert_eq!(
        "Factur-X PDF + XML — Factur-X 1.0 (D23B) · EN 16931 conformant",
        format("busdox-docid-qns::urn:peppol:doctype:pdf+xml##urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:Factur-X:1.0::D23B")
    );
    assert_eq!(
        "UBL Invoice — PINT Billing @zz-1",
        format("peppol-doctype-wildcard::urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:peppol:pint:billing-1@zz-1::2.1")
    );
    assert_eq!("UBL Invoice — EN 16931", format(&format!("{UBL_INVOICE}urn:cen.eu:en16931:2017::2.2")));
}

#[test]
fn names_a_missing_or_unknown_type() {
    assert_eq!("Other document", format(" "));
    assert_eq!("Other document", format("busdox-docid-qns::urn:example:doc"));
}
