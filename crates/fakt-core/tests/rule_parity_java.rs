//! Java expectations are written only by Probe.validate, never by this binary.
use fakt_core::{ValidationProfile, registry::RuleSetVersions, validate_xml};
use std::{collections::BTreeSet, fs, path::PathBuf, process::Command};

const DAY: &str = "2026-12-24";
const EN: &str = "urn:cen.eu:en16931:2017";
const PEPPOL: &str = "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0";
const XR: &str = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
const CDAR: &str = r#"<CrossDomainAcknowledgementAndResponse xmlns="urn:un:unece:uncefact:data:standard:CrossDomainAcknowledgementAndResponse:100" xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
<ExchangedDocumentContext><ram:GuidelineSpecifiedDocumentContextParameter><ram:ID>urn.cpro.gouv.fr:1p0:CDV:invoice</ram:ID></ram:GuidelineSpecifiedDocumentContextParameter></ExchangedDocumentContext>
<ExchangedDocument><ram:RecipientTradeParty/></ExchangedDocument>
<AcknowledgementDocument><ram:ReferenceReferencedDocument/></AcknowledgementDocument>
</CrossDomainAcknowledgementAndResponse>"#;

struct Case {
    id: String,
    xml: String,
    day: &'static str,
    profile: &'static str,
    version: &'static str,
}

