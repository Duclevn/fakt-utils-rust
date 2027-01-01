use fakt_core::date::Date;
use fakt_core::test_invoice::{Country, Format, Process, TestInvoice};

use super::{DAY, PEPPOL, XR};

fn envelopes() -> Vec<(String, &'static helger_phive_rules::VesDef, String)> {
    let cases = super::corpus();
    let mut out = Vec::new();
    for v in helger_phive_rules::all().iter().filter(|v| v.group.ends_with(".sbdh-envelope")) {
        let credit = v.artifact.starts_with("creditnote");
        let name = if credit { "cn-peppol" } else { "peppol" };
        let kind = if credit { "CreditNote" } else { "Invoice" };
        let xml = &cases.iter().find(|c| c.id == name).unwrap().xml;
        // Prefixes used by the payload are deliberately inherited from the envelope.
        let (_, body) = xml.split_once("?>").unwrap();
        let (open, rest) = body.trim_start().split_once('>').unwrap();
        let (root, bindings) = open.split_once("xmlns:cac").unwrap();
        let payload = format!("{root}>{rest}");
        let header = format!(
            r#"<StandardBusinessDocumentHeader>
          <HeaderVersion>1.0</HeaderVersion>
          <Sender><Identifier Authority="iso6523-actorid-upis">0009:784301772</Identifier></Sender>
          <Receiver><Identifier Authority="iso6523-actorid-upis">0009:98765432100017</Identifier></Receiver>
          <DocumentIdentification><Standard>urn:oasis:names:specification:ubl:schema:xsd:{kind}-2</Standard>
            <TypeVersion>2.1</TypeVersion><InstanceIdentifier>x</InstanceIdentifier><Type>{kind}</Type>
            <CreationDateAndTime>2026-12-24T00:00:00Z</CreationDateAndTime></DocumentIdentification>
          <BusinessScope><Scope><Type>DOCUMENTID</Type><InstanceIdentifier>x</InstanceIdentifier></Scope></BusinessScope>
        </StandardBusinessDocumentHeader>"#
        );
        let mut push = |case: &str, h: &str, body: &str| {
            let id = format!("{}-{case}", v.id().replace(':', "-"));
            let xml = format!(
                r#"<StandardBusinessDocument xmlns="http://www.unece.org/cefact/namespaces/StandardBusinessDocumentHeader" xmlns:cac{bindings}>{h}{body}</StandardBusinessDocument>"#
            );
            out.push((id, v, xml));
        };
        push("amount", &header, &payload.replace(">120.00</cbc:Payable", ">100.00</cbc:Payable"));
        if v.artifact.ends_with("-self-billing") {
            // Self-billing reverses the sender and receiver checks.
            let body = payload.replace("poacc:billing:", "poacc:selfbilling:");
            assert_ne!(body, payload);
            push("reversed-parties", &header, &body);
        }
        if v.artifact == "invoice" && v.version == "2026.5" {
            push("base", &header, &payload);
            push("wrong-parties", &header.replace("0009:", "0088:"), &payload);
            push("missing-header", "", &payload);
            push("double-header", &header.repeat(2), &payload);
            push("bad-header", &header.replace("<Type>DOCUMENTID</Type>", ""), &payload);
            push("missing-body", &header, "");
            push("double-body", &header, &payload.repeat(2));
            push("bad-body", &header, &payload.replace("2026-06-22", "2026-02-29"));
        }
    }
    out
}

pub(super) fn export_envelopes() {
    let mut manifest = String::new();
    for (id, v, xml) in envelopes() {
        std::fs::write(super::out().join(format!("{id}.xml")), xml).unwrap();
        manifest.push_str(&format!("{id}\t{}\n", v.id()));
    }
    std::fs::write(super::out().join("envelopes.tsv"), manifest).unwrap();
}

#[test]
fn envelope_verdicts() {
    let pins = std::fs::read_to_string("../../tools/rule-parity/envelopes.tsv").unwrap();
    let cases = envelopes();
    assert_eq!(pins.lines().count(), cases.len());
    for ((id, v, xml), line) in cases.into_iter().zip(pins.lines()) {
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let results = helger_phive::execute(v, &doc, "test.xml").unwrap();
        let mut fields = line.split('\t');
        assert_eq!(fields.next(), Some(id.as_str()));
        assert_eq!(fields.next(), Some(v.id().as_str()));
        fields.next();
        let steps = results
            .iter()
            .map(|r| {
                let ids = r
                    .errors
                    .iter()
                    .map(|e| format!("{}:{}", format!("{:?}", e.level).to_lowercase().replace("fatalerror", "fatal_error"), e.id.as_deref().unwrap_or("-")))
                    .collect::<std::collections::BTreeSet<_>>();
                format!(
                    "{}[{}]",
                    format!("{:?}", r.validity).to_uppercase().replace("IGNORED", "NOT_APPLICABLE"),
                    ids.into_iter().collect::<Vec<_>>().join(",")
                )
            })
            .collect::<Vec<_>>();
        // Compare the verdict and all findings by executor. Saxon can recover
        // a match error on duplicate payloads. Rust skips that envelope check
        // before the payload XSD rejects the document.
        let expected = fields.collect::<Vec<_>>();
        assert_eq!(expected.len(), steps.len());
        assert_eq!(expected.iter().any(|s| s.starts_with("INVALID")), steps.iter().any(|s| s.starts_with("INVALID")), "{id}");
        for (index, (java, rust)) in expected.iter().zip(&steps).enumerate() {
            if *java == "VALID[]" && rust == "SKIPPED[]" {
                assert!(expected[index + 1].starts_with("INVALID[fatal_error:"), "{id}");
            } else {
                assert_eq!(*java, rust, "{id}");
            }
        }
    }
}

