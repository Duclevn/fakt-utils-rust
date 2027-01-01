//! `EbInterfaceTest` of the Java core: ebInterface, the Austrian invoice format.

use fakt_core::analyze::{XmlInvoiceAnalysis, analyze_xml};
use fakt_core::document::InvoiceSummary;
use fakt_core::national::NationalFormat;
use fakt_core::peppol::Party;
use fakt_core::registry::RuleSetVersions;
use fakt_core::test_invoice::{Country, Format, Process, TestInvoice};
use fakt_core::{ValidationLayer, ValidationProfile, ValidationReport, validate_xml};
use regex::Regex;

const RICH_43: &str = include_str!("data/ebinterface-4p3.xml");
const RICH_61: &str = include_str!("data/ebinterface-6p1.xml");

fn invoice(credit_note: bool) -> String {
    let day = fakt_core::date::Date::new(2027, 1, 1);
    let lines = Country::Austria.sample_lines();
    let made = TestInvoice::new(Country::Austria, Format::EbInterface, Process::None, credit_note, "T-1", day, "T-0", day, lines, vec![]);
    String::from_utf8(made.unwrap().to_xml()).unwrap()
}

fn validate(xml: &str) -> ValidationReport {
    validate_xml(xml.as_bytes(), "invoice.xml", ValidationProfile::Default, "")
}

fn problems(xml: &str) -> Vec<String> {
    validate(xml).issues().iter().filter(|i| i.blocking() || i.warning()).map(|i| i.code.clone()).collect()
}

fn analyze(xml: &str) -> XmlInvoiceAnalysis {
    analyze_xml(xml.as_bytes()).unwrap()
}

#[test]
fn reads_the_values_of_the_invoice() {
    let analysis = analyze(&invoice(false));
    let expected = InvoiceSummary {
        invoice_id: "T-1".into(),
        type_code: "Invoice".into(),
        issue_date: "2027-01-01".into(),
        seller_name: "Musterlieferant Test GmbH".into(),
        buyer_name: "Mustereinkauf Test GmbH".into(),
        currency: "EUR".into(),
        line_count: 2,
        tax_total: "192.45".into(),
        grand_total: "1216.95".into(),
        due_payable: "1216.95".into(),
        guideline_id: "http://www.ebinterface.at/schema/6p1/".into(),
        syntax_id: "ebinterface".into(),
        profile_name: "ebInterface 6.1".into(),
        ves_id: "at.ebinterface:invoice:6.1".into(),
    };
    assert_eq!(analysis.summary, expected);
    assert!(analysis.national_format() == Some(NationalFormat::EbInterface) && !analysis.cii && !analysis.ubl && !analysis.cdar);
    for (party, vat_id) in [(Party::Seller, "ATU99999993"), (Party::Buyer, "ATU99999984")] {
        let details = analysis.party(party);
        assert_eq!((details.vat_id.as_str(), details.tax_registration_id.as_str(), details.country_code.as_str()), (vat_id, "", "AT"));
    }
    assert!(analysis.peppol_endpoints.iter().all(|e| e.participant_id.is_none()));
}

/// Version 4 has its attributes in the namespace, and another element for the tax.
#[test]
fn reads_version_4_too() {
    let analysis = analyze(RICH_43);
    let s = &analysis.summary;
    assert_eq!((s.type_code.as_str(), s.currency.as_str(), s.tax_total.as_str(), s.line_count), ("Invoice", "EUR", "162.00", 2));
    assert_eq!((s.profile_name.as_str(), s.ves_id.as_str()), ("ebInterface 4.3", "at.ebinterface:invoice:4.3"));
    assert_eq!(analysis.party(Party::Seller).country_code, "AT");
    assert_eq!(problems(RICH_43), [""; 0]);
    assert_eq!(analyze(RICH_61).summary.tax_total, "33.47");
    assert_eq!(analyze(&RICH_61.replace("<TaxAmount>32<", "<TaxAmount>3.2E1<")).summary.tax_total, "1.47");
}

