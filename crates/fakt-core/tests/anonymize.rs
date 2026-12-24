//! Ported from `InvoiceAnonymizationTest` of the Java core. The tests of the anonymized Factur-X
//! PDF are in the Factur-X tests.

use fakt_core::anonymize::anonymize_xml;
use fakt_core::{validate_xml, ValidationProfile};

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

fn anonymized(xml: &str) -> String {
    String::from_utf8(anonymize_xml(xml.as_bytes()).unwrap()).unwrap()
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

#[test]
fn refuses_a_copy_without_disclosing_a_party_name_that_survives_as_an_item_name() {
    let seller = "Ateliers Dupont SARL";
    for invoice in [cii(), ubl()] {
        let xml = invoice.replace("Consulting service", seller);
        let error = anonymize_xml(xml.as_bytes()).unwrap_err().to_string();
        assert!(error.contains("no copy was made"), "{error}");
        assert!(!error.contains(seller));
    }
}

#[test]
fn refuses_a_copy_with_a_party_name_that_a_comment_kept_apart_from_the_text_beside_it() {
    for invoice in [cii(), ubl()] {
        for text in ["Ateliers Dupont SARL<!--split--> consulting", "Consulting for <?split?>Ateliers Dupont SARL", "Ateliers <!--split-->Dupont SARL"] {
            let error = anonymize_xml(invoice.replace("Consulting service", text).as_bytes()).unwrap_err().to_string();
            assert!(error.contains("no copy was made"), "{error}");
        }
    }
}

/// A free-form line ID is replaced, or no copy is made: the name never comes through.
#[test]
fn a_party_name_in_a_line_id_never_reaches_the_copy() {
    let ids = ["Ateliers Dupont SARL<!--split--> consulting", "<cbc:x>Ateliers Dupont SARL</cbc:x> 1", "Ateliers<!--a--> Dupont SARL<!--b--> consulting", "1 (Ateliers Dupont SARL)"];
    for id in ids {
        let xml = ubl().replace("<cbc:ID>1</cbc:ID>", &format!("<cbc:ID>{id}</cbc:ID>"));
        assert_ne!(xml, ubl(), "fixture changed");
        match anonymize_xml(xml.as_bytes()) {
            Ok(copy) => assert!(!String::from_utf8(copy).unwrap().contains("Dupont"), "{id}"),
            Err(error) => assert!(error.to_string().contains("no copy was made"), "{error}"),
        }
    }
}

#[test]
fn refuses_a_copy_that_its_line_breaks_would_make_enormous() {
    let attributes: String = (0..10_000).map(|i| format!(" a{i}='1'")).collect();
    let extension = format!("<ext:UBLExtensions xmlns:ext='urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2'><{name}{attributes}/></ext:UBLExtensions>", name = "n".repeat(2 << 20));
    let original = ubl();
    let at = original.find("<cbc:").unwrap();
    let error = anonymize_xml(format!("{}{extension}{}", &original[..at], &original[at..]).as_bytes()).unwrap_err().to_string();
    assert!(error.contains("10 MiB"), "{error}");
}

/// A namespace of 2 MiB is there once, however many elements are in it: the copy is written within
/// its limit and then refused for the extension, without running out of memory.
#[test]
fn refuses_an_extension_with_many_elements_in_a_very_long_namespace() {
    let extension = format!("<ext:UBLExtensions xmlns:ext='urn:oasis:names:specification:ubl:schema:xsd:CommonExtensionComponents-2' xmlns:n='{}'>{}</ext:UBLExtensions>", "u".repeat(2 << 20), "<n:a/>".repeat(10_000));
    let original = ubl();
    let at = original.find("<cbc:").unwrap();
    let error = anonymize_xml(format!("{}{extension}{}", &original[..at], &original[at..]).as_bytes()).unwrap_err().to_string();
    assert!(error.contains("unsupported XML extension"), "{error}");
}

#[test]
fn anonymizes_an_anonymized_invoice_again_and_allows_an_invoice_number_reused_as_a_line_id() {
    let once = anonymize_xml(ubl().as_bytes()).unwrap();
    let twice = anonymize_xml(&once).unwrap();
    assert!(is_ubl(&twice));
    // The line ID equals the invoice number; the rules keep line IDs, the invoice number is replaced.
    let reused = ubl().replace("<cbc:ID>1</cbc:ID>", "<cbc:ID>INV-2026-0042</cbc:ID>");
    assert_ne!(reused.find("INV-2026-0042"), reused.rfind("INV-2026-0042"), "fixture changed");
    assert!(!anonymized(&reused).contains("Ateliers Dupont SARL"));
}

#[test]
fn anonymized_invoice_stays_valid_where_the_original_was() {
    let original = ubl();
    let before = validate_xml(original.as_bytes(), "invoice.xml", ValidationProfile::Default, "");
    let after = validate_xml(&anonymize_xml(original.as_bytes()).unwrap(), "invoice.xml", ValidationProfile::Default, "");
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
    let with_doctype = cii().replace(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><!DOCTYPE x [<!ENTITY e SYSTEM \"file:///c:/x\">]>",
    );
    assert!(anonymize_xml(with_doctype.as_bytes()).is_err());
}