/// ebInterface: each version and rule, and the signs and numbers that decide them.
fn ebinterface(add: &mut impl FnMut(&str, &str, bool, &'static str, &'static str)) {
    let (v4, v6) =
        (include_str!("../../crates/fakt-core/tests/data/ebinterface-4p3.xml"), include_str!("../../crates/fakt-core/tests/data/ebinterface-6p1.xml"));
    let (v4, v6) = (v4.replace("\r\n", "\n"), v6.replace("\r\n", "\n"));
    for version in ["3p0", "4p2", "4p3", "5p0", "6p0", "6p1", "6p2", "10p0", "6p", "6p01"] {
        for (syntax, xml) in
            [("v4", v4.replace("schema/4p3/", &format!("schema/{version}/"))), ("v6", v6.replace("schema/6p1/", &format!("schema/{version}/")))]
        {
            add(&format!("eb-{syntax}-{version}"), &xml, false, "", DAY);
            add(&format!("fr-eb-{syntax}-{version}"), &xml, true, "", DAY);
        }
    }
    add("eb-other-root", &v6.replace("<Invoice ", "<CreditNote ").replace("</Invoice>", "</CreditNote>"), false, "", DAY);
    add("eb-rule-set-version", &v6, false, "6.0", DAY);
    for kind in ["Invoice", "CreditMemo", "SelfBilling", "SubsequentCredit", "Other"] {
        for (sign, amount) in [("plus", "123.50"), ("zero", "0.00"), ("minus", "-123.50"), ("long", "1234567890123456789012345678901234567890.1")] {
            for (way, method) in [("none", ""), ("no-payment", "<PaymentMethod><NoPayment/></PaymentMethod>")] {
                let (head, rest) = v6.split_once("<PaymentMethod>").unwrap();
                let (_, tail) = rest.split_once("</PaymentMethod>").unwrap();
                let xml = format!("{head}{method}{tail}").replace("FinalSettlement", kind).replace(">123.50<", &format!(">{amount}<"));
                add(&format!("eb-{kind}-{sign}-{way}"), &xml, false, "", DAY);
            }
        }
    }
    for (id, from, to) in [
        ("discount-zero", "<Percentage>2.5<", "<Percentage>0<"),
        ("discount-hundred", "<Percentage>2.5<", "<Percentage>100<"),
        ("discount-hundred-decimals", "<Percentage>2.5<", "<Percentage>100.00<"),
        ("discount-below", "<Percentage>2.5<", "<Percentage>99.99<"),
        ("base-zero", "BaseQuantity=\"7\"", "BaseQuantity=\"0\""),
        ("base-negative", "BaseQuantity=\"7\"", "BaseQuantity=\"-4\""),
        ("base-plus", "BaseQuantity=\"7\"", "BaseQuantity=\" +2.5000 \""),
        ("base-small", "BaseQuantity=\"7\"", "BaseQuantity=\".0003\""),
        ("base-point", "BaseQuantity=\"7\"", "BaseQuantity=\"8.\""),
        ("base-empty", "BaseQuantity=\"7\"", "BaseQuantity=\"\""),
        ("order-space", "<OrderID>4700000001</OrderID>\n      <Desc", "<OrderID> 4700000001&#160;</OrderID>\n      <Desc"),
        ("order-letters", "<OrderPositionNumber>10<", "<OrderPositionNumber>10a<"),
        ("order-arabic", "<OrderPositionNumber>10<", "<OrderPositionNumber>\u{661}<"),
        ("order-comment", "<OrderPositionNumber>10<", "<OrderPositionNumber>1<!-- x -->0<"),
        ("order-other", "<OrderID>4700000001</OrderID>\n          <OrderPositionNumber>20", "<OrderID>47</OrderID>\n          <OrderPositionNumber>20"),
        ("email-blank", "<Email>test@example.com</Email>", "<Email> </Email>"),
        ("account-none", "<SEPADirectDebit>", "<UniversalBankTransaction/></PaymentMethod><PaymentMethod><SEPADirectDebit>"),
        ("mandate", "<MandateReference>M-1</MandateReference>", ""),
        ("foreign-attribute", "DocumentType=\"FinalSettlement\"", "DocumentType=\"FinalSettlement\" x:DocumentType=\"Other\" xmlns:x=\"urn:x\""),
        ("doubled-number", "<InvoiceNumber>T-61</InvoiceNumber>", "<InvoiceNumber>T-61</InvoiceNumber><InvoiceNumber/>"),
    ] {
        assert!(v6.contains(from), "{id}");
        add(&format!("eb-{id}"), &v6.replacen(from, to, 1), false, "", DAY);
    }
    for (id, from, to) in [
        ("plain-attribute", "eb:BaseQuantity=\"100\"", "BaseQuantity=\"100\""),
        ("currency-long", "eb:InvoiceCurrency=\"EUR\"", "eb:InvoiceCurrency=\"EURO\""),
        ("accounts", "<eb:BeneficiaryAccount>", "<eb:BeneficiaryAccount/><eb:BeneficiaryAccount>"),
        ("vat-text", "<eb:Amount>162.00<", "<eb:Amount>162,00<"),
        ("signature", "<eb:InvoiceNumber>T-43", "<d:Signature xmlns:d=\"http://www.w3.org/2000/09/xmldsig#\"/><eb:InvoiceNumber>T-43"),
    ] {
        assert!(v4.contains(from), "{id}");
        add(&format!("eb-v4-{id}"), &v4.replacen(from, to, 1), false, "", DAY);
    }
}

fn made(country: Country, format: Format, credit_note: bool) -> String {
    let day = Date::new(2026, 12, 20);
    let invoice = TestInvoice::new(country, format, Process::None, credit_note, "T-1", day, "T-0", day, country.sample_lines(), vec![]).unwrap();
    String::from_utf8(invoice.to_xml()).unwrap()
}

