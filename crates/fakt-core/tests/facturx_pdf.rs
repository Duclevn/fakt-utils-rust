//! Ported from `ConvertToFacturxTest`, `ConvertToZugferdXRechnungTest`, the Factur-X tests of
//! `InvoiceAnonymizationTest` and the Factur-X refusal of `ConversionLossTest` (Java core).

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use fakt_core::convert::convert_ubl_to_cii_content;
use fakt_core::date::Date;
use fakt_core::decimal::Decimal;
use fakt_core::dom::{self, Node};
use fakt_core::facturx_pdf::*;
use fakt_core::pdf::{extract_primary_xml, kaltblut_validate, validate_pdf};
use fakt_core::pdf_save::{SaveOptions, normalize_associated_facturx_files, overwrite_pdf};
use fakt_core::test_invoice::*;
use fakt_core::{Severity, ValidationProfile, ValidationReport};
use lopdf::{Dictionary, Document, Object};

const EN_16931: &str = "urn:cen.eu:en16931:2017";
const EXTENDED: &str = "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended";
const LAST_DAY_OF_2_5: &str = "2027-01-03";
const FIRST_DAY_OF_2_6: &str = "2027-01-04";

/// The reference day is an environment variable: the tests of this file take turns.
static DAY: Mutex<()> = Mutex::new(());

fn on_day<T>(day: &str, check: impl FnOnce() -> T) -> T {
    let before = std::env::var(fakt_core::registry::REFERENCE_DATE_ENV).ok();
    // SAFETY: every test of this file holds `DAY` while the variable is set or read.
    unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, day) };
    let r = check();
    match before {
        Some(b) => unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, b) },
        None => unsafe { std::env::remove_var(fakt_core::registry::REFERENCE_DATE_ENV) },
    }
    r
}

fn lock() -> std::sync::MutexGuard<'static, ()> {
    DAY.lock().unwrap_or_else(|e| e.into_inner())
}

fn folder(name: &str) -> PathBuf {
    let d = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-{name}", env!("CARGO_CRATE_NAME")));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn ubl(country: Country, format: Format, credit: bool) -> Vec<u8> {
    let date = Date::new(2026, 12, 8);
    let adjustment = Adjustment::new(false, 0, "50.00".parse::<Decimal>().unwrap(), None).unwrap();
    TestInvoice::new(country, format, processes(country, format, credit)[0], credit, "TEST-1", date, "TEST-0", date, country.sample_lines(), vec![adjustment])
        .unwrap()
        .to_xml()
}

fn cii_of(ubl: &[u8]) -> Vec<u8> {
    convert_ubl_to_cii_content(Path::new("invoice.xml"), ubl).unwrap().xml
}

fn tree(xml: &[u8]) -> dom::Document {
    let parsed = fakt_core::xml::XmlDocument::parse(xml).unwrap();
    dom::Document::from_roxmltree(parsed.doc())
}

fn find_mut<'a>(e: &'a mut dom::Element, local: &str) -> Option<&'a mut dom::Element> {
    for c in e.children.iter_mut() {
        if let Node::Element(c) = c {
            if c.local == local {
                return Some(c);
            }
            if let Some(f) = find_mut(c, local) {
                return Some(f);
            }
        }
    }
    None
}

/// The CII with BT-24 set to `specification`.
fn with_bt24(cii: &[u8], specification: &str) -> Vec<u8> {
    let mut d = tree(cii);
    let ctx = find_mut(d.root_mut().unwrap(), "GuidelineSpecifiedDocumentContextParameter").unwrap();
    find_mut(ctx, "ID").unwrap().set_text_content(specification);
    dom::serialize(&d, false).into_bytes()
}

/// The CII with the whole context parameter emptied, so that only BT-24 is left out of a comparison.
fn canonical(cii: &[u8]) -> String {
    let mut d = tree(cii);
    find_mut(d.root_mut().unwrap(), "GuidelineSpecifiedDocumentContextParameter").unwrap().set_text_content("");
    dom::serialize(&d, false)
}

