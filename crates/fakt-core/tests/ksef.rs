//! `KsefTest` of the Java core: the structured invoice of KSeF, which structure gets which schema, what the app reads,
//! and the checks of KSeF.

use fakt_core::analyze::analyze_xml;
use fakt_core::date::Date;
use fakt_core::document::InvoiceSummary;
use fakt_core::peppol::Party;
use fakt_core::test_invoice::{Country, Format, Process, TestInvoice, is_valid_date};
use fakt_core::{ValidationLayer, ValidationProfile, ValidationReport, validate_xml};
use regex::Regex;

const FA2: &str = "http://crd.gov.pl/wzor/2023/06/29/12648/";
const NONE: [&str; 0] = [];

fn invoice_of(day: Option<Date>, credit_note: bool) -> String {
    let (country, format) = (Country::Poland, Format::Ksef);
    let made = TestInvoice::new(country, format, Process::None, credit_note, "T-1", day, "T-0", day, country.sample_lines(), vec![]);
    String::from_utf8(made.unwrap().to_xml()).unwrap()
}

fn invoice(credit_note: bool) -> String {
    invoice_of(Date::new(2026, 12, 20), credit_note)
}

fn validate(xml: &str) -> ValidationReport {
    validate_xml(xml.as_bytes(), "invoice.xml", ValidationProfile::Default, "")
}

fn problems_of(report: &ValidationReport) -> Vec<String> {
    report.issues().iter().filter(|i| i.blocking() || i.warning()).map(|i| i.code.clone()).collect()
}

fn problems(xml: &str) -> Vec<String> {
    problems_of(&validate(xml))
}

fn summary(xml: &str) -> InvoiceSummary {
    analyze_xml(xml.as_bytes()).unwrap().summary
}

#[test]
fn reads_the_values_of_the_invoice() {
    let analysis = analyze_xml(invoice(false).as_bytes()).unwrap();
    let expected = InvoiceSummary {
        invoice_id: "T-1".into(),
        type_code: "VAT".into(),
        issue_date: "2026-12-20".into(),
        seller_name: "Test Seller Sp. z o.o.".into(),
        buyer_name: "Test Buyer Sp. z o.o.".into(),
        currency: "PLN".into(),
        line_count: 2,
        tax_total: "213.23".into(),
        grand_total: "1237.73".into(),
        due_payable: "1237.73".into(),
        guideline_id: "http://crd.gov.pl/wzor/2025/06/25/13775/".into(),
        syntax_id: "ksef".into(),
        profile_name: "KSeF FA(3)".into(),
        ves_id: "pl.ksef:ksef:3.0.0".into(),
    };
    assert_eq!(analysis.summary, expected);
    assert!(!analysis.cii && !analysis.ubl && !analysis.cdar);
    for (party, number) in [(Party::Seller, "9999999982"), (Party::Buyer, "9999999976")] {
        let details = analysis.party(party);
        assert_eq!((details.vat_id.as_str(), details.tax_registration_id.as_str(), details.country_code.as_str()), (number, "", "PL"));
    }
    assert!(analysis.peppol_endpoints.iter().all(|e| e.participant_id.is_none()));
}

#[test]
fn the_amount_to_pay_follows_the_payment() {
    let payment = Regex::new("(?s)<Platnosc>.*</Platnosc>").unwrap();
    let paid = payment.replace(&invoice(false), "<Platnosc><Zaplacono>1</Zaplacono><DataZaplaty>2026-12-20</DataZaplaty></Platnosc>").into_owned();
    assert_eq!(problems(&paid), NONE);
    assert_eq!(summary(&paid).due_payable, "0");
    let settled = invoice(false).replace("<Platnosc>", "<Rozliczenie><DoZaplaty>1000</DoZaplaty></Rozliczenie><Platnosc>");
    assert_eq!(problems(&settled), NONE);
    assert_eq!(summary(&settled).due_payable, "1000");
}

/// A correcting invoice states the difference, so crediting everything turns every sign around.
#[test]
fn a_credit_note_is_a_correcting_invoice() {
    let correction = invoice(true);
    let s = summary(&correction);
    assert_eq!([s.type_code, s.tax_total, s.grand_total, s.due_payable], ["KOR", "-213.23", "-1237.73", "-1237.73"]);
    assert!(correction.contains("<NrFaKorygowanej>T-0<"), "{correction}");
    assert_eq!(problems(&correction), NONE);
}