/// The invoices that `changes` makes of `xml`: every part that a pattern matches is replaced.
fn changed<'a>(xml: &str, changes: &[(&'a str, &[(&str, &str)])]) -> Vec<(&'a str, String)> {
    let change = |id: &str, xml: String, pattern: &str, new: &str| {
        let result = regex::Regex::new(&format!("(?s){pattern}")).unwrap().replace_all(&xml, new).into_owned();
        assert_ne!(result, xml, "{id}: {pattern}");
        result
    };
    changes.iter().map(|(id, edits)| (*id, edits.iter().fold(xml.to_string(), |xml, (pattern, new)| change(id, xml, pattern, new)))).collect()
}

/// FatturaPA: each schema and check of the SdI.
fn fatturapa(add: &mut impl FnMut(&str, &str, bool, &'static str, &'static str)) {
    const VAT: &str = r"(<CessionarioCommittente>\s*<DatiAnagrafici>\s*)<IdFiscaleIVA>.*?</IdFiscaleIVA>";
    const FOREIGN: (&str, &str) = (r"(<CedentePrestatore>.*?<IdPaese>)IT(</IdPaese>\s*<IdCodice>)[0-9]+", "${1}DE${2}999999999");
    const SAME: (&str, &str) = ("99999980156", "99999990585");
    const FUND: &str =
        "<DatiCassaPrevidenziale><TipoCassa>TC01</TipoCassa><AlCassa>4.00</AlCassa><ImportoContributoCassa>10.00</ImportoContributoCassa><AliquotaIVA>";
    let (invoice, credit_note) = (made(Country::Italy, Format::FatturaPa, false), made(Country::Italy, Format::FatturaPa, true));
    for (day, version) in
        [(DAY, ""), ("2027-01-10", ""), ("2027-01-11", ""), (DAY, "1.2"), (DAY, "1.2.1"), (DAY, "1.2.2"), (DAY, "1.2.3"), (DAY, "1.2.4"), (DAY, "9")]
    {
        for french in [false, true] {
            add(&format!("it-{}{version}-{day}", if french { "fr-" } else { "" }), &invoice, french, version, day);
        }
    }
    add("it-credit-note", &credit_note, false, "", DAY);
    add("it-credit-note-older", &credit_note.replacen("<Data>2026-12-20", "<Data>2026-12-19", 1), false, "", DAY);
    add(
        "it-simplified",
        r#"<p:FatturaElettronicaSemplificata xmlns:p="http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.0" versione="FSM10"/>"#,
        false,
        "",
        DAY,
    );
    let fund = |end: &str| format!("{FUND}{end}</DatiCassaPrevidenziale><ImportoTotaleDocumento>");
    let (good_fund, zero_fund) = (fund("22.00</AliquotaIVA>"), fund("0.00</AliquotaIVA>"));
    let (withheld_fund, reason_fund) = (fund("22.00</AliquotaIVA><Ritenuta>SI</Ritenuta>"), fund("22.00</AliquotaIVA><Natura>N4</Natura>"));
    let end = "</p:FatturaElettronica>";
    let body = &invoice[invoice.find("<FatturaElettronicaBody>").unwrap()..invoice.find(end).unwrap()];
    let (other, credit) = (body.replace(">T-1<", ">T-2<"), body.replace("TD01", "TD04"));
    let (same_lot, other_lot, credit_lot) = (format!("{body}{end}"), format!("{other}{end}"), format!("{credit}{end}"));
    let day_lot = format!("{}{end}", body.replace("2026-12-20", "2026-12-19"));
    for (id, xml) in changed(
        &invoice,
        &[
            ("v1.1", &[("http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2", "http://www.fatturapa.gov.it/sdi/fatturapa/v1.1")]),
            ("v1.0", &[("http://ivaservizi.agenziaentrate.gov.it/docs/xsd/fatture/v1.2", "http://www.fatturapa.gov.it/sdi/fatturapa/v1.0")]),
            ("person", &[("<Denominazione>Test Buyer S.r.l.</Denominazione>", "<Nome>Anna</Nome><Cognome>Esempio</Cognome>")]),
            ("date-word", &[("<Data>2026-12-20<", "<Data>today<")]),
            ("date-early", &[("<Data>2026-12-20<", "<Data>1969-12-31<")]),
            ("date-zone", &[("<Data>2026-12-20<", "<Data>2026-12-20+01:00<")]),
            ("00428", &[("versione=\"FPR12\"", "versione=\"FPA12\"")]),
            ("00427", &[("0000000", "ABC123")]),
            ("00427-office", &[("FPR12", "FPA12")]),
            ("office", &[("FPR12", "FPA12"), ("0000000", "ABC123")]),
            ("00313", &[("0000000", "XXXXXXX")]),
            ("00330", &[("</CodiceDestinatario>", "</CodiceDestinatario><PECDestinatario>SDI01@pec.fatturapa.it</PECDestinatario>")]),
            ("mailbox", &[("</CodiceDestinatario>", "</CodiceDestinatario><PECDestinatario>sdi@pec.fatturapa.it</PECDestinatario>")]),
            ("00425", &[(">T-1<", ">ABC<")]),
            ("number-long", &[(">T-1<", ">123456789012345678901<")]),
            ("number-accent", &[(">T-1<", ">T\u{e9}1<")]),
            ("00403", &[("<Data>2026-12-20<", "<Data>2099-12-20<")]),
            ("00301", &[("<IdCodice>99999990585", "<IdCodice>99999990586")]),
            ("00305", &[("<IdCodice>99999980156", "<IdCodice>123")]),
            ("00437", &[("<ImportoTotaleDocumento>", "<ScontoMaggiorazione><Tipo>SC</Tipo></ScontoMaggiorazione><ImportoTotaleDocumento>")]),
            ("00411", &[("(<PrezzoTotale>900.00</PrezzoTotale>\\s*<AliquotaIVA>22.00</AliquotaIVA>)", "${1}<Ritenuta>SI</Ritenuta>")]),
            ("00413", &[("<ImportoTotaleDocumento>", &zero_fund)]),
            ("00414", &[("<ImportoTotaleDocumento>", &reason_fund)]),
            ("00415", &[("<ImportoTotaleDocumento>", &withheld_fund)]),
            ("fund", &[("<ImportoTotaleDocumento>", &good_fund), ("<ImponibileImporto>900", "<ImponibileImporto>910"), ("<Imposta>198.00", "<Imposta>200.20")]),
            ("00417", &[(VAT, "${1}"), ("<CodiceFiscale>99999980156</CodiceFiscale>", "")]),
            ("no-vat-number", &[(VAT, "${1}")]),
            ("00475", &[(VAT, "${1}"), ("TD01", "TD20")]),
            ("00471", &[SAME, ("TD01", "TD20")]),
            ("same", &[SAME, ("TD01", "TD21")]),
            ("00472", &[("TD01", "TD21")]),
            ("00473", &[("TD01", "TD17")]),
            ("00473-foreign", &[FOREIGN, ("TD01", "TD29")]),
            ("foreign", &[FOREIGN, ("TD01", "TD17")]),
            ("00476", &[FOREIGN, ("(<CessionarioCommittente>.*?<IdPaese>)IT", "${1}FR")]),
            ("00423", &[("<PrezzoTotale>900.00<", "<PrezzoTotale>900.02<")]),
            ("price-cent", &[("<PrezzoTotale>900.00<", "<PrezzoTotale>900.01<")]),
            ("00421", &[("<Imposta>198.00<", "<Imposta>198.02<")]),
            ("tax-cent", &[("<Imposta>198.00<", "<Imposta>198.01<")]),
            ("00422", &[("<ImponibileImporto>900.00<", "<ImponibileImporto>901.01<"), ("<Imposta>198.00<", "<Imposta>198.22<")]),
            ("00438", &[("<PrezzoTotale>", "<ScontoMaggiorazione><Tipo>SC</Tipo></ScontoMaggiorazione><PrezzoTotale>")]),
            ("00401", &[("<AliquotaIVA>4.00</AliquotaIVA>", "<AliquotaIVA>4.00</AliquotaIVA><Natura>N4</Natura>")]),
            ("00400", &[("<AliquotaIVA>4.00</AliquotaIVA>", "<AliquotaIVA>0.00</AliquotaIVA>")]),
            ("00445", &[("<AliquotaIVA>4.00</AliquotaIVA>", "<AliquotaIVA>0.00</AliquotaIVA><Natura>N3</Natura>")]),
            (
                "00420",
                &[
                    ("<AliquotaIVA>4.00</AliquotaIVA>", "<AliquotaIVA>0.00</AliquotaIVA><Natura>N6.1</Natura>"),
                    ("(</Imposta>)", "${1}<EsigibilitaIVA>S</EsigibilitaIVA>"),
                ],
            ),
            ("00474", &[SAME, ("TD01", "TD21"), ("<AliquotaIVA>4.00</AliquotaIVA>", "<AliquotaIVA>0.00</AliquotaIVA><Natura>N4</Natura>")]),
            ("00424", &[("<AliquotaIVA>4.00", "<AliquotaIVA>0.04")]),
            ("00443", &[("(<PrezzoTotale>900.00</PrezzoTotale>\\s*<AliquotaIVA>)22.00", "${1}21.00")]),
            ("00444", &[("(<PrezzoTotale>900.00</PrezzoTotale>\\s*<AliquotaIVA>)22.00</AliquotaIVA>", "${1}0.00</AliquotaIVA><Natura>N1</Natura>")]),
            ("00409", &[(end, &same_lot)]),
            ("00409-day", &[(end, &day_lot)]),
            ("lot", &[(end, &other_lot)]),
            ("lot-credit", &[(end, &credit_lot)]),
            ("lot-art73", &[(end, &day_lot), ("</ImportoTotaleDocumento>", "</ImportoTotaleDocumento><Art73>SI</Art73>")]),
        ],
    ) {
        add(&format!("it-{id}"), &xml, false, "", DAY);
    }
}

