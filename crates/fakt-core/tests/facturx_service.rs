//! Ported from `FacturxServiceTest` and `InvoicePartyDetailsTest` of the Java core. The
//! visualization tests are in `visualize.rs`, the Factur-X conversions in `facturx_pdf.rs`.

mod common;
use common::*;

use fakt_core::analyze::{analyze_xml, open_xml_with_analysis, PartyDetails};
use fakt_core::document::{open, summarize, InvoiceSourceType};
use fakt_core::identity::HybridIdentity;
use fakt_core::peppol::Party;
use fakt_core::{validate_xml, ValidationLayer, ValidationProfile};
use std::path::Path;

#[test]
fn validates_malformed_xml_as_fatal() {
    let report = validate_xml(b"<broken>", "broken.xml", ValidationProfile::Default, "");
    assert!(report.fatal_count() > 0);
}

#[test]
fn summarizes_cii_and_determines_vesid() {
    let s = summarize(valid_invoice_xml("INV-1").as_bytes(), &HybridIdentity::default()).unwrap();
    assert_eq!("INV-1", s.invoice_id);
    assert_eq!("Seller", s.seller_name);
    assert_eq!("Buyer", s.buyer_name);
    assert_eq!("EUR", s.currency);
    assert!(!s.ves_id.trim().is_empty());
}

#[test]
fn analyzes_interactive_xml_in_one_consistent_snapshot() {
    let a = analyze_xml(valid_invoice_xml("INV-ANALYSIS").as_bytes()).unwrap();
    assert_eq!("INV-ANALYSIS", a.summary.invoice_id);
    assert_eq!("Seller", a.summary.seller_name);
    assert!(a.cii);
    assert!(!a.ubl);
    assert!(!a.cdar);
    assert_eq!(2, a.peppol_endpoints.len());
}

#[test]
fn opens_standalone_xml_with_its_analysis_from_one_parse() {
    let dir = temp_dir("analysis");
    let xml = dir.join("invoice.xml");
    std::fs::write(&xml, valid_invoice_xml("XML-ANALYZED")).unwrap();
    let (document, analysis) = open_xml_with_analysis(&xml).unwrap();
    let expected = open(&xml, false).unwrap();
    assert_eq!(expected.source_path, document.source_path);
    assert_eq!(InvoiceSourceType::Xml, document.source_type);
    assert_eq!(expected.original_xml, document.original_xml);
    assert_eq!(expected.xml_text, document.xml_text);
    assert_eq!(expected.summary, document.summary);
    assert!(document.validation_report.issues().is_empty());
    let again = analyze_xml(&std::fs::read(&xml).unwrap()).unwrap();
    assert_eq!(again.summary, analysis.summary);
    assert_eq!(again.parties, analysis.parties);
    assert_eq!(again.peppol_document_type, analysis.peppol_document_type);
    assert_eq!(document.summary, analysis.summary);

    let pdf = dir.join("invoice.pdf");
    std::fs::write(&pdf, [1u8]).unwrap();
    assert!(open_xml_with_analysis(&pdf).is_err());
}

// --- InvoicePartyDetailsTest

#[test]
fn cii_gives_the_vat_id_tax_number_and_country_of_both_parties() {
    let a = analyze_xml(
        br#"<rsm:CrossIndustryInvoice xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"
    xmlns:ram="urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100">
  <rsm:SupplyChainTradeTransaction>
    <ram:ApplicableHeaderTradeAgreement>
      <ram:SellerTradeParty>
        <ram:Name>Seller SAS</ram:Name>
        <ram:PostalTradeAddress><ram:CountryID>FR</ram:CountryID></ram:PostalTradeAddress>
        <ram:SpecifiedTaxRegistration><ram:ID schemeID="FC">12/345/67890</ram:ID></ram:SpecifiedTaxRegistration>
        <ram:SpecifiedTaxRegistration><ram:ID schemeID="VA"> FR12345678901 </ram:ID></ram:SpecifiedTaxRegistration>
      </ram:SellerTradeParty>
      <ram:BuyerTradeParty>
        <ram:Name>Buyer GmbH</ram:Name>
        <ram:PostalTradeAddress><ram:CountryID>DE</ram:CountryID></ram:PostalTradeAddress>
      </ram:BuyerTradeParty>
    </ram:ApplicableHeaderTradeAgreement>
  </rsm:SupplyChainTradeTransaction>
</rsm:CrossIndustryInvoice>
"#,
    )
    .unwrap();
    assert_eq!(PartyDetails::new(Party::Seller, "FR12345678901", "12/345/67890", "FR"), a.party(Party::Seller));
    assert_eq!(PartyDetails::new(Party::Buyer, "", "", "DE"), a.party(Party::Buyer));
}