fn corpus() -> Vec<Case> {
    let mut cases = Vec::new();
    let mut add = |id: &str, xml: &str, fr: bool, version, day| {
        cases.push(Case {
            id: id.into(),
            xml: xml.replace("\r\n", "\n"),
            day,
            version,
            profile: if fr { "FRANCE_CTC" } else { "DEFAULT" },
        });
    };
    let u = include_str!("data/anonymize-ubl.xml");
    let c = include_str!("data/anonymize-cii.xml");
    let minimal = include_str!("data/minimal-cii.xml");
    let eu = u.replace(PEPPOL, EN);
    let bad_u = u
        .replace("EUR", "ZZZ")
        .replace("C62", "BADUNIT")
        .replace(">S<", ">Q<")
        .replace("FR<", "XX<")
        .replace(">380<", ">999<")
        .replace(">58<", ">XY<")
        .replace(">100.00<", ">-100.123<")
        .replace(">120.00<", ">99.999<")
        .replace("20.00<", "1.111<")
        .replace("0009", "9999")
        .replace("<cbc:BuyerReference>PO-778899</cbc:BuyerReference>", "")
        .replace("<cbc:Name>Consulting service</cbc:Name>", "")
        .replace(
            "<cbc:RegistrationName>Ateliers Dupont SARL</cbc:RegistrationName>",
            "",
        );
    let bad_c = c
        .replace("EUR", "ZZZ")
        .replace("C62", "BADUNIT")
        .replace(">S<", ">Q<")
        .replace("FR<", "XX<")
        .replace(">380<", ">999<")
        .replace(">58<", ">XY<")
        .replace(">100.00<", ">-100.123<")
        .replace(">120.00<", ">99.999<")
        .replace("20.00<", "1.111<");
    for (id, xml) in [
        ("peppol", u),
        ("en-ubl", &eu),
        ("en-cii", c),
        ("minimal", minimal),
        ("wide", include_str!("data/complete-ubl-invoice.xml")),
        ("cdar", CDAR),
        ("cdar-xsd", &CDAR.replace("<ram:RecipientTradeParty/>", "")),
        ("broken", "<x>"),
        ("unknown", "<x/>"),
        ("report", "<Report/>"),
    ] {
        add(id, xml, false, "", DAY);
        add(&format!("fr-{id}"), xml, true, "", DAY);
    }
    for (id, profile) in [("bis", PEPPOL), ("en", EN), ("xr", XR)] {
        for (name,xml) in [("base",u.to_string()),("many",bad_u.clone()),
            ("total",u.replace(">120.00</cbc:Payable",">121.00</cbc:Payable")),
            ("endpoint",u.replace("<cbc:EndpointID schemeID=\"0009\">784301772</cbc:EndpointID>","")),
            ("vat",u.replace(">20</cbc:Percent>",">0</cbc:Percent>")),
            ("period",u.replace("<cac:AccountingSupplierParty>", "<cac:InvoicePeriod><cbc:StartDate>2026-03-01</cbc:StartDate><cbc:EndDate>2026-02-28</cbc:EndDate></cac:InvoicePeriod><cac:AccountingSupplierParty>")),
            ("date",u.replace("2026-06-22","2026-02-29")),
            ("blank",u.replace("INV-2026-0042"," ")),
            ("space",u.replace("INV-2026-0042","\u{a0}")),
            ("number",u.replace(">100.00</cbc:Price",">100.00000000000000000000000000000001</cbc:Price")),
            ("huge",u.replace(">100.00</cbc:Price",">100000000000000000000000000000000000000000</cbc:Price")),
            ("unit",u.replace("C62","BAD")),
            ("ref",u.replace("<cbc:BuyerReference>PO-778899</cbc:BuyerReference>",""))] {
            add(&format!("{id}-{name}"),&xml.replace(PEPPOL,profile),false,"",DAY);
        }
    }
    for (id, attr) in [
        ("nil-zero", "nil=\"0\""),
        ("nil-space", "nil=\" true \""),
        ("type-same", "type=\" cbc:IDType \""),
        ("type-unknown", "type=\"bad:IDType\""),
        ("type-any", "type=\"xs:anyType\" xmlns:xs=\"http://www.w3.org/2001/XMLSchema\""),
        ("location", "schemaLocation=\"urn:test file.xsd\""),
        ("location-odd", "schemaLocation=\"urn:test\""),
        ("location-none", "noNamespaceSchemaLocation=\"schema.xsd\""),
        ("location-invalid", "noNamespaceSchemaLocation=\"%xx\""),
        ("nil-1", "nil=\"1\""),
        ("nil-true", "nil=\"true\""),
        ("nil-false", "nil=\"false\""),
        ("nil-bad", "nil=\"maybe\""),
        ("unknown-attr", "bogus=\"x\""),
        ("type", "type=\"cbc:NameType\""),
    ] {
        let xml = eu.replacen(
            "<cbc:ID>",
            &format!("<cbc:ID xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:{attr}>"),
            1,
        );
        add(id, &xml, false, "", DAY);
    }
    for (id, gl) in [
        ("cii", EN),
        ("xr-cii", XR),
        (
            "fx",
            "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
        ),
        (
            "zf",
            "urn:cen.eu:en16931:2017#conformant#urn:zugferd.de:2p0:extended",
        ),
        (
            "basic",
            "urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic",
        ),
        ("minimum", "urn:factur-x.eu:1p0:minimum"),
        ("basicwl", "urn:factur-x.eu:1p0:basicwl"),
    ] {
        for (name, xml) in [
            ("base", c),
            ("many", &bad_c),
            ("minimal", minimal),
            ("date", &c.replace("20260622", "20260229")),
            ("total", &c.replace(">120.00</ram:Due", ">121.00</ram:Due")),
        ] {
            add(
                &format!("{id}-{name}"),
                &xml.replace(EN, gl),
                false,
                "",
                DAY,
            );
        }
        add(&format!("fr-{id}-base"), &c.replace(EN, gl), true, "", DAY);
        add(
            &format!("{id}-next"),
            &c.replace(EN, gl),
            false,
            "",
            "2027-01-04",
        );
    }
    add(
        "fr-old",
        &c.replace(
            EN,
            "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
        ),
        true,
        "1.4",
        DAY,
    );
    add(
        "fr-cius",
        &u.replace(
            PEPPOL,
            "urn:cen.eu:en16931:2017#compliant#urn:peppol:france:billing:cius:1.0",
        ),
        true,
        "",
        DAY,
    );
    add(
        "flux1",
        &u.replace(PEPPOL, "urn.cpro.gouv.fr:1p0:einvoicingextract#Full"),
        true,
        "",
        DAY,
    );
    add("bad-version", c, false, "0.0.999", DAY);
    add("en-old", minimal, false, "1.3.15", DAY);
    add("en-first", minimal, false, "1.3.0", DAY);
    add("peppol-pre", u, false, "", "2027-02-21");
    add("peppol-post", u, false, "", "2027-02-22");
    add("peppol-explicit", u, false, "2026.5", DAY);
    add("fr-many", &bad_u, true, "", DAY);
    add("fr-cii-many", &bad_c, true, "", DAY);
    add("en-retired", minimal, false, "1.3.6", DAY);
    add("en-retired-endpoint", c, false, "1.3.6", DAY);
    add(
        "en-retired-clean",
        &c.replace("0225", "0088"),
        false,
        "1.3.6",
        DAY,
    );
    add(
        "profile-nbsp",
        &u.replace(PEPPOL, &format!("{PEPPOL}\u{a0}")),
        false,
        "",
        DAY,
    );
    add(
        "profile-space",
        &u.replace(PEPPOL, &format!(" {PEPPOL} ")),
        false,
        "",
        DAY,
    );
    add("profile-missing", &u.replace(PEPPOL, ""), false, "", DAY);
    add(
        "profile-unknown",
        &u.replace(PEPPOL, "urn:example:unknown"),
        false,
        "",
        DAY,
    );
    add(
        "fx-before",
        &c.replace(
            EN,
            "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
        ),
        false,
        "",
        "2027-01-03",
    );
    add(
        "fx-explicit",
        &c.replace(
            EN,
            "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
        ),
        false,
        "1.10",
        DAY,
    );
    add(
        "fx-retired",
        &c.replace(
            EN,
            "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended",
        ),
        false,
        "1.0.5",
        DAY,
    );
    for (id, price) in [
        ("limit", "100.02"),
        ("over", "100.02001"),
        ("precision", "100.0200000000000000000000000000000001"),
    ] {
        add(
            id,
            &u.replace(">100.00</cbc:Price", &format!(">{price}</cbc:Price")),
            false,
            "",
            DAY,
        );
    }
    for (id, iban) in [
        ("iban", "DE89370400440532013000"),
        ("iban-space", "DE89 370400440532013000"),
        ("iban-nbsp", "DE89\u{a0}370400440532013000"),
        ("iban-bad", "DE89370400440532013001"),
    ] {
        let de = u
            .replace("FR<", "DE<")
            .replace("FR7630006000011234567890189", iban);
        add(id, &de, false, "", DAY);
    }
    let credit = |s: &str| {
        s.replace("Invoice", "CreditNote")
            .replace("CreditNotedQuantity", "CreditedQuantity")
            .replace(">380<", ">381<")
            .replace("<cbc:DueDate>2026-07-22</cbc:DueDate>", "")
    };
    for (id, gl) in [("peppol", PEPPOL), ("en", EN), ("xr", XR)] {
        add(
            &format!("cn-{id}"),
            &credit(&u.replace(PEPPOL, gl)),
            false,
            "",
            DAY,
        );
        add(
            &format!("cn-{id}-bad"),
            &credit(&bad_u.replace(PEPPOL, gl)),
            false,
            "",
            DAY,
        );
    }
    add("cn-fr", &credit(u), true, "", DAY);
    let strip = |s: &str, tags: &str| {
        let mut s = s.to_string();
        for tag in tags.split_whitespace() {
            let pattern = format!(r"(?s)<ram:{tag}>.*?</ram:{tag}>");
            s = regex::Regex::new(&pattern)
                .unwrap()
                .replace_all(&s, "")
                .into_owned();
        }
        s
    };
    let basic = strip(c, "DefinedTradeContact");
    let wl = strip(&basic, "IncludedSupplyChainTradeLineItem");
    let min = strip(
        &wl,
        "IncludedNote PostcodeCode LineOne CityName URIUniversalCommunication SpecifiedTradeSettlementPaymentMeans ApplicableTradeTax SpecifiedTradePaymentTerms LineTotalAmount",
    );
    let (seller, buyer) = min.split_once("<ram:BuyerTradeParty>").unwrap();
    let minimal_fx = format!(
        "{seller}<ram:BuyerTradeParty>{}",
        strip(buyer, "PostalTradeAddress SpecifiedTaxRegistration")
    );
    add(
        "minimum-trimmed",
        &minimal_fx.replace(EN, "urn:factur-x.eu:1p0:minimum"),
        false,
        "",
        DAY,
    );
    for (id, s, gl) in [
        (
            "basic",
            basic,
            "urn:cen.eu:en16931:2017#compliant#urn:factur-x.eu:1p0:basic",
        ),
        ("basicwl", wl, "urn:factur-x.eu:1p0:basicwl"),
        ("minimum", min, "urn:factur-x.eu:1p0:minimum"),
    ] {
        let doc = s.replace(EN, gl);
        add(&format!("{id}-small"), &doc, false, "", DAY);
        add(
            &format!("{id}-small-bad"),
            &doc.replace("EUR", "ZZZ")
                .replace(">380<", ">999<")
                .replace("FR<", "XX<")
                .replace(">120.00</ram:Due", ">121.00</ram:Due"),
            false,
            "",
            DAY,
        );
        add(&format!("{id}-fr"), &doc, true, "", DAY);
    }
    extra::extend(u, c, &mut add);
    cases
}

