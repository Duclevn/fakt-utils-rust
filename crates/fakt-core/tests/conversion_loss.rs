//! Ported from `ConversionLossTest` of the Java core: what the conversions leave out is reported,
//! and nothing else is.

use std::path::Path;

use fakt_core::convert::{convert_cii_to_ubl_content, convert_ubl_to_cii_content, loss::content_lost_by_conversion};
use fakt_core::date::Date;
use fakt_core::test_invoice::*;

fn complete_ubl() -> String {
    std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/complete-ubl-invoice.xml")).expect("the fixture")
}

fn to_cii(ubl: &[u8]) -> Vec<u8> {
    convert_ubl_to_cii_content(Path::new("invoice.xml"), ubl).unwrap().xml
}

fn to_ubl(cii: &[u8]) -> Vec<u8> {
    convert_cii_to_ubl_content(Path::new("target/invoice.xml"), cii).unwrap().xml
}

fn lost(source: &[u8], converted: &[u8]) -> Vec<String> {
    content_lost_by_conversion(source, converted).unwrap()
}

fn lost_in_cii(ubl: &str) -> Vec<String> {
    lost(ubl.as_bytes(), &to_cii(ubl.as_bytes()))
        .into_iter()
        // A group is named with its text, which is long for a whole line.
        .map(|v| if v.starts_with("InvoiceLine/SubInvoiceLine: ") { "InvoiceLine/SubInvoiceLine".to_string() } else { v })
        .collect()
}

fn has(list: &[String], value: &str) -> bool {
    list.iter().any(|v| v == value)
}

#[test]
fn reports_exactly_what_an_invoice_with_every_business_term_loses() {
    let ubl = complete_ubl();
    let cii = to_cii(ubl.as_bytes());
    assert_eq!(
        vec!["InvoiceDocumentReference/ID: PREC-1", "InvoiceDocumentReference/IssueDate: 2025-11-01", "CardAccount/NetworkID: card-net"],
        lost(ubl.as_bytes(), &cii)
    );
    assert_eq!(vec!["SellerTradeParty/ID: seller-id-2", "ApplicableHeaderTradeSettlement/CreditorReferenceID: sepa-creditor"], lost(&cii, &to_ubl(&cii)));
}

#[test]
fn reports_a_lost_value_also_when_the_same_text_was_kept_elsewhere() {
    let ubl = complete_ubl();
    // The earlier invoice has the order's number, which the conversion keeps.
    assert!(has(&lost_in_cii(&ubl.replace("PREC-1", "order-id")), "InvoiceDocumentReference/ID: order-id"));
    // The seller's second identifier is the buyer's, which the conversion keeps. Of two equal
    // values, the one named lost is the later one.
    let cii = to_cii(ubl.replace("seller-id-2", "buyer-id").as_bytes());
    assert!(has(&lost(&cii, &to_ubl(&cii)), "BuyerTradeParty/GlobalID: buyer-id"));
}

#[test]
fn reports_nothing_for_the_test_invoices() {
    let date = Date::new(2026, 12, 8);
    for &country in Country::ALL {
        for &format in country.formats().iter().filter(|f| !matches!(f.container(), Container::EbInterface | Container::FatturaPa | Container::Ksef)) {
            for credit in [false, true] {
                let process = processes(country, format, credit)[0];
                let invoice = TestInvoice::new(
                    country,
                    format,
                    process,
                    credit,
                    "TEST-1",
                    date,
                    "TEST-0",
                    date,
                    country.sample_lines(),
                    vec![Adjustment::new(false, 0, "50.00".parse().unwrap(), None).unwrap()],
                )
                .unwrap();
                let ubl = invoice.to_xml();
                let cii = to_cii(&ubl);
                let name = format!("{country:?} {format:?} {credit}");
                assert_eq!(Vec::<String>::new(), lost(&ubl, &cii), "{name}");
                assert_eq!(Vec::<String>::new(), lost(&cii, &to_ubl(&cii)), "{name}");
            }
        }
    }
}

#[test]
fn reports_groups_by_name_even_when_their_values_occur_elsewhere() {
    let ubl = complete_ubl();
    let start = ubl.find("<cac:InvoiceLine>").unwrap() + "<cac:InvoiceLine>".len();
    let end = ubl.find("</cac:InvoiceLine>").unwrap();
    let nested = format!("{}<cac:SubInvoiceLine>{}</cac:SubInvoiceLine>{}", &ubl[..end], &ubl[start..end], &ubl[end..]);
    assert!(has(&lost_in_cii(&nested), "InvoiceLine/SubInvoiceLine"));
    // The same earlier invoice in the header and on a line: only the header's is kept.
    let item = start + ubl[start..].find("<cac:DocumentReference>").unwrap();
    assert!(item > start && item < end);
    let on_line = format!(
        "{}<cac:BillingReference><cac:InvoiceDocumentReference><cbc:ID>PREC-2</cbc:ID></cac:InvoiceDocumentReference></cac:BillingReference>{}",
        &ubl[..item],
        &ubl[item..]
    );
    assert!(has(&lost_in_cii(&on_line), "InvoiceLine/BillingReference: PREC-2"));
}

