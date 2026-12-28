//! Ported from `FacturxServiceTest` and `InvoicePartyDetailsTest` of the Java core. The
//! visualization tests are in `visualize.rs`, the Factur-X conversions in `facturx_pdf.rs`.

mod common;
use common::*;

use fakt_core::analyze::{PartyDetails, analyze_xml, open_xml_with_analysis};
use fakt_core::document::{InvoiceSourceType, open, summarize};
use fakt_core::identity::HybridIdentity;
use fakt_core::peppol::Party;
use fakt_core::{ValidationLayer, ValidationProfile, validate_xml};
use std::path::Path;

/// The rules of Factur-X change on 2027-01-04. The tests that name a version go by a day before it.
fn before_the_next_rules() {
    static DAY: std::sync::Once = std::sync::Once::new();
    // SAFETY: it is set once, and the tests that do not call this do not depend on the day.
    DAY.call_once(|| unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, "2026-12-24") });
}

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
    let from_bare = String::from_utf8(fakt_core::convert::convert_cii_to_ubl_content(&cii_source, without.as_bytes()).unwrap().xml).unwrap();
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
        let ubl = ubl_invoice_xml(
            &id,
            type_code,
            "",
            &default_ubl_tax_subtotal("S", "20", "", ""),
            &default_ubl_line(&id, "1", "", "", "", "Consulting service", "100.00", ""),
        )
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
        fakt_core::document::overwrite_xml(&invoice, valid_invoice_xml("INV-UPDATED").as_bytes(), fakt_core::pdf_save::SaveOptions::ALLOW_INVALID_XML).unwrap();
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
    let mut doc =
        lopdf::Document::load_mem(&fakt_core::facturx_pdf::convert_to_facturx(mustang_invoice_xml("INV-BROKEN-ATTACHMENT").as_bytes()).unwrap()).unwrap();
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
    before_the_next_rules();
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
    before_the_next_rules();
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
    before_the_next_rules();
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

#[test]
fn skips_kaltblut_when_validating_standalone_xml_with_france_ctc_profile() {
    let report = fakt_core::validate::validate_xml_with_facturx_format(
        valid_invoice_xml("INV-FRANCE-CTC").as_bytes(),
        "factur-x.xml",
        None,
        ValidationProfile::FranceCtc,
        "",
    );
    assert!(has(&report, |i| i.layer == ValidationLayer::FrCtc));
    assert!(!has(&report, |i| i.layer == ValidationLayer::Kaltblut));
}

// --- How a finding names its place

use fakt_core::{Severity, ValidationIssue};

#[test]
fn displays_kaltblut_source_filename_as_validation_context() {
    let issue = ValidationIssue::new(Severity::Fatal, ValidationLayer::Kaltblut, "KALTBLUT-ERROR", "PDF validation failed.", "ZUGFeRD-Example.pdf");
    assert_eq!("PDF / embedded XML check", issue.display_location());
}

#[test]
fn preserves_specific_xml_validation_location_for_display() {
    let issue = ValidationIssue::new(
        Severity::Fatal,
        ValidationLayer::Phive,
        "BR-CO-10",
        "Business rule failed.",
        "/rsm:CrossIndustryInvoice/ram:SupplyChainTradeTransaction",
    );
    assert_eq!("/rsm:CrossIndustryInvoice/ram:SupplyChainTradeTransaction", issue.display_location());
}

#[test]
fn preserves_phive_schematron_element_xpath_test_source_and_artefact() {
    let report = validate_xml(convertible_invoice_xml("INV-DETAILS").as_bytes(), "invoice.xml", ValidationProfile::Default, "");
    let issue = report
        .issues()
        .iter()
        .find(|i| i.layer == ValidationLayer::Phive && !i.details.test.trim().is_empty())
        .unwrap_or_else(|| panic!("{:?}", report.issues()));
    assert!(issue.location.starts_with("/rsm:CrossIndustryInvoice"), "{}", issue.location);
    assert!(!issue.artefact.trim().is_empty());
    assert!(issue.details.source_location.contains("invoice.xml"), "{}", issue.details.source_location);
}