/// KSeF: each structure and check.
fn ksef(add: &mut impl FnMut(&str, &str, bool, &'static str, &'static str)) {
    const FA2: &[(&str, &str)] = &[
        ("http://crd.gov.pl/wzor/2025/06/25/13775/", "http://crd.gov.pl/wzor/2023/06/29/12648/"),
        ("FA \\(3\\)", "FA (2)"),
        ("<WariantFormularza>3", "<WariantFormularza>2"),
        ("<(JST|GV)>2</(JST|GV)>", ""),
    ];
    let invoice = made(Country::Poland, Format::Ksef, false);
    for (version, french) in [("", false), ("", true), ("3.0.0", false), ("2.0.0", false), ("9", false)] {
        add(&format!("pl-{}{version}", if french { "fr-" } else { "" }), &invoice, french, version, DAY);
    }
    add("pl-correction", &made(Country::Poland, Format::Ksef, true), false, "", DAY);
    let old = changed(&invoice, &[("old", FA2)]).remove(0).1;
    add("pl-fa2", &old, false, "", DAY);
    add("pl-fr-fa2", &old, true, "", DAY);
    add("pl-byte-order-mark", &format!("\u{FEFF}{invoice}"), false, "", DAY);
    add("pl-size", &invoice.replace("</Faktura>", &format!("<!--{}--></Faktura>", "x".repeat(1_000_000))), false, "", DAY);
    for (id, xml) in changed(
        &invoice,
        &[
            ("fa1", &[("http://crd.gov.pl/wzor/2025/06/25/13775/", "http://crd.gov.pl/wzor/2021/11/29/11089/")]),
            ("fa-rr", &[("http://crd.gov.pl/wzor/2025/06/25/13775/", "http://crd.gov.pl/wzor/2026/03/06/14189/")]),
            ("encoding-name", &[("encoding=\"UTF-8\"", "encoding=\"utf-8\"")]),
            ("encoding-none", &[(" encoding=\"UTF-8\"", "")]),
            ("instruction-first", &[("<Faktura", "<?xml-stylesheet href=\"a.xsl\"?><Faktura")]),
            ("instruction", &[("<Fa>", "<Fa><?note?>")]),
            ("character", &[("Consulting day", "Consulting\u{80}day")]),
            ("character-comment", &[("<Fa>", "<Fa><!--\u{7f}-->")]),
            ("letters", &[("Consulting day", "Za\u{17c}\u{f3}\u{142}\u{107} g\u{119}\u{15b}l\u{105} ja\u{17a}\u{144} \u{1f600}\u{85}")]),
            ("nip-seller", &[("<NIP>9999999982", "<NIP>9999999983")]),
            ("nip-buyer", &[("<NIP>9999999976", "<NIP>9999999977")]),
            ("nip-short", &[("<NIP>9999999976", "<NIP>999999997")]),
            ("date", &[("<P_1>2026", "<P_1>2049")]),
            ("date-word", &[("<P_1>2026-12-20<", "<P_1>today<")]),
            ("date-early", &[("<P_1>2026-12-20<", "<P_1>2005-12-31<")]),
            ("date-late", &[("<P_1>2026-12-20<", "<P_1>2050-01-02<")]),
            ("created-early", &[("<DataWytworzeniaFa>.*?<", "<DataWytworzeniaFa>2025-08-31T23:59:59Z<")]),
            ("created-first", &[("<DataWytworzeniaFa>.*?<", "<DataWytworzeniaFa>2025-09-01T00:00:00Z<")]),
            ("created-local", &[("<DataWytworzeniaFa>.*?<", "<DataWytworzeniaFa>2025-09-01T00:00:00<")]),
            ("paid", &[("<Platnosc>.*</Platnosc>", "<Platnosc><Zaplacono>1</Zaplacono><DataZaplaty>2026-12-20</DataZaplaty></Platnosc>")]),
            ("unknown-kind", &[("<RodzajFaktury>VAT<", "<RodzajFaktury>FV<")]),
            ("unknown-currency", &[("<KodWaluty>PLN<", "<KodWaluty>PLZ<")]),
        ],
    ) {
        add(&format!("pl-{id}"), &xml, false, "", DAY);
    }
}

