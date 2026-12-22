//! File > New test invoice (`TestInvoicePage`): what the form shows for what was typed, and the file
//! it makes. The page in `ui/testinvoice.js` sends the whole form on every change.

use std::path::Path;

use fakt_core::date::Date;
use fakt_core::decimal::Decimal;
use fakt_core::test_invoice::{self as ti, Adjustment, Country, Format, Line, Process, TestInvoice, Totals};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Form {
    pub country: String,
    pub format: String,
    pub process: String,
    pub credit_note: bool,
    pub number: String,
    pub issue_date: String,
    pub preceding_number: String,
    pub preceding_date: String,
    pub lines: Vec<LineInput>,
    pub adjustments: Vec<AdjustmentInput>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LineInput {
    pub description: String,
    pub quantity: String,
    pub price: String,
    pub rate: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AdjustmentInput {
    pub charge: bool,
    /// The index of a line, or -1 for the whole invoice.
    pub target: i32,
    pub amount: String,
    /// The whole invoice's rate; a line's own rate counts on a line.
    pub rate: String,
}

/// `TestInvoicePage.decimal`: a decimal with a point, as the XML writes it; `None` for anything else.
pub fn decimal(text: &str) -> Option<Decimal> {
    let t = text.trim();
    let (int, frac) = match t.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (t, None),
    };
    let digits = |s: &str, max: usize| (1..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(int, 6) || frac.is_some_and(|f| !digits(f, 6)) {
        return None;
    }
    t.parse().ok()
}

/// `TestInvoicePage.date`: `YYYY-MM-DD` from 2000 to 2099.
pub fn date(text: &str) -> Option<Date> {
    let d = Date::parse(text.trim());
    if ti::is_valid_date(d) { d } else { None }
}

/// `TestInvoicePage.money`: `#,##0.00` with a minus sign.
pub fn money(amount: &Decimal) -> String {
    let plain = amount.set_scale_half_even(2).to_plain_string();
    let (negative, plain) = match plain.strip_prefix('-') {
        Some(p) => (true, p.to_string()),
        None => (false, plain),
    };
    let (int, frac) = plain.split_once('.').unwrap_or((&plain, "00"));
    let mut grouped = String::new();
    for (i, c) in int.chars().enumerate() {
        if i > 0 && (int.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{}{grouped}.{frac}", if negative { "−" } else { "" })
}

fn country_of(id: &str) -> Country {
    Country::from_java_name(id).unwrap_or(Country::France)
}

fn rate_of(country: Country, text: &str) -> Decimal {
    let rates = country.vat_rates();
    rates.iter().find(|r| r.to_plain_string() == text).cloned().unwrap_or_else(|| rates[0])
}

/// What a country sets: its formats, VAT rates, note, companies and sample lines.
pub fn country_defaults(id: &str) -> Value {
    let country = country_of(id);
    let party = |title: &str, c: ti::Company| {
        json!({
            "title": title,
            "facts": [["Name", c.name], ["Address", c.address(country)], ["VAT ID", c.vat_id], ["Peppol ID", c.participant_id()]],
        })
    };
    json!({
        "country": country.java_name(),
        "countries": Country::ALL.iter().map(|c| json!({ "id": c.java_name(), "code": c.code(), "label": c.label() })).collect::<Vec<_>>(),
        "formats": country.formats().iter().map(|f| json!({ "id": f.java_name(), "label": f.label() })).collect::<Vec<_>>(),
        "vatRates": country.vat_rates().iter().map(|r| r.to_plain_string()).collect::<Vec<_>>(),
        "currency": country.currency(),
        "note": country.note(),
        "parties": [party("Seller", country.seller()), party("Buyer", country.buyer())],
        "sampleLines": country.sample_lines().iter().map(|l| json!({
            "description": l.description,
            "quantity": l.quantity.to_plain_string(),
            "price": l.net_price.to_plain_string(),
            "rate": l.vat_rate.to_plain_string(),
        })).collect::<Vec<_>>(),
    })
}

struct Read {
    lines: Vec<Line>,
    adjustments: Vec<Adjustment>,
    line_amounts: Vec<String>,
    adjustment_amounts: Vec<String>,
    invalid_lines: Vec<Value>,
    invalid_adjustments: Vec<bool>,
    message: Option<String>,
}

/// `readRows`: every row it can read; the first message of a row that cannot be used.
fn read_rows(country: Country, form: &Form) -> Read {
    let one = Decimal::new(1, 0);
    let quantity_message = "Quantity: above 0, up to 9,999, at most 3 decimals";
    let price_message = "Net price: above 0, up to 99,999.99, at most 4 decimals";
    let amount_message = "Discount or charge: above 0, up to 99,999.99, at most 2 decimals";
    let mut r = Read {
        lines: Vec::new(),
        adjustments: Vec::new(),
        line_amounts: Vec::new(),
        adjustment_amounts: Vec::new(),
        invalid_lines: Vec::new(),
        invalid_adjustments: Vec::new(),
        message: None,
    };
    for input in &form.lines {
        let rate = rate_of(country, &input.rate);
        let quantity = decimal(&input.quantity);
        let price = decimal(&input.price);
        // Each field is tried alone, so every wrong one is marked, not only the first.
        let bad_description = Line::new(&input.description, one, one, one).is_err();
        let bad_quantity = quantity.map_or(true, |q| Line::new("x", q, one, one).is_err());
        let bad_price = price.map_or(true, |p| Line::new("x", one, p, one).is_err());
        r.invalid_lines.push(json!({ "description": bad_description, "quantity": bad_quantity, "price": bad_price }));
        // The Java record checks the description, then the quantity, then the price.
        let read = match (quantity, price) {
            (Some(q), Some(p)) => Line::new(&input.description, q, p, rate).map_err(|e| e.to_string()),
            _ if bad_description => Err(Line::new(&input.description, one, one, one).err().map(|e| e.to_string()).unwrap_or_default()),
            _ if bad_quantity => Err(quantity_message.to_string()),
            _ => Err(price_message.to_string()),
        };
        match read {
            Ok(line) => {
                r.line_amounts.push(money(&line.amount()));
                r.lines.push(line);
            }
            Err(m) => {
                r.line_amounts.push("—".into());
                r.message.get_or_insert(m);
            }
        }
    }
    for input in &form.adjustments {
        let target = if input.target >= 0 && (input.target as usize) < form.lines.len() { input.target } else { ti::WHOLE_INVOICE };
        let rate = if target == ti::WHOLE_INVOICE { Some(rate_of(country, &input.rate)) } else { None };
        let read = match decimal(&input.amount) {
            Some(amount) => Adjustment::new(input.charge, target, amount, rate).map_err(|e| e.to_string()),
            None => Err(amount_message.to_string()),
        };
        r.invalid_adjustments.push(read.is_err());
        match read {
            Ok(a) => {
                r.adjustment_amounts.push(format!("{}{}", if a.charge { "" } else { "−" }, money(&a.amount)));
                r.adjustments.push(a);
            }
            Err(m) => {
                r.adjustment_amounts.push("—".into());
                r.message.get_or_insert(m);
            }
        }
    }
    r
}

fn build(country: Country, format: Format, process: Process, form: &Form, read: &Read) -> fakt_core::Result<TestInvoice> {
    TestInvoice::new(
        country,
        format,
        process,
        form.credit_note,
        &form.number,
        date(&form.issue_date),
        &form.preceding_number,
        date(&form.preceding_date),
        read.lines.clone(),
        read.adjustments.clone(),
    )
}

fn choices(form: &Form) -> (Country, Format, Vec<Process>, Process) {
    let country = country_of(&form.country);
    let format = Format::from_java_name(&form.format).filter(|f| country.formats().contains(f)).unwrap_or(country.formats()[0]);
    let offered = ti::processes(country, format, form.credit_note);
    let process = Process::from_java_name(&form.process).filter(|p| offered.contains(p)).unwrap_or(offered[0]);
    (country, format, offered, process)
}

/// `rebuildRows` and `refresh`: everything the page shows for the form as it is.
pub fn view(form: &Form) -> Value {
    let (country, format, offered, process) = choices(form);
    let read = read_rows(country, form);
    let complete = read.message.is_none();
    let totals = complete.then(|| Totals::of(&read.lines, &read.adjustments, process.already_paid()));
    let currency = format!(" {}", country.currency());
    let mut rows = Vec::new();
    if let Some(sums) = &totals {
        rows.push(json!({ "name": "Net", "value": money(&sums.net), "sum": false }));
        for vat in &sums.vat {
            rows.push(json!({
                "name": format!("VAT {} % on {}", vat.rate.to_plain_string(), money(&vat.taxable)),
                "value": money(&vat.tax),
                "sum": false,
            }));
        }
        rows.push(json!({ "name": "Total", "value": format!("{}{currency}", money(&sums.total)), "sum": true }));
        if process.already_paid() {
            rows.push(json!({ "name": "Paid", "value": format!("−{}", money(&sums.paid)), "sum": false }));
            rows.push(json!({ "name": "Amount due", "value": format!("{}{currency}", money(&sums.due)), "sum": true }));
        }
    }
    let number_valid = ti::is_valid_number(&form.number);
    let preceding_valid = !form.credit_note || ti::is_valid_number(&form.preceding_number);
    let preceding_date_valid = !form.credit_note || date(&form.preceding_date).is_some();
    let date_valid = date(&form.issue_date).is_some();
    let mut message = read.message.clone();
    if !number_valid {
        message = Some("Invoice number: 1 to 35 letters, digits or - + _ /".into());
    } else if !date_valid {
        message = Some("Issue date: use YYYY-MM-DD, from 2000 to 2099".into());
    } else if !preceding_valid {
        message = Some("Preceding invoice: 1 to 35 letters, digits or - + _ /".into());
    } else if !preceding_date_valid {
        message = Some("Preceding invoice date: use YYYY-MM-DD, from 2000 to 2099".into());
    } else if complete {
        if let Err(refused) = build(country, format, process, form, &read) {
            message = Some(refused.to_string());
        }
    }
    let go_to_field = message.is_some() && (!complete || !number_valid || !date_valid || !preceding_valid || !preceding_date_valid);
    let extension = format.container().extension();
    json!({
        "country": country.java_name(),
        "format": format.java_name(),
        "formats": country.formats().iter().map(|f| json!({ "id": f.java_name(), "label": f.label() })).collect::<Vec<_>>(),
        "process": process.java_name(),
        "processes": offered.iter().map(|p| json!({ "id": p.java_name(), "label": format!("{} · {}", p.label(), p.value()) })).collect::<Vec<_>>(),
        // One choice is no choice, but it still says what the XML will hold.
        "processLocked": offered.len() == 1,
        "currency": country.currency(),
        "lineAmounts": read.line_amounts,
        "adjustmentAmounts": read.adjustment_amounts,
        "invalid": {
            "number": !number_valid,
            "issueDate": !date_valid,
            "precedingNumber": !preceding_valid,
            "precedingDate": !preceding_date_valid,
            "lines": read.invalid_lines,
            "adjustments": read.invalid_adjustments,
        },
        "numberHint": if number_valid { "" } else { "1–35 letters, digits or - + _ /" },
        "dateHint": if date_valid { "YYYY-MM-DD" } else { "Use YYYY-MM-DD (2000–2099)" },
        "totals": rows,
        "message": message,
        "goToField": go_to_field,
        "canCreate": message.is_none(),
        // chooseTestInvoiceTarget
        "extension": extension,
        "defaultName": format!("{}{extension}", form.number.replace(['/', '+'], "-")),
        "filterName": strip_parenthesis(format.label()),
        "maxLines": ti::MAX_LINES,
        "maxAdjustments": ti::MAX_ADJUSTMENTS,
    })
}

/// `label().replaceFirst(" \\([^)]*\\)$", "")`.
fn strip_parenthesis(label: &str) -> String {
    if label.ends_with(')') {
        if let Some(i) = label.rfind(" (") {
            if !label[i + 2..label.len() - 1].contains(')') {
                return label[..i].to_string();
            }
        }
    }
    label.to_string()
}

/// `createTestInvoice`: the invoice in its format's container, written to `target`.
pub fn create(form: &Form, target: &Path) -> Result<Value, String> {
    let (country, format, _, process) = choices(form);
    let read = read_rows(country, form);
    if let Some(m) = read.message {
        return Err(m);
    }
    let invoice = build(country, format, process, form, &read).map_err(|e| e.to_string())?;
    let ubl = invoice.to_ubl();
    let bytes = match format.container() {
        ti::Container::Ubl => ubl,
        ti::Container::Cii => fakt_core::convert::convert_ubl_to_cii_content(Path::new("test-invoice.xml"), &ubl).map_err(|e| e.to_string())?.xml,
        ti::Container::Pdf => fakt_core::facturx_pdf::convert_to_facturx(&ubl).map_err(|e| e.to_string())?,
    };
    let path = crate::actions::write_generated_file(&bytes, target, format.container().extension()).map_err(|e| e.to_string())?;
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(json!({
        "path": path.display().to_string(),
        "announce": format!("Saved the test invoice as {name}."),
        "profile": if format.validation_profile() == fakt_core::ValidationProfile::FranceCtc { "FRANCE_CTC" } else { "DEFAULT" },
    }))
}

/// `newNumber`: TEST-yyyyMMdd-HHmmss in local time.
pub fn new_number() -> String {
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
        + java_compat::date::local_offset_seconds(now);
    let day = Date::from_epoch_day(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!("TEST-{:04}{:02}{:02}-{:02}{:02}{:02}", day.year, day.month, day.day, s / 3600, s / 60 % 60, s % 60)
}

/// Today and thirty days before it, in local time, for the issue date and the preceding invoice's date.
pub fn today_and_month_before() -> (String, String) {
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
        + java_compat::date::local_offset_seconds(now);
    let today = Date::from_epoch_day(secs.div_euclid(86_400));
    (today.to_string(), today.plus_days(-30).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form(country: &str) -> Form {
        let defaults = country_defaults(country);
        Form {
            country: country.into(),
            number: "TEST-1".into(),
            issue_date: "2026-12-08".into(),
            preceding_number: "TEST-0000".into(),
            preceding_date: "2026-11-08".into(),
            lines: defaults["sampleLines"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| LineInput {
                    description: l["description"].as_str().unwrap().into(),
                    quantity: l["quantity"].as_str().unwrap().into(),
                    price: l["price"].as_str().unwrap().into(),
                    rate: l["rate"].as_str().unwrap().into(),
                })
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn reads_decimals_and_dates_as_the_page_does() {
        assert_eq!(decimal(" 12.5 ").unwrap().to_plain_string(), "12.5");
        assert!(decimal("1,5").is_none());
        assert!(decimal("1234567").is_none());
        assert!(decimal(".5").is_none());
        assert!(decimal("1.").is_none());
        assert!(date("2026-02-30").is_none());
        assert!(date("1999-12-31").is_none());
        assert!(date("2099-12-31").is_some());
    }

    #[test]
    fn formats_money_with_groups_and_a_minus_sign() {
        assert_eq!(money(&"1234567.5".parse().unwrap()), "1,234,567.50");
        assert_eq!(money(&"-50".parse().unwrap()), "−50.00");
        assert_eq!(money(&"0".parse().unwrap()), "0.00");
    }

    #[test]
    fn shows_totals_for_the_french_sample() {
        let v = view(&form("FRANCE"));
        assert_eq!(v["format"], "FACTURX_EN16931");
        assert_eq!(v["canCreate"], true);
        assert_eq!(v["lineAmounts"], json!(["900.00", "124.50"]));
        let names: Vec<&str> = v["totals"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!(names[0], "Net");
        assert_eq!(*names.last().unwrap(), "Total");
        assert_eq!(v["defaultName"], "TEST-1.pdf");
        assert_eq!(v["extension"], ".pdf");
    }

    #[test]
    fn names_the_first_problem() {
        let mut f = form("GERMANY");
        f.number = "bad number".into();
        let v = view(&f);
        assert_eq!(v["message"], "Invoice number: 1 to 35 letters, digits or - + _ /");
        assert_eq!(v["numberHint"], "1–35 letters, digits or - + _ /");
        assert_eq!(v["goToField"], true);
        let mut f = form("GERMANY");
        f.lines[0].quantity = "0".into();
        let v = view(&f);
        assert_eq!(v["message"], "Quantity: above 0, up to 9,999, at most 3 decimals");
        assert_eq!(v["invalid"]["lines"][0]["quantity"], true);
        assert_eq!(v["lineAmounts"][0], "—");
        assert_eq!(v["totals"], json!([]));
        let mut f = form("GERMANY");
        f.adjustments.push(AdjustmentInput { charge: false, target: 1, amount: "500.00".into(), rate: String::new() });
        assert_eq!(view(&f)["message"], "A discount is larger than its line");
    }

    #[test]
    fn creates_each_container() {
        let dir = std::env::temp_dir().join(format!("fakt-test-invoice-view-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (country, format, ext) in [("FRANCE", "FACTURX_EN16931", "pdf"), ("GERMANY", "XRECHNUNG_CII", "xml"), ("BELGIUM", "PEPPOL_BIS", "xml")] {
            let mut f = form(country);
            f.format = format.into();
            let target = dir.join(format!("{country}.{ext}"));
            let made = create(&f, &target).unwrap();
            assert_eq!(made["announce"], format!("Saved the test invoice as {country}.{ext}."));
            let doc = fakt_core::document::open(&target, true).unwrap();
            assert_eq!(doc.summary.invoice_id, "TEST-1");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn makes_numbers_from_the_local_time() {
        let n = new_number();
        assert!(n.starts_with("TEST-20") && n.len() == "TEST-20261208-101010".len(), "{n}");
        assert!(ti::is_valid_number(&n));
    }
}