#[test]
fn displays_phive_source_filename_as_rule_context() {
    let country = ValidationIssue::new(
        Severity::Fatal,
        ValidationLayer::Phive,
        "BR-CL-14",
        "[BR-CL-14]-Country codes in an invoice MUST be coded using ISO code list 3166-1",
        "facturx_BR_FR_error.xml",
    );
    let term = ValidationIssue::new(
        Severity::Warning,
        ValidationLayer::Phive,
        "BR-FR-05_BT-22_PMD",
        "BR-FR-05/BT-22 : La mention relative aux penalites de retard (code PMD) est absente.",
        "facturx_BR_FR_error.xml",
    );
    assert_eq!("Code list ISO 3166-1", country.display_location());
    assert_eq!("Business term BT-22", term.display_location());
}

// --- Opening

#[test]
fn opens_standalone_xml_invoice() {
    let dir = temp_dir("open-xml");
    let xml = dir.join("invoice.xml");
    std::fs::write(&xml, valid_invoice_xml("XML-1")).unwrap();
    let document = open(&xml, true).unwrap();
    assert_eq!(InvoiceSourceType::Xml, document.source_type);
    assert_eq!("XML-1", document.summary.invoice_id);
    assert_eq!(0, document.pdf_page_count);
}

#[test]
fn opens_standalone_xml_invoice_without_validation() {
    let dir = temp_dir("open-xml-noval");
    let xml = dir.join("invoice.xml");
    std::fs::write(&xml, valid_invoice_xml("XML-NOVAL")).unwrap();
    let document = open(&xml, false).unwrap();
    assert_eq!(InvoiceSourceType::Xml, document.source_type);
    assert_eq!("XML-NOVAL", document.summary.invoice_id);
    assert!(document.validation_report.issues().is_empty());
}

#[test]
fn normalizes_utf16_and_single_byte_editor_xml_to_utf8() {
    let dir = temp_dir("open-encodings");
    let unicode = valid_invoice_xml("INV-É")
        .replace("<ram:Name>Seller</ram:Name>", "<ram:Name>Société Éclair</ram:Name>")
        .replace("<ram:Name>Buyer</ram:Name>", "<ram:Name>München Käufer</ram:Name>");
    let utf16le = utf16_with_bom(&unicode.replace("UTF-8", "UTF-16"), true);
    let file = dir.join("invoice.cii.xml");
    std::fs::write(&file, &utf16le).unwrap();
    let document = open(&file, false).unwrap();
    assert_eq!(utf16le, document.original_xml);
    assert!(document.xml_text.contains("Société Éclair"));
    assert!(document.xml_text.contains("encoding=\"UTF-8\""));
    assert_eq!("INV-É", summarize(document.xml_text.as_bytes(), &HybridIdentity::default()).unwrap().invoice_id);

    let be = dir.join("invoice-be.xml");
    std::fs::write(&be, utf16_with_bom(&unicode.replace("UTF-8", "UTF-16"), false)).unwrap();
    assert!(open(&be, false).unwrap().xml_text.contains("München Käufer"));

    let latin_file = dir.join("invoice.ubl.xml");
    let latin = valid_invoice_xml("INV-À").replace("UTF-8", "ISO-8859-1").replace("<ram:Name>Seller</ram:Name>", "<ram:Name>Société À</ram:Name>");
    let bytes: Vec<u8> = latin.chars().map(|c| c as u32 as u8).collect();
    std::fs::write(&latin_file, bytes).unwrap();
    assert!(open(&latin_file, false).unwrap().xml_text.contains("Société À"));
}