/// `two.replaceAll ("(<cbc:ID>A</cbc:ID>|<cbc:ID>B</cbc:ID>)\\s*<cbc:IssueDate>[^<]*</cbc:IssueDate>", "$1")`.
fn without_issue_dates(text: &str, ids: [&str; 2]) -> String {
    let mut out = text.to_string();
    for id in ids {
        let tag = format!("<cbc:ID>{id}</cbc:ID>");
        let mut from = 0;
        while let Some(i) = out[from..].find(&tag).map(|i| i + from) {
            let after = i + tag.len();
            let rest = &out[after..];
            let trimmed = rest.trim_start();
            if let Some(date) = trimmed.strip_prefix("<cbc:IssueDate>")
                && let Some(close) = date.find("</cbc:IssueDate>")
                && !date[..close].contains('<')
            {
                let cut = after + (rest.len() - trimmed.len()) + "<cbc:IssueDate>".len() + close + "</cbc:IssueDate>".len();
                out.replace_range(after..cut, "");
            }
            from = after;
        }
    }
    out
}

#[test]
fn tells_invoice_numbers_codes_and_schemes_apart() {
    let ubl = complete_ubl();
    for [a, b] in [["0004711", "4711"], ["2026.10", "2026.1"], ["INV 1042", "INV1042"]] {
        let two = ubl.replace("PREC-1", a).replace("PREC-2", b);
        assert!(has(&lost_in_cii(&two), &format!("InvoiceDocumentReference/ID: {a}")), "{a}");
        let undated = without_issue_dates(&two, [a, b]);
        assert!(!undated.contains("2025-11-01"), "{a}");
        let refused = fakt_core::facturx_pdf::convert_to_facturx(undated.as_bytes()).unwrap_err().to_string();
        assert!(refused.contains("several earlier invoices"), "{refused}");
    }
    assert!(has(&lost_in_cii(&ubl.replace("<cbc:ID>item-seller", "<cbc:ID schemeID=\"ZZ9\">item-seller")), "SellersItemIdentification/ID schemeID: ZZ9"));
    // The scheme of another identifier, even of one with the same text, does not stand in for it.
    for number in ["item-seller", "item-std"] {
        let lost = lost_in_cii(&ubl.replace("<cbc:ID>item-seller", &format!("<cbc:ID schemeID=\"0160\">{number}")));
        assert!(has(&lost, "SellersItemIdentification/ID schemeID: 0160") || has(&lost, "StandardItemIdentification/ID schemeID: 0160"), "{number}: {lost:?}");
    }
    assert!(has(&lost_in_cii(&ubl.replace("<cbc:ID>item-buyer", "<cbc:ID schemeID=\"0160\">item-buyer")), "BuyersItemIdentification/ID schemeID: 0160"));
    assert!(has(
        &lost_in_cii(&ubl.replace("<cbc:IssueDate>2026-01-02", "<cbc:CopyIndicator>true</cbc:CopyIndicator><cbc:IssueDate>2026-01-02")),
        "CopyIndicator: true"
    ));
    assert_eq!(lost_in_cii(&ubl), lost_in_cii(&ubl.replacen(">7.5</cbc:InvoicedQuantity>", ">007.50</cbc:InvoicedQuantity>", 1)));
    assert_eq!(lost_in_cii(&ubl), lost_in_cii(&ubl.replace("<cbc:IssueDate>2026-01-02", "<cbc:CopyIndicator>0</cbc:CopyIndicator><cbc:IssueDate>2026-01-02")));
    assert!(has(
        &lost_in_cii(
            &ubl.replace("line-cost</cbc:AccountingCost>", "line-cost</cbc:AccountingCost><cbc:FreeOfChargeIndicator>true</cbc:FreeOfChargeIndicator>")
        ),
        "InvoiceLine/FreeOfChargeIndicator: true"
    ));
    assert_eq!(lost_in_cii(&ubl), lost_in_cii(&ubl.replace("#AAI#note-1", "#INFO#note-1")));
    assert!(!lost_in_cii(&ubl.replace("card-net", "mapped-from-cii")).iter().any(|v| v.contains("NetworkID")));
    // BT-8: 35 in UBL is 29 in CII.
    let vat_date = ubl.replacen("<cbc:TaxPointDate>2026-01-04</cbc:TaxPointDate>", "", 1).replacen(
        "<cbc:EndDate>2026-01-06</cbc:EndDate>",
        "<cbc:EndDate>2026-01-06</cbc:EndDate><cbc:DescriptionCode>35</cbc:DescriptionCode>",
        1,
    );
    let cii = to_cii(vat_date.as_bytes());
    assert!(String::from_utf8_lossy(&cii).contains("DueDateTypeCode>29<"));
    assert_eq!(lost_in_cii(&ubl), lost_in_cii(&vat_date));
    let plain = to_cii(ubl.as_bytes());
    assert_eq!(lost(&plain, &to_ubl(&plain)), lost(&cii, &to_ubl(&cii)));
}

#[test]
fn says_why_a_cii_without_lines_cannot_become_ubl() {
    let cii = String::from_utf8(to_cii(complete_ubl().as_bytes())).unwrap();
    let first = cii.find("<ram:IncludedSupplyChainTradeLineItem>").unwrap();
    let last = cii.rfind("</ram:IncludedSupplyChainTradeLineItem>").unwrap() + "</ram:IncludedSupplyChainTradeLineItem>".len();
    let minimum = format!("{}{}", &cii[..first], &cii[last..]);
    let refused = convert_cii_to_ubl_content(Path::new("target/invoice.xml"), minimum.as_bytes()).unwrap_err().to_string();
    assert!(refused.starts_with("UBL needs at least one invoice line"), "{refused}");
}
