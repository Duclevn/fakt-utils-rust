//! The visualization tests of the Java app's `FacturxServiceTest`.

use fakt_core::test_invoice::{Country, Process, TestInvoice};
use fakt_core::visualize::{self, Locale, visualize_xml_into_pdf};
use lopdf::{Document, Object};

mod common;
use common::valid_invoice_xml;

/// The text of all pages, in drawing order; lines are joined with spaces.
fn text_of(pdf: &[u8]) -> String {
    let doc = Document::load_mem(pdf).expect("PDF loads");
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    doc.extract_text(&pages).expect("text")
}

/// The URI targets of the link annotations.
fn link_targets(pdf: &[u8]) -> Vec<String> {
    let doc = Document::load_mem(pdf).expect("PDF loads");
    let mut out = Vec::new();
    for (_, id) in doc.get_pages() {
        let page = doc.get_dictionary(id).unwrap();
        let Ok(annots) = page.get(b"Annots") else { continue };
        let annots = match annots {
            Object::Reference(r) => doc.get_object(*r).unwrap().as_array().unwrap().clone(),
            o => o.as_array().unwrap().clone(),
        };
        for a in annots {
            let d = match &a {
                Object::Reference(r) => doc.get_dictionary(*r).unwrap(),
                o => o.as_dict().unwrap(),
            };
            if d.get(b"Subtype").and_then(|s| s.as_name()).ok() != Some(b"Link".as_slice()) {
                continue;
            }
            let action = match d.get(b"A") {
                Ok(Object::Reference(r)) => doc.get_dictionary(*r).unwrap(),
                Ok(o) => o.as_dict().unwrap(),
                Err(_) => continue,
            };
            if let Ok(Object::String(s, _)) = action.get(b"URI") {
                out.push(String::from_utf8_lossy(s).into_owned());
            }
        }
    }
    out
}

#[test]
fn visualizes_xml_into_pdf() {
    let xml = valid_invoice_xml("INV-PDF").replace(">Seller<", ">Sample\tSeller<");
    let pdf = visualize_xml_into_pdf(xml.as_bytes()).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
    let text = text_of(&pdf);
    assert!(text.contains("22 Jun 2026"), "{text}");
    assert!(text.contains("Sample Seller"), "{text}");
}

/// XML and conversion keep every digit; a number left out of the picture would show another invoice.
#[test]
fn draws_amounts_of_any_length() {
    let precise = include_str!("../../../tools/feature-parity/precise-cii.xml");
    let zeros = "0".repeat(40);
    let long = precise
        .replace(">308.08</ram:DuePayableAmount>", ">123456789012345678901234567890123456789012.34</ram:DuePayableAmount>")
        .replace(">520.2</ram:ChargeAmount>", &format!(">{zeros}520.2{zeros}</ram:ChargeAmount>"));
    // An amount wider than its column is broken where the line is full.
    let packed = |xml: &str| text_of(&visualize_xml_into_pdf(xml.as_bytes()).unwrap()).split_whitespace().collect::<String>();
    let (shown, shown_long) = (packed(precise), packed(&long));
    assert!(shown.contains("99,999,999,999,999,999,999.1234567890123456789"), "{shown}");
    assert!(shown.contains("308.08"), "{shown}");
    assert!(shown_long.contains("123,456,789,012,345,678,901,234,567,890,123,456,789,012.34"), "{shown_long}");
    assert_eq!(shown.matches("520.20").count(), shown_long.matches("520.20").count());
    assert!(shown.contains("520.20"), "{shown}");
}

#[test]
fn visualizes_supporting_document_references_even_when_the_link_scheme_is_blocked() {
    let xml = include_str!("data/complete-ubl-invoice.xml").replace("http://uri-2.example", "ftp://uri-2.example");
    let pdf = visualize_xml_into_pdf(xml.as_bytes()).unwrap();
    let text = text_of(&pdf);
    assert!(text.contains("ftp://uri-2.example"), "{text}");
    let targets = link_targets(&pdf);
    assert!(targets.contains(&"http://uri-1.example".to_string()), "{targets:?}");
    assert!(!targets.contains(&"ftp://uri-2.example".to_string()), "{targets:?}");
}