#[test]
fn opening_a_pdf_reports_the_same_findings_as_validating_it_again() {
    let dir = temp_dir("open-once");
    let pdf = dir.join("open-validates-once.pdf");
    std::fs::write(&pdf, pdf_with_attachment(mustang_invoice_xml("INV-OPEN-ONCE").as_bytes(), false)).unwrap();
    let opened = open(&pdf, true).unwrap();
    let again = fakt_core::pdf::validate_pdf(&pdf, ValidationProfile::Default, "", None, None);
    assert_eq!(InvoiceSourceType::Pdf, opened.source_type);
    assert_eq!("INV-OPEN-ONCE", opened.summary.invoice_id);
    assert!(!opened.validation_report.issues().is_empty());
    assert_eq!(format!("{:?}", again.issues()), format!("{:?}", opened.validation_report.issues()));
}

#[test]
fn extracts_utf16_xml_from_canonical_associated_file_fallback() {
    let dir = temp_dir("utf16-af");
    let pdf = dir.join("utf16-associated-file.pdf");
    let xml = utf16_with_bom(&mustang_invoice_xml("INV-UTF16-AF").replace("UTF-8", "UTF-16"), true);
    std::fs::write(&pdf, pdf_with_attachment(&xml, true)).unwrap();
    assert_eq!(xml, fakt_core::pdf::extract_primary_xml(&pdf).unwrap());
}

#[test]
fn accepts_compound_xml_names_and_rejects_bare_syntax_suffixes() {
    let dir = temp_dir("compound-names");
    let accepted = dir.join("invoice.ubl.xml");
    std::fs::write(&accepted, valid_invoice_xml("XML-COMPOUND")).unwrap();
    assert_eq!("XML-COMPOUND", open(&accepted, false).unwrap().summary.invoice_id);
    let rejected = dir.join("invoice.cii");
    std::fs::write(&rejected, valid_invoice_xml("XML-REJECT")).unwrap();
    let e = open(&rejected, true).unwrap_err().to_string();
    assert!(e.contains("standalone .xml"), "{e}");
}

// --- Saving XML

use fakt_core::document::{overwrite_xml_with, save_invoice_with, save_xml};
use fakt_core::pdf_save::SaveOptions;

#[test]
fn blocks_invalid_standalone_xml_save_by_default() {
    let dir = temp_dir("strict-xml");
    let xml = dir.join("invoice.xml");
    let original = valid_invoice_xml("XML-STRICT");
    std::fs::write(&xml, &original).unwrap();
    let document = open(&xml, true).unwrap();
    assert!(fakt_core::document::save_invoice(&document, b"<broken>").is_err());
    assert_eq!(original, std::fs::read_to_string(&xml).unwrap());
}

#[test]
fn validator_backed_xml_save_writes_exactly_the_bytes_it_validated() {
    let dir = temp_dir("validator-save");
    let xml = dir.join("invoice.xml");
    std::fs::write(&xml, valid_invoice_xml("XML-VALIDATOR-ORIGINAL")).unwrap();
    let edited = valid_invoice_xml("XML-VALIDATOR-EDITED").into_bytes();
    let mut ids = Vec::new();
    let saved = overwrite_xml_with(
        &xml,
        &edited,
        SaveOptions::STRICT,
        Some(|candidate: &[u8], id: &str| {
            assert_eq!(edited.as_slice(), candidate);
            ids.push(id.to_string());
            Some(fakt_core::ValidationReport::new())
        }),
    )
    .unwrap();
    assert!(saved.report.issues().is_empty());
    assert_eq!(vec!["invoice.xml".to_string()], ids);
    assert_eq!(edited, std::fs::read(&xml).unwrap());

    let blocking = || {
        let mut r = fakt_core::ValidationReport::new();
        r.add(Severity::Error, ValidationLayer::Phive, "BR-01", "Blocked.", "/Invoice");
        r
    };
    let next = valid_invoice_xml("XML-VALIDATOR-BLOCKED").into_bytes();
    assert!(overwrite_xml_with(&xml, &next, SaveOptions::STRICT, Some(|_: &[u8], _: &str| Some(blocking()))).is_err());
    assert!(overwrite_xml_with(&xml, &next, SaveOptions::STRICT, Some(|_: &[u8], _: &str| None)).is_err());
    assert!(overwrite_xml_with(&xml, &next, SaveOptions::STRICT, None::<fn(&[u8], &str) -> Option<fakt_core::ValidationReport>>).is_err());
    assert_eq!(edited, std::fs::read(&xml).unwrap());
    overwrite_xml_with(&xml, &next, SaveOptions::ALLOW_INVALID_XML, Some(|_: &[u8], _: &str| Some(blocking()))).unwrap();
    assert_eq!(next, std::fs::read(&xml).unwrap());
}

