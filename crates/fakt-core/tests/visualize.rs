//! The visualization tests of the Java app's `FacturxServiceTest`.

use fakt_core::visualize::visualize_xml_into_pdf;
use lopdf::{Document, Object};

fn valid_invoice_xml(invoice_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<rsm:CrossIndustryInvoice
    xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100"
    xmlns:udt="urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100">
  <rsm:ExchangedDocumentContext>
    <ram:GuidelineSpecifiedDocumentContextParameter>
      <ram:ID>urn:factur-x.eu:1p0:en16931</ram:ID>
    </ram:GuidelineSpecifiedDocumentContextParameter>
  </rsm:ExchangedDocumentContext>
  <rsm:ExchangedDocument>
    <ram:ID>{invoice_id}</ram:ID>
    <ram:TypeCode>380</ram:TypeCode>
    <ram:IssueDateTime>
      <udt:DateTimeString format="102">20260622</udt:DateTimeString>
    </ram:IssueDateTime>
  </rsm:ExchangedDocument>
  <rsm:SupplyChainTradeTransaction>
    <ram:IncludedSupplyChainTradeLineItem>
      <ram:AssociatedDocumentLineDocument>
        <ram:LineID>1</ram:LineID>
      </ram:AssociatedDocumentLineDocument>
    </ram:IncludedSupplyChainTradeLineItem>
    <ram:ApplicableHeaderTradeAgreement>
      <ram:SellerTradeParty>
        <ram:Name>Seller</ram:Name>
      </ram:SellerTradeParty>
      <ram:BuyerTradeParty>
        <ram:Name>Buyer</ram:Name>
      </ram:BuyerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
    <ram:ApplicableHeaderTradeSettlement>
      <ram:InvoiceCurrencyCode>EUR</ram:InvoiceCurrencyCode>
      <ram:SpecifiedTradeSettlementHeaderMonetarySummation>
        <ram:TaxTotalAmount currencyID="EUR">20.00</ram:TaxTotalAmount>
        <ram:GrandTotalAmount currencyID="EUR">120.00</ram:GrandTotalAmount>
        <ram:DuePayableAmount currencyID="EUR">120.00</ram:DuePayableAmount>
      </ram:SpecifiedTradeSettlementHeaderMonetarySummation>
    </ram:ApplicableHeaderTradeSettlement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>
"#
    )
}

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
