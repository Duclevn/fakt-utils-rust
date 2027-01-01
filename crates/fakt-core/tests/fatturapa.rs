//! `FatturaPaTest` of the Java core: which schema FatturaPA gets, what the app reads, and the checks of the Sistema di
//! Interscambio.

use fakt_core::analyze::analyze_xml;
use fakt_core::document::{InvoiceSummary, summarize};
use fakt_core::identity::HybridIdentity;
use fakt_core::peppol::Party;
use fakt_core::test_invoice::{Country, Format, Line, Process, TestInvoice, is_valid_number};
use fakt_core::{ValidationLayer, ValidationProfile, ValidationReport, validate_xml};
use regex::Regex;

const SELLER: &str = "99999990585";
const BUYER: &str = "99999980156";
const NONE: [&str; 0] = [];

fn made(credit_note: bool, lines: Vec<Line>) -> fakt_core::Result<String> {
    let day = fakt_core::date::Date::new(2026, 12, 20);
    let invoice = TestInvoice::new(Country::Italy, Format::FatturaPa, Process::None, credit_note, "T-1", day, "T-0", day, lines, vec![])?;
    Ok(String::from_utf8(invoice.to_xml()).unwrap())
}

fn invoice(credit_note: bool) -> String {
    made(credit_note, Country::Italy.sample_lines()).unwrap()
}

fn line(description: &str, price: &str, rate: &str) -> Line {
    Line::new(description, "1".parse().unwrap(), price.parse().unwrap(), rate.parse().unwrap()).unwrap()
}

fn validate(xml: &str) -> ValidationReport {
    validate_xml(xml.as_bytes(), "invoice.xml", ValidationProfile::Default, "")
}

fn problems(xml: &str) -> Vec<String> {
    validate(xml).issues().iter().filter(|i| i.blocking() || i.warning()).map(|i| i.code.clone()).collect()
}

/// Replaces the first match, which must be there.
fn first(xml: &str, pattern: &str, new: &str) -> String {
    let result = Regex::new(&format!("(?s){pattern}")).unwrap().replace(xml, new).into_owned();
    assert_ne!(result, xml, "{pattern}");
    result
}

/// The errors that follow from the same mistake come beside the one under test, in any order.
fn assert_errors(xml: &str, expected: &[&str]) {
    let report = validate(xml);
    let found: Vec<_> = report.issues().iter().filter(|i| i.blocking() || i.warning()).collect();
    let mut codes: Vec<_> = found.iter().map(|i| i.code.as_str()).collect();
    codes.sort();
    assert_eq!(codes, expected, "{found:?}");
    for issue in &found {
        assert_eq!(issue.layer, ValidationLayer::ItSdi);
        assert!(issue.location.starts_with("/p:FatturaElettronica[1]"), "{issue:?}");
    }
    assert!(report.has_blocking_errors());
}

// The reference day is an environment variable: the tests that set it or depend on it take turns.
static DAY: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn on_day(day: &str, check: impl FnOnce()) {
    let _guard = DAY.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: the tests of this file that depend on the day hold DAY.
    unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, day) };
    check();
    unsafe { std::env::remove_var(fakt_core::registry::REFERENCE_DATE_ENV) };
}

#[test]
fn reads_the_values_of_the_invoice() {
    on_day("2027-01-10", || {
        let analysis = analyze_xml(invoice(false).as_bytes()).unwrap();
        let expected = InvoiceSummary {
            invoice_id: "T-1".into(),
            type_code: "TD01".into(),
            issue_date: "2026-12-20".into(),
            seller_name: "Test Seller S.r.l.".into(),
            buyer_name: "Test Buyer S.r.l.".into(),
            currency: "EUR".into(),
            line_count: 2,
            tax_total: "202.98".into(),
            grand_total: "1227.48".into(),
            due_payable: "1227.48".into(),
            guideline_id: "http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2".into(),
            syntax_id: "fatturapa".into(),
            profile_name: "FatturaPA 1.2".into(),
            ves_id: "it.fatturapa:invoice:1.2.3".into(),
        };
        assert_eq!(analysis.summary, expected);
        assert!(!analysis.cii && !analysis.ubl && !analysis.cdar);
        for (party, number) in [(Party::Seller, SELLER), (Party::Buyer, BUYER)] {
            let details = analysis.party(party);
            let read = (details.vat_id.as_str(), details.tax_registration_id.as_str(), details.country_code.as_str());
            assert_eq!(read, (format!("IT{number}").as_str(), number, "IT"));
        }
        assert!(analysis.peppol_endpoints.iter().all(|e| e.participant_id.is_none()));
    });
}