/// XML that Java's parser refuses for its declaration goes nowhere, though the editor can read it.
#[test]
fn a_wrong_declaration_stops_validating_saving_converting_and_drawing() {
    use fakt_core::{anonymize, convert, facturx_pdf, visualize};
    let dir = temp_dir("wrong-declaration");
    let xml = dir.join("invoice.xml");
    let ubl = include_str!("data/anonymize-ubl.xml").replace("\r\n", "\n");
    let cii = include_str!("data/anonymize-cii.xml").replace("\r\n", "\n");
    std::fs::write(&xml, &ubl).unwrap();
    let document = open(&xml, false).unwrap();
    let malformed = |what: &str, message: String| assert!(message.contains("not well-formed"), "{what}: {message}");
    for declaration in ["version=\"1.0\" encoding=\"utf-16\"", "version=\"1.0\" encoding=\"ANSI\"", "version=\"1.0\" standalone=\"true\"", "version=\"2.0\""] {
        let with = |text: &str| format!("<?xml {declaration}{}", &text[text.find("?>").unwrap()..]).into_bytes();
        let (ubl, cii) = (with(&ubl), with(&cii));
        assert!(fakt_core::xml::decode(&ubl).unwrap().contains(declaration));
        assert!(fakt_core::validate::validate_xml(&ubl, "x.xml", Default::default(), "").issues().iter().any(|i| i.code == "XML-MALFORMED" && i.blocking()));
        assert!(fakt_core::document::save_invoice(&document, &ubl).is_err());
        assert_eq!(std::fs::read_to_string(&xml).unwrap(), include_str!("data/anonymize-ubl.xml").replace("\r\n", "\n"));
        malformed("open", open(&xml, false).and_then(|_| fakt_core::document::summarize(&ubl, &Default::default())).map(|_| ()).unwrap_err().to_string());
        malformed("UBL to CII", convert::convert_ubl_to_cii_content(&xml, &ubl).map(|_| ()).unwrap_err().to_string());
        malformed("CII to UBL", convert::convert_cii_to_ubl_content(&xml, &cii).map(|_| ()).unwrap_err().to_string());
        malformed("picture", visualize::visualize_xml_into_pdf(&cii).map(|_| ()).unwrap_err().to_string());
        malformed("Factur-X", facturx_pdf::convert_to_facturx(&cii).map(|_| ()).unwrap_err().to_string());
        malformed("XRechnung", facturx_pdf::convert_to_zugferd_xrechnung(&cii).map(|_| ()).unwrap_err().to_string());
        malformed("anonymize", anonymize::anonymize_xml(&ubl).map(|_| ()).unwrap_err().to_string());
    }
}

#[test]
fn saves_invalid_standalone_xml_when_explicitly_allowed() {
    let dir = temp_dir("allow-invalid");
    let xml = dir.join("invoice.xml");
    std::fs::write(&xml, valid_invoice_xml("XML-ALLOW-INVALID")).unwrap();
    let document = open(&xml, true).unwrap();
    let result = save_invoice_with(&document, b"<broken>", SaveOptions::ALLOW_INVALID_XML).unwrap();
    assert_eq!(std::path::absolute(&xml).unwrap(), result.output_path);
    assert!(result.report.fatal_count() > 0);
    assert_eq!("<broken>", std::fs::read_to_string(&xml).unwrap());
}