#[test]
fn reports_xml_the_visualizer_cannot_render_with_a_stable_message() {
    let e = visualize_xml_into_pdf(b"<root/>").unwrap_err();
    assert_eq!(
        e.to_string(),
        "Could not visualize XML into PDF: the visualizer produced no output for this XML. \
         It may not be a CII or UBL invoice that it supports."
    );
}

#[test]
fn visualizes_utf16_xml_according_to_its_declared_encoding() {
    let s = valid_invoice_xml("INV-UTF16-VISUALIZE").replace("UTF-8", "UTF-16");
    let mut bytes = vec![0xFF, 0xFE];
    for u in s.encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    let pdf = visualize_xml_into_pdf(&bytes).unwrap();
    assert!(pdf.starts_with(b"%PDF"));
}

#[test]
fn refuses_xml_over_the_size_limit() {
    let mut xml = valid_invoice_xml("INV-BIG").into_bytes();
    xml.resize(10 * 1024 * 1024 + 1, b' ');
    let e = visualize_xml_into_pdf(&xml).unwrap_err();
    assert_eq!(e.to_string(), "XML content exceeds the 10 MiB limit.");
}

/// The 2026 edition is drawn as the one before, in both syntaxes; there are no rules for it yet.
#[test]
fn visualizes_the_2026_edition() {
    let cii = include_str!("../../../tools/feature-parity/base.xml").replace("\r\n", "\n");
    let ubl = String::from_utf8(fakt_core::convert::convert_cii_to_ubl_content(std::path::Path::new("base.xml"), cii.as_bytes()).unwrap().xml).unwrap();
    for xml in [ubl, cii] {
        let start = xml.find("urn:cen.eu:en16931:2017").unwrap();
        let end = start + xml[start..].find('<').unwrap();
        let new = format!("{}urn:cen.eu:en16931:2026{}", &xml[..start], &xml[end..]);
        let (old, new) = (visualize_xml_into_pdf(xml.as_bytes()).unwrap(), visualize_xml_into_pdf(new.as_bytes()).unwrap());
        assert!(!text_of(&new).is_empty());
        assert_eq!(text_of(&new).replace("urn:cen.eu:en16931:2026", &xml[start..end]), text_of(&old));
    }
}

/// The PDF names the libraries it is made as.
#[test]
fn names_the_versions_of_the_java_libraries() {
    let pdf = visualize_xml_into_pdf(include_bytes!("../../../tools/feature-parity/base.xml")).unwrap();
    let doc = lopdf::Document::load_mem(&pdf).unwrap();
    let info = doc.get_dictionary(doc.trailer.get(b"Info").unwrap().as_reference().unwrap()).unwrap();
    let upstream = include_str!("../../../port-java-to-rust/UPSTREAM.toml").replace("\r\n", "\n");
    for (library, key) in [("ph-pdf-layout", b"Producer".as_slice()), ("phlox", b"Creator")] {
        let version = upstream.split(&format!("[{library}]\n")).nth(1).unwrap().split("version = \"").nth(1).unwrap().split('"').next().unwrap();
        let text = String::from_utf8_lossy(info.get(key).unwrap().as_str().unwrap());
        assert!(text.contains(&format!("{library} {version} ")), "{text}");
    }
}

#[test]
fn only_pages_that_are_looked_at_name_the_program() {
    let xml = valid_invoice_xml("INV-MARK");
    let named = |pdf: &[u8]| text_of(pdf).matches("Visualized with fakt-utils").count();
    let seen = visualize_xml_into_pdf(xml.as_bytes()).unwrap();
    assert_eq!(named(&seen), Document::load_mem(&seen).unwrap().get_pages().len());
    assert!(text_of(&seen).contains("Page 1 of 1"));

    let sent = visualize::invoice_pages_in(xml.as_bytes(), Locale::EnGb).unwrap();
    assert_eq!(named(&sent), 0);
    assert!(text_of(&sent).contains("Page 1 of 1"));
    assert_eq!(named(&fakt_core::facturx_pdf::convert_to_facturx(xml.as_bytes()).unwrap()), 0);
}

/// The font has one glyph for a space and a no-break space.
fn words_of(pdf: &[u8]) -> String {
    text_of(pdf).replace(['\u{a0}', '\u{202f}'], " ")
}