/// Version 6.0 has the elements the test invoice uses, and 5.0 too. The France profile changes nothing.
#[test]
fn every_version_runs_its_own_schema() {
    for version in ["5.0", "6.0", "6.1"] {
        let xml = invoice(false).replace("schema/6p1/", &format!("schema/{}/", version.replace('.', "p")));
        // Version 5.0 names the language with three letters.
        let xml = if version == "5.0" { xml.replace("Language=\"en\"", "Language=\"eng\"") } else { xml };
        for profile in [ValidationProfile::Default, ValidationProfile::FranceCtc] {
            let report = validate_xml(xml.as_bytes(), "invoice.xml", profile, "");
            assert_eq!(report.issues()[0].message, format!("at.ebinterface:invoice:{version}"));
            assert!(!report.issues().iter().any(|i| i.blocking() || i.warning()), "{:?}", report.issues());
            assert_eq!(report.issues().last().unwrap().code, "EBINTERFACE-SCOPE");
        }
    }
    // Version 4.3 writes its attributes in the namespace of the format, so this is no valid invoice of it.
    let old = validate(&invoice(false).replace("schema/6p1/", "schema/4p3/"));
    assert_eq!(old.issues()[0].message, "at.ebinterface:invoice:4.3");
    assert!(old.issues().iter().any(|i| i.error() && i.code == "XSD"));
    assert!(old.issues().iter().any(|i| i.code == "RULES-NOT-RUN" && i.layer == ValidationLayer::AtGov));
    assert_eq!(problems(&invoice(false).replace("schema/6p1/", "schema/4p2/")), ["EBINTERFACE-VERSION"]);
}

#[test]
fn schema_errors_name_their_element() {
    let report = validate(&invoice(false).replace("<InvoiceDate>2027-01-01<", "<InvoiceDate>today<"));
    assert_eq!(report.issues().iter().find(|i| i.error()).unwrap().location, "/eb:Invoice[1]/eb:InvoiceDate[1]");
}

fn without(xml: &str, element: &str) -> String {
    let result = Regex::new(&format!(r"(?s)\s*<{element}[ >].*?</{element}>")).unwrap().replace(xml, "").into_owned();
    assert_ne!(result, xml, "{element}");
    result
}

fn method(xml: &str, method: &str) -> String {
    Regex::new("(?s)<UniversalBankTransaction>.*</UniversalBankTransaction>").unwrap().replace(xml, method).into_owned()
}

fn assert_rule(code: &str, xml: &str) {
    let report = validate(xml);
    let found: Vec<_> = report.issues().iter().filter(|i| i.blocking() || i.warning()).collect();
    assert_eq!(found.iter().map(|i| i.code.as_str()).collect::<Vec<_>>(), [code]);
    assert_eq!(found[0].layer, ValidationLayer::AtGov);
    assert!(found[0].location.starts_with("/eb:Invoice[1]"), "{:?}", found[0]);
    assert!(!report.has_blocking_errors());
}