#[test]
fn allows_well_formed_xml_with_schema_or_business_rule_findings_when_explicitly_allowed() {
    let dir = temp_dir("allow-findings");
    let xml = dir.join("invoice.xml");
    std::fs::write(&xml, valid_invoice_xml("XML-ALLOW-FINDINGS")).unwrap();
    let edited = with_empty_header_delivery(&mustang_invoice_xml("XML-ALLOW-FINDINGS-EDITED"));
    let document = open(&xml, true).unwrap();
    let result = save_invoice_with(&document, edited.as_bytes(), SaveOptions::ALLOW_INVALID_XML).unwrap();
    assert_eq!(std::path::absolute(&xml).unwrap(), result.output_path);
    assert!(result.report.has_blocking_errors(), "{}", result.report.summary());
    assert!(std::fs::read_to_string(&xml).unwrap().contains("XML-ALLOW-FINDINGS-EDITED"));
}

#[test]
fn classifies_pdfa_and_hybrid_container_findings_for_metadata_repair_retry() {
    let issue = |code: &str, message: &str, location: &str, artefact: &str| ValidationIssue {
        artefact: artefact.into(),
        ..ValidationIssue::new(Severity::Error, ValidationLayer::Kaltblut, code, message, location)
    };
    use fakt_core::pdf_save::is_repairable_container_finding as repairable;
    assert!(repairable(&issue("VERAPDF-6.2.11-1", "Output intent is missing.", "/root/document[0]/Catalog[0]", "Kaltblut veraPDF PDF/A")));
    assert!(repairable(&issue("BR-HYBRID-03", "Factur-X XMP metadata is invalid.", "/root/document[0]/Catalog[0]", "Kaltblut BR-HYBRID")));
    assert!(!repairable(&issue("VERAPDF-6.4.3-1", "Signature digest is invalid.", "/root/document[0]/AcroForm[0]/formFields[0]", "Kaltblut veraPDF PDF/A")));
}

#[test]
fn allows_schematron_only_save_but_still_rejects_malformed_xml() {
    let dir = temp_dir("schematron-only");
    let (source, output) = (dir.join("invoice.xml"), dir.join("invoice-copy.xml"));
    let invalid = with_empty_header_delivery(&mustang_invoice_xml("XML-SCHEMATRON-ONLY"));
    std::fs::write(&source, valid_invoice_xml("XML-SCHEMATRON-SOURCE")).unwrap();
    let overwritten = fakt_core::document::overwrite_xml(&source, invalid.as_bytes(), SaveOptions::ALLOW_INVALID_SCHEMATRON).unwrap();
    assert!(overwritten.report.issues().iter().any(|i| !i.details.test.trim().is_empty()));
    assert_eq!(invalid, std::fs::read_to_string(&source).unwrap());
    let copied = save_xml(&output, invalid.as_bytes(), SaveOptions::ALLOW_INVALID_SCHEMATRON, ValidationProfile::Default).unwrap();
    assert!(copied.report.issues().iter().any(|i| !i.details.test.trim().is_empty()));
    assert!(fakt_core::document::overwrite_xml(&source, b"<broken>", SaveOptions::ALLOW_INVALID_SCHEMATRON).is_err());
    assert!(save_xml(&output, b"<broken>", SaveOptions::ALLOW_INVALID_SCHEMATRON, ValidationProfile::Default).is_err());
}

// --- Digitally signed PDFs: the unsigned test copy

use fakt_core::pdf_save::{has_pdf_digital_signature, is_eligible_signed_recovery, overwrite_pdf, save_unsigned_facturx_copy};
use fakt_core::{FaktError, IssueDetails, ValidationReport};