#[test]
fn ubl_tells_the_vat_scheme_from_another_tax_scheme() {
    let a = analyze_xml(
        br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"
    xmlns:cac="urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2"
    xmlns:cbc="urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2">
  <cac:AccountingSupplierParty><cac:Party>
    <cac:PostalAddress><cac:Country><cbc:IdentificationCode>NO</cbc:IdentificationCode></cac:Country></cac:PostalAddress>
    <cac:PartyTaxScheme><cbc:CompanyID>Foretaksregisteret</cbc:CompanyID><cac:TaxScheme><cbc:ID>TAX</cbc:ID></cac:TaxScheme></cac:PartyTaxScheme>
    <cac:PartyTaxScheme><cbc:CompanyID>NO999999999MVA</cbc:CompanyID><cac:TaxScheme><cbc:ID>VAT</cbc:ID></cac:TaxScheme></cac:PartyTaxScheme>
  </cac:Party></cac:AccountingSupplierParty>
  <cac:AccountingCustomerParty><cac:Party>
    <cac:PostalAddress><cac:Country><cbc:IdentificationCode>SE</cbc:IdentificationCode></cac:Country></cac:PostalAddress>
    <cac:PartyTaxScheme><cbc:CompanyID>SE556677889901</cbc:CompanyID><cac:TaxScheme><cbc:ID>VAT</cbc:ID></cac:TaxScheme></cac:PartyTaxScheme>
  </cac:Party></cac:AccountingCustomerParty>
</Invoice>
"#,
    )
    .unwrap();
    assert_eq!(PartyDetails::new(Party::Seller, "NO999999999MVA", "Foretaksregisteret", "NO"), a.party(Party::Seller));
    assert_eq!(PartyDetails::new(Party::Buyer, "SE556677889901", "", "SE"), a.party(Party::Buyer));
}

#[test]
fn an_xml_without_parties_gives_empty_details() {
    let a = analyze_xml(b"<other/>").unwrap();
    assert_eq!(PartyDetails::empty(Party::Seller), a.party(Party::Seller));
    let older = fakt_core::analyze::XmlInvoiceAnalysis { parties: vec![], ..a };
    assert_eq!(PartyDetails::empty(Party::Buyer), older.party(Party::Buyer));
}

// --- Syntax detection and conversions

#[test]
fn detects_cii_syntax() {
    assert!(fakt_core::analyze::is_cii_syntax(valid_invoice_xml("INV-CII").as_bytes()));
    assert!(!fakt_core::analyze::is_cii_syntax(
        b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Invoice xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:Invoice-2\"/>\n"
    ));
}

#[test]
fn detects_ubl_syntax() {
    assert!(fakt_core::analyze::is_ubl_syntax(convertible_ubl_invoice_xml("INV-UBL").as_bytes()));
    assert!(!fakt_core::analyze::is_ubl_syntax(valid_invoice_xml("INV-CII").as_bytes()));
    assert!(!fakt_core::analyze::is_ubl_syntax(b"<broken>"));
}

#[test]
fn detects_cdar_syntax() {
    use fakt_core::analyze::is_cdar_syntax;
    assert!(is_cdar_syntax(cdar_xml().as_bytes()));
    assert!(!is_cdar_syntax(valid_invoice_xml("INV-CII").as_bytes()));
    assert!(!is_cdar_syntax(b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Invoice xmlns=\"urn:oasis:names:specification:ubl:schema:xsd:Invoice-2\"/>\n"));
    assert!(!is_cdar_syntax(b"<broken>"));
}

#[test]
fn converts_ubl_to_cii_content_without_creating_the_suggested_file() {
    let dir = temp_dir("u2c-content");
    let source = dir.join("invoice.ubl.xml");
    let ubl = ubl_invoice_xml(
        "INV-CII-TAB",
        "380",
        "",
        &default_ubl_tax_subtotal("S", "20", "", ""),
        &default_ubl_line("INV-CII-TAB", "1", "", "", "", "Consulting service", "100.00", ""),
    );
    std::fs::write(&source, &ubl).unwrap();
    let result = fakt_core::convert::convert_ubl_to_cii_content(&source, ubl.as_bytes()).unwrap();
    assert_eq!(dir.join("invoice.cii.xml"), result.suggested_output_path);
    assert!(!result.suggested_output_path.exists());
    let cii = String::from_utf8(result.xml.clone()).unwrap();
    assert!(cii.contains("CrossIndustryInvoice"));
    assert!(cii.contains("urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"));
    assert!(cii.contains("INV-CII-TAB"));
    assert!(cii.starts_with("<?xml"));
}