#[test]
fn warns_about_what_the_public_sector_refuses() {
    let invoice = invoice(false);
    assert_rule("AT-GOV-DOCUMENT-TYPE", &invoice.replace("DocumentType=\"Invoice\"", "DocumentType=\"SelfBilling\""));
    for (code, element) in [
        ("AT-GOV-SUPPLIER-NUMBER", "InvoiceRecipientsBillerID"),
        ("AT-GOV-EMAIL", "Email"),
        ("AT-GOV-DELIVERY", "Delivery"),
        ("AT-GOV-ORDER", "OrderReference"),
        ("AT-GOV-PAYMENT", "PaymentMethod"),
        ("AT-GOV-IBAN", "IBAN"),
        ("AT-GOV-ACCOUNT", "BeneficiaryAccount"),
    ] {
        assert_rule(code, &without(&invoice, element));
    }
    let described = |length| invoice.replace("</Date>", &format!("</Date><Description>{}</Description>", "ü".repeat(length)));
    assert_rule("AT-GOV-DELIVERY-TEXT", &described(501));
    assert_eq!(problems(&described(500)), [""; 0]);
    assert_rule("AT-GOV-NO-PAYMENT", &method(&invoice, "<NoPayment/>"));
    assert_rule("AT-GOV-PAYMENT-METHOD", &method(&invoice, "<OtherPayment/>"));
    assert_rule("AT-GOV-DIRECT-DEBIT", &method(&invoice, "<SEPADirectDebit><Type>B2B</Type></SEPADirectDebit>"));
    let discount = "<Discount><PaymentDate>2027-01-10</PaymentDate><Percentage>3</Percentage></Discount>";
    let discounts = |list: &str| invoice.replace("</DueDate>", &format!("</DueDate>{list}"));
    assert_eq!(problems(&discounts(&discount.repeat(2))), [""; 0]);
    assert_rule("AT-GOV-DISCOUNTS", &discounts(&discount.repeat(3)));
    assert_rule("AT-GOV-DISCOUNT", &discounts(&discount.replace(">3<", ">100<")));
    let per = |base: &str| invoice.replace("<UnitPrice>24.90", &format!("<UnitPrice BaseQuantity=\"{base}\">24.90"));
    assert_rule("AT-GOV-BASE-QUANTITY", &per("7"));
    assert_rule("AT-GOV-BASE-QUANTITY", &per("0"));
    assert_eq!(problems(&per("100")), [""; 0]);
    let line = Regex::new("(?s)<ListLineItem>.*?</ListLineItem>").unwrap().find(&invoice).unwrap().as_str();
    assert_rule("AT-GOV-LINES", &invoice.replace("</ItemList>", &format!("{}</ItemList>", line.repeat(998))));
}

#[test]
fn a_federal_order_number_needs_its_positions() {
    let invoice = invoice(false).replace("Z01:TEST-REFERENCE", "4700000001");
    assert_eq!(problems(&invoice), ["AT-GOV-ORDER-POSITION"; 2]);
    let position = "<InvoiceRecipientsOrderReference><OrderID>4700000001</OrderID>\
                    <OrderPositionNumber>10</OrderPositionNumber></InvoiceRecipientsOrderReference><TaxItem>";
    let complete = Regex::new(r"(</UnitPrice>\s*)<TaxItem>").unwrap().replace_all(&invoice, format!("${{1}}{position}")).into_owned();
    assert_eq!(problems(&complete), [""; 0]);
    assert_eq!(problems(&complete.replacen("<OrderID>4700000001", "<OrderID>4700000002", 1)), ["AT-GOV-ONE-ORDER"; 2]);
}

#[test]
fn a_credit_note_needs_no_payment() {
    let credit_note = invoice(true);
    assert!(credit_note.contains("DocumentType=\"CreditMemo\"") && credit_note.contains("<NoPayment/>"), "{credit_note}");
    assert_eq!(problems(&without(&credit_note, "PaymentMethod")), [""; 0]);
    // With a negative amount it asks for money.
    assert_eq!(problems(&credit_note.replace("<PayableAmount>", "<PayableAmount>-")), ["AT-GOV-NO-PAYMENT"]);
    // And an invoice with one is a credit note.
    assert_eq!(problems(&without(&invoice(false), "PaymentMethod").replace("<PayableAmount>", "<PayableAmount>-")), [""; 0]);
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
fn offers_the_rate_for_staple_foods() {
    assert!(Country::Austria.vat_rates().contains(&"4.9".parse().unwrap()));
}

#[test]
fn a_report_says_by_which_rules() {
    for (xml, name) in [(RICH_43, "ebInterface 4.3"), (RICH_61, "ebInterface 6.1"), (&RICH_61.replace("<InvoiceDate>", "<InvoiceDate>x"), "ebInterface 6.1")] {
        let rules = RuleSetVersions::of(&validate(xml)).expect("the rule set");
        // The invoice names its version: there is no other to choose.
        assert_eq!((rules.used_name().as_str(), rules.versions.len()), (name, 1));
    }
    assert!(RuleSetVersions::of(&validate(&RICH_61.replace("schema/6p1/", "schema/4p2/"))).is_none());
}
