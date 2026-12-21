//! End-to-end checks of `validate_xml` on small documents written for these tests. The full
//! comparison with the Java app runs on a corpus outside the repository (see tools/java-oracle).

use fakt_core::{validate_xml, Severity, ValidationProfile};

fn codes(r: &fakt_core::ValidationReport) -> Vec<String> {
    r.issues().iter().map(|i| i.code.clone()).collect()
}

#[test]
fn incomplete_cii_invoice_breaks_business_rules() {
    let xml = include_bytes!("data/minimal-cii.xml");
    let r = validate_xml(xml, "minimal-cii.xml", ValidationProfile::Default, "");
    let c = codes(&r);
    assert_eq!(r.issues()[0].code, "VESID");
    assert!(r.issues()[0].message.starts_with("eu.cen.en16931:cii:"), "{:?}", r.issues()[0]);
    assert!(c.contains(&"RULE-SET-VERSIONS".to_string()));
    // No seller VAT data, no totals, no lines: the EN 16931 rules fail.
    assert!(c.iter().any(|c| c.starts_with("BR-")), "{c:?}");
    assert!(!c.iter().any(|c| c.ends_with("PHIVE-ERROR")), "{c:?}");
    assert!(r.error_count() > 0);
}

#[test]
fn an_older_rule_set_version_can_be_chosen() {
    let xml = include_bytes!("data/minimal-cii.xml");
    let r = validate_xml(xml, "minimal-cii.xml", ValidationProfile::Default, "1.3.15");
    let v = fakt_core::registry::RuleSetVersions::of(&r).expect("rule set versions");
    assert_eq!(v.used_version, "1.3.15");
    assert_ne!(v.default_version, "1.3.15");
}

#[test]
fn malformed_xml_is_fatal() {
    let r = validate_xml(b"<a><b></a>", "bad.xml", ValidationProfile::Default, "");
    assert_eq!(codes(&r), ["XML-MALFORMED"]);
    assert_eq!(r.issues()[0].severity, Severity::Fatal);
}

#[test]
fn unknown_documents_have_no_rule_set() {
    let r = validate_xml(b"<note xmlns='urn:example'/>", "note.xml", ValidationProfile::Default, "");
    assert_eq!(codes(&r), ["VESID-NOT-DETERMINED"]);
}

#[test]
fn schema_errors_skip_the_business_rules() {
    let xml = String::from_utf8_lossy(include_bytes!("data/minimal-cii.xml")).replace("<ram:TypeCode>380</ram:TypeCode>", "<ram:Bogus/>");
    let r = validate_xml(xml.as_bytes(), "x.xml", ValidationProfile::Default, "");
    let c = codes(&r);
    assert!(c.contains(&"XSD".to_string()), "{c:?}");
    assert_eq!(c.last().map(String::as_str), Some("RULES-NOT-RUN"));
    let xsd = r.issues().iter().find(|i| i.code == "XSD").unwrap();
    assert_eq!(xsd.location, "/rsm:CrossIndustryInvoice[1]/rsm:ExchangedDocument[1]/ram:Bogus[1]");
}