#[test]
fn reads_the_name_of_a_person() {
    let xml = invoice(false).replace("<Denominazione>Test Buyer S.r.l.</Denominazione>", "<Nome>Anna</Nome><Cognome>Esempio</Cognome>");
    assert_eq!(analyze_xml(xml.as_bytes()).unwrap().summary.buyer_name, "Anna Esempio");
    assert_eq!(problems(&xml), NONE);
}

/// The files name no schema release, so the day decides, and the older and newer ones can be chosen.
#[test]
fn the_schema_follows_the_day() {
    let xml = invoice(false);
    for (day, version) in [("2027-01-10", "1.2.3"), ("2027-01-11", "1.2.4")] {
        on_day(day, || assert_eq!(validate(&xml).issues()[0].message, format!("it.fatturapa:invoice:{version}")));
    }
    for profile in [ValidationProfile::Default, ValidationProfile::FranceCtc] {
        let report = validate_xml(xml.as_bytes(), "invoice.xml", profile, "1.2.2");
        let named = report.issues().iter().any(|i| i.code == "RULE-SET-VERSIONS" && i.message.starts_with("Validated with fatturaPA 1.2.2"));
        assert!(named && !report.has_blocking_errors(), "{:?}", report.issues());
    }
}

#[test]
fn refuses_the_versions_it_has_no_schema_for() {
    for old in ["http://www.fatturapa.gov.it/sdi/fatturapa/v1.1", "http://www.fatturapa.gov.it/sdi/fatturapa/v1.0"] {
        assert_eq!(problems(&invoice(false).replace(Format::FatturaPa.specification(), old)), ["FATTURAPA-VERSION"]);
    }
    let simplified = r#"<p:FatturaElettronicaSemplificata xmlns:p="http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.0" versione="FSM10"/>"#;
    assert_eq!(problems(simplified), ["FATTURAPA-VERSION"]);
}

#[test]
fn schema_errors_name_their_element() {
    let report = validate(&invoice(false).replace("<Data>2026-12-20<", "<Data>today<"));
    let location = &report.issues().iter().find(|i| i.error()).unwrap().location;
    assert_eq!(location, "/p:FatturaElettronica[1]/FatturaElettronicaBody[1]/DatiGenerali[1]/DatiGeneraliDocumento[1]/Data[1]");
    assert!(report.issues().iter().any(|i| i.code == "RULES-NOT-RUN" && i.layer == ValidationLayer::ItSdi));
}

#[test]
fn checks_the_transmission_data() {
    let invoice = invoice(false);
    assert_errors(&invoice.replace("versione=\"FPR12\"", "versione=\"FPA12\""), &["SDI-00428"]);
    assert_errors(&invoice.replace(">0000000<", ">ABC123<"), &["SDI-00427"]);
    assert_errors(&invoice.replace("FPR12", "FPA12"), &["SDI-00427"]);
    assert_eq!(problems(&invoice.replace("FPR12", "FPA12").replace(">0000000<", ">ABC123<")), NONE);
    assert_errors(&invoice.replace(">0000000<", ">XXXXXXX<"), &["SDI-00313"]);
    let mailbox = "</CodiceDestinatario><PECDestinatario>sdi01@pec.fatturapa.it</PECDestinatario>";
    assert_errors(&invoice.replace("</CodiceDestinatario>", mailbox), &["SDI-00330"]);
}

#[test]
fn checks_the_document_data() {
    let invoice = invoice(false);
    assert_errors(&invoice.replace("<Numero>T-1<", "<Numero>ABC<"), &["SDI-00425"]);
    let future = invoice.replace("<Data>2026-12-20<", "<Data>2099-12-20<");
    assert_eq!(problems(&future), ["SDI-00403"]);
    assert!(!validate(&future).has_blocking_errors());
    assert_eq!(problems(&invoice.replace(&format!("<IdCodice>{SELLER}"), "<IdCodice>99999990586")), ["SDI-00301"]);
    assert_eq!(problems(&invoice.replace(&format!("<IdCodice>{BUYER}"), "<IdCodice>123")), ["SDI-00305"]);

    let credit_note = self::invoice(true);
    assert_eq!(problems(&credit_note), NONE);
    assert_errors(&first(&credit_note, "(<DatiFattureCollegate>.*?<Data>)2026-12-20", "${1}2026-12-21"), &["SDI-00418"]);
    let change = "<ScontoMaggiorazione><Tipo>SC</Tipo></ScontoMaggiorazione><ImportoTotaleDocumento>";
    assert_errors(&invoice.replace("<ImportoTotaleDocumento>", change), &["SDI-00437"]);
    assert_errors(&invoice.replacen("</AliquotaIVA>", "</AliquotaIVA><Ritenuta>SI</Ritenuta>", 1), &["SDI-00411"]);
}

