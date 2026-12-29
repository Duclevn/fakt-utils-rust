//! The visualization tests of the Java app's `FacturxServiceTest`, and those of the app's own layout.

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

/// Phlox refuses a layout of the Java app that leaves out a term, so whatever that one names has to be in ours.
#[test]
fn the_layout_shows_every_term_that_the_java_app_shows() {
    let terms = |template: &str| -> std::collections::BTreeSet<String> {
        let mut found = std::collections::BTreeSet::new();
        for (i, _) in template.match_indices("BT-").chain(template.match_indices("BG-")) {
            let number: String = template[i + 3..].chars().take_while(|c| c.is_ascii_digit() || *c == '-').collect();
            found.insert(format!("{}{}", &template[i..i + 3], number.trim_end_matches('-')));
        }
        found
    };
    let (java, ours) = (terms(visualize::java::TEMPLATE), terms(visualize::TEMPLATE));
    assert!(java.len() > 200, "{}", java.len());
    assert_eq!(java.difference(&ours).collect::<Vec<_>>(), Vec::<&String>::new());
}

#[test]
fn the_pages_say_all_that_those_of_the_java_app_say() {
    let ubl = include_str!("data/complete-ubl-invoice.xml");
    let cii = include_str!("../../../tools/feature-parity/precise-cii.xml");
    for xml in [ubl, cii] {
        let words = |pdf: Vec<u8>| text_of(&pdf).to_lowercase();
        let ours: String = words(visualize_xml_into_pdf(xml.as_bytes()).unwrap()).split_whitespace().collect();
        let java = words(visualize::java::visualize_xml_into_pdf(xml.as_bytes()).unwrap());
        // Headings that the layout does without.
        let headings = ["category", "reason", "base", "from", "date"];
        let missing: Vec<&str> = java.split_whitespace().filter(|w| !headings.contains(w) && !ours.contains(*w)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}

#[test]
fn only_pages_that_are_looked_at_name_the_program() {
    let xml = valid_invoice_xml("INV-MARK");
    let named = |pdf: &[u8]| text_of(pdf).matches("Visualized with fakt-utils").count();
    let seen = visualize_xml_into_pdf(xml.as_bytes()).unwrap();
    assert_eq!(named(&seen), Document::load_mem(&seen).unwrap().get_pages().len());
    assert!(text_of(&seen).contains("Page 1 of 1"));

    let sent = visualize::invoice_pages_in(xml.as_bytes(), Locale::De).unwrap();
    assert_eq!(named(&sent), 0);
    assert!(text_of(&sent).contains("Page 1 of 1"));
    assert_eq!(named(&fakt_core::facturx_pdf::convert_to_facturx(xml.as_bytes()).unwrap()), 0);
}

#[test]
fn a_trading_name_that_is_the_name_is_shown_once() {
    let ubl = include_str!("data/complete-ubl-invoice.xml");
    let shown = |xml: &str| text_of(&visualize_xml_into_pdf(xml.as_bytes()).unwrap());
    assert!(shown(ubl).contains("seller-trade"));
    let same = shown(&ubl.replace("seller-trade", "seller-name"));
    // The name, and the head of the second page.
    assert_eq!(same.matches("seller-name").count(), shown(ubl).matches("seller-name").count(), "{same}");
}