#[path = "../../../tools/rule-parity/extra.rs"]
mod extra;

fn out() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/rule-parity")
}

#[test]
#[ignore = "Exports only inputs for the Java oracle"]
fn export_inputs() {
    fs::create_dir_all(out()).unwrap();
    let mut manifest = String::new();
    let mut ids = BTreeSet::new();
    for c in corpus() {
        assert!(ids.insert(c.id.clone()), "duplicate {}", c.id);
        fs::write(out().join(format!("{}.xml", c.id)), c.xml).unwrap();
        manifest.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            c.id, c.day, c.profile, c.version
        ));
    }
    fs::write(out().join("cases.tsv"), manifest).unwrap();
    extra::export_envelopes();
}

fn actual(c: &Case) -> String {
    let p = if c.profile == "DEFAULT" {
        ValidationProfile::Default
    } else {
        ValidationProfile::FranceCtc
    };
    let r = validate_xml(c.xml.as_bytes(), "test.xml", p, c.version);
    for i in r
        .issues()
        .iter()
        .filter(|i| i.code.ends_with("PHIVE-ERROR"))
    {
        eprintln!("{}: {}", c.id, i.message);
    }
    let mut codes = BTreeSet::new();
    let mut routes = BTreeSet::new();
    if let Some(v) = RuleSetVersions::of(&r) {
        routes.insert(format!("used={}", v.used_vesid()));
        if !v.default_used() {
            routes.insert(format!("default={}", v.default_version));
        }
    }
    for i in r.issues() {
        if i.code.ends_with("VESID") {
            routes.insert(format!("{}={}", i.code, i.message));
        }
        if i.blocking() || i.warning() || i.code == "RULES-NOT-RUN" {
            codes.insert(format!("{}:{}:{}", i.layer.name(), i.severity, i.code));
        }
    }
    let join = |s: BTreeSet<String>| {
        if s.is_empty() {
            "-".to_string()
        } else {
            s.into_iter().collect::<Vec<_>>().join(",")
        }
    };
    format!(
        "{}\t{}\t{}",
        !r.has_blocking_errors(),
        join(routes),
        join(codes)
    )
}