#[test]
fn the_pages_are_drawn_in_the_language_asked_for() {
    let xml = valid_invoice_xml("INV-LANG");
    // Title, amount due, page number and the footer's note.
    let expected = [
        (Locale::De, ["HANDELSRECHNUNG", "FÄLLIGER BETRAG", "Seite 1 von 1", "Visualisiert mit fakt-utils"]),
        (Locale::Fr, ["FACTURE COMMERCIALE", "MONTANT À PAYER", "Page 1 sur 1", "Visualisé avec fakt-utils"]),
        (Locale::Es, ["FACTURA COMERCIAL", "IMPORTE A PAGAR", "Página 1 de 1", "Visualizado con fakt-utils"]),
        (Locale::Nl, ["HANDELSFACTUUR", "TE BETALEN", "Pagina 1 van 1", "Weergegeven met fakt-utils"]),
    ];
    for (locale, texts) in expected {
        let seen = words_of(&visualize::visualize_in(xml.as_bytes(), locale).unwrap());
        for text in texts {
            assert!(seen.contains(text), "{text} in {seen}");
        }
        for word in ["Issued", "BILL TO", "Description", "Total excl.", "Amount due", "Germany"] {
            assert!(!seen.contains(word) || (word, locale) == ("Description", Locale::Fr), "{word} in {seen}");
        }
        let pdf = fakt_core::facturx_pdf::convert_to_facturx_in(xml.as_bytes(), locale).unwrap();
        let copy = fakt_core::facturx_pdf::anonymize_to_facturx_in(xml.as_bytes(), locale).unwrap();
        for sent in [pdf, copy.bytes] {
            let text = words_of(&sent);
            assert!(text.contains(texts[2]) && !text.contains("fakt-utils"), "{text}");
        }
    }
}

#[test]
fn quantities_have_the_decimal_sign_and_the_unit_of_the_language() {
    let xml = include_bytes!("data/complete-ubl-invoice.xml");
    for (locale, quantity) in [(Locale::EnGb, "7.5 day"), (Locale::De, "7,5 Tag"), (Locale::Fr, "7,5 jour"), (Locale::Es, "7,5 día"), (Locale::Nl, "7,5 dag")]
    {
        let text = words_of(&visualize::visualize_in(xml, locale).unwrap());
        assert!(text.contains(quantity), "{quantity} in {text}");
    }
}

#[test]
fn a_trading_name_that_is_the_name_is_shown_once() {
    let ubl = include_str!("data/complete-ubl-invoice.xml");
    let shown = |xml: &str| text_of(&visualize_xml_into_pdf(xml.as_bytes()).unwrap());
    let same = shown(&ubl.replace("seller-trade", "seller-name").replace("buyer-trade", "buyer-name"));
    for party in ["seller", "buyer"] {
        assert!(shown(ubl).contains(&format!("{party}-trade")));
        let name = format!("{party}-name");
        assert_eq!(same.matches(&name).count(), shown(ubl).matches(&name).count(), "{same}");
    }
}

// ebInterface, FatturaPA and KSeF, as `NationalPagesTest` of the Java core.

const LANGUAGES: [Locale; 5] = [Locale::EnGb, Locale::De, Locale::Fr, Locale::Es, Locale::Nl];

fn national_invoice(country: Country, credit_note: bool) -> String {
    let day = fakt_core::date::Date::new(2026, 12, 20);
    let made = TestInvoice::new(country, country.formats()[0], Process::None, credit_note, "T-1", day, "T-0", day, country.sample_lines(), vec![]);
    String::from_utf8(made.unwrap().to_xml()).unwrap()
}

/// Its pages in that language, without any white space.
fn flat_pages(xml: &str, locale: Locale) -> String {
    text_of(&visualize::visualize_in(xml.as_bytes(), locale).unwrap()).split_whitespace().collect()
}

fn says(xml: &str, locale: Locale, expected: &[&str]) {
    let pages = flat_pages(xml, locale);
    for words in expected {
        assert!(pages.contains(&words.replace(' ', "")), "{words} in {pages}");
    }
}