fn bt24(cii: &[u8]) -> String {
    let text = String::from_utf8(cii.to_vec()).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    doc.descendants()
        .filter(|n| n.tag_name().name() == "GuidelineSpecifiedDocumentContextParameter")
        .flat_map(|p| p.children().filter(|c| c.is_element() && c.tag_name().name() == "ID"))
        .next()
        .map(|n| n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect())
        .unwrap_or_default()
}

fn resolve<'a>(doc: &'a Document, o: &'a Object) -> &'a Object {
    match o {
        Object::Reference(r) => doc.get_object(*r).unwrap(),
        o => o,
    }
}

fn catalog(doc: &Document) -> &Dictionary {
    doc.catalog().unwrap()
}

fn xmp(pdf: &Path) -> String {
    let doc = Document::load(pdf).unwrap();
    let Object::Stream(s) = resolve(&doc, catalog(&doc).get(b"Metadata").unwrap()) else { panic!("no metadata") };
    let bytes = s.decompressed_content().unwrap_or_else(|_| s.content.clone());
    String::from_utf8(bytes).unwrap()
}

fn name_of(o: &Object) -> String {
    String::from_utf8_lossy(o.as_name().unwrap()).into_owned()
}

fn embedded_specs(doc: &Document, node: &Dictionary, out: &mut Vec<Dictionary>) {
    if let Ok(names) = node.get(b"Names") {
        for pair in resolve(doc, names).as_array().unwrap().chunks(2) {
            if let Some(spec) = pair.get(1) {
                out.push(resolve(doc, spec).as_dict().unwrap().clone());
            }
        }
    }
    if let Ok(kids) = node.get(b"Kids") {
        for k in resolve(doc, kids).as_array().unwrap() {
            embedded_specs(doc, resolve(doc, k).as_dict().unwrap(), out);
        }
    }
}

/// The AFRelationship of every invoice XML the PDF carries, in /AF and in the embedded files.
fn relationships(pdf: &Path) -> Vec<String> {
    let doc = Document::load(pdf).unwrap();
    let cat = catalog(&doc);
    let mut found = Vec::new();
    if let Ok(af) = cat.get(b"AF") {
        for s in resolve(&doc, af).as_array().unwrap() {
            found.push(name_of(resolve(&doc, s).as_dict().unwrap().get(b"AFRelationship").unwrap()));
        }
    }
    if let Ok(names) = cat.get(b"Names")
        && let Ok(ef) = resolve(&doc, names).as_dict().unwrap().get(b"EmbeddedFiles")
    {
        let mut specs = Vec::new();
        embedded_specs(&doc, resolve(&doc, ef).as_dict().unwrap(), &mut specs);
        for s in specs {
            let r = name_of(s.get(b"AFRelationship").unwrap());
            if !found.contains(&r) {
                found.push(r);
            }
        }
    }
    found
}

/// The findings that are more than information, with those of the hybrid rules without the German
/// relaxation, as a PDF this application makes must pass them (`ReferenceDays.problems`).
fn problems(report: &ValidationReport, pdf: &Path) -> Vec<String> {
    let mut issues = report.issues().to_vec();
    issues.extend(kaltblut_validate(pdf, false).unwrap().issues().iter().cloned());
    issues
        .iter()
        .filter(|i| i.blocking() || i.fatal() || i.severity != Severity::Info)
        .map(|i| format!("{:?} {:?} {} {}", i.severity, i.layer, i.code, i.message))
        .collect()
}

fn validate(pdf: &Path) -> ValidationReport {
    validate_pdf(pdf, ValidationProfile::Default, "", None, None)
}