#[test]
fn unsigned_facturx_recovery_removes_signatures_and_preserves_source() {
    let dir = temp_dir("unsigned-recovery");
    let original_xml = mustang_invoice_xml("INV-UNSIGNED-RECOVERY");
    let signed = add_placeholder_signature(&non_compliant_facturx_pdf(&dir, &original_xml));
    let original_pdf = std::fs::read(&signed).unwrap();
    assert!(has_pdf_digital_signature(&signed).unwrap());

    let output = signed.with_file_name("invoice-invalid.pdf");
    let edited = original_xml.replace("INV-UNSIGNED-RECOVERY", "INV-UNSIGNED-EDITED");
    let result = save_unsigned_facturx_copy(&signed, edited.as_bytes(), &output, SaveOptions::ALLOW_INVALID_SCHEMATRON).unwrap();

    assert_eq!(std::path::absolute(&output).unwrap(), result.output_path);
    assert!(!has_pdf_digital_signature(&output).unwrap());
    assert_eq!(original_pdf, std::fs::read(&signed).unwrap());
    let extracted = String::from_utf8(fakt_core::pdf::extract_primary_xml(&output).unwrap()).unwrap();
    assert!(extracted.contains("INV-UNSIGNED-EDITED"));
    let doc = lopdf::Document::load(&output).unwrap();
    let catalog = doc.get_dictionary(catalog_id(&doc)).unwrap();
    assert!(catalog.get(b"Perms").is_err());
    let form = catalog.get(b"AcroForm").ok().map(|o| match o {
        lopdf::Object::Reference(id) => doc.get_dictionary(*id).unwrap(),
        o => o.as_dict().unwrap(),
    });
    assert!(form.is_none_or(|f| f.get(b"Fields").ok().and_then(|a| a.as_array().ok()).is_none_or(|a| a.is_empty())));
}