#[test]
fn keeps_a_zero_tax_total_through_ubl_to_cii_and_back() {
    let dir = temp_dir("zero-tax");
    let source = dir.join("exempt.ubl.xml");
    let ubl = ubl_invoice_xml(
        "INV-ZERO-TAX",
        "380",
        "",
        &default_ubl_tax_subtotal("E", "0", "Exempt", ""),
        &default_ubl_line("INV-ZERO-TAX", "1", "", "", "", "Exempt service", "100.00", ""),
    )
    .replacen(r#"<cbc:TaxAmount currencyID="EUR">20.00</cbc:TaxAmount>"#, r#"<cbc:TaxAmount currencyID="EUR">0.00</cbc:TaxAmount>"#, 1)
    .replace(">120.00<", ">100.00<");
    std::fs::write(&source, &ubl).unwrap();
    let cii = String::from_utf8(fakt_core::convert::convert_ubl_to_cii_content(&source, ubl.as_bytes()).unwrap().xml).unwrap();
    assert!(cii.contains(r#"<ram:TaxTotalAmount currencyID="EUR">0.00</ram:TaxTotalAmount>"#), "{cii}");

    let cii_source = dir.join("exempt.cii.xml");
    std::fs::write(&cii_source, &cii).unwrap();
    let back = String::from_utf8(fakt_core::convert::convert_cii_to_ubl_content(&cii_source, cii.as_bytes()).unwrap().xml).unwrap();
    let zero = regex::Regex::new(r#"(?s)<cac:TaxTotal>\s*<cbc:TaxAmount currencyID="EUR">0(\.0+)?</cbc:TaxAmount>"#).unwrap();
    assert!(zero.is_match(&back), "{back}");

    // A CII that leaves the zero total out still gives a UBL with one.
    let without = regex::Regex::new(r"\s*<ram:TaxTotalAmount[^>]*>0\.00</ram:TaxTotalAmount>").unwrap().replace(&cii, "").into_owned();
    assert!(!without.contains("TaxTotalAmount"), "{without}");
    let from_bare =
        String::from_utf8(fakt_core::convert::convert_cii_to_ubl_content(&cii_source, without.as_bytes()).unwrap().xml).unwrap();
    assert!(zero.is_match(&from_bare), "{from_bare}");
}

#[test]
fn rejects_non_ubl_input_for_ubl_to_cii_conversion() {
    let e = fakt_core::convert::convert_ubl_to_cii_content(Path::new("invoice.xml"), valid_invoice_xml("INV-NOT-UBL").as_bytes()).unwrap_err();
    assert!(e.to_string().contains("not UBL"), "{e}");
}

#[test]
fn converts_cii_to_ubl_next_to_source_invoice() {
    let dir = temp_dir("c2u-next");
    let source = dir.join("invoice.cii");
    let cii = convertible_invoice_xml("INV-UBL");
    std::fs::write(&source, &cii).unwrap();
    let output = fakt_core::convert::convert_cii_to_ubl(&source, cii.as_bytes()).unwrap();
    assert_eq!(dir.join("invoice.ubl.xml"), output);
    let ubl = std::fs::read_to_string(&output).unwrap();
    assert!(ubl.contains("Invoice"));
    assert!(ubl.contains("urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"));
    for private in ["SELLER-PRIVATE", "BUYER-PRIVATE", "PAYEE-PRIVATE", "DELIVERY-PRIVATE"] {
        assert!(!ubl.contains(private), "{private}");
    }
    let report = validate_xml(ubl.as_bytes(), "invoice.ubl.xml", ValidationProfile::FranceCtc, "");
    assert!(!report.issues().iter().any(|i| i.code.starts_with("BR-FR-CO-10_")));
}

#[test]
fn a_non_french_cii_keeps_every_identifier_through_the_ubl_conversion() {
    let dir = temp_dir("non-french");
    let source = dir.join("invoice.cii");
    let cii = convertible_invoice_xml("INV-NON-FRENCH").replace("<ram:CountryID>FR</ram:CountryID>", "<ram:CountryID>DE</ram:CountryID>");
    std::fs::write(&source, &cii).unwrap();
    assert!(!fakt_core::analyze::is_france_ctc_source(cii.as_bytes()));
    let ubl = String::from_utf8(fakt_core::convert::convert_cii_to_ubl_content(&source, cii.as_bytes()).unwrap().xml).unwrap();
    for private in ["SELLER-PRIVATE", "BUYER-PRIVATE", "PAYEE-PRIVATE", "DELIVERY-PRIVATE"] {
        assert!(ubl.contains(private), "{private}: {ubl}");
    }
    let back = String::from_utf8(fakt_core::convert::convert_ubl_to_cii_content(&source, ubl.as_bytes()).unwrap().xml).unwrap();
    for kept in ["INV-NON-FRENCH", "SELLER-PRIVATE", "BUYER-PRIVATE"] {
        assert!(back.contains(kept), "{kept}: {back}");
    }
}

#[test]
fn the_france_ctc_cleaning_runs_only_for_a_french_source() {
    use fakt_core::analyze::is_france_ctc_source as french;
    let plain = convertible_invoice_xml("INV-MARKERS").replace("FR</ram:CountryID>", "DE</ram:CountryID>");
    assert!(!french(plain.as_bytes()));
    assert!(!french(b"not xml"));
    let cius = plain.replace("urn:factur-x.eu:1p0:en16931", "urn:cen.eu:en16931:2017#compliant#urn:peppol:france:billing:cius:1.0");
    assert!(french(cius.as_bytes()));
    let extended_ctc = plain.replace("urn:factur-x.eu:1p0:en16931", "urn:factur-x.eu:1p0:extended-ctc-fr");
    assert!(french(extended_ctc.as_bytes()));
    assert!(french(convertible_invoice_xml("INV-FR-PARTY").as_bytes()));
    let siren = plain.replace("<ram:ID>SELLER-PRIVATE</ram:ID>", "<ram:ID schemeID=\"0002\">123456789</ram:ID>");
    assert!(french(siren.as_bytes()));
    let vat = plain.replace(
        "<ram:Name>Seller</ram:Name>",
        "<ram:Name>Seller</ram:Name><ram:SpecifiedTaxRegistration><ram:ID schemeID=\"VA\">FR12345678901</ram:ID></ram:SpecifiedTaxRegistration>",
    );
    assert!(french(vat.as_bytes()));
}

#[test]
fn converts_cii_to_ubl_content_without_creating_the_suggested_file() {
    let dir = temp_dir("c2u-content");
    let source = dir.join("invoice.cii");
    let cii = convertible_invoice_xml("INV-UBL-TAB");
    std::fs::write(&source, &cii).unwrap();
    let result = fakt_core::convert::convert_cii_to_ubl_content(&source, cii.as_bytes()).unwrap();
    assert_eq!(dir.join("invoice.ubl.xml"), result.suggested_output_path);
    assert!(!result.suggested_output_path.exists());
    let ubl = String::from_utf8(result.xml).unwrap();
    assert!(ubl.contains("Invoice") && ubl.contains("urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"));
}

#[test]
fn rejects_typed_cii_to_ubl_output_when_converter_reports_errors() {
    let dir = temp_dir("c2u-error");
    let source = dir.join("invoice-with-converter-error.cii");
    let card = "      <ram:SpecifiedTradeSettlementPaymentMeans>\n        <ram:TypeCode>48</ram:TypeCode>\n        <ram:ApplicableTradeSettlementFinancialCard/>\n      </ram:SpecifiedTradeSettlementPaymentMeans>\n";
    let header_tax = "      <ram:ApplicableTradeTax>\n        <ram:CalculatedAmount>20.00</ram:CalculatedAmount>\n";
    let cii = convertible_invoice_xml("INV-CONVERTER-ERROR").replace(header_tax, &format!("{card}{header_tax}"));
    assert!(cii.contains("FinancialCard"), "fixture changed");
    std::fs::write(&source, &cii).unwrap();
    let e = fakt_core::convert::convert_cii_to_ubl_content(&source, cii.as_bytes()).unwrap_err().to_string();
    assert!(e.contains("converter reported errors"), "{e}");
    assert!(!dir.join("invoice-with-converter-error.ubl.xml").exists());
}

#[test]
fn ubl_summary_keeps_the_grand_total_apart_from_the_amount_due() {
    for type_code in ["380", "381"] {
        let id = format!("INV-PREPAID-{type_code}");
        let ubl = ubl_invoice_xml(&id, type_code, "", &default_ubl_tax_subtotal("S", "20", "", ""), &default_ubl_line(&id, "1", "", "", "", "Consulting service", "100.00", ""))
            .replace(
                r#"<cbc:PayableAmount currencyID="EUR">120.00</cbc:PayableAmount>"#,
                r#"<cbc:PrepaidAmount currencyID="EUR">20.00</cbc:PrepaidAmount><cbc:PayableAmount currencyID="EUR">100.00</cbc:PayableAmount>"#,
            );
        let s = summarize(ubl.as_bytes(), &HybridIdentity::default()).unwrap();
        assert_eq!("120.00", s.grand_total, "{type_code}");
        assert_eq!("100.00", s.due_payable, "{type_code}");
    }
}

// --- Files

#[test]
fn creates_save_temp_pdf_next_to_source_invoice() {
    let dir = temp_dir("save-temp");
    let temp = fakt_core::pdf_save::create_save_temp_pdf(&dir.join("invoice.pdf")).unwrap();
    assert_eq!(dir, temp.parent().unwrap());
    std::fs::remove_file(temp).unwrap();
}

#[test]
fn replace_file_overwrites_existing_target() {
    let dir = temp_dir("replace");
    let (temp, target) = (dir.join("invoice-updated.pdf"), dir.join("invoice.pdf"));
    std::fs::write(&temp, "updated").unwrap();
    std::fs::write(&target, "original").unwrap();
    fakt_core::atomic::replace(&temp, &target).unwrap();
    assert!(!temp.exists());
    assert_eq!("updated", std::fs::read_to_string(&target).unwrap());
}

#[test]
fn replace_file_restores_original_when_replacement_fails() {
    let dir = temp_dir("replace-fails");
    let target = dir.join("invoice.pdf");
    std::fs::write(&target, "original").unwrap();
    assert!(fakt_core::atomic::replace(&dir.join("missing.pdf"), &target).is_err());
    assert_eq!("original", std::fs::read_to_string(&target).unwrap());
    assert_eq!(1, entries(&dir));
}

#[test]
fn publish_staged_file_replaces_or_creates_the_target_and_keeps_it_when_publishing_fails() {
    use fakt_core::document::publish_staged_file;
    let dir = temp_dir("publish");
    let (staged, existing, created) = (dir.join("staged.xml"), dir.join("existing.xml"), dir.join("created.xml"));
    std::fs::write(&staged, "new").unwrap();
    std::fs::write(&existing, "old").unwrap();
    assert!(publish_staged_file(&dir.join("missing.xml"), &existing).is_err());
    assert_eq!("old", std::fs::read_to_string(&existing).unwrap());
    publish_staged_file(&staged, &existing).unwrap();
    assert_eq!("new", std::fs::read_to_string(&existing).unwrap());
    assert!(!staged.exists());
    std::fs::write(&staged, "fresh").unwrap();
    publish_staged_file(&staged, &created).unwrap();
    assert_eq!("fresh", std::fs::read_to_string(&created).unwrap());
}

#[test]
fn overwrite_xml_stages_and_replaces_an_existing_invoice() {
    let dir = temp_dir("overwrite-xml");
    let invoice = dir.join("invoice.xml");
    std::fs::write(&invoice, valid_invoice_xml("INV-ORIGINAL")).unwrap();
    let result =
        fakt_core::document::overwrite_xml(&invoice, valid_invoice_xml("INV-UPDATED").as_bytes(), fakt_core::pdf_save::SaveOptions::ALLOW_INVALID_XML)
            .unwrap();
    assert_eq!(std::path::absolute(&invoice).unwrap(), result.output_path);
    assert!(std::fs::read_to_string(&invoice).unwrap().contains("INV-UPDATED"));
    assert!(!std::fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with(".facturx-save-")));
}

#[test]
fn save_xml_without_validation_atomically_replaces_existing_output() {
    let dir = temp_dir("save-plain");
    let output = dir.join("generated.xml");
    std::fs::write(&output, "old output").unwrap();
    fakt_core::document::save_xml_without_validation(&output, b"new output").unwrap();
    assert_eq!("new output", std::fs::read_to_string(&output).unwrap());
}

#[test]
fn write_fully_handles_partial_channel_writes() {
    struct ThreeAtATime(Vec<u8>);
    impl std::io::Write for ThreeAtATime {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let n = buf.len().min(3);
            self.0.extend_from_slice(&buf[..n]);
            Ok(n)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let expected = b"partial writes are permitted";
    let mut out = ThreeAtATime(Vec::new());
    fakt_core::atomic::write_fully(&mut out, expected).unwrap();
    assert_eq!(expected.to_vec(), out.0);
}

// --- Limits

#[test]
fn rejects_pdf_over_page_limit_before_extraction_or_validation() {
    let dir = temp_dir("page-limit");
    let pdf = dir.join("too-many-pages.pdf");
    std::fs::write(&pdf, blank_pdf(fakt_core::pdf::MAX_PDF_PAGES + 1)).unwrap();
    let e = open(&pdf, false).unwrap_err().to_string();
    assert!(e.contains("page limit"), "{e}");
    let report = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::Default, "", None, None);
    assert!(report.fatal_count() > 0);
    assert!(report.issues().iter().any(|i| i.message.contains("page limit")));
}

#[test]
fn overwrite_pdf_enforces_page_limit_before_validating_edited_xml() {
    let dir = temp_dir("page-limit-save");
    let pdf = dir.join("too-many-pages-before-save.pdf");
    std::fs::write(&pdf, blank_pdf(fakt_core::pdf::MAX_PDF_PAGES + 1)).unwrap();
    let e = fakt_core::pdf_save::overwrite_pdf(&pdf, b"<broken>", fakt_core::pdf_save::SaveOptions::STRICT).unwrap_err().to_string();
    assert!(e.contains("page limit"), "{e}");
}

#[test]
fn overwrite_pdf_enforces_source_size_before_validating_edited_xml() {
    let dir = temp_dir("size-limit-save");
    let pdf = dir.join("over-sized-before-save.pdf");
    let f = std::fs::File::create(&pdf).unwrap();
    f.set_len(fakt_core::xml::MAX_SOURCE_FILE_BYTES + 1).unwrap();
    let e = fakt_core::pdf_save::overwrite_pdf(&pdf, b"<broken>", fakt_core::pdf_save::SaveOptions::STRICT).unwrap_err().to_string();
    assert!(e.contains("100 MiB limit"), "{e}");
}

#[test]
fn allow_invalid_xml_never_bypasses_an_unreadable_pdf_attachment() {
    let dir = temp_dir("unreadable-attachment");
    let pdf = dir.join("invoice.pdf");
    // A Factur-X PDF without its output intent, as Mustang made it in the Java test.
    let mut doc = lopdf::Document::load_mem(&fakt_core::facturx_pdf::convert_to_facturx(mustang_invoice_xml("INV-BROKEN-ATTACHMENT").as_bytes()).unwrap()).unwrap();
    let root = doc.trailer.get(b"Root").unwrap().as_reference().unwrap();
    doc.get_dictionary_mut(root).unwrap().remove(b"OutputIntents");
    doc.save(&pdf).unwrap();
    let original = std::fs::read(&pdf).unwrap();
    let e = fakt_core::pdf_save::overwrite_pdf(&pdf, b"<broken>", fakt_core::pdf_save::SaveOptions::ALLOW_INVALID_XML).unwrap_err().to_string();
    assert!(e.contains("re-embedded PDF") || e.contains("embedded Factur-X XML"), "{e}");
    assert_eq!(original, std::fs::read(&pdf).unwrap());
}

#[test]
fn validation_rejects_xml_that_exceeds_the_configured_limit() {
    let report = validate_xml(&vec![0u8; fakt_core::xml::MAX_XML_BYTES + 1], "oversized.xml", ValidationProfile::Default, "");
    assert!(report.fatal_count() > 0);
    assert!(report.issues().iter().any(|i| i.code == "XML-LIMIT"));
}

#[test]
fn maps_ddd_en16931_latest_vesid_to_registered_phive_rules() {
    let xml = valid_invoice_xml("CEN-1").replace("urn:factur-x.eu:1p0:en16931", "urn:cen.eu:en16931:2017");
    let report = validate_xml(xml.as_bytes(), "cen-cii.xml", ValidationProfile::Default, "");
    assert!(report.issues().iter().any(|i| i.layer == ValidationLayer::Ddd && i.code == "VESID" && i.message == "eu.cen.en16931:cii:latest"));
    assert!(!report.issues().iter().any(|i| i.code == "VESID-NOT-REGISTERED"));
}

// --- Validation of hybrid PDFs

fn has(report: &fakt_core::ValidationReport, f: impl Fn(&fakt_core::ValidationIssue) -> bool) -> bool {
    report.issues().iter().any(f)
}

#[test]
fn detects_facturx_hybrid_pdf_and_selects_facturx_validation_rules() {
    let dir = temp_dir("hybrid-rules");
    let xml = mustang_invoice_xml("INV-HYBRID");
    let pdf = non_compliant_facturx_pdf(&dir, &xml);
    let document = open(&pdf, false).unwrap();
    let default_report = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::Default, "", None, None);
    let france = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::FranceCtc, "", None, None);
    let edited = fakt_core::validate::validate_xml_with_facturx_format(xml.as_bytes(), "invoice.pdf", Some(&pdf), ValidationProfile::FranceCtc, "");
    assert_eq!(InvoiceSourceType::Pdf, document.source_type);
    assert_eq!("cii", document.summary.syntax_id);
    assert_eq!("Factur-X EN 16931", document.summary.profile_name);
    assert_eq!("fr.factur-x:en16931:1.0.9-2", document.summary.ves_id);
    assert_eq!("Factur-X / ZUGFeRD hybrid PDF", document.format_name());
    assert!(has(&default_report, |i| i.layer == ValidationLayer::Ddd && i.code == "VESID" && i.message == "fr.factur-x:en16931:1.0.9-2"));
    assert!(has(&france, |i| i.layer == ValidationLayer::Phive && i.code == "COMPLIANCE-VESID" && i.message == "fr.factur-x:en16931:1.0.9-2"));
    assert!(has(&france, |i| i.layer == ValidationLayer::FrCtc && i.code == "FR-CTC-VESID" && i.message.starts_with("fr.ctc:facturx-en16931:")));
    assert!(!has(&france, |i| i.message == "fr.ctc:cii:1.3.1"));
    assert!(has(&edited, |i| i.layer == ValidationLayer::FrCtc && i.artefact.contains("BR-FR-Flux2-Schematron-CII")));
    assert!(!has(&edited, |i| i.artefact.contains("V1.3.1")));
}

#[test]
fn validates_cii_with_france_ctc_profile() {
    let report = validate_xml(valid_invoice_xml("FR-CTC-1").as_bytes(), "fr-ctc.xml", ValidationProfile::FranceCtc, "");
    assert_eq!(1, report.issues().iter().filter(|i| i.layer == ValidationLayer::Ddd).count());
    assert!(has(&report, |i| i.layer == ValidationLayer::Ddd && (i.code == "VESID" || i.code == "DOCUMENT-DETAILS")));
    assert!(!has(&report, |i| i.layer == ValidationLayer::Ddd && i.code.starts_with("FR-RFE-")));
    assert!(has(&report, |i| i.layer == ValidationLayer::Phive && i.code == "COMPLIANCE-VESID" && i.message == "fr.factur-x:en16931:1.0.9-2"));
    assert!(has(&report, |i| i.layer == ValidationLayer::FrCtc && i.code == "FR-CTC-VESID" && i.message.starts_with("fr.ctc:facturx-en16931:")));
    assert!(!has(&report, |i| i.message == "fr.ctc:cii:1.3.1"));
    assert!(!has(&report, |i| i.code == "VESID-NOT-REGISTERED"));
}

#[test]
fn validates_standalone_xml_with_phive_without_running_hybrid_pdf_checks() {
    let report =
        fakt_core::validate::validate_xml_with_facturx_format(valid_invoice_xml("INV-PHIVE").as_bytes(), "factur-x.xml", None, ValidationProfile::Default, "");
    assert!(has(&report, |i| i.layer == ValidationLayer::Phive));
    assert!(!has(&report, |i| i.layer == ValidationLayer::Kaltblut));
}

#[test]
fn preserves_phive_findings_when_using_facturx_format_entry_point() {
    let xml = with_empty_header_delivery(&mustang_invoice_xml("INV-PHIVE-FINDING"));
    let report = fakt_core::validate::validate_xml_with_facturx_format(xml.as_bytes(), "factur-x.xml", None, ValidationProfile::Default, "");
    assert!(has(&report, |i| i.layer == ValidationLayer::Phive && i.code == "BR-S-02"), "{:?}", report.issues());
}

#[test]
fn reports_pdf_a3_conformance_failures_from_kaltblut() {
    let dir = temp_dir("pdfa-failures");
    let pdf = non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-PDFA"));
    for profile in [ValidationProfile::Default, ValidationProfile::FranceCtc] {
        let report = fakt_core::pdf::validate_pdf(&pdf, profile, "", None, None);
        assert!(has(&report, |i| i.layer == ValidationLayer::Kaltblut && i.blocking() && i.code.starts_with("VERAPDF-")), "{:?}", report.issues());
    }
}

#[test]
fn reports_missing_facturx_xmp_metadata() {
    let dir = temp_dir("no-xmp");
    let pdf = non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-XMP"));
    let without = dir.join("invoice-without-xmp.pdf");
    edit_pdf(&pdf, &without, |doc| {
        let root = catalog_id(doc);
        doc.get_dictionary_mut(root).unwrap().remove(b"Metadata");
    });
    let report = fakt_core::pdf::validate_pdf(&without, ValidationProfile::Default, "", None, None);
    let opened = open(&without, false).unwrap();
    assert!(has(&report, |i| i.layer == ValidationLayer::Kaltblut && i.blocking() && i.code == "BR-HYBRID-03"), "{:?}", report.issues());
    assert_eq!("Factur-X EN 16931", opened.summary.profile_name);
    assert_eq!("fr.factur-x:en16931:1.0.9-2", opened.summary.ves_id);
}

#[test]
fn runs_kaltblut_checks_when_embedded_xml_extraction_fails() {
    let dir = temp_dir("broken-attachment");
    let source = non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-MALFORMED-XML"));
    let malformed = dir.join("invoice-malformed-xml.pdf");
    edit_pdf(&source, &malformed, |doc| {
        for o in doc.objects.values_mut() {
            if let lopdf::Object::Stream(s) = o
                && s.dict.get(b"Type").and_then(|t| t.as_name()).ok() == Some(b"EmbeddedFile".as_slice())
            {
                s.dict.remove(b"Filter");
                s.dict.remove(b"Params");
                s.set_plain_content(b"<broken>".to_vec());
            }
        }
    });
    let report = fakt_core::pdf::validate_pdf(&malformed, ValidationProfile::Default, "", None, None);
    assert!(has(&report, |i| i.layer == ValidationLayer::Kaltblut && i.code == "PDF-XML"), "{:?}", report.issues());
    assert!(has(&report, |i| i.layer == ValidationLayer::Kaltblut && i.code.starts_with("VERAPDF-")), "{:?}", report.issues());
}

#[test]
fn saving_unchanged_xml_repairs_malformed_hybrid_pdf_metadata() {
    let dir = temp_dir("repair-xmp");
    let pdf = non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-REPAIR"));
    let malformed = dir.join("invoice-to-repair.pdf");
    edit_pdf(&pdf, &malformed, |doc| {
        let mut meta = lopdf::Dictionary::new();
        meta.set("Type", lopdf::Object::Name(b"Metadata".to_vec()));
        meta.set("Subtype", lopdf::Object::Name(b"XML".to_vec()));
        let id = doc.add_object(lopdf::Object::Stream(lopdf::Stream::new(meta, b"<x:xmpmeta><broken>".to_vec())));
        let root = catalog_id(doc);
        doc.get_dictionary_mut(root).unwrap().set("Metadata", lopdf::Object::Reference(id));
    });
    let before = fakt_core::pdf::validate_pdf(&malformed, ValidationProfile::Default, "", None, None);
    let staged = dir.join(".peppol-utils-copy-repair.pdf");
    std::fs::copy(&malformed, &staged).unwrap();
    let opened = open(&staged, false).unwrap();
    let result = fakt_core::document::save_invoice_with(&opened, &opened.original_xml, fakt_core::pdf_save::SaveOptions::ALLOW_INVALID_XML).unwrap();
    assert!(has(&before, |i| i.layer == ValidationLayer::Kaltblut && i.code == "BR-HYBRID-03"), "{:?}", before.issues());
    assert!(!has(&result.report, |i| i.layer == ValidationLayer::Kaltblut && i.blocking()), "{:?}", result.report.issues());
    let repaired = lopdf::Document::load(&staged).unwrap();
    let catalog = repaired.catalog().unwrap();
    assert!(catalog.get(b"Metadata").is_ok());
    assert!(catalog.get(b"OutputIntents").is_ok());
    assert!(repaired.trailer.get(b"ID").is_ok());
}