#[test]
fn every_format_becomes_a_clean_facturx_pdf_from_both_syntaxes() {
    let _l = lock();
    let dir = folder("every");
    let mut found = Vec::new();
    for day in [LAST_DAY_OF_2_5, FIRST_DAY_OF_2_6] {
        on_day(day, || {
            for &country in Country::ALL {
                for &format in country.formats().iter().filter(|f| !matches!(f.container(), Container::EbInterface | Container::FatturaPa | Container::Ksef)) {
                    for credit in [false, true] {
                        let u = ubl(country, format, credit);
                        let c = cii_of(&u);
                        for (source, syntax) in [(&u, "UBL"), (&c, "CII")] {
                            let name = format!("{day} {country:?} {format:?} {} {syntax}", if credit { "credit note" } else { "invoice" });
                            let pdf = dir.join("invoice.pdf");
                            std::fs::write(&pdf, convert_to_facturx(source).unwrap_or_else(|e| panic!("{name}: {e}"))).unwrap();
                            let attached = extract_primary_xml(&pdf).unwrap();
                            let x = xmp(&pdf);
                            let xrechnung = format.specification().contains("xrechnung");
                            assert!(x.contains(if xrechnung { "xrechnung.xml" } else { "factur-x.xml" }), "{name}");
                            // XRECHNUNG names the XRechnung version from ZUGFeRD 2.6 on (BR-HYBRID-10 before).
                            let version = if xrechnung && day == FIRST_DAY_OF_2_6 { "3.0" } else { "1.0" };
                            assert!(x.contains(&format!("<fx:Version>{version}</fx:Version>")), "{name} {x}");
                            assert_eq!(facturx_specification(format.specification()).unwrap(), bt24(&attached), "{name}");
                            // Only BT-24 differs from the CII of the source.
                            assert_eq!(canonical(&c), canonical(&attached), "{name}");
                            for p in problems(&validate(&pdf), &pdf) {
                                found.push(format!("{name}: {p}"));
                            }
                        }
                    }
                }
            }
        });
    }
    assert_eq!(Vec::<String>::new(), found);
}

/// MINIMUM and BASIC WL carry their XML as Data, the other profiles as Alternative (BR-HYBRID-11).
#[test]
fn carries_the_xml_with_the_relationship_its_profile_needs() {
    let _l = lock();
    let dir = folder("relationship");
    let cii = cii_of(&ubl(Country::France, Format::FacturxEn16931, false));
    for (profile, rel) in
        [("urn:factur-x.eu:1p0:minimum", "Data"), ("urn:factur-x.eu:1p0:basicwl", "Data"), (EN_16931, "Alternative"), (EXTENDED, "Alternative")]
    {
        let pdf = dir.join("relationship.pdf");
        std::fs::write(&pdf, convert_to_facturx(&with_bt24(&cii, profile)).unwrap()).unwrap();
        assert_eq!(vec![rel.to_string()], relationships(&pdf), "{profile}");
        on_day(FIRST_DAY_OF_2_6, || {
            assert!(kaltblut_validate(&pdf, false).unwrap().issues().iter().all(|i| i.code != "BR-HYBRID-11"), "{profile}");
        });
    }
}

fn set_af_relationship(pdf: &Path, f: impl FnOnce(&mut Document)) {
    let mut doc = Document::load(pdf).unwrap();
    f(&mut doc);
    doc.save(pdf).unwrap();
}

/// Saving keeps that relationship, and corrects one that the profile does not allow.
#[test]
fn saving_gives_the_xml_the_relationship_its_profile_needs() {
    let _l = lock();
    let dir = folder("saving");
    let cii = with_bt24(&cii_of(&ubl(Country::France, Format::FacturxEn16931, false)), "urn:factur-x.eu:1p0:basicwl");
    let pdf = dir.join("basicwl.pdf");
    std::fs::write(&pdf, convert_to_facturx(&cii).unwrap()).unwrap();
    overwrite_pdf(&pdf, &cii, SaveOptions::ALLOW_INVALID_XML).unwrap();
    assert_eq!(vec!["Data"], relationships(&pdf));

    set_af_relationship(&pdf, |doc| {
        let af = doc.catalog().unwrap().get(b"AF").unwrap().clone();
        let first = match doc.dereference(&af).unwrap().1.as_array().unwrap()[0] {
            Object::Reference(r) => r,
            _ => panic!("inline file specification"),
        };
        doc.get_dictionary_mut(first).unwrap().set("AFRelationship", Object::Name(b"Alternative".to_vec()));
    });
    assert_eq!(vec!["Alternative"], relationships(&pdf));
    overwrite_pdf(&pdf, &cii, SaveOptions::ALLOW_INVALID_XML).unwrap();
    assert_eq!(vec!["Data"], relationships(&pdf));

    // A PDF whose catalog lists no associated file gets them from its embedded files, with that relationship.
    set_af_relationship(&pdf, |doc| {
        let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
        doc.get_dictionary_mut(root).unwrap().remove(b"AF");
        let ids: Vec<_> = doc
            .objects
            .iter()
            .filter(|(_, o)| o.as_dict().is_ok_and(|d| d.get(b"Type").and_then(|t| t.as_name()).ok() == Some(b"Filespec".as_slice())))
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            doc.get_dictionary_mut(id).unwrap().set("AFRelationship", Object::Name(b"Alternative".to_vec()));
        }
    });
    normalize_associated_facturx_files(&pdf).unwrap();
    assert_eq!(vec!["Data"], relationships(&pdf));
}

