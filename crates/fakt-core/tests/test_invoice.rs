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

#[test]
fn every_offered_document_can_be_made() {
    let mut count = 0;
    for &country in Country::ALL {
        for &format in country.formats() {
            for credit in [false, true] {
                for process in processes(country, format, credit) {
                    for adjustments in [vec![], all_adjustments(country)] {
                        let invoice = TestInvoice::new(country, format, process, credit, "TEST-20261208-0631", day(), "TEST-0000",
                            day().map(|d| d.plus_days(-30)), country.sample_lines(), adjustments).unwrap();
                        let xml = String::from_utf8(invoice.to_ubl()).unwrap();
                        for value in [invoice.process.value(), format.specification(), "TEST-20261208-0631"] {
                            assert!(xml.contains(&format!(">{value}<")), "{country:?} {format:?}: without {value}");
                        }
                        count += 1;
                    }
                }
            }
        }
    }
    assert_eq!(166, count);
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
            assert!(seen.insert(company.vat_id.to_string()) && seen.insert(format!("{}{}", company.street, company.city)) && seen.insert(company.name.to_string()));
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
    (0..n).map(|i| {
        let x = digit(s, n - 1 - i) * (i as u64 % 2 + 1);
        x / 10 + x % 10
    }).sum::<u64>() % 10 == 0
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
            s.len() == 8 && (sum + digit(s, 7)) % 10 == 0
        }
        Country::Italy | Country::Spain => luhn(s),
        Country::Poland => weighted(s, &[6, 5, 7, 2, 3, 4, 5, 6, 7]) % 11 == digit(s, 9),
        Country::UnitedKingdom => (weighted(s, &[8, 7, 6, 5, 4, 3, 2]) + s[7..].parse::<u64>().unwrap()) % 97 == 0,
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
    refused("not available", TestInvoice::new(Country::Spain, Format::XrechnungUbl, Process::Billing, false, "A", day(), "", None, Country::Spain.sample_lines(), vec![]));
    refused("not valid", TestInvoice::new(Country::France, Format::FacturxEn16931, Process::S2, true, "A", day(), "B", day(), sample, vec![]));
    assert!(!is_valid_date(Date::new(1999, 12, 31)));
}
