//! Ported from `XsdValidationTest` of the Java core: Schematron rules alone accept XML that breaks
//! its schema, so every rule set must check the XSD first.

use fakt_core::date::Date;
use fakt_core::report::{RULES_NOT_RUN_CODE, XSD_CODE};
use fakt_core::test_invoice::*;
use fakt_core::{Severity, ValidationIssue, ValidationLayer, ValidationProfile, ValidationReport};

const NUMBER: &str = "XSD-1";

fn validate(xml: &str, profile: ValidationProfile) -> ValidationReport {
    fakt_core::validate_xml(xml.as_bytes(), "test.xml", profile, "")
}

fn changed(before: &str, after: String) -> String {
    assert_ne!(before, after);
    after
}

fn ubl(country: Country, format: Format) -> String {
    let invoice = TestInvoice::new(
        country,
        format,
        processes(country, format, false)[0],
        false,
        NUMBER,
        Date::new(2026, 12, 8),
        "",
        None,
        country.sample_lines(),
        vec![],
    )
    .unwrap();
    String::from_utf8(invoice.to_xml()).unwrap()
}

fn cii(country: Country, format: Format) -> String {
    let xml = fakt_core::convert::convert_ubl_to_cii_content(std::path::Path::new("test.xml"), ubl(country, format).as_bytes()).unwrap().xml;
    String::from_utf8(xml).unwrap()
}

fn facturx(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-xsd-{name}", env!("CARGO_CRATE_NAME")));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("test.pdf");
    std::fs::write(&pdf, fakt_core::facturx_pdf::convert_to_facturx(ubl(Country::France, Format::FacturxEn16931).as_bytes()).unwrap()).unwrap();
    let xml = String::from_utf8(fakt_core::pdf::extract_primary_xml(&pdf).unwrap()).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    xml
}

fn with_unknown_element(cii: &str) -> String {
    let number = format!("<ram:ID>{NUMBER}</ram:ID>");
    changed(cii, cii.replace(&number, &format!("{number}<ram:Unknown>x</ram:Unknown>")))
}

fn xsd_errors(report: &ValidationReport) -> Vec<&ValidationIssue> {
    report.issues().iter().filter(|i| i.blocking() && i.code == XSD_CODE).collect()
}

fn layers_not_run(report: &ValidationReport) -> Vec<ValidationLayer> {
    report.issues().iter().filter(|i| i.severity == Severity::Info && i.code == RULES_NOT_RUN_CODE).map(|i| i.layer).collect()
}

fn assert_xsd_error(report: &ValidationReport, location: &str) {
    let errors = xsd_errors(report);
    assert_eq!(1, errors.len(), "{:?}", report.issues());
    assert_eq!(1, report.blocking_count(), "{:?}", report.issues());
    assert_eq!(location, errors[0].location);
    assert!(errors[0].artefact.ends_with(".xsd"), "{}", errors[0].artefact);
    assert_eq!("test.xml", errors[0].details.source_location);
    assert_eq!(vec![ValidationLayer::Phive], layers_not_run(report));
}

#[test]
fn every_registered_rule_set_starts_with_an_xsd_that_stops_the_run() {
    for ves in helger_phive_rules::all() {
        assert!(matches!(ves.executors.first().map(helger_phive_rules::Executor::inner), Some(helger_phive_rules::Executor::Xsd { .. })), "{}", ves.id());
    }
}

#[test]
fn ubl_that_only_breaks_its_schema_is_an_error_at_its_element() {
    let xml = ubl(Country::Belgium, Format::PeppolBis);
    assert!(!validate(&xml, ValidationProfile::Default).has_blocking_errors());
    let number = format!("<cbc:ID>{NUMBER}</cbc:ID>");
    let re = regex::Regex::new(&format!(r"(?s)({})(\s*)(<cbc:IssueDate>[^<]*</cbc:IssueDate>)", regex::escape(&number))).unwrap();
    let swapped = changed(&xml, re.replace(&xml, "$3$2$1").into_owned());
    assert_xsd_error(&validate(&swapped, ValidationProfile::Default), "/ubl:Invoice[1]/cbc:IssueDate[1]");
    let unknown = changed(&xml, xml.replace(&number, &format!("{number}<cbc:Unknown>x</cbc:Unknown>")));
    assert_xsd_error(&validate(&unknown, ValidationProfile::Default), "/ubl:Invoice[1]/cbc:Unknown[1]");
}