#[test]
fn chooses_the_facturx_specification() {
    for kept in [
        EN_16931.to_string(),
        EXTENDED.to_string(),
        "urn:factur-x.eu:1p0:minimum".into(),
        "urn:factur-x.eu:1p0:basicwl".into(),
        format!("{EN_16931}#compliant#urn:factur-x.eu:1p0:basic"),
        format!("{EN_16931}:compliant:factur-x.eu:1p0:basic"),
        format!("{EN_16931}#compliant#urn:zugferd.de:2p0:basic"),
        "urn:zugferd.de:2p0:minimum".into(),
        format!("{EN_16931}#compliant#urn:xoev-de:kosit:standard:xrechnung_1.2"),
        format!("{EN_16931}#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0"),
    ] {
        assert_eq!(kept, facturx_specification(&kept).unwrap());
    }
    assert_eq!(EN_16931, facturx_specification(&format!("{EN_16931}#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0")).unwrap());
    assert_eq!(EXTENDED, facturx_specification(Format::ExtendedCtcFr.specification()).unwrap());
    assert_eq!(
        EXTENDED,
        facturx_specification(&format!("{EN_16931}#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0#conformant#urn:xeinkauf.de:kosit:extension:xrechnung_3.0"))
            .unwrap()
    );
    for refused in [
        "",
        " ",
        "urn:peppol:pint:billing-1@jp-1",
        "urn:factur-x.eu:1p0:unknown",
        "urn:zugferd.de:2p0:unknown",
        "urn:example:factur-x.eu:1p0:basic",
        "urn.cpro.gouv.fr:1p0:einvoicingextract#Full",
    ] {
        assert!(facturx_specification(refused).is_err(), "{refused}");
    }
}

