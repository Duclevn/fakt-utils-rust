//! Ported from `InvoiceAnonymizationTest` of the Java core. The tests of the anonymized Factur-X
//! PDF are in the Factur-X tests.

use fakt_core::anonymize::{Anonymized, anonymize_xml};
use fakt_core::{ValidationProfile, validate_xml};

/// Every value here identifies a party, a person, an account or the document, and must not survive.
const SECRETS: &[&str] = &[
    "Ateliers Dupont SARL",
    "FR32123456789",
    "784301772",
    "12 rue des Lilas",
    "Lyon",
    "69003",
    "Claire Martin",
    "claire.martin@dupont.example",
    "+33 4 72 00 00 00",
    "FR7630006000011234567890189",
    "Boulangerie Moreau",
    "FR55987654321",
    "Jean Moreau",
    "INV-2026-0042",
    "PO-778899",
    "Livraison au quai 3 avant midi",
];

fn cii() -> String {
    include_str!("data/anonymize-cii.xml").to_string()
}

fn ubl() -> String {
    include_str!("data/anonymize-ubl.xml").to_string()
}

/// A copy with nothing left to look at.
fn anonymized(xml: &str) -> String {
    let (copy, told) = checked(xml);
    assert!(told.is_empty(), "{told:?}");
    copy
}

/// The copy, and what the user is told to look at: the line itself in place of its number.
fn checked(xml: &str) -> (String, Vec<String>) {
    let Anonymized { bytes, review } = anonymize_xml(xml.as_bytes()).unwrap();
    let copy = String::from_utf8(bytes).unwrap();
    let told = [("kept", review.kept), ("extension", review.extensions)].into_iter().flat_map(|(what, places)| places.into_iter().map(move |p| (what, p)));
    let told = told.map(|(what, p)| format!("{what} {} | {}", p.element, copy.lines().nth(p.line - 1).unwrap().trim())).collect();
    (copy, told)
}

fn is_ubl(xml: &[u8]) -> bool {
    let doc = roxmltree::Document::parse(std::str::from_utf8(xml).unwrap()).unwrap();
    fakt_core::convert::is_ubl_root(&doc)
}

#[test]
fn anonymizes_cii_and_keeps_amounts_dates_and_profile() {
    let xml = anonymized(&cii());
    for secret in SECRETS {
        assert!(!xml.contains(secret), "still contains {secret}");
    }
    for kept in ["urn:cen.eu:en16931:2017", ">FRANONYMIZED-TAX-ID<", "20260622", "120.00", "Consulting service", ">FR<"] {
        assert!(xml.contains(kept), "{xml}");
    }
    let summary = fakt_core::document::summarize(xml.as_bytes(), &Default::default()).unwrap();
    assert_eq!("EUR", summary.currency);
}

#[test]
fn anonymizes_ubl_and_keeps_amounts_dates_and_profile() {
    let xml = anonymized(&ubl());
    for secret in SECRETS {
        assert!(!xml.contains(secret), "still contains {secret}");
    }
    for kept in ["urn:fdc:peppol.eu:2017:poacc:billing:3.0", ">FRANONYMIZED-TAX-ID<", "2026-06-22", "120.00", "Consulting service"] {
        assert!(xml.contains(kept), "{xml}");
    }
    assert!(is_ubl(xml.as_bytes()));
}

/// Best effort: what cannot be replaced is told, and the user looks at it.
#[test]
fn a_party_name_in_an_item_name_is_told_with_its_place() {
    let seller = "Ateliers Dupont SARL";
    for (invoice, place) in [(cii(), "ram:SpecifiedTradeProduct \u{203a} ram:Name"), (ubl(), "cac:Item \u{203a} cbc:Name")] {
        for text in [seller, "Consulting for ATELIERS  DUPONT sarl, May", "Consulting for Ateliers Dupont SARL2"] {
            let (copy, told) = checked(&invoice.replace("Consulting service", text));
            assert!(copy.contains(text));
            assert_eq!(told.len(), 1, "{told:?}");
            assert!(told[0].starts_with(&format!("kept {place} | ")) && told[0].contains(text), "{told:?}");
        }
    }
}