/// The fixtures hold every field of the schema once: each value must be on the pages, in every language.
#[test]
fn leaves_no_value_of_a_national_invoice_out() {
    let (mut checked, mut missing) = (0, Vec::new());
    for xml in [include_str!("data/ebinterface-complete.xml"), include_str!("data/fatturapa-complete.xml"), include_str!("data/ksef-complete.xml")] {
        let doc = roxmltree::Document::parse(xml).unwrap();
        let mut values = Vec::new();
        for element in doc.descendants().filter(|n| n.is_element()) {
            values.extend(element.attributes().map(|a| (a.name(), a.value())));
            // The page writes the name of a country beside its code in its own language.
            if !element.children().any(|n| n.is_element()) && element.tag_name().name() != "Country" {
                values.push((element.tag_name().name(), element.text().unwrap_or_default().trim()));
            }
        }
        for locale in LANGUAGES {
            let in_english = locale == Locale::EnGb;
            // Amounts are compared in English only, without the separators of thousands.
            let compared = regex::Regex::new(if in_english { r"^(v\d{3}x|\d+\.\d+|\d{4})$" } else { r"^v\d{3}x$" }).unwrap();
            let pages = flat_pages(xml, locale);
            let pages = if in_english { pages.replace(',', "") } else { pages };
            for (name, value) in values.iter().filter(|(_, v)| compared.is_match(v)) {
                checked += 1;
                if !pages.contains(value) {
                    missing.push(format!("{locale:?} {name} {value}"));
                }
            }
        }
    }
    assert!(missing.is_empty(), "{missing:#?}");
    assert!(checked > 3000, "{checked}");
}

#[test]
fn draws_a_national_invoice_in_the_language_of_the_pages() {
    let austria = national_invoice(Country::Austria, false);
    says(&austria, Locale::EnGb, &["INVOICE", "BILL TO", "€ 1,216.95", "Supplier number", "Visualized with"]);
    says(&austria, Locale::De, &["RECHNUNG", "1.216,95 €", "Lieferantennummer", "20.12.2026"]);
    says(&austria, Locale::Fr, &["FACTURE", "N° fournisseur"]);
    says(&austria, Locale::Es, &["FACTURA", "N.º de proveedor"]);
    says(&austria, Locale::Nl, &["FACTUUR", "Leveranciersnummer"]);
    let italy = national_invoice(Country::Italy, false);
    says(&italy, Locale::EnGb, &["INVOICE (TD01)", "€ 1,227.48", "Bank transfer (MP05)", "Fiscal code"]);
    says(&italy, Locale::De, &["RECHNUNG (TD01)", "Überweisung (MP05)", "Steuernummer"]);
    says(&italy, Locale::Fr, &["FACTURE (TD01)", "Virement (MP05)"]);
    says(&italy, Locale::Es, &["FACTURA (TD01)", "Transferencia (MP05)"]);
    says(&italy, Locale::Nl, &["FACTUUR (TD01)", "Overschrijving (MP05)"]);
    let poland = national_invoice(Country::Poland, false);
    says(&poland, Locale::EnGb, &["INVOICE (VAT)", "PLN 1,237.73", "Standard rate (23% or 22%)"]);
    says(&poland, Locale::De, &["RECHNUNG (VAT)", "Regelsatz (23 % oder 22 %)"]);
    says(&poland, Locale::Fr, &["FACTURE (VAT)", "Virement (6)"]);
    says(&poland, Locale::Es, &["FACTURA (VAT)", "Transferencia (6)"]);
    says(&poland, Locale::Nl, &["FACTUUR (VAT)", "Overschrijving (6)"]);
}

#[test]
fn draws_national_credit_notes() {
    says(&national_invoice(Country::Austria, true), Locale::EnGb, &["CREDIT NOTE", "Related document T-0"]);
    says(&national_invoice(Country::Italy, true), Locale::EnGb, &["CREDIT NOTE (TD04)", "Related invoice T-0"]);
    says(&national_invoice(Country::Poland, true), Locale::EnGb, &["CORRECTION INVOICE (KOR)", "Corrected invoice T-0", "-PLN 1,237.73"]);
}