#[test]
fn the_location_counts_the_elements_of_the_same_name() {
    let xml = ubl(Country::Belgium, Format::PeppolBis);
    let first = xml.find("<cac:InvoiceLine>").unwrap();
    let second = first + 1 + xml[first + 1..].find("<cac:InvoiceLine>").unwrap();
    let inside = second + "<cac:InvoiceLine>".len();
    let broken = format!("{}<cbc:Unknown>x</cbc:Unknown>{}", &xml[..inside], &xml[inside..]);
    assert_xsd_error(&validate(&broken, ValidationProfile::Default), "/ubl:Invoice[1]/cac:InvoiceLine[2]/cbc:Unknown[1]");
}

#[test]
fn cii_that_only_breaks_its_schema_is_an_error_at_its_element() {
    let xml = cii(Country::Germany, Format::XrechnungCii);
    assert!(!validate(&xml, ValidationProfile::Default).has_blocking_errors());
    assert_xsd_error(
        &validate(&with_unknown_element(&xml), ValidationProfile::Default),
        "/rsm:CrossIndustryInvoice[1]/rsm:ExchangedDocument[1]/ram:Unknown[1]",
    );
}

/// Both schemas fail: the error is listed once, and both layers say that their rules did not run.
#[test]
fn a_schema_error_of_both_france_ctc_layers_is_reported_once() {
    let report = validate(&with_unknown_element(&facturx("both")), ValidationProfile::FranceCtc);
    assert_eq!(1, report.blocking_count(), "{:?}", report.issues());
    assert_eq!(ValidationLayer::Phive, xsd_errors(&report)[0].layer);
    assert_eq!(vec![ValidationLayer::Phive, ValidationLayer::FrCtc], layers_not_run(&report));
}

/// ValidFromDateTime has another type in the D22B schema of the France rules than in the D16B
/// schema of EN 16931. Only the France rule set rejects it then, and its BR-FR rules do not run.
#[test]
fn a_schema_error_of_only_the_france_ctc_layer_is_reported() {
    let notes = regex::Regex::new(r"(?s)<ram:IncludedNote>.*?</ram:IncludedNote>\s*").unwrap();
    let without_notes = notes.replace_all(&facturx("france"), "").into_owned();
    assert!(validate(&without_notes, ValidationProfile::FranceCtc).issues().iter().any(|i| i.blocking() && i.code.starts_with("BR-FR-05")));
    let settlement = without_notes.find("<ram:ApplicableHeaderTradeSettlement>").unwrap();
    let tax = settlement + without_notes[settlement..].find("<ram:ApplicableTradeTax>").unwrap();
    let xml = format!(
        "{}{}{}",
        &without_notes[..tax],
        "<ram:SpecifiedTradeSettlementPaymentMeans><ram:TypeCode>48</ram:TypeCode>\n\
         <ram:ApplicableTradeSettlementFinancialCard><ram:ID>1234</ram:ID><ram:ValidFromDateTime>\n\
         <udt:DateTimeString format=\"102\">20260101</udt:DateTimeString></ram:ValidFromDateTime>\n\
         </ram:ApplicableTradeSettlementFinancialCard></ram:SpecifiedTradeSettlementPaymentMeans>\n",
        &without_notes[tax..]
    );
    assert!(!validate(&xml, ValidationProfile::Default).has_blocking_errors());

    let report = validate(&xml, ValidationProfile::FranceCtc);
    assert!(report.has_blocking_errors(), "{:?}", report.issues());
    let error = xsd_errors(&report)[0];
    assert_eq!(ValidationLayer::FrCtc, error.layer);
    assert!(error.location.ends_with("/ram:ValidFromDateTime[1]"), "{}", error.location);
    assert_eq!(vec![ValidationLayer::FrCtc], layers_not_run(&report));
}

#[test]
fn a_valid_invoice_has_no_note_about_rules_that_did_not_run() {
    assert_eq!(Vec::<ValidationLayer>::new(), layers_not_run(&validate(&facturx("valid"), ValidationProfile::FranceCtc)));
}

/// The Schematron-only save option does not cover XML that breaks its schema.
#[test]
fn a_schema_error_blocks_the_save() {
    let xml = ubl(Country::Belgium, Format::PeppolBis);
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-xsd-save", env!("CARGO_CRATE_NAME")));
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("invoice.xml");
    std::fs::write(&target, &xml).unwrap();
    let number = format!("<cbc:ID>{NUMBER}</cbc:ID>");
    let broken = changed(&xml, xml.replace(&number, &format!("{number}<cbc:Unknown>x</cbc:Unknown>")));
    for options in [fakt_core::pdf_save::SaveOptions::STRICT, fakt_core::pdf_save::SaveOptions::ALLOW_INVALID_SCHEMATRON] {
        assert!(matches!(fakt_core::document::overwrite_xml(&target, broken.as_bytes(), options), Err(fakt_core::FaktError::Facturx(_))));
    }
    assert_eq!(xml, std::fs::read_to_string(&target).unwrap());
    let _ = std::fs::remove_dir_all(&dir);
}
