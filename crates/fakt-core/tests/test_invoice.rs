//! Ported from `TestInvoiceTest` of the Java core.

use fakt_core::date::Date;
use fakt_core::decimal::Decimal;
use fakt_core::test_invoice::*;

fn d(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn day() -> Option<Date> {
    Date::new(2026, 12, 8)
}

fn discount(line: i32, amount: &str) -> fakt_core::Result<Adjustment> {
    Adjustment::new(false, line, d(amount), Some(d("20")))
}

fn line(description: &str, quantity: &str, price: &str, rate: &str) -> fakt_core::Result<Line> {
    Line::new(description, d(quantity), d(price), d(rate))
}

fn all_adjustments(country: Country) -> Vec<Adjustment> {
    let lines = country.sample_lines();
    vec![
        discount(0, "10.01").unwrap(),
        Adjustment::new(true, 0, d("3.330"), None).unwrap(),
        Adjustment::new(false, WHOLE_INVOICE, d("50.05"), Some(lines[0].vat_rate)).unwrap(),
        Adjustment::new(true, WHOLE_INVOICE, d("15.15"), Some(lines.last().unwrap().vat_rate)).unwrap(),
    ]
}

fn invoice(number: &str, lines: Vec<Line>, adjustments: Vec<Adjustment>) -> fakt_core::Result<TestInvoice> {
    TestInvoice::new(Country::France, Format::FacturxEn16931, Process::S1, false, number, day(), "", None, lines, adjustments)
}

/// ebInterface, FatturaPA and KSeF have neither a process nor an address in the Peppol network.
fn is_national(format: Format) -> bool {
    matches!(format, Format::EbInterface | Format::FatturaPa | Format::Ksef)
}

#[test]
fn every_offered_document_can_be_made() {
    let mut count = 0;
    for &country in Country::ALL {
        for &format in country.formats() {
            for credit in [false, true] {
                for process in processes(country, format, credit) {
                    for adjustments in [vec![], all_adjustments(country)] {
                        let invoice = TestInvoice::new(
                            country,
                            format,
                            process,
                            credit,
                            "TEST-20261208-0631",
                            day(),
                            "TEST-0000",
                            day().map(|d| d.plus_days(-30)),
                            country.sample_lines(),
                            adjustments,
                        )
                        .unwrap();
                        let xml = String::from_utf8(invoice.to_xml()).unwrap();
                        let ubl = [invoice.process.value(), format.specification()];
                        let ubl = ubl.into_iter().filter(|_| !is_national(format));
                        for value in ubl.chain(["TEST-20261208-0631"]) {
                            assert!(xml.contains(&format!(">{value}<")), "{country:?} {format:?}: without {value}");
                        }
                        count += 1;
                    }
                }
            }
        }
    }
    assert_eq!(226, count);
}

#[test]
fn totals_round_per_rate() {
    let totals = Totals::of(&Country::France.sample_lines(), &all_adjustments(Country::France), false);
    assert_eq!(vec![d("893.32"), d("124.50")], totals.line_amounts);
    assert_eq!(d("982.92"), totals.net);
    assert_eq!(d("176.33"), totals.tax);
    assert_eq!(d("1159.25"), totals.total);
    assert_eq!(d("1159.25"), totals.due);
    let paid = Totals::of(&Country::France.sample_lines(), &[], true);
    assert_eq!(d("1211.35"), paid.paid);
    assert_eq!("0.00", paid.due.to_plain_string());
}

#[test]
fn companies_belong_to_their_country() {
    let mut seen = std::collections::HashSet::new();
    for &country in Country::ALL {
        for company in [country.seller(), country.buyer()] {
            assert!(company.vat_id.starts_with(country.code()), "{}", company.vat_id);
            assert!(
                seen.insert(company.vat_id.to_string()) && seen.insert(format!("{}{}", company.street, company.city)) && seen.insert(company.name.to_string())
            );
            let digits: String = company.vat_id.chars().filter(|c| c.is_ascii_digit()).collect();
            assert!(has_valid_check_digits(country, &digits), "{}", company.vat_id);
            let pc = company.postal_code;
            let ok = match country {
                Country::Austria | Country::Belgium => pc.len() == 4 && pc.bytes().all(|b| b.is_ascii_digit()),
                Country::France | Country::Germany | Country::Italy | Country::Spain => pc.len() == 5 && pc.bytes().all(|b| b.is_ascii_digit()),
                Country::Poland => pc.len() == 6 && &pc[2..3] == "-",
                Country::UnitedKingdom => pc.contains(' '),
            };
            assert!(ok, "{pc}");
        }
    }
    assert_eq!("10 Example Street, London EC1A 1BB", Country::UnitedKingdom.seller().address(Country::UnitedKingdom));
    assert_eq!("Via dell'Esempio 10, 00184 Roma RM", Country::Italy.seller().address(Country::Italy));
}

fn digit(s: &str, i: usize) -> u64 {
    (s.as_bytes()[i] - b'0') as u64
}

fn weighted(s: &str, w: &[u64]) -> u64 {
    w.iter().enumerate().map(|(i, w)| digit(s, i) * w).sum()
}

fn luhn(s: &str) -> bool {
    let n = s.len();
    (0..n)
        .map(|i| {
            let x = digit(s, n - 1 - i) * (i as u64 % 2 + 1);
            x / 10 + x % 10
        })
        .sum::<u64>()
        % 10
        == 0
}

fn has_valid_check_digits(country: Country, s: &str) -> bool {
    match country {
        Country::France => luhn(&s[2..]) && s[..2].parse::<u64>().unwrap() == (12 + 3 * (s[2..].parse::<u64>().unwrap() % 97)) % 97,
        Country::Belgium => 97 - s[..8].parse::<u64>().unwrap() % 97 == s[8..].parse::<u64>().unwrap(),
        Country::Austria => {
            let mut sum = 4;
            for i in 0..7 {
                let t = digit(s, i) * (1 + i as u64 % 2);
                sum += t / 10 + t % 10;
            }
            s.len() == 8 && (sum + digit(s, 7)).is_multiple_of(10)
        }
        Country::Italy | Country::Spain => luhn(s),
        Country::Poland => weighted(s, &[6, 5, 7, 2, 3, 4, 5, 6, 7]) % 11 == digit(s, 9),
        Country::UnitedKingdom => (weighted(s, &[8, 7, 6, 5, 4, 3, 2]) + s[7..].parse::<u64>().unwrap()).is_multiple_of(97),
        Country::Germany => {
            let mut product = 10;
            for i in 0..8 {
                let sum = (digit(s, i) + product) % 10;
                product = 2 * (if sum == 0 { 10 } else { sum }) % 11;
            }
            (11 - product) % 10 == digit(s, 8)
        }
    }
}

fn refused<T: std::fmt::Debug>(message: &str, r: fakt_core::Result<T>) {
    let actual = r.unwrap_err().to_string();
    assert!(actual.contains(message), "{actual}");
}

#[test]
fn refuses_what_no_invoice_can_hold() {
    let sample = Country::France.sample_lines();
    refused("Invoice number", invoice("A B", sample.clone(), vec![]));
    refused("Description", line(" ", "1", "1", "20"));
    refused("Description", line("a\u{1}", "1", "1", "20"));
    refused("Quantity", line("a", "0", "1", "20"));
    refused("Quantity", line("a", "1.0001", "1", "20"));
    refused("Net price", line("a", "1", "100000", "20"));
    refused("Discount or charge", discount(0, "0.001"));
    refused("VAT rate", invoice("A", vec![line("a", "1", "1", "19").unwrap()], vec![]));
    refused("larger than its line", invoice("A", sample.clone(), vec![discount(1, "124.51").unwrap()]));
    refused("larger than the lines at 20 %", invoice("A", sample.clone(), vec![discount(WHOLE_INVOICE, "900.01").unwrap()]));
    refused(
        "not available",
        TestInvoice::new(Country::Spain, Format::XrechnungUbl, Process::Billing, false, "A", day(), "", None, Country::Spain.sample_lines(), vec![]),
    );
    refused("not valid", TestInvoice::new(Country::France, Format::FacturxEn16931, Process::S2, true, "A", day(), "B", day(), sample, vec![]));
    assert!(!is_valid_date(Format::PeppolBis, Date::new(1999, 12, 31)));
}

// --- Every offered document passes its own validation, on the last day of the 2.5 rules and the
// first day of the 2.6 rules (the reference day is an environment variable: these tests take turns).

static DAY_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn on_day(day: &str, check: impl FnOnce()) {
    let _guard = DAY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let before = std::env::var(fakt_core::registry::REFERENCE_DATE_ENV).ok();
    // SAFETY: the tests of this file that read the reference day hold DAY_LOCK.
    unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, day) };
    check();
    match before {
        Some(b) => unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, b) },
        None => unsafe { std::env::remove_var(fakt_core::registry::REFERENCE_DATE_ENV) },
    }
}