pub(super) fn extend(u: &str, c: &str, add: &mut impl FnMut(&str, &str, bool, &'static str, &'static str)) {
    ebinterface(add);
    fatturapa(add);
    ksef(add);
    let mut check = |id: &str, xml: String| add(id, &xml, false, "", DAY);
    for (id, space) in [("em", "\u{2003}"), ("narrow", "\u{202f}"), ("tab", "\t")] {
        check(&format!("profile-{id}"), u.replace(PEPPOL, &format!("{space}{PEPPOL}")));
        check(&format!("iban-{id}"), u.replace("FR<", "DE<").replace("FR7630006000011234567890189", &format!("DE89{space}370400440532013000")));
        check(&format!("content-{id}"), u.replace("<cac:Price>", &format!("<cac:Price>{space}")));
        check(&format!("quantity-{id}"), u.replace(">1</cbc:Invoiced", &format!(">{space}1</cbc:Invoiced")));
    }
    let huge = "9".repeat(85);
    for (tag, value) in [
        ("ChargeAmount", "100.00"),
        ("BilledQuantity", "1"),
        ("LineTotalAmount", "100.00"),
        ("BasisAmount", "100.00"),
        ("CalculatedAmount", "20.00"),
        ("GrandTotalAmount", "120.00"),
    ] {
        check(&format!("cii-large-{tag}"), c.replace(&format!(">{value}</ram:{tag}"), &format!(">{huge}</ram:{tag}")));
    }
    for country in ["BE", "DK", "NL", "NO", "IT", "SE", "GR", "IS", "PL", "AU"] {
        check(&format!("local-{country}"), u.replace("FR<", &format!("{country}<")));
    }
    for (id, attr) in [
        ("schema-bad-uri", "schemaLocation='urn:test %zz'"),
        ("type-base", "type='udt:IdentifierType' xmlns:udt='urn:oasis:names:specification:ubl:schema:xsd:UnqualifiedDataTypes-2'"),
        ("type-nbsp", "type='cbc:IDType&#160;'"),
        ("schema-wrong-case", "schemalocation='urn:test file.xsd'"),
    ] {
        check(id, u.replacen("<cbc:ID>", &format!("<cbc:ID xmlns:i='http://www.w3.org/2001/XMLSchema-instance' i:{attr}>"), 1));
    }
    for (tag, value) in [
        ("TaxAmount", "20.00"),
        ("TaxableAmount", "100.00"),
        ("LineExtensionAmount", "100.00"),
        ("PayableAmount", "120.00"),
        ("Percent", "20"),
        ("InvoicedQuantity", "1"),
        ("PriceAmount", "100.00"),
    ] {
        check(&format!("large-{tag}"), u.replace(&format!(">{value}</cbc:{tag}"), &format!(">{huge}</cbc:{tag}")));
    }
    for (id, value) in [
        ("below", "99.97999999999999999999999999999999999999"),
        ("negative", "-0.000000000000000000000000000000000001"),
        ("equal", "100.02000000000000000000000000000000000000"),
    ] {
        check(&format!("price-{id}"), u.replace(">100.00</cbc:Price", &format!(">{value}</cbc:Price")));
    }
    check("quantity-edge", u.replace(">1</cbc:Invoiced", ">1.00020000000000000000000000000000000001</cbc:Invoiced"));
    for vat in ["E", "AE", "K", "G", "O", "Z", "L", "M", "B"] {
        check(&format!("vat-{vat}"), u.replace(">S<", &format!(">{vat}<")));
        check(&format!("cii-vat-{vat}"), c.replace(">S<", &format!(">{vat}<")));
    }
    for (id, from, to) in [
        ("profile-id", "poacc:billing:01:1.0", "bad"),
        ("currency", "<cbc:TaxAmount currencyID=\"EUR\"", "<cbc:TaxAmount currencyID=\"GBP\""),
        ("currency-duplicate", "</cbc:DocumentCurrencyCode>", "</cbc:DocumentCurrencyCode><cbc:TaxCurrencyCode>EUR</cbc:TaxCurrencyCode>"),
        ("tax-reason", "</cbc:Percent>", "</cbc:Percent><cbc:TaxExemptionReasonCode>BAD</cbc:TaxExemptionReasonCode>"),
        ("notes", "</cbc:Note>", "</cbc:Note><cbc:Note>second</cbc:Note>"),
        ("base-quantity", "</cbc:PriceAmount>", "</cbc:PriceAmount><cbc:BaseQuantity unitCode=\"KGM\">-2</cbc:BaseQuantity>"),
        ("origin", "<cac:Classified", "<cac:OriginCountry><cbc:IdentificationCode>ZZ</cbc:IdentificationCode></cac:OriginCountry><cac:Classified"),
        (
            "allowance-total",
            "<cbc:PayableAmount",
            "<cbc:AllowanceTotalAmount currencyID=\"EUR\">3.456</cbc:AllowanceTotalAmount><cbc:ChargeTotalAmount currencyID=\"EUR\">4.567</cbc:ChargeTotalAmount><cbc:PrepaidAmount currencyID=\"EUR\">1.111</cbc:PrepaidAmount><cbc:PayableRoundingAmount currencyID=\"EUR\">1.222</cbc:PayableRoundingAmount><cbc:PayableAmount",
        ),
        (
            "line-allowance",
            "<cac:Item>",
            "<cac:AllowanceCharge><cbc:ChargeIndicator>false</cbc:ChargeIndicator><cbc:AllowanceChargeReasonCode>BAD</cbc:AllowanceChargeReasonCode><cbc:MultiplierFactorNumeric>5</cbc:MultiplierFactorNumeric><cbc:Amount currencyID=\"EUR\">15.555</cbc:Amount><cbc:BaseAmount currencyID=\"EUR\">10.123</cbc:BaseAmount></cac:AllowanceCharge><cac:Item>",
        ),
        ("missing-due", "<cbc:DueDate>2026-07-22</cbc:DueDate>", ""),
        ("vat-id", "FR32123456789", "INVALID"),
        ("payment", "<cbc:ID>FR7630006000011234567890189</cbc:ID>", ""),
        ("card", ">58<", ">48<"),
        ("direct-debit", ">58<", ">59<"),
        ("endpoint-scheme", "schemeID=\"0009\"", "schemeID=\"0088\""),
    ] {
        let xml = u.replace(from, to);
        assert_ne!(xml, u, "{id}");
        check(&format!("bis-{id}"), xml.clone());
        check(&format!("xr-{id}"), xml.replace(PEPPOL, XR));
    }
    // The declaration alone decides whether the invoice is valid.
    for (id, xml) in [("ubl", u), ("cii", c)] {
        let (_, body) = xml.split_once("?>").unwrap();
        for (name, declaration) in [
            ("utf8", "version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\""),
            ("latin1", "version=\"1.0\" encoding=\"ISO-8859-1\""),
            ("cp1252", "version='1.0' encoding='windows-1252'"),
            ("ibm850", "version=\"1.0\" encoding=\"IBM850\""),
            ("version-1.1", "version=\"1.1\" encoding=\"UTF-8\""),
            ("utf16", "version=\"1.0\" encoding=\"utf-16\""),
            ("ansi", "version=\"1.0\" encoding=\"ANSI\""),
            ("ascii", "version=\"1.0\" encoding=\"US-ASCII\""),
            ("standalone", "version=\"1.0\" standalone=\"true\""),
            ("version-2.0", "version=\"2.0\""),
            ("no-version", "encoding=\"UTF-8\""),
        ] {
            let body = body.replacen("</", "é</", usize::from(name == "ascii"));
            check(&format!("{id}-declares-{name}"), format!("<?xml {declaration}?>{body}"));
        }
        check(&format!("{id}-tab-declaration"), xml.replacen("<?xml ", "<?xml\t", 1));
        check(&format!("{id}-empty-prefix"), xml.replacen("xmlns:", "xmlns:p=\"\" xmlns:", 1));
        check(&format!("{id}-prefix-xmlns"), xml.replacen("xmlns:", "xmlns:xmlns=\"urn:x\" xmlns:", 1));
        check(&format!("{id}-two-marks"), format!("\u{feff}\u{feff}{xml}"));
    }
    let fx = c.replace(super::EN, "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended");
    add("fx-invalid-day", &fx, false, "", "2027-02-29");
    add("fx-invalid-format", &fx, false, "", "2027-1-5");
    add("fx-leap-day", &fx, false, "", "2028-02-29");
    // The national rule sets, in each version and on each side of the Dutch change; and the specifications that have none.
    const CIUS: &str = "urn:cen.eu:en16931:2017#compliant#";
    let credit = |s: &str| {
        s.replace("Invoice", "CreditNote")
            .replace("CreditNotedQuantity", "CreditedQuantity")
            .replace(">380<", ">381<")
            .replace("<cbc:DueDate>2026-07-22</cbc:DueDate>", "")
    };
    let of = |s: &str, country: &str, currency: &str| s.replace("FR<", &format!("{country}<")).replace("EUR", currency);
    let worse = |s: &str| {
        s.replace("C62", "BADUNIT")
            .replace(">120.00</cbc:Payable", ">121.00</cbc:Payable")
            .replace(">120.00</ram:Due", ">121.00</ram:Due")
            .replace("<cbc:BuyerReference>PO-778899</cbc:BuyerReference>", "")
            .replace(">58<", ">XY<")
    };
    let croatia = "urn:mfin.gov.hr:cius-2025:1.0#conformant#urn:mfin.gov.hr:ext-2025:1.0";
    let serbia = "urn:mfin.gov.rs:srbdt:2022";
    let own = [
        ("nl", "NL", "EUR", "urn:fdc:nen.nl:nlcius:v1.0", &["2.0.3-14", "2.0.3-13", "2.0.3-12"][..], &["1.0.3-14", "1.0.3-13", "1.0.3-12"][..]),
        ("ro", "RO", "RON", "urn:efactura.mfinante.ro:CIUS-RO:1.0.1", &["1.0.9", "1.0.8"], &[]),
        ("hr", "HR", "EUR", croatia, &["1.0.4", "1.0.3"], &[]),
        ("rs", "RS", "RSD", serbia, &["1"], &[]),
        ("rs-ext", "RS", "RSD", "urn:mfin.gov.rs:srbdt:2022#conformant#urn:mfin.gov.rs:srbdtext:2022", &["1"], &[]),
    ];
    for (id, country, currency, cius, ubl_versions, cii_versions) in own {
        let named = format!("{CIUS}{cius}");
        let (ubl, cii) = (u.replace(PEPPOL, &named), c.replace(super::EN, &named));
        for (kind, xml, versions) in [("ubl", ubl.clone(), ubl_versions), ("cn", credit(&ubl), ubl_versions), ("cii", cii, cii_versions)] {
            let home = of(&xml, country, currency);
            for (state, xml) in [("abroad", xml.clone()), ("home", home.clone()), ("worse", worse(&home))] {
                add(&format!("{id}-{kind}-{state}"), &xml, false, "", DAY);
                add(&format!("{id}-{kind}-{state}-2027"), &xml, false, "", "2027-02-22");
                for version in versions {
                    add(&format!("{id}-{kind}-{state}-{version}"), &xml, false, version, DAY);
                }
            }
            add(&format!("{id}-{kind}-fr"), &home, true, "", DAY);
            add(&format!("{id}-{kind}-no-such-version"), &home, false, "1.0.2", DAY);
        }
    }
    // Croatian invoices that keep every rule: nobody publishes any. The numbers are made up, with right check digits.
    let croatian = of(&u.replace(PEPPOL, &format!("{CIUS}{croatia}")), "HR", "EUR")
        .replace("</cbc:IssueDate>", "</cbc:IssueDate><cbc:IssueTime>10:15:00</cbc:IssueTime>")
        .replace("urn:fdc:peppol.eu:2017:poacc:billing:01:1.0", "P1")
        .replace("FR32123456789", "HR12345678903")
        .replace("FR55987654321", "HR98765432106")
        .replace("</cac:AccountingSupplierParty>", "<cac:SellerContact><cbc:ID>11122233343</cbc:ID><cbc:Name>Operater 1</cbc:Name></cac:SellerContact></cac:AccountingSupplierParty>")
        .replace("<cac:ClassifiedTaxCategory>", "<cac:CommodityClassification><cbc:ItemClassificationCode listID=\"CG\">62.10.11</cbc:ItemClassificationCode></cac:CommodityClassification><cac:ClassifiedTaxCategory>");
    for (kind, xml) in [("ubl", croatian.clone()), ("cn", credit(&croatian))] {
        for version in ["", "1.0.3"] {
            add(&format!("hr-{kind}-valid{version}"), &xml, false, version, DAY);
            add(&format!("hr-{kind}-operator{version}"), &xml.replace("11122233343", "11122233344"), false, version, DAY);
        }
    }
    add("nl-day-before", &of(&u.replace(PEPPOL, &format!("{CIUS}urn:fdc:nen.nl:nlcius:v1.0")), "NL", "EUR"), false, "", "2027-02-21");
    for (id, specification) in [
        ("pt", format!("{CIUS}urn:feap.gov.pt:CIUS-PT:2.1.1")),
        ("some-cius", format!("{CIUS}urn:example.org:cius:1.0")),
        ("cius-spaces", format!(" {CIUS}urn:example.org:cius:1.0\u{2003}")),
        ("cius-capitals", format!("{}urn:example.org:cius:1.0", CIUS.to_uppercase())),
        ("cius-empty", CIUS.to_string()),
        ("nl-longer", format!("{CIUS}urn:fdc:nen.nl:nlcius:v1.0.1")),
        ("nl-extension", format!("{CIUS}urn:fdc:nen.nl:nlcius:v1.0#conformant#urn:fdc:nen.nl:gaccount:v1.0")),
        ("nl-old", "urn:cen.eu:en16931:2017:compliant:urn:fdc:nen.nl:nlcius:v1.0".to_string()),
        ("ro-other", format!("{CIUS}urn:efactura.mfinante.ro:CIUS-RO:2.0")),
        ("ro-extension", format!("{CIUS}urn:efactura.mfinante.ro:CIUS-RO:1.0.1#conformant#urn:x")),
        ("hr-cius", format!("{CIUS}urn:mfin.gov.hr:cius-2025:1.0")),
        ("rs-other", format!("{CIUS}urn:mfin.gov.rs:srbdt:2023")),
        ("be", "urn:cen.eu:en16931:2017#conformant#urn:UBL.BE:1.0.0.20180214".to_string()),
        ("some-extension", format!("{CIUS}urn:example.org:cius#conformant#urn:example.org:extension")),
        ("pint", "urn:peppol:pint:billing-1@eu-1".to_string()),
        ("en-2026", "urn:cen.eu:en16931:2026".to_string()),
    ] {
        let (ubl, cii) = (u.replace(PEPPOL, &specification), c.replace(super::EN, &specification));
        for (kind, xml) in [("cn", credit(&ubl)), ("bad", worse(&ubl)), ("ubl", ubl), ("cii", cii)] {
            add(&format!("own-{id}-{kind}"), &xml, false, "", DAY);
        }
    }
    // The United Arab Emirates (Peppol PINT AE), in each kind and version, with one thing wrong at a time.
    let uae = include_str!("../../crates/fakt-core/tests/data/pint-ae-invoice.xml").replace("\r\n", "\n");
    let uae_credit = uae
        .replace("xsd:Invoice-2", "xsd:CreditNote-2")
        .replace("<Invoice ", "<CreditNote ")
        .replace("</Invoice>", "</CreditNote>")
        .replace("<cbc:DueDate>2027-02-10</cbc:DueDate>", "")
        .replace("InvoiceTypeCode>380</cbc:InvoiceTypeCode", "CreditNoteTypeCode>381</cbc:CreditNoteTypeCode")
        .replace("cac:InvoiceLine>", "cac:CreditNoteLine>")
        .replace("InvoicedQuantity", "CreditedQuantity");
    let own_bill = |s: &str| s.replace("pint:billing-1@", "pint:selfbilling-1@");
    for (kind, xml) in [("ubl", uae.clone()), ("cn", uae_credit.clone()), ("self", own_bill(&uae)), ("self-cn", own_bill(&uae_credit))] {
        for (id, from, to) in [
            ("base", "", ""),
            ("payable", ">1050.00</cbc:PayableAmount>", ">999.00</cbc:PayableAmount>"),
            ("tax-number", "199999999100003", "123"),
            ("no-execution", "<cbc:ProfileExecutionID>00001010</cbc:ProfileExecutionID>", ""),
            ("odd-execution", ">00001010<", ">0000101x<"),
            ("emirate", ">SHJ<", ">Sharjah<"),
            ("no-authority", " schemeAgencyName=\"Example Licensing Office\"", ""),
            ("no-kind", " schemeAgencyID=\"TL\"", ""),
            ("passport", "schemeAgencyName=\"GB\"", "schemeAgencyName=\"UK\""),
            ("endpoint", "\"0235\">1999999991<", "\"0235\">2999999991<"),
            ("shared-endpoint", "\"0235\">1999999992<", "\"0235\">9900000098<"),
            ("currency", "AED", "USD"),
            ("rate", "<cbc:Percent>5<", "<cbc:Percent>7<"),
            ("category", "<cbc:ID>S<", "<cbc:ID>Z<"),
            ("reverse-charge", "<cbc:ID>S<", "<cbc:ID>AE<"),
            ("exports", ">00001010<", ">00000001<"),
            ("margin", ">00001010<", ">00100000<"),
            ("agent", ">00001010<", ">00000100<"),
            ("line-total", "<cbc:LineExtensionAmount currencyID=\"AED\">1000.00<", "<cbc:LineExtensionAmount currencyID=\"AED\">1000.013<"),
            ("unit", "unitCode=\"H87\"", "unitCode=\"BAD\""),
            ("no-uuid", "<cbc:UUID>5b1f0c52-7c1d-4a55-9d0e-3a2f6f1c9e10</cbc:UUID>", ""),
            ("same-payee", "Sample Oasis Finance", "Sample Dune Trading"),
            ("schema", "<cbc:IssueDate>2027-01-11<", "<cbc:IssueDate>2027-02-29<"),
        ] {
            let xml = if from.is_empty() { xml.clone() } else { xml.replace(from, to) };
            for version in ["", "2026.5"] {
                add(&format!("ae-{kind}-{id}{version}"), &xml, false, version, DAY);
            }
        }
        add(&format!("ae-{kind}-fr"), &xml, true, "", DAY);
        add(&format!("ae-{kind}-removed-version"), &xml, false, "2026.3", DAY);
        add(&format!("ae-{kind}-first-day"), &xml, false, "", "2026-11-17");
    }
    for (id, specification) in [
        ("spaces", " urn:peppol:pint:billing-1@ae-1\u{2003}"),
        ("capitals", "URN:peppol:pint:billing-1@ae-1"),
        ("longer", "urn:peppol:pint:billing-1@ae-1#x"),
        ("wildcard", "urn:peppol:pint:billing-1@ae-1*"),
        ("next", "urn:peppol:pint:billing-1@ae-2"),
        ("plain", "urn:peppol:pint:billing-1"),
        ("sg", "urn:peppol:pint:billing-1@sg-1"),
        ("aunz", "urn:peppol:pint:billing-1@aunz-1"),
        ("jp", "urn:peppol:pint:billing-1@jp-1"),
        ("my", "urn:peppol:pint:billing-1@my-1"),
        ("om", "urn:peppol:pint:billing-1@om-1"),
        ("nontax-jp", "urn:peppol:pint:nontaxinvoice-1@jp-1"),
    ] {
        add(&format!("pint-{id}"), &uae.replace("urn:peppol:pint:billing-1@ae-1", specification), false, "", DAY);
    }
    add("pint-cii", &c.replace(super::EN, "urn:peppol:pint:billing-1@ae-1"), false, "", DAY);
}