#[test]
fn java_verdicts() {
    let cases = corpus();
    // Isolate reference dates without changing process-wide state in a multithreaded test.
    if let Ok(day) = std::env::var("PARITY_CHILD_DAY") {
        assert_eq!(std::env::var("FAKT_UTILS_REFERENCE_DATE").unwrap(), day);
        let mut lines = String::new();
        for c in cases.iter().filter(|c| c.day == day) {
            lines.push_str(&format!("{}\t{}\n", c.id, actual(c)));
        }
        assert!(!lines.is_empty());
        fs::write(out().join(format!("rust-{day}.tsv")), lines).unwrap();
        return;
    }
    fs::create_dir_all(out()).unwrap();
    let mut results = std::collections::BTreeMap::new();
    for day in cases.iter().map(|c| c.day).collect::<BTreeSet<_>>() {
        let status = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "java_verdicts", "--nocapture"])
            .env("PARITY_CHILD_DAY", day)
            .env("FAKT_UTILS_REFERENCE_DATE", day)
            .status()
            .unwrap();
        assert!(status.success());
        for line in fs::read_to_string(out().join(format!("rust-{day}.tsv")))
            .unwrap()
            .lines()
        {
            let (id, r) = line.split_once('\t').unwrap();
            assert!(results.insert(id.to_string(), r.to_string()).is_none());
        }
    }
    let mut errors = Vec::new();
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tools/rule-parity");
    {
        let reference = "java.tsv";
        let mut remaining = results;
        for line in fs::read_to_string(dir.join(reference)).unwrap().lines() {
            let mut parts = line.splitn(3, '\t');
            let id = parts.next().unwrap();
            // audit.mjs separately checks the input SHA-256 against the Java pin.
            let _input_hash = parts.next().unwrap();
            let java = parts.next().unwrap();
            let rust = remaining.remove(id).unwrap();
            if java != rust {
                errors.push(format!("{reference} {id}\nJava {java}\nRust {rust}"));
            }
        }
        assert!(remaining.is_empty());
    }
    assert!(
        errors.is_empty(),
        "{} differences\n{}",
        errors.len(),
        errors.join("\n")
    );
}