/// `ReferenceDays.problems`: the findings that are more than information, and those of the hybrid
/// container rules without the German relaxation.
fn problems(report: &fakt_core::ValidationReport, pdf: Option<&std::path::Path>) -> Vec<String> {
    let mut issues: Vec<fakt_core::ValidationIssue> = report.issues().to_vec();
    if let Some(pdf) = pdf {
        issues.extend(fakt_core::pdf::kaltblut_validate(pdf, false).unwrap().issues().iter().cloned());
    }
    issues
        .iter()
        .filter(|i| i.blocking() || i.fatal() || i.severity != fakt_core::Severity::Info)
        .map(|i| format!("{:?} {:?} {} {}", i.severity, i.layer, i.code, i.message))
        .collect()
}

fn check(invoice: &TestInvoice, name: &str, dir: &std::path::Path, problems_out: &mut Vec<String>) {
    use fakt_core::identity::HybridIdentity;
    let ubl = invoice.to_xml();
    let profile = invoice.format.validation_profile();
    let (xml, report, checked_pdf) = if invoice.format.container() == Container::Pdf {
        let pdf = dir.join("test.pdf");
        std::fs::write(&pdf, fakt_core::facturx_pdf::convert_to_facturx(&ubl).unwrap()).unwrap();
        let xml = fakt_core::pdf::extract_primary_xml(&pdf).unwrap();
        let report = fakt_core::pdf::validate_pdf(&pdf, profile, "", None, None);
        if invoice.format == Format::ZugferdXrechnung {
            let opened = fakt_core::document::open(&pdf, false).unwrap();
            if opened.format_name() != "XRechnung hybrid PDF" {
                problems_out.push(format!("{name}: opens as {}", opened.format_name()));
            }
        }
        (xml, report, Some(pdf))
    } else {
        let xml = if invoice.format.container() == Container::Cii {
            fakt_core::convert::convert_ubl_to_cii_content(std::path::Path::new("test.xml"), &ubl).unwrap().xml
        } else {
            ubl.clone()
        };
        let report = fakt_core::validate_xml(&xml, "test.xml", profile, "");
        (xml, report, None)
    };
    if fakt_core::registry::RuleSetVersions::of(&report).is_none() {
        problems_out.push(format!("{name}: the report does not say by which rules"));
    }
    for p in problems(&report, checked_pdf.as_deref()) {
        problems_out.push(format!("{name}: {p}"));
    }
    // The conversion must not lose or change what the form shows.
    let summary = fakt_core::document::summarize(&xml, &HybridIdentity::default()).unwrap();
    let totals = invoice.totals();
    // A correction of KSeF states what it takes away, and a credit note of FatturaPA has no amount that is due.
    let signed = |amount: Decimal| if invoice.format == Format::Ksef && invoice.credit_note { amount.negate() } else { amount };
    let payable = if summary.due_payable.is_empty() { &summary.grand_total } else { &summary.due_payable };
    let due: Option<Decimal> = payable.parse().ok();
    let tax: Option<Decimal> = summary.tax_total.parse().ok();
    if due != Some(signed(totals.due))
        || tax != Some(signed(totals.tax))
        || summary.currency != invoice.country.currency()
        || !summary.type_code.starts_with(invoice.format.type_code(invoice.credit_note))
    {
        problems_out.push(format!("{name}: summary {} {} {} {}", summary.type_code, summary.currency, summary.tax_total, summary.due_payable));
    }
    let text = String::from_utf8_lossy(&xml);
    let national = is_national(invoice.format);
    let mut values = vec![invoice.number.clone()];
    if !national {
        values.extend([invoice.process.value().to_string(), invoice.format.specification().to_string()]);
    }
    if summary.guideline_id != invoice.format.specification() {
        problems_out.push(format!("{name}: specification {}", summary.guideline_id));
    }
    for company in [invoice.country.seller(), invoice.country.buyer()] {
        values.extend([company.name, company.street].map(str::to_string));
        // KSeF has one line for the town and its postal code, and these formats write a number without its country.
        if invoice.format == Format::Ksef {
            values.push(format!("{} {}", company.postal_code, company.city));
        } else {
            values.extend([company.city, company.postal_code].map(str::to_string));
        }
        if !matches!(invoice.format, Format::FatturaPa | Format::Ksef) {
            values.push(company.vat_id.to_string());
        }
        if !national {
            values.push(company.endpoint_id.to_string());
        }
        if !company.legal_id.is_empty() {
            values.push(company.legal_id.to_string());
        }
    }
    for value in values {
        if !text.contains(&format!(">{value}<")) {
            problems_out.push(format!("{name}: without {value}"));
        }
    }
}