/// The invoices of one FatturaPA file follow each other, each with its own pages and number.
#[test]
fn draws_every_invoice_of_a_file() {
    let (invoice, end) = (national_invoice(Country::Italy, false), "</p:FatturaElettronica>");
    let body = &invoice[invoice.find("<FatturaElettronicaBody>").unwrap()..invoice.find(end).unwrap()];
    let second = body.replace("<Numero>T-1<", "<Numero>T-2<");
    let pages = flat_pages(&invoice.replace(end, &format!("{second}{end}")), Locale::EnGb);
    assert_eq!(pages.matches("Page1of1").count(), 2, "{pages}");
    // The seller and the buyer are stated once for all of them.
    for words in ["T-1·Page1of1", "T-2·Page1of1"] {
        assert!(pages.contains(words), "{words} in {pages}");
    }
    assert!(["TestSellerS.r.l.", "TestBuyerS.r.l."].iter().all(|name| pages.matches(name).count() >= 2), "{pages}");
}

#[test]
fn the_amount_due_of_a_polish_invoice_follows_the_payment() {
    let payment = regex::Regex::new("(?s)<Platnosc>.*</Platnosc>").unwrap();
    let with = |new: &str| payment.replace(&national_invoice(Country::Poland, false), new).into_owned();
    let paid = with("<Platnosc><Zaplacono>1</Zaplacono><DataZaplaty>2026-12-20</DataZaplaty></Platnosc>");
    says(&paid, Locale::EnGb, &["Paid −PLN 1,237.73", "Amount due PLN 0.00"]);
    let partly = with(
        "<Platnosc><ZnacznikZaplatyCzesciowej>1</ZnacznikZaplatyCzesciowej><ZaplataCzesciowa>\
         <KwotaZaplatyCzesciowej>237.73</KwotaZaplatyCzesciowej><DataZaplatyCzesciowej>2026-12-20</DataZaplatyCzesciowej>\
         </ZaplataCzesciowa></Platnosc>",
    );
    says(&partly, Locale::EnGb, &["Paid −PLN 237.73", "Amount due PLN 1,000.00"]);
    assert_eq!(fakt_core::analyze::analyze_xml(partly.as_bytes()).unwrap().summary.due_payable, "1000.00");
}

/// Signatures and values that are no numbers or dates do no harm.
#[test]
fn draws_national_invoices_that_are_not_valid() {
    let number = regex::Regex::new(r">[\d.]+<").unwrap();
    for country in [Country::Austria, Country::Italy, Country::Poland] {
        let invoice = national_invoice(country, false);
        says(&invoice.replace(">2026-12-20<", ">20 foo<"), Locale::EnGb, &["T-1", "20 foo"]);
        says(&number.replace_all(&invoice, "><"), Locale::EnGb, &["T-1"]);
        says(&invoice.replace("Consulting day", "&lt;b> **x** {{BT-1}}"), Locale::EnGb, &["T-1", "<b>"]);
        let end = &invoice[invoice.rfind("</").unwrap()..];
        let signature = r#"<s:Signature xmlns:s="http://www.w3.org/2000/09/xmldsig#"><s:SignatureValue>abcdef</s:SignatureValue></s:Signature>"#;
        assert!(!flat_pages(&invoice.replace(end, &format!("{signature}{end}")), Locale::EnGb).contains("abcdef"));
        let root = invoice.find("?>").unwrap() + 2;
        let open = root + invoice[root..].find('>').unwrap() + 1;
        flat_pages(&format!("{}{end}", &invoice[..open]), Locale::EnGb);
    }
}

/// Versions without a rule set here are not understood well enough to draw them.
#[test]
fn draws_only_the_national_versions_it_has_rules_for() {
    let austria = national_invoice(Country::Austria, false);
    let poland = national_invoice(Country::Poland, false);
    for xml in [
        austria.replace("schema/6p1/", "schema/4p0/"),
        austria.replace("schema/6p1/", "schema/6p2/"),
        poland.replace("http://crd.gov.pl/wzor/2025/06/25/13775/", "http://crd.gov.pl/wzor/2021/11/29/11089/"),
    ] {
        let error = visualize_xml_into_pdf(xml.as_bytes()).unwrap_err();
        assert!(error.to_string().contains("no output"), "{error}");
    }
}
