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

pub(super) fn extend(u: &str, c: &str, add: &mut impl FnMut(&str, &str, bool, &'static str, &'static str)) {
    ebinterface(add);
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
