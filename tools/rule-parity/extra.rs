use super::{DAY, PEPPOL, XR};

fn envelopes() -> Vec<(String, &'static helger_phive_rules::VesDef, String)> {
    let cases = super::corpus();
    let mut out = Vec::new();
    for v in helger_phive_rules::all()
        .iter()
        .filter(|v| v.group.ends_with(".sbdh-envelope"))
    {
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
        push(
            "amount",
            &header,
            &payload.replace(">120.00</cbc:Payable", ">100.00</cbc:Payable"),
        );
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
            push(
                "bad-header",
                &header.replace("<Type>DOCUMENTID</Type>", ""),
                &payload,
            );
            push("missing-body", &header, "");
            push("double-body", &header, &payload.repeat(2));
            push(
                "bad-body",
                &header,
                &payload.replace("2026-06-22", "2026-02-29"),
            );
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
                    .map(|e| {
                        format!(
                            "{}:{}",
                            format!("{:?}", e.level)
                                .to_lowercase()
                                .replace("fatalerror", "fatal_error"),
                            e.id.as_deref().unwrap_or("-")
                        )
                    })
                    .collect::<std::collections::BTreeSet<_>>();
                format!(
                    "{}[{}]",
                    format!("{:?}", r.validity)
                        .to_uppercase()
                        .replace("IGNORED", "NOT_APPLICABLE"),
                    ids.into_iter().collect::<Vec<_>>().join(",")
                )
            })
            .collect::<Vec<_>>();
        // Compare the verdict and all findings by executor. Saxon can recover
        // a match error on duplicate payloads. Rust skips that envelope check
        // before the payload XSD rejects the document.
        let expected = fields.collect::<Vec<_>>();
        assert_eq!(expected.len(), steps.len());
        assert_eq!(
            expected.iter().any(|s| s.starts_with("INVALID")),
            steps.iter().any(|s| s.starts_with("INVALID")),
            "{id}"
        );
        for (index, (java, rust)) in expected.iter().zip(&steps).enumerate() {
            if *java == "VALID[]" && rust == "SKIPPED[]" {
                assert!(
                    expected[index + 1].starts_with("INVALID[fatal_error:"),
                    "{id}"
                );
            } else {
                assert_eq!(*java, rust, "{id}");
            }
        }
    }
}

pub(super) fn extend(
    u: &str,
    c: &str,
    add: &mut impl FnMut(&str, &str, bool, &'static str, &'static str),
) {
    let mut check = |id: &str, xml: String| add(id, &xml, false, "", DAY);
    for (id, space) in [("em", "\u{2003}"), ("narrow", "\u{202f}"), ("tab", "\t")] {
        check(
            &format!("profile-{id}"),
            u.replace(PEPPOL, &format!("{space}{PEPPOL}")),
        );
        check(
            &format!("iban-{id}"),
            u.replace("FR<", "DE<").replace(
                "FR7630006000011234567890189",
                &format!("DE89{space}370400440532013000"),
            ),
        );
        check(
            &format!("content-{id}"),
            u.replace("<cac:Price>", &format!("<cac:Price>{space}")),
        );
        check(
            &format!("quantity-{id}"),
            u.replace(">1</cbc:Invoiced", &format!(">{space}1</cbc:Invoiced")),
        );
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
        check(
            &format!("cii-large-{tag}"),
            c.replace(
                &format!(">{value}</ram:{tag}"),
                &format!(">{huge}</ram:{tag}"),
            ),
        );
    }
    for country in ["BE", "DK", "NL", "NO", "IT", "SE", "GR", "IS", "PL", "AU"] {
        check(
            &format!("local-{country}"),
            u.replace("FR<", &format!("{country}<")),
        );
    }
    for (id, attr) in [
        ("schema-bad-uri", "schemaLocation='urn:test %zz'"),
        (
            "type-base",
            "type='udt:IdentifierType' xmlns:udt='urn:oasis:names:specification:ubl:schema:xsd:UnqualifiedDataTypes-2'",
        ),
        ("type-nbsp", "type='cbc:IDType&#160;'"),
        ("schema-wrong-case", "schemalocation='urn:test file.xsd'"),
    ] {
        check(
            id,
            u.replacen(
                "<cbc:ID>",
                &format!("<cbc:ID xmlns:i='http://www.w3.org/2001/XMLSchema-instance' i:{attr}>"),
                1,
            ),
        );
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
        check(
            &format!("large-{tag}"),
            u.replace(
                &format!(">{value}</cbc:{tag}"),
                &format!(">{huge}</cbc:{tag}"),
            ),
        );
    }
    for (id, value) in [
        ("below", "99.97999999999999999999999999999999999999"),
        ("negative", "-0.000000000000000000000000000000000001"),
        ("equal", "100.02000000000000000000000000000000000000"),
    ] {
        check(
            &format!("price-{id}"),
            u.replace(">100.00</cbc:Price", &format!(">{value}</cbc:Price")),
        );
    }
    check(
        "quantity-edge",
        u.replace(
            ">1</cbc:Invoiced",
            ">1.00020000000000000000000000000000000001</cbc:Invoiced",
        ),
    );
    for vat in ["E", "AE", "K", "G", "O", "Z", "L", "M", "B"] {
        check(&format!("vat-{vat}"), u.replace(">S<", &format!(">{vat}<")));
        check(
            &format!("cii-vat-{vat}"),
            c.replace(">S<", &format!(">{vat}<")),
        );
    }
    for (id, from, to) in [
        ("profile-id", "poacc:billing:01:1.0", "bad"),
        (
            "currency",
            "<cbc:TaxAmount currencyID=\"EUR\"",
            "<cbc:TaxAmount currencyID=\"GBP\"",
        ),
        (
            "currency-duplicate",
            "</cbc:DocumentCurrencyCode>",
            "</cbc:DocumentCurrencyCode><cbc:TaxCurrencyCode>EUR</cbc:TaxCurrencyCode>",
        ),
        (
            "tax-reason",
            "</cbc:Percent>",
            "</cbc:Percent><cbc:TaxExemptionReasonCode>BAD</cbc:TaxExemptionReasonCode>",
        ),
        (
            "notes",
            "</cbc:Note>",
            "</cbc:Note><cbc:Note>second</cbc:Note>",
        ),
        (
            "base-quantity",
            "</cbc:PriceAmount>",
            "</cbc:PriceAmount><cbc:BaseQuantity unitCode=\"KGM\">-2</cbc:BaseQuantity>",
        ),
        (
            "origin",
            "<cac:Classified",
            "<cac:OriginCountry><cbc:IdentificationCode>ZZ</cbc:IdentificationCode></cac:OriginCountry><cac:Classified",
        ),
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
        (
            "payment",
            "<cbc:ID>FR7630006000011234567890189</cbc:ID>",
            "",
        ),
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
    let fx = c.replace(
        super::EN,
        "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
    );
    add("fx-invalid-day", &fx, false, "", "2027-02-29");
    add("fx-invalid-format", &fx, false, "", "2027-1-5");
    add("fx-leap-day", &fx, false, "", "2028-02-29");
}