#[test]
fn unsigned_recovery_rejects_malformed_xml_and_preserves_existing_target() {
    let dir = temp_dir("unsigned-malformed");
    let signed = add_placeholder_signature(&non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-UNSIGNED-MALFORMED")));
    let output = signed.with_file_name("pre-existing-invalid.pdf");
    std::fs::write(&output, b"pre-existing output").unwrap();

    let failure = save_unsigned_facturx_copy(&signed, b"<broken>", &output, SaveOptions::ALLOW_INVALID_SCHEMATRON);
    assert!(matches!(failure, Err(FaktError::Facturx(_) | FaktError::SignedPdfSave { .. })), "{failure:?}");
    assert_eq!(b"pre-existing output".to_vec(), std::fs::read(&output).unwrap());
}

#[test]
fn unsigned_recovery_rejects_same_file_without_changing_signed_source() {
    let dir = temp_dir("unsigned-same-file");
    let signed = add_placeholder_signature(&non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-UNSIGNED-SAME-FILE")));
    let original = std::fs::read(&signed).unwrap();

    let failure =
        save_unsigned_facturx_copy(&signed, mustang_invoice_xml("INV-UNSIGNED-SAME-FILE-EDITED").as_bytes(), &signed, SaveOptions::ALLOW_INVALID_SCHEMATRON);
    assert!(matches!(failure, Err(FaktError::Facturx(_))), "{failure:?}");
    assert_eq!(original, std::fs::read(&signed).unwrap());
}

#[test]
fn signed_recovery_classifier_rejects_mixed_unrelated_blockers() {
    let digest = |r: &mut ValidationReport| {
        r.add(Severity::Error, ValidationLayer::Kaltblut, "VERAPDF-6.4.3-1", "signature digest failure", "/root/document[0]/AcroForm[0]/formFields[0]")
    };
    let mut eligible = ValidationReport::new();
    digest(&mut eligible);
    eligible.add_full(
        Severity::Error,
        ValidationLayer::FrCtc,
        "BR-FR-CO-03",
        "business rule",
        "invoice.xml",
        "",
        IssueDetails { source_location: "invoice.xml".into(), test: "not($typeCode = '262')".into(), role: "fatal".into() },
    );
    assert!(is_eligible_signed_recovery(&eligible));

    let mut mixed = ValidationReport::new();
    digest(&mut mixed);
    mixed.add(Severity::Error, ValidationLayer::Kaltblut, "BR-HYBRID-03", "unrelated container failure", "/root/document[0]/Catalog[0]");
    assert!(!is_eligible_signed_recovery(&mixed));
}

#[test]
fn unsigned_source_failure_does_not_become_signed_pdf_recovery_failure() {
    let dir = temp_dir("unsigned-failure");
    let pdf = non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-UNSIGNED-FAILURE"));
    let failure = overwrite_pdf(&pdf, b"<broken>", SaveOptions::ALLOW_INVALID_XML);
    assert!(matches!(failure, Err(FaktError::Facturx(_))), "{failure:?}");
}

#[test]
fn signed_placeholder_save_failure_is_not_offered_unsigned_recovery() {
    // Not in the Java suite; checked against the Java app: the placeholder signature's widget has
    // no /F and no appearance, so veraPDF also reports 6.3.2-1 and 6.3.3-1, which an unsigned
    // copy does not address, and the save fails as an ordinary failure.
    let dir = temp_dir("signed-save-failure");
    let signed = add_placeholder_signature(&non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-SIGNED-SAVE")));
    let before = std::fs::read(&signed).unwrap();
    let failure = overwrite_pdf(&signed, mustang_invoice_xml("INV-SIGNED-SAVE-EDITED").as_bytes(), SaveOptions::ALLOW_INVALID_SCHEMATRON);
    let Err(FaktError::Facturx(message)) = failure else { panic!("{failure:?}") };
    assert_eq!(message.code, Some(fakt_core::MessageCode::PDF_VALIDATION));
    for code in ["VERAPDF-6.3.2-1", "VERAPDF-6.3.3-1", "VERAPDF-6.4.3-1"] {
        assert!(message.text.contains(code), "{message}");
    }
    assert_eq!(before, std::fs::read(&signed).unwrap());
}

#[test]
fn signed_source_whose_only_pdf_failure_is_the_signature_offers_unsigned_recovery() {
    let dir = temp_dir("signed-save-recovery");
    let pdf = non_compliant_facturx_pdf(&dir, &mustang_invoice_xml("INV-SIGNED-ONLY"));
    let signed = add_placeholder_signature(&pdf);
    // A widget with a print flag and no area, so the signature digest is the only PDF failure.
    edit_pdf(&signed.clone(), &signed, |doc| {
        let page = *doc.get_pages().values().next().unwrap();
        let annots = doc.get_dictionary(page).unwrap().get(b"Annots").unwrap().as_array().unwrap().clone();
        let widget = annots[0].as_reference().unwrap();
        let w = doc.get_dictionary_mut(widget).unwrap();
        w.set("F", 4);
        w.set("Rect", vec![0.into(), 0.into(), 0.into(), 0.into()]);
    });
    match overwrite_pdf(&signed, mustang_invoice_xml("INV-SIGNED-ONLY-EDITED").as_bytes(), SaveOptions::ALLOW_INVALID_SCHEMATRON) {
        Err(FaktError::SignedPdfSave { source_pdf, report, .. }) => {
            assert_eq!(std::path::absolute(&signed).unwrap(), source_pdf);
            assert!(is_eligible_signed_recovery(&report));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn save_anyway_reembeds_well_formed_email_uriid_despite_xml_findings() {
    let dir = temp_dir("uriid-em");
    let original = mustang_invoice_xml("INV-URIID-EM");
    let pdf = non_compliant_facturx_pdf(&dir, &original);
    let edited = with_empty_header_delivery(&original.replace(
        "<ram:ID>SELLER-PRIVATE</ram:ID>",
        "<ram:URIUniversalCommunication><ram:URIID schemeID=\"EM\">billing@example.com</ram:URIID></ram:URIUniversalCommunication>",
    ));
    let edited_report = validate_xml(edited.as_bytes(), "edited.xml", ValidationProfile::Default, "");
    assert!(edited_report.has_blocking_errors(), "{}", edited_report.summary());

    let result = overwrite_pdf(&pdf, edited.as_bytes(), SaveOptions::ALLOW_INVALID_XML).unwrap();

    let embedded = String::from_utf8(fakt_core::pdf::extract_primary_xml(&pdf).unwrap()).unwrap();
    assert!(embedded.contains("schemeID=\"EM\""), "{embedded}");
    assert!(embedded.contains("billing@example.com"), "{embedded}");
    assert!(!has(&result.report, |i| i.layer == ValidationLayer::Kaltblut && i.blocking()), "{:?}", result.report.issues());
}

// --- The official samples, when a path to them is set (as the Java -Dfacturx.*.sample.pdf)

/// The sample named by `env` (as `FAKT_FACTURX_SAMPLE_PDF`), else `local-test-fixtures/<name>`;
/// `None` (the test passes without running) when the file is not there.
fn configured_sample(env: &str, name: &str) -> Option<std::path::PathBuf> {
    let path = std::env::var_os(env).filter(|v| !v.is_empty()).map(std::path::PathBuf::from).unwrap_or_else(|| Path::new("local-test-fixtures").join(name));
    if path.exists() {
        Some(path)
    } else {
        eprintln!("Set {env}=<path> to run this sample test.");
        None
    }
}

fn reembed_edited_id(sample: &Path, dir_name: &str, copy_name: &str, only_the_id_element: bool) {
    let dir = temp_dir(dir_name);
    let copy = dir.join(copy_name);
    std::fs::copy(sample, &copy).unwrap();
    let document = open(&copy, true).unwrap();
    let original = String::from_utf8(document.original_xml.clone()).unwrap();
    let id = document.summary.invoice_id.clone();
    let (edited, expected) = if only_the_id_element {
        let edited_id = format!("{id}-EDIT");
        let tag = format!("<ram:ID>{edited_id}</ram:ID>");
        (original.replace(&format!("<ram:ID>{id}</ram:ID>"), &tag), tag)
    } else {
        (original.replace(&id, "INV-EDITED"), "INV-EDITED".to_string())
    };
    let result = fakt_core::document::save_invoice(&document, edited.as_bytes()).unwrap();
    assert_eq!(copy, result.output_path);
    assert!(!result.report.has_blocking_errors(), "{}", result.report.summary());
    let extracted = String::from_utf8(fakt_core::pdf::extract_primary_xml(&copy).unwrap()).unwrap();
    assert!(extracted.contains(&expected));
}

#[test]
fn validates_official_facturx_sample_with_kaltblut_when_available() {
    let Some(sample) = configured_sample("FAKT_FACTURX_SAMPLE_PDF", "official-en16931-sample.pdf") else { return };
    let extracted = fakt_core::pdf::extract_primary_xml(&sample).unwrap();
    let report = fakt_core::pdf::validate_pdf(&sample, ValidationProfile::Default, "", None, None);
    assert!(!extracted.is_empty());
    assert!(has(&report, |i| i.layer == ValidationLayer::Kaltblut && i.code == "BR-HYBRID-01"), "{:?}", report.issues());
    assert!(!has(&report, |i| i.layer == ValidationLayer::Kaltblut && i.blocking()), "{:?}", report.issues());
}

#[test]
fn reembeds_edited_xml_in_official_sample_copy_when_available() {
    let Some(sample) = configured_sample("FAKT_FACTURX_SAMPLE_PDF", "official-en16931-sample.pdf") else { return };
    reembed_edited_id(&sample, "official-sample", "sample.pdf", false);
}

#[test]
fn saves_edited_xml_in_french_pilot_sample_when_mustang_cannot_rewrite_pdf() {
    let Some(sample) = configured_sample("FAKT_FACTURX_FRENCH_PILOT_SAMPLE_PDF", "french-pilot-sample.pdf") else { return };
    reembed_edited_id(&sample, "french-pilot-sample", "french-pilot-sample.pdf", true);
}

#[test]
fn reembeds_edited_xml_in_extended_sample_copy_when_available() {
    let Some(sample) = configured_sample("FAKT_FACTURX_EXTENDED_SAMPLE_PDF", "official-extended-sample.pdf") else { return };
    reembed_edited_id(&sample, "extended-sample", "extended-sample.pdf", true);
}