#[test]
fn each_structure_runs_its_own_schema() {
    // FA(2) knows neither JST nor GV of the buyer, and has its own rate of zero.
    let old = invoice(false).replace(Format::Ksef.specification(), FA2).replace("FA (3)", "FA (2)").replace("<WariantFormularza>3", "<WariantFormularza>2");
    let old = Regex::new(r"\s*<(JST|GV)>2</(JST|GV)>").unwrap().replace_all(&old, "").into_owned();
    for profile in [ValidationProfile::Default, ValidationProfile::FranceCtc] {
        let report = validate_xml(old.as_bytes(), "invoice.xml", profile, "");
        assert_eq!(report.issues()[0].message, "pl.ksef:ksef:2.0.0");
        assert_eq!(problems_of(&report), ["KSEF-OLD-STRUCTURE"], "{:?}", report.issues());
    }
    for other in ["http://crd.gov.pl/wzor/2021/11/29/11089/", "http://crd.gov.pl/wzor/2026/03/06/14189/"] {
        assert_eq!(problems(&invoice(false).replace(Format::Ksef.specification(), other)), ["KSEF-VERSION"]);
    }
}

#[test]
fn schema_errors_name_their_element() {
    let report = validate(&invoice(false).replace("<P_1>2026-12-20<", "<P_1>today<"));
    assert_eq!(report.issues().iter().find(|i| i.error()).unwrap().location, "/fa:Faktura[1]/fa:Fa[1]/fa:P_1[1]");
    assert!(report.issues().iter().any(|i| i.code == "RULES-NOT-RUN" && i.layer == ValidationLayer::PlKsef));
}

fn assert_finding(code: &str, blocking: bool, xml: &str) {
    let report = validate(xml);
    let found: Vec<_> = report.issues().iter().filter(|i| i.blocking() || i.warning()).collect();
    assert_eq!(found.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), [code], "{found:?}");
    assert_eq!(found[0].layer, ValidationLayer::PlKsef);
    assert!(found[0].location.starts_with("/fa:Faktura[1]"), "{found:?}");
    assert_eq!(report.has_blocking_errors(), blocking);
}

#[test]
fn checks_what_ksef_checks_in_the_file() {
    let invoice = invoice(false);
    assert_finding("KSEF-ENCODING", true, &format!("\u{FEFF}{invoice}"));
    // In ISO 8859-2, ł is 0xB3, ó is 0xF3 and ś is 0xB6.
    let latin: Vec<u8> = invoice
        .replace("encoding=\"UTF-8\"", "encoding=\"ISO-8859-2\"")
        .chars()
        .map(|c| match c {
            'ł' => 0xB3,
            'ó' => 0xF3,
            'ś' => 0xB6,
            c => u8::try_from(c).ok().filter(u8::is_ascii).unwrap_or_else(|| panic!("{c}")),
        })
        .collect();
    let report = validate_xml(&latin, "invoice.xml", ValidationProfile::Default, "");
    assert_eq!(report.issues().iter().filter(|i| i.error()).map(|i| i.code.as_str()).collect::<Vec<_>>(), ["KSEF-ENCODING"]);
    assert_finding("KSEF-INSTRUCTION", true, &invoice.replacen("<Faktura", "<?xml-stylesheet href=\"a.xsl\"?><Faktura", 1));
    assert_finding("KSEF-INSTRUCTION", true, &invoice.replace("<Fa>", "<Fa><?note?>"));
    assert_finding("KSEF-CHARACTER", true, &invoice.replace("Consulting day", "Consulting\u{80}day"));
    assert_eq!(problems(&invoice.replace("Consulting day", "Zażółć gęślą jaźń 😀")), NONE);
    assert_finding("KSEF-NIP", true, &invoice.replace("<NIP>9999999982", "<NIP>9999999983"));
    assert_finding("KSEF-NIP", true, &invoice.replace("<NIP>9999999976", "<NIP>9999999977"));
    assert_finding("KSEF-DATE", false, &invoice.replace("<P_1>2026", "<P_1>2049"));
    assert_finding("KSEF-SIZE", false, &invoice.replace("</Faktura>", &format!("<!--{}--></Faktura>", "x".repeat(1_000_000))));
}

#[test]
fn is_never_converted_or_anonymized() {
    let xml = invoice(false).into_bytes();
    let path = std::path::Path::new("a.xml");
    assert!(fakt_core::anonymize::anonymize_xml(&xml).is_err());
    assert!(fakt_core::facturx_pdf::convert_to_facturx(&xml).is_err());
    assert!(fakt_core::convert::convert_ubl_to_cii_content(path, &xml).is_err());
    assert!(fakt_core::convert::convert_cii_to_ubl_content(path, &xml).is_err());
}

#[test]
fn a_test_invoice_keeps_to_the_dates_of_the_schema() {
    assert!(!is_valid_date(Format::Ksef, Date::new(2016, 12, 31)));
    assert!(!is_valid_date(Format::Ksef, Date::new(2049, 1, 1)));
    assert!(is_valid_date(Format::PeppolBis, Date::new(2016, 12, 31)));
    for day in [Date::new(2017, 1, 1), Date::new(2048, 12, 31)] {
        assert!(!validate(&invoice_of(day, false)).has_blocking_errors(), "{day:?}");
    }
}