#[test]
fn checks_the_contribution_to_a_welfare_fund() {
    let fund = "<DatiCassaPrevidenziale><TipoCassa>TC01</TipoCassa><AlCassa>4.00</AlCassa>\
                <ImportoContributoCassa>10.00</ImportoContributoCassa><AliquotaIVA>22.00</AliquotaIVA>\
                </DatiCassaPrevidenziale><ImportoTotaleDocumento>";
    // The contribution is part of the taxable amount at its rate.
    let invoice = self::invoice(false)
        .replace("<ImportoTotaleDocumento>", fund)
        .replace("<ImponibileImporto>900.00<", "<ImponibileImporto>910.00<")
        .replace("<Imposta>198.00<", "<Imposta>200.20<");
    assert_eq!(problems(&invoice), NONE);
    let with = |element: &str| invoice.replace("</AliquotaIVA></DatiCassa", &format!("</AliquotaIVA>{element}</DatiCassa"));
    assert_errors(&with("<Natura>N4</Natura>"), &["SDI-00414", "SDI-00444"]);
    assert_errors(&self::invoice(false).replace("<ImportoTotaleDocumento>", &fund.replace("22.00", "0.00")), &["SDI-00413", "SDI-00443"]);
    assert_errors(&with("<Ritenuta>SI</Ritenuta>"), &["SDI-00415"]);
}

#[test]
fn checks_the_parties_of_each_document_type() {
    let invoice = invoice(false);
    let vat_number = r"(<CessionarioCommittente>\s*<DatiAnagrafici>\s*)<IdFiscaleIVA>.*?</IdFiscaleIVA>";
    let without_vat_number = first(&invoice, vat_number, "${1}");
    assert_eq!(problems(&without_vat_number), NONE);
    assert_errors(&without_vat_number.replace(&format!("<CodiceFiscale>{BUYER}</CodiceFiscale>"), ""), &["SDI-00417"]);
    assert_errors(&without_vat_number.replace("TD01", "TD20"), &["SDI-00475"]);
    let same_party = invoice.replace(BUYER, SELLER);
    assert_eq!(problems(&same_party), NONE);
    assert_errors(&same_party.replace("TD01", "TD20"), &["SDI-00471"]);
    assert_errors(&invoice.replace("TD01", "TD21"), &["SDI-00472"]);
    assert_eq!(problems(&same_party.replace("TD01", "TD21")), NONE);
    assert_errors(&invoice.replace("TD01", "TD17"), &["SDI-00473"]);
    let foreign = r"(<CedentePrestatore>.*?<IdPaese>)IT(</IdPaese>\s*<IdCodice>)[0-9]+";
    let foreign_seller = first(&invoice, foreign, "${1}DE${2}999999999");
    assert_eq!(problems(&foreign_seller.replace("TD01", "TD17")), NONE);
    assert_errors(&foreign_seller.replace("TD01", "TD29"), &["SDI-00473"]);
    assert_errors(&first(&foreign_seller, "(<CessionarioCommittente>.*?<IdPaese>)IT", "${1}FR"), &["SDI-00476"]);
}

#[test]
fn checks_the_amounts() {
    let invoice = invoice(false);
    let taxed = |taxable: &str, tax: &str| {
        invoice.replace("<ImponibileImporto>900.00<", &format!("<ImponibileImporto>{taxable}<")).replace("<Imposta>198.00<", &format!("<Imposta>{tax}<"))
    };
    assert_errors(&invoice.replace("<PrezzoTotale>900.00<", "<PrezzoTotale>900.02<"), &["SDI-00423"]);
    assert_eq!(problems(&invoice.replace("<PrezzoTotale>900.00<", "<PrezzoTotale>900.01<")), NONE);
    assert_errors(&taxed("900.00", "198.02"), &["SDI-00421"]);
    assert_eq!(problems(&taxed("900.00", "198.01")), NONE);
    assert_eq!(problems(&taxed("901.00", "198.22")), NONE);
    let wrong = taxed("901.01", "198.22");
    assert_errors(&wrong, &["SDI-00422"]);
    assert_eq!(problems(&wrong.replacen("<ImponibileImporto>", "<Arrotondamento>1.01</Arrotondamento><ImponibileImporto>", 1)), NONE);
    let change = "<ScontoMaggiorazione><Tipo>SC</Tipo></ScontoMaggiorazione><PrezzoTotale>";
    assert_errors(&invoice.replacen("<PrezzoTotale>", change, 1), &["SDI-00438"]);
}