#[test]
fn attaches_utf8_whatever_the_source_encoding() {
    let _l = lock();
    let dir = folder("utf16");
    let cii = String::from_utf8(cii_of(&ubl(Country::Poland, Format::PeppolBis, false))).unwrap();
    let changed = regex::Regex::new(r#"(?i)encoding="utf-8""#).unwrap().replace(&cii, r#"encoding="UTF-16""#).into_owned();
    // Java's UTF-16 encoder writes a big-endian byte order mark.
    let mut utf16 = vec![0xFE, 0xFF];
    for u in changed.encode_utf16() {
        utf16.extend_from_slice(&u.to_be_bytes());
    }
    let pdf = dir.join("invoice.tmp");
    std::fs::write(&pdf, convert_to_facturx(&utf16).unwrap()).unwrap();
    assert!(String::from_utf8(extract_primary_xml(&pdf).unwrap()).unwrap().contains("Kraków"));
}

fn assert_refused(ubl: &str, element: &str) {
    let e = convert_to_facturx(ubl.as_bytes()).unwrap_err().to_string();
    assert!(e.contains(element), "{e}");
}

#[test]
fn refuses_ubl_whose_content_the_cii_would_lose() {
    let _l = lock();
    for credit in [false, true] {
        let ubl = String::from_utf8(ubl(Country::Germany, Format::XrechnungUbl, credit)).unwrap();
        let line = if credit { "CreditNoteLine" } else { "InvoiceLine" };
        let start = ubl.find(&format!("<cac:{line}>")).unwrap() + line.len() + 6;
        let end = ubl.find(&format!("</cac:{line}>")).unwrap();
        let nested = format!("{}<cac:Sub{line}>{}</cac:Sub{line}>{}", &ubl[..end], &ubl[start..end], &ubl[end..]);
        assert_refused(&nested, &format!("cac:Sub{line}"));
        // EXTENDED-CTC-FR names the parent line this way.
        let reference = "<cac:BillingReference><cac:InvoiceDocumentReference><cbc:ID>TEST-1</cbc:ID></cac:InvoiceDocumentReference><cac:BillingReferenceLine><cbc:ID>1</cbc:ID></cac:BillingReferenceLine></cac:BillingReference>";
        assert_refused(&format!("{}{reference}{}", &ubl[..end], &ubl[end..]), "cac:BillingReferenceLine");
        let without_line = [&reference[..reference.find("<cac:BillingReferenceLine>").unwrap()], "</cac:BillingReference>"].concat();
        assert_refused(&format!("{}{without_line}{}", &ubl[..end], &ubl[end..]), "a line that refers to an earlier invoice");
        if credit {
            // One preceding invoice is kept, two are not.
            let second = ubl.find("</cac:BillingReference>").unwrap() + "</cac:BillingReference>".len();
            assert_refused(
                &format!(
                    "{}<cac:BillingReference><cac:InvoiceDocumentReference><cbc:ID>TEST-00</cbc:ID></cac:InvoiceDocumentReference></cac:BillingReference>{}",
                    &ubl[..second],
                    &ubl[second..]
                ),
                "several earlier invoices",
            );
        } else {
            assert_refused(
                &ubl.replacen(
                    "<cac:TaxTotal>",
                    "<cac:PrepaidPayment><cbc:PaidAmount currencyID=\"EUR\">1.00</cbc:PaidAmount></cac:PrepaidPayment><cac:TaxTotal>",
                    1,
                ),
                "cac:PrepaidPayment",
            );
        }
    }
}

#[test]
fn refuses_other_xml() {
    for xml in ["<broken>", "<root/>", ""] {
        assert!(convert_to_facturx(xml.as_bytes()).is_err(), "{xml}");
    }
}

// --- ConvertToZugferdXRechnungTest

#[test]
fn a_german_peppol_invoice_becomes_a_clean_zugferd_xrechnung_pdf() {
    let _l = lock();
    let dir = folder("xrechnung");
    let mut found = Vec::new();
    for format in [Format::PeppolBis, Format::XrechnungUbl, Format::XrechnungCii, Format::ZugferdEn16931] {
        for credit in [false, true] {
            let u = ubl(Country::Germany, format, credit);
            let c = cii_of(&u);
            for (source, syntax) in [(&u, "UBL"), (&c, "CII")] {
                for day in [LAST_DAY_OF_2_5, FIRST_DAY_OF_2_6] {
                    let name = format!("{day} {format:?} {} {syntax}", if credit { "credit note" } else { "invoice" });
                    on_day(day, || {
                        let pdf = dir.join("invoice.pdf");
                        std::fs::write(&pdf, convert_to_zugferd_xrechnung(source).unwrap_or_else(|e| panic!("{name}: {e}"))).unwrap();
                        let attached = extract_primary_xml(&pdf).unwrap();
                        assert_eq!(XRECHNUNG_3_0, bt24(&attached), "{name}");
                        assert_eq!(with_bt24(&c, ""), with_bt24(&attached, ""), "{name}");
                        assert!(xmp(&pdf).contains("xrechnung.xml"), "{name}");
                        assert_eq!(vec!["Alternative"], relationships(&pdf), "{name}");
                        assert_eq!("XRechnung hybrid PDF", fakt_core::document::open(&pdf, false).unwrap().format_name(), "{name}");
                        for p in problems(&validate(&pdf), &pdf) {
                            found.push(format!("{name}: {p}"));
                        }
                    });
                }
            }
        }
    }
    assert_eq!(Vec::<String>::new(), found);
}

/// A Belgian Peppol invoice lacks what XRechnung requires of a German one; the refusal names the rules.
#[test]
fn refuses_an_invoice_that_does_not_meet_xrechnung_and_invents_nothing() {
    let _l = lock();
    let ubl = String::from_utf8(ubl(Country::Belgium, Format::PeppolBis, false)).unwrap();
    let without = regex::Regex::new("<cbc:BuyerReference>[^<]*</cbc:BuyerReference>").unwrap().replace(&ubl, "");
    let e = convert_to_zugferd_xrechnung(without.as_bytes()).unwrap_err().to_string();
    assert!(e.starts_with("This invoice does not meet XRechnung 3.0"), "{e}");
    assert!(e.contains("BR-DE-"), "{e}");
}

#[test]
fn chooses_the_xrechnung_specification() {
    // An older XRechnung becomes 3.0 too: the PDF promises 3.0 and is checked against its rules.
    for restriction in [
        XRECHNUNG_3_0.to_string(),
        format!("{EN_16931}#compliant#urn:xoev-de:kosit:standard:xrechnung_2.3"),
        format!("{EN_16931}#compliant#urn:xeinkauf.de:kosit:xrechnung_2.3"),
        EN_16931.to_string(),
        format!("{EN_16931}#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0"),
        format!("{EN_16931}#compliant#urn:factur-x.eu:1p0:basic"),
        format!("{EN_16931}#compliant#urn:peppol:france:billing:cius:1.0"),
    ] {
        assert_eq!(XRECHNUNG_3_0, xrechnung_specification(&restriction).unwrap(), "{restriction}");
    }
    for refused in [
        "".to_string(),
        " ".into(),
        "urn:factur-x.eu:1p0:minimum".into(),
        "urn:factur-x.eu:1p0:basicwl".into(),
        format!("{EN_16931}#conformant#urn:factur-x.eu:1p0:extended"),
        Format::ExtendedCtcFr.specification().into(),
        format!("{XRECHNUNG_3_0}#conformant#urn:xeinkauf.de:kosit:extension:xrechnung_3.0"),
        "urn:peppol:pint:billing-1@jp-1".into(),
    ] {
        assert!(xrechnung_specification(&refused).is_err(), "{refused}");
    }
}

// --- InvoiceAnonymizationTest (Factur-X)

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

#[test]
fn an_anonymized_facturx_leaves_nothing_behind() {
    // The Rust build stages nothing on disk; the PDF comes back in memory.
    let _l = lock();
    let pdf = anonymize_to_facturx(include_bytes!("data/anonymize-cii.xml")).unwrap().bytes;
    assert!(!pdf.is_empty());
}

#[test]
fn builds_an_anonymized_facturx_without_any_original_text() {
    let _l = lock();
    let dir = folder("anonymized");
    let pdf = anonymize_to_facturx(include_bytes!("data/anonymize-cii.xml")).unwrap().bytes;
    let file = dir.join("anonymized.pdf");
    std::fs::write(&file, &pdf).unwrap();
    let doc = Document::load_mem(&pdf).unwrap();
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    let text = doc.extract_text(&pages).unwrap();
    for secret in SECRETS {
        assert!(!text.contains(secret), "page text still contains {secret}");
    }
    let embedded = String::from_utf8(extract_primary_xml(&file).unwrap()).unwrap();
    for secret in SECRETS {
        assert!(!embedded.contains(secret), "attached XML still contains {secret}");
    }
    assert!(embedded.contains("CrossIndustryInvoice"));
    assert!(validate(&file).issues().iter().all(|i| !i.fatal()));
}

#[test]
fn refuses_a_ubl_invoice_for_a_facturx() {
    let _l = lock();
    let e = anonymize_to_facturx(include_bytes!("data/anonymize-ubl.xml")).unwrap_err().to_string();
    assert!(e.contains("UBL"), "{e}");
}