#[test]
fn a_party_name_that_a_comment_kept_apart_from_the_text_beside_it_is_told() {
    for invoice in [cii(), ubl()] {
        for text in ["Ateliers Dupont SARL<!--split--> consulting", "Consulting for <?split?>Ateliers Dupont SARL", "Ateliers <!--split-->Dupont SARL"] {
            assert_eq!(checked(&invoice.replace("Consulting service", text)).1.len(), 1, "{text}");
        }
    }
}

/// All that is replaced somewhere is looked for: also what is no party's name, number or address.
#[test]
fn every_replaced_value_that_stands_elsewhere_is_told() {
    for (value, invoice) in [
        ("PO-778899", cii()),
        ("PO-778899", ubl()),
        ("Livraison au quai 3 avant midi", ubl()),
        ("INV-2026-0042", cii()),
        ("Jean Moreau", ubl()),
        ("Lyon", cii()),
        ("69003", ubl()),
        ("F69003", ubl()),
    ] {
        assert!(invoice.contains(value.trim_start_matches('F')), "fixture changed");
        assert_eq!(checked(&invoice.replace("Consulting service", &format!("Service, {value}."))).1.len(), 1, "{value}");
    }
    // Part of another word or number, an amount, and what the rules wrote themselves.
    for text in ["Lyonnaise", "690031"] {
        anonymized(&ubl().replace("Consulting service", text));
    }
    anonymized(&ubl().replace("69003", "120"));
    anonymized(&ubl().replace("Ateliers Dupont SARL", "Company"));
}

/// A free-form line ID is replaced, or the user is told of the name in it.
#[test]
fn a_party_name_in_a_line_id_never_reaches_the_copy_unmentioned() {
    let ids = [
        "Ateliers Dupont SARL<!--split--> consulting",
        "<cbc:x>Ateliers Dupont SARL</cbc:x> 1",
        "Ateliers<!--a--> Dupont SARL<!--b--> consulting",
        "1 (Ateliers Dupont SARL)",
    ];
    for id in ids {
        let xml = ubl().replace("<cbc:ID>1</cbc:ID>", &format!("<cbc:ID>{id}</cbc:ID>"));
        assert_ne!(xml, ubl(), "fixture changed");
        let (copy, told) = checked(&xml);
        assert!(!copy.contains("Dupont") || !told.is_empty(), "{id}");
    }
}

#[test]
fn an_extension_is_copied_as_it_is_and_told_once() {
    let extension = "<x:Client xmlns:x='urn:custom' x:vat='FR32123456789'>Private<x:More>Ateliers Dupont SARL</x:More></x:Client>";
    for (invoice, end) in [(cii(), "</rsm:CrossIndustryInvoice>"), (ubl(), "</Invoice>")] {
        let (copy, told) = checked(&invoice.replace(end, &format!("{extension}{end}")));
        assert!(copy.contains("Private") && copy.contains("x:vat=\"FR32123456789\""), "{copy}");
        // The known values in it are told too.
        assert_eq!(told.iter().map(|t| t.split(" | ").next().unwrap()).collect::<Vec<_>>().len(), 3, "{told:?}");
        assert_eq!(told.iter().filter(|t| t.starts_with("extension ") && t.contains("x:Client")).count(), 1, "{told:?}");
    }
}

/// As many values as lines, each of them looked for everywhere.
#[test]
fn a_large_invoice_is_looked_through_quickly() {
    let original = ubl();
    let (from, to) = (original.find("<cac:InvoiceLine>").unwrap(), original.find("</cac:InvoiceLine>").unwrap() + "</cac:InvoiceLine>".len());
    let line = |i: usize| {
        original[from..to]
            .replace("<cac:Item>", &format!("<cac:Item><cac:SellersItemIdentification><cbc:ID>ARTICLE-{i:06}</cbc:ID></cac:SellersItemIdentification>"))
    };
    let xml = format!("{}{}{}", &original[..from], (0..8000).map(line).collect::<String>(), &original[to..]);
    assert!(xml.contains("ARTICLE-007999"));
    let before = std::time::Instant::now();
    anonymized(&xml);
    assert!(before.elapsed().as_secs() < 30, "{:?}", before.elapsed());
}