/// 450 less 10 % is 405, and 5 more is 410, which is not 450 plus 5 less 10 %. An amount goes before a percentage.
#[test]
fn discounts_apply_one_after_the_other() {
    let changes = "<ScontoMaggiorazione><Tipo>SC</Tipo><Percentuale>10.00</Percentuale></ScontoMaggiorazione>\
                   <ScontoMaggiorazione><Tipo>MG</Tipo><Percentuale>50.00</Percentuale><Importo>5.00</Importo></ScontoMaggiorazione>\
                   <PrezzoTotale>820.00<";
    let changed = invoice(false)
        .replace("<PrezzoTotale>900.00<", changes)
        .replace("<ImponibileImporto>900.00<", "<ImponibileImporto>820.00<")
        .replace("<Imposta>198.00<", "<Imposta>180.40<");
    assert_eq!(problems(&changed), NONE);
}

#[test]
fn checks_the_vat_rates_and_their_reasons() {
    let sample = Country::Italy.sample_lines();
    let exempt = made(false, vec![sample[0].clone(), line("Training", "100", "0")]).unwrap();
    assert_eq!(problems(&exempt), NONE);
    let second = r"(<DettaglioLinee>\s*<NumeroLinea>2.*?)";
    assert_errors(&first(&exempt, &format!("{second}<Natura>N4</Natura>"), "${1}"), &["SDI-00400"]);
    let summary = r"(<DatiRiepilogo>\s*<AliquotaIVA>0.00</AliquotaIVA>\s*)<Natura>N4</Natura>";
    assert_errors(&first(&exempt, summary, "${1}"), &["SDI-00429", "SDI-00444"]);
    assert_errors(&first(&exempt, &format!("{second}N4"), "${1}N1"), &["SDI-00444"]);
    assert_eq!(problems(&exempt.replace(">N4<", ">N3<")), ["SDI-00445", "SDI-00445"]);
    let split = exempt.replace(">N4<", ">N6.1<").replace("<RiferimentoNormativo>", "<EsigibilitaIVA>S</EsigibilitaIVA><RiferimentoNormativo>");
    assert_errors(&split, &["SDI-00420"]);
    assert_errors(&exempt.replace(BUYER, SELLER).replace("TD01", "TD21"), &["SDI-00474"]);

    let invoice = invoice(false);
    let rate = "<AliquotaIVA>4.00</AliquotaIVA>";
    assert_eq!(problems(&invoice.replace(rate, &format!("{rate}<Natura>N4</Natura>"))), ["SDI-00401", "SDI-00430"]);
    assert_errors(&invoice.replacen("<AliquotaIVA>4.00", "<AliquotaIVA>5.00", 1), &["SDI-00422", "SDI-00443"]);
    // 4 % written as 0.04, in the line and in the summary.
    assert_eq!(problems(&invoice.replace("<AliquotaIVA>4.00", "<AliquotaIVA>0.04")), ["SDI-00424", "SDI-00424", "SDI-00421"]);
}

#[test]
fn a_file_may_hold_several_invoices() {
    let (invoice, end) = (invoice(false), "</p:FatturaElettronica>");
    let body = &invoice[invoice.find("<FatturaElettronicaBody>").unwrap()..invoice.find(end).unwrap()];
    let lot = invoice.replace(end, &format!("{}{end}", body.replace("<Numero>T-1<", "<Numero>T-2<")));
    assert_eq!(problems(&lot), NONE);
    assert!(validate(&lot).issues().iter().any(|i| i.code == "SDI-LOT"));
    assert_eq!(summarize(lot.as_bytes(), &HybridIdentity::default()).unwrap().invoice_id, "T-1");

    let same = lot.replace("<Numero>T-2<", "<Numero>T-1<");
    assert_eq!(problems(&same), ["SDI-00409", "SDI-00409"]);
    // A credit note has its own numbers, and under article 73 a number may return on another day.
    assert_eq!(problems(&same.replacen("TD01", "TD04", 1)), NONE);
    let other_day = same.replacen("<Data>2026-12-20", "<Data>2026-12-19", 1);
    assert_eq!(problems(&other_day), ["SDI-00409", "SDI-00409"]);
    assert_eq!(problems(&other_day.replace("</ImportoTotaleDocumento>", "</ImportoTotaleDocumento><Art73>SI</Art73>")), NONE);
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
fn a_test_invoice_keeps_to_the_limits_of_the_format() {
    assert!(!is_valid_number(Format::FatturaPa, "ABC"));
    assert!(!is_valid_number(Format::FatturaPa, &"1".repeat(21)));
    assert!(is_valid_number(Format::PeppolBis, "ABC"));
    assert!(made(false, vec![line("Price in €", "1", "22")]).is_err());
    assert_eq!(problems(&made(false, vec![line("Società & <Perù>", "1", "22")]).unwrap()), NONE);
}