#[test]
fn every_offered_document_is_valid() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-every-offered", env!("CARGO_CRATE_NAME")));
    std::fs::create_dir_all(&dir).unwrap();
    let mut found: Vec<String> = Vec::new();
    for day in ["2027-01-03", "2027-01-04"] {
        on_day(day, || {
            let mut count = 0;
            for &country in Country::ALL {
                for &format in country.formats() {
                    for credit in [false, true] {
                        for process in processes(country, format, credit) {
                            for adjustments in [vec![], all_adjustments(country)] {
                                let n = adjustments.len();
                                let invoice = TestInvoice::new(
                                    country,
                                    format,
                                    process,
                                    credit,
                                    "TEST-20261208-0631",
                                    self::day(),
                                    "TEST-0000",
                                    self::day().map(|d| d.plus_days(-30)),
                                    country.sample_lines(),
                                    adjustments,
                                )
                                .unwrap();
                                let name = format!("{day} {country:?} {format:?} {process:?}{}{n}", if credit { " credit note " } else { " " });
                                check(&invoice, &name, &dir, &mut found);
                                count += 1;
                            }
                        }
                    }
                }
            }
            assert_eq!(226, count);
        });
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(Vec::<String>::new(), found);
}

/// Letters outside Latin-1 and the characters XML reserves reach the XML and the drawn page unchanged.
#[test]
fn text_survives_into_xml_and_page() {
    let description = "A & B <C> \"ł\" ß";
    let invoice = TestInvoice::new(
        Country::Germany,
        Format::ZugferdEn16931,
        Process::Billing,
        false,
        "T-1",
        day(),
        "",
        None,
        vec![line(description, "1.125", "12.3456", "19").unwrap()],
        vec![],
    )
    .unwrap();
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{}-text-survives", env!("CARGO_CRATE_NAME")));
    std::fs::create_dir_all(&dir).unwrap();
    let pdf = dir.join("text.pdf");
    std::fs::write(&pdf, fakt_core::facturx_pdf::convert_to_facturx(&invoice.to_xml()).unwrap()).unwrap();

    let xml = fakt_core::pdf::extract_primary_xml(&pdf).unwrap();
    let text = String::from_utf8(xml).unwrap();
    let doc = roxmltree::Document::parse(&text).unwrap();
    let name = doc
        .descendants()
        .find(|n| n.tag_name().name() == "Name" && n.parent().is_some_and(|p| p.tag_name().name() == "SpecifiedTradeProduct"))
        .and_then(|n| n.text())
        .unwrap();
    assert_eq!(description, name);
    // The page text, as pdftotext reads it in UTF-8 (xpdf on Windows writes Latin-1 unless asked; PDFBox's text stripper in the Java test).
    if let Ok(out) = std::process::Command::new("pdftotext").args(["-enc", "UTF-8", pdf.to_str().unwrap(), "-"]).output() {
        let page = String::from_utf8_lossy(&out.stdout);
        assert!(page.contains('ł'), "{page}");
        assert!(page.contains("Musterstraße 10"), "{page}");
    } else {
        eprintln!("pdftotext is not installed: the page text is not checked");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