#[test]
fn refuses_a_copy_that_its_line_breaks_would_make_enormous() {
    // Java takes no longer names, and no more attributes. Each line starts below the first attribute.
    let attributes: String = (0..200).map(|i| format!(" a{i}='1'")).collect();
    let element = format!("<{}{attributes}/>", "n".repeat(1000)).repeat(100);
    let extension =
        format!("<ext:UBLExtensions xmlns:ext='urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2'>{element}</ext:UBLExtensions>");
    let original = ubl();
    let at = original.find("<cbc:").unwrap();
    let error = anonymize_xml(format!("{}{extension}{}", &original[..at], &original[at..]).as_bytes()).unwrap_err().to_string();
    assert!(error.contains("10 MiB"), "{error}");
}

/// A long namespace is there once, however many elements are in it, and a long name is not told whole.
#[test]
fn an_extension_with_very_long_names_takes_no_more_room_than_it_has() {
    let long = "u".repeat(1000);
    let extension = format!(
        "<ext:UBLExtensions xmlns:ext='urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2' xmlns:n='{long}'>{}<{long}/></ext:UBLExtensions>",
        "<n:a/>".repeat(10_000)
    );
    let original = ubl();
    let at = original.find("<cbc:").unwrap();
    let Anonymized { review, .. } = anonymize_xml(format!("{}{extension}{}", &original[..at], &original[at..]).as_bytes()).unwrap();
    assert_eq!((review.kept.len(), review.extensions.len()), (0, 1), "{review:?}");
    let extension = format!("<{long} xmlns='urn:custom'/>");
    let Anonymized { review, .. } = anonymize_xml(format!("{}{extension}{}", &original[..at], &original[at..]).as_bytes()).unwrap();
    assert!(review.extensions[0].element.len() < 200);
}

#[test]
fn anonymizes_an_anonymized_invoice_again_and_allows_an_invoice_number_reused_as_a_line_id() {
    let twice = anonymized(&anonymized(&ubl()));
    assert!(is_ubl(twice.as_bytes()));
    // The line ID equals the invoice number; the rules keep line IDs, the invoice number is replaced.
    let reused = ubl().replace("<cbc:ID>1</cbc:ID>", "<cbc:ID>INV-2026-0042</cbc:ID>");
    assert_ne!(reused.find("INV-2026-0042"), reused.rfind("INV-2026-0042"), "fixture changed");
    assert!(!anonymized(&reused).contains("Ateliers Dupont SARL"));
}

#[test]
fn anonymized_invoice_stays_valid_where_the_original_was() {
    let original = ubl();
    let before = validate_xml(original.as_bytes(), "invoice.xml", ValidationProfile::Default, "");
    let after = validate_xml(anonymized(&original).as_bytes(), "invoice.xml", ValidationProfile::Default, "");
    assert!(after.issues().iter().all(|i| !i.fatal()), "{}", after.summary());
    assert_eq!(before.summary(), after.summary());
}

#[test]
fn refuses_xml_that_is_not_an_invoice() {
    let error = anonymize_xml(b"<order xmlns=\"urn:example\"><id>1</id></order>").unwrap_err().to_string();
    assert!(error.starts_with("Anonymize needs a CII invoice"), "{error}");
}

#[test]
fn refuses_a_doctype_before_any_transformation() {
    let with_doctype = cii()
        .replace("<?xml version=\"1.0\" encoding=\"UTF-8\"?>", "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE x [<!ENTITY e SYSTEM \"file:///c:/x\">]>");
    assert!(anonymize_xml(with_doctype.as_bytes()).is_err());
}
