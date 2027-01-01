//! New test invoice. Keep a Form for edits and refresh its View after each change.
use crate::{Language, actions};
use fakt_core::date::Date;
use fakt_core::decimal::Decimal;
use fakt_core::test_invoice::{self as ti, Adjustment, Line, TestInvoice, Totals};
use std::path::{Path, PathBuf};
pub use ti::{Country, Format, MAX_ADJUSTMENTS, MAX_LINES, Process, WHOLE_INVOICE};

#[derive(Debug, Clone)]
pub struct Form {
    pub country: Country,
    pub format: Format,
    pub process: Process,
    pub credit_note: bool,
    pub number: String,
    pub issue_date: String,
    pub preceding_number: String,
    pub preceding_date: String,
    pub lines: Vec<LineInput>,
    pub adjustments: Vec<AdjustmentInput>,
}

#[derive(Debug, Clone, Default)]
pub struct LineInput {
    pub description: String,
    pub quantity: String,
    pub price: String,
    pub rate: String,
}

#[derive(Debug, Clone, Default)]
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

/// `TestInvoicePage.date`: `YYYY-MM-DD` within the years the format takes.
pub fn date(format: Format, text: &str) -> Option<Date> {
    let text = text.trim();
    if !text.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        return None;
    }
    let d = Date::parse(text);
    if ti::is_valid_date(format, d) { d } else { None }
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

fn rate_of(country: Country, text: &str) -> Decimal {
    let rates = country.vat_rates();
    rates.iter().find(|r| r.to_plain_string() == text).cloned().unwrap_or_else(|| rates[0])
}

fn samples(country: Country) -> Vec<LineInput> {
    country
        .sample_lines()
        .into_iter()
        .map(|l| LineInput {
            description: l.description,
            quantity: l.quantity.to_plain_string(),
            price: l.net_price.to_plain_string(),
            rate: l.vat_rate.to_plain_string(),
        })
        .collect()
}

impl Default for Form {
    fn default() -> Self {
        Self::new(Country::France)
    }
}

impl Form {
    pub fn new(country: Country) -> Self {
        let format = country.formats()[0];
        let (issue_date, preceding_date) = today_and_month_before();
        Self {
            country,
            format,
            process: ti::processes(country, format, false)[0],
            credit_note: false,
            number: new_number(),
            issue_date,
            preceding_date,
            preceding_number: "TEST-0000".into(),
            lines: samples(country),
            adjustments: Vec::new(),
        }
    }

    /// Preserve edited lines. Standard, zero and reduced rates follow the new country.
    pub fn change_country(&mut self, country: Country) {
        let previous = self.country;
        let rates = country.vat_rates();
        let lower = country.sample_lines().last().unwrap().vat_rate;
        let translate = |value: &mut String| {
            let rate = rate_of(previous, value);
            *value = if rate == previous.vat_rates()[0] {
                rates[0]
            } else if rate.signum() == 0 {
                *rates.last().unwrap()
            } else {
                lower
            }
            .to_plain_string();
        };
        for line in &mut self.lines {
            translate(&mut line.rate);
        }
        for adjustment in &mut self.adjustments {
            translate(&mut adjustment.rate);
        }
        if self.lines.is_empty() {
            self.lines = samples(country);
        }
        self.country = country;
        self.format = country.formats()[0];
        self.process = choices(self).2;
    }

    pub fn add_line(&mut self, lang: Language) {
        if self.lines.len() >= MAX_LINES {
            return;
        }
        let rates = self.country.vat_rates();
        let rate = rates.iter().find(|rate| self.lines.iter().all(|l| rate_of(self.country, &l.rate) != **rate)).unwrap_or(&rates[0]);
        self.lines.push(LineInput {
            description: lang.format("item", &[&(self.lines.len() + 1).to_string()]),
            quantity: "1".into(),
            price: "100.00".into(),
            rate: rate.to_plain_string(),
        });
    }

    pub fn add_adjustment(&mut self, charge: bool) {
        if self.adjustments.len() >= MAX_ADJUSTMENTS || self.lines.is_empty() {
            return;
        }
        self.adjustments.push(AdjustmentInput {
            charge,
            target: WHOLE_INVOICE,
            amount: if charge { "15.00" } else { "50.00" }.into(),
            rate: self.lines[0].rate.clone(),
        });
    }

    pub fn remove_line(&mut self, index: usize) {
        if self.lines.len() <= 1 || index >= self.lines.len() {
            return;
        }
        self.lines.remove(index);
        self.adjustments.retain_mut(|a| {
            if a.target == index as i32 {
                return false;
            }
            if a.target > index as i32 {
                a.target -= 1;
            }
            true
        });
    }
}

#[derive(Debug, Clone)]
pub struct Defaults {
    pub country: Country,
    pub countries: Vec<(Country, &'static str)>,
    pub formats: &'static [Format],
    pub vat_rates: Vec<String>,
    pub currency: &'static str,
    pub note: String,
    pub parties: [Party; 2],
    pub sample_lines: Vec<LineInput>,
}

#[derive(Debug, Clone)]
pub struct Party {
    pub title: &'static str,
    pub facts: [(&'static str, String); 4],
}

pub fn country_defaults(lang: Language, country: Country) -> Defaults {
    let party = |title: &str, c: ti::Company| Party {
        title: lang.text(title),
        facts: [
            (lang.text("name"), c.name.into()),
            (lang.text("address"), c.address(country)),
            (lang.text("vat.id"), c.vat_id.into()),
            (lang.text("peppol.id"), c.participant_id()),
        ],
    };
    let countries = Country::ALL
        .iter()
        .map(|&c| (c, if lang == Language::En { c.label() } else { crate::code_lists::country_name(lang, c.code()).unwrap_or(c.label()) }))
        .collect();
    let note = if lang == Language::En || country.note().is_empty() { country.note().into() } else { lang.format("domestic", &["AEAT"]) };
    Defaults {
        country,
        countries,
        formats: country.formats(),
        vat_rates: country.vat_rates().iter().map(|r| r.to_plain_string()).collect(),
        currency: country.currency(),
        note,
        parties: [party("seller", country.seller()), party("buyer", country.buyer())],
        sample_lines: samples(country),
    }
}

#[derive(Debug, Clone)]
pub struct InvalidLine {
    pub description: bool,
    pub quantity: bool,
    pub price: bool,
}
#[derive(Debug, Clone)]
pub struct Invalid {
    pub number: bool,
    pub issue_date: bool,
    pub preceding_number: bool,
    pub preceding_date: bool,
    pub lines: Vec<InvalidLine>,
    pub adjustments: Vec<bool>,
}

struct Read {
    lines: Vec<Line>,
    adjustments: Vec<Adjustment>,
    line_amounts: Vec<String>,
    adjustment_amounts: Vec<String>,
    invalid_lines: Vec<InvalidLine>,
    invalid_adjustments: Vec<bool>,
    message: Option<String>,
}

/// `readRows`: every row it can read; the first message of a row that cannot be used.
fn read_rows(lang: Language, country: Country, form: &Form) -> Read {
    let one = Decimal::new(1, 0);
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
        let bad_quantity = quantity.is_none_or(|q| Line::new("x", q, one, one).is_err());
        let bad_price = price.is_none_or(|p| Line::new("x", one, p, one).is_err());
        r.invalid_lines.push(InvalidLine { description: bad_description, quantity: bad_quantity, price: bad_price });
        let read = quantity.zip(price).and_then(|(q, p)| Line::new(&input.description, q, p, rate).ok());
        match read {
            Some(line) => {
                r.line_amounts.push(money(&line.amount()));
                r.lines.push(line);
            }
            None => {
                let m = lang
                    .text(if bad_description {
                        "test.invoice.description.range"
                    } else if bad_quantity {
                        "test.invoice.quantity.range"
                    } else {
                        "test.invoice.price.range"
                    })
                    .into();
                r.line_amounts.push("—".into());
                r.message.get_or_insert(m);
            }
        }
    }
    for input in &form.adjustments {
        let target = if input.target >= 0 && (input.target as usize) < form.lines.len() { input.target } else { ti::WHOLE_INVOICE };
        let rate = if target == ti::WHOLE_INVOICE { Some(rate_of(country, &input.rate)) } else { None };
        let read = decimal(&input.amount).and_then(|amount| Adjustment::new(input.charge, target, amount, rate).ok());
        r.invalid_adjustments.push(read.is_none());
        match read {
            Some(a) => {
                r.adjustment_amounts.push(format!("{}{}", if a.charge { "" } else { "−" }, money(&a.amount)));
                r.adjustments.push(a);
            }
            None => {
                let m = lang.text("test.invoice.adjustment.range").into();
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
        date(format, &form.issue_date),
        &form.preceding_number,
        date(format, &form.preceding_date),
        read.lines.clone(),
        read.adjustments.clone(),
    )
}

fn choices(form: &Form) -> (Format, Vec<Process>, Process) {
    let formats = form.country.formats();
    let format = if formats.contains(&form.format) { form.format } else { formats[0] };
    let offered = ti::processes(form.country, format, form.credit_note);
    let process = if offered.contains(&form.process) { form.process } else { offered[0] };
    (format, offered, process)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TotalKind {
    Net,
    Vat(Decimal),
    Total,
    Paid,
    Due,
}
#[derive(Debug, Clone)]
pub struct TotalRow {
    pub kind: TotalKind,
    pub name: String,
    pub value: String,
    pub sum: bool,
}

#[derive(Debug, Clone)]
pub struct View {
    pub country: Country,
    pub format: Format,
    pub process: Process,
    pub processes: Vec<(Process, String)>,
    pub line_amounts: Vec<String>,
    pub adjustment_amounts: Vec<String>,
    pub invalid: Invalid,
    pub number_hint: &'static str,
    pub date_hint: String,
    pub totals: Vec<TotalRow>,
    pub message: Option<String>,
    pub go_to_field: bool,
    pub extension: &'static str,
    pub default_name: String,
    pub filter_name: String,
}

impl View {
    pub fn can_create(&self) -> bool {
        self.message.is_none()
    }

    /// Keep the previous rows in place during an incomplete edit, as TestInvoicePage does.
    pub fn refresh(&mut self, lang: Language, form: &Form) {
        let mut next = view(lang, form);
        if next.totals.is_empty() {
            next.totals = std::mem::take(&mut self.totals);
            for row in &mut next.totals {
                row.value = "—".into();
                if let TotalKind::Vat(rate) = row.kind {
                    row.name = lang.format("vat.total", &[&rate.to_plain_string(), "—"]);
                }
            }
        }
        *self = next;
    }
}

pub fn view(lang: Language, form: &Form) -> View {
    evaluate(lang, form).0
}

// Use the same typed invoice for the preview's validation and the final write.
fn evaluate(lang: Language, form: &Form) -> (View, Option<TestInvoice>) {
    let mut invoice = None;
    let country = form.country;
    let (format, offered, process) = choices(form);
    let read = read_rows(lang, country, form);
    let mut totals = Vec::new();
    let mut problem = read.message.clone();
    let mut go_to_field = problem.is_some();
    if problem.is_none() {
        let sums = Totals::of(&read.lines, &read.adjustments, process.already_paid());
        let mut add = |kind, name: String, value: String| totals.push(TotalRow { kind, name, value, sum: matches!(kind, TotalKind::Total | TotalKind::Due) });
        add(TotalKind::Net, lang.text("net").into(), money(&sums.net));
        for v in &sums.vat {
            add(TotalKind::Vat(v.rate), lang.format("vat.total", &[&v.rate.to_plain_string(), &money(&v.taxable)]), money(&v.tax));
        }
        let currency = country.currency();
        add(TotalKind::Total, lang.text("total").into(), format!("{} {currency}", money(&sums.total)));
        if process.already_paid() {
            add(TotalKind::Paid, lang.text("paid").into(), format!("−{}", money(&sums.paid)));
            add(TotalKind::Due, lang.text("amount.due").into(), format!("{} {currency}", money(&sums.due)));
        }
        match build(country, format, process, form, &read) {
            Ok(valid) => invoice = Some(valid),
            Err(e) => {
                use fakt_core::MessageCode::{TEST_DISCOUNT, TEST_LATIN_DESCRIPTION};
                problem = Some(match (e.code(), e.params()) {
                    (Some(TEST_DISCOUNT), []) => lang.text("test.invoice.discount.line").into(),
                    (Some(TEST_DISCOUNT), [rate]) => lang.format("test.invoice.discount.rate", &[rate]),
                    (Some(TEST_LATIN_DESCRIPTION), _) => crate::core_messages::text(lang, "core.TEST_LATIN_DESCRIPTION").into(),
                    _ => crate::core_messages::detailed_error(lang, &e),
                });
            }
        }
    }
    let invalid = Invalid {
        number: !ti::is_valid_number(format, &form.number),
        issue_date: date(format, &form.issue_date).is_none(),
        preceding_number: form.credit_note && !ti::is_valid_number(format, &form.preceding_number),
        preceding_date: form.credit_note && date(format, &form.preceding_date).is_none(),
        lines: read.invalid_lines,
        adjustments: read.invalid_adjustments,
    };
    let fatturapa = format == Format::FatturaPa;
    let (first, last) = ti::years(format);
    let years = [&*first.to_string(), &*last.to_string()];
    for (bad, key) in [
        (invalid.number, if fatturapa { "invoice.number.fatturapa" } else { "invoice.number.1.to.35.letters.digits" }),
        (invalid.issue_date, "issue.date.use.yyyy.mm.dd.from"),
        (invalid.preceding_number, if fatturapa { "preceding.invoice.fatturapa" } else { "preceding.invoice.1.to.35.letters.digits" }),
        (invalid.preceding_date, "preceding.invoice.date.use.yyyy.mm.dd"),
    ] {
        if bad {
            problem = Some(lang.format(key, &years));
            go_to_field = true;
            break;
        }
    }
    let number_hint = match (invalid.number, fatturapa) {
        (false, _) => "",
        (true, false) => lang.text("1.35.letters.digits.or"),
        (true, true) => lang.text("number.hint.fatturapa"),
    };
    let date_hint = if invalid.issue_date { lang.format("date.hint", &years) } else { lang.text("date.format").into() };
    let extension = format.container().extension();
    let process_name = |p: Process| {
        let name = lang.text(&format!("process.{}", p.java_name()));
        if p.value().is_empty() { name.to_string() } else { format!("{name} · {}", p.value()) }
    };
    let processes = offered.into_iter().map(|p| (p, process_name(p))).collect();
    (
        View {
            country,
            format,
            process,
            processes,
            line_amounts: read.line_amounts,
            adjustment_amounts: read.adjustment_amounts,
            invalid,
            number_hint,
            date_hint,
            totals,
            message: problem,
            go_to_field,
            extension,
            default_name: format!("{}{extension}", form.number.replace(['/', '+'], "-")),
            filter_name: strip_parenthesis(format.label()),
        },
        invoice,
    )
}

/// `label().replaceFirst(" \\([^)]*\\)$", "")`.
fn strip_parenthesis(label: &str) -> String {
    label.strip_suffix(')').and_then(|s| s.rsplit_once(" (")).filter(|(_, suffix)| !suffix.contains(')')).map_or(label, |(name, _)| name).to_string()
}

#[derive(Debug, Clone)]
pub struct Created {
    pub path: PathBuf,
    pub announce: String,
    pub profile: fakt_core::ValidationProfile,
    /// What was written, to tell the file from one that takes its name later.
    pub bytes: Vec<u8>,
}

pub fn create(lang: Language, form: &Form, target: &Path, open_files: &[PathBuf]) -> fakt_core::Result<Created> {
    create_if(lang, form, target, open_files, &|| true)
}

/// [`create`], which asks `may_write` right before the file gets its name.
pub fn create_if(lang: Language, form: &Form, target: &Path, open_files: &[PathBuf], may_write: &dyn Fn() -> bool) -> fakt_core::Result<Created> {
    let (state, invoice) = evaluate(lang, form);
    if let Some(reason) = state.message {
        return Err(fakt_core::FaktError::Facturx(reason.into()));
    }
    let place = actions::Place::of(lang, target, state.extension, open_files)?;
    let invoice = invoice.expect("a complete form has a validated invoice");
    let format = state.format;
    let created = invoice.to_xml();
    let bytes = match format.container() {
        ti::Container::Ubl | ti::Container::EbInterface | ti::Container::FatturaPa | ti::Container::Ksef => created,
        ti::Container::Cii => fakt_core::convert::convert_ubl_to_cii_content(Path::new("test-invoice.xml"), &created)?.xml,
        ti::Container::Pdf => fakt_core::facturx_pdf::convert_to_facturx_in(&created, lang.of_pages())?,
    };

    let file = place.staged(lang, &bytes)?;
    let path = place.publish(lang, file, may_write)?;
    let announce = lang.format("saved.the.test.invoice.as.format", &[&path.file_name().unwrap().to_string_lossy()]);
    Ok(Created { path, announce, profile: format.validation_profile(), bytes })
}

/// `newNumber`: TEST-yyyyMMdd-HHmmss in local time.
pub fn new_number() -> String {
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + java_compat::date::local_offset_seconds(now);
    let day = Date::from_epoch_day(secs.div_euclid(86_400));
    let s = secs.rem_euclid(86_400);
    format!("TEST-{:04}{:02}{:02}-{:02}{:02}{:02}", day.year, day.month, day.day, s / 3600, s / 60 % 60, s % 60)
}

/// The time of day here, such as "14:05".
pub fn time_of_day() -> String {
    let now = std::time::SystemTime::now();
    let since = now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let minutes = (since + java_compat::date::local_offset_seconds(now)).div_euclid(60);
    format!("{:02}:{:02}", minutes.div_euclid(60).rem_euclid(24), minutes.rem_euclid(60))
}

/// Today and thirty days before it, in local time, for the issue date and the preceding invoice's date.
pub fn today_and_month_before() -> (String, String) {
    let now = std::time::SystemTime::now();
    let secs = now.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) + java_compat::date::local_offset_seconds(now);
    let today = Date::from_epoch_day(secs.div_euclid(86_400));
    (today.to_string(), today.plus_days(-30).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    use Language::En;
    fn form(country: &str) -> Form {
        let mut f = Form::new(Country::from_java_name(country).unwrap());
        f.number = "TEST-1".into();
        f.issue_date = "2026-12-08".into();
        f
    }
    #[test]
    fn reads_decimals_and_dates_as_the_page_does() {
        assert_eq!(decimal(" 12.5 ").unwrap().to_plain_string(), "12.5");
        assert!(decimal("1,5").is_none());
        assert!(decimal("1234567").is_none());
        assert!(decimal(".5").is_none());
        assert!(decimal("1.").is_none());
        let day = |text| date(Format::PeppolBis, text);
        assert!(day("2026-02-30").is_none());
        assert!(day("1999-12-31").is_none());
        assert!(day("2099-12-31").is_some());
        assert!(date(Format::Ksef, "2049-01-01").is_none());
    }

    #[test]
    fn formats_money_with_groups_and_a_minus_sign() {
        assert_eq!(money(&"1234567.5".parse().unwrap()), "1,234,567.50");
        assert_eq!(money(&"-50".parse().unwrap()), "−50.00");
        assert_eq!(money(&"0".parse().unwrap()), "0.00");
    }

    #[test]
    fn shows_totals_for_the_french_sample() {
        let v = view(En, &form("FRANCE"));
        assert_eq!(v.format, Format::FacturxEn16931);
        assert!(v.message.is_none());
        assert_eq!(v.line_amounts, ["900.00", "124.50"]);
        let names: Vec<&str> = v.totals.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names[0], "Net");
        assert_eq!(*names.last().unwrap(), "Total");
        assert_eq!(v.default_name, "TEST-1.pdf");
        assert_eq!(v.extension, ".pdf");
    }

    #[test]
    fn names_the_first_problem() {
        let mut f = form("GERMANY");
        f.number = "bad number".into();
        let v = view(En, &f);
        assert_eq!(v.message.as_deref().unwrap(), "Invoice number: 1 to 35 letters, digits or - + _ /");
        assert_eq!(v.number_hint, "1–35 letters, digits or - + _ /");
        assert!(v.go_to_field);
        let mut f = form("GERMANY");
        f.lines[0].quantity = "0".into();
        let v = view(En, &f);
        assert_eq!(v.message.as_deref().unwrap(), "Quantity: above 0, up to 9,999, at most 3 decimals");
        assert!(v.invalid.lines[0].quantity);
        assert_eq!(v.line_amounts[0], "—");
        assert!(v.totals.is_empty());
        let mut f = form("GERMANY");
        f.adjustments.push(AdjustmentInput { charge: false, target: 1, amount: "500.00".into(), rate: String::new() });
        assert_eq!(view(En, &f).message.as_deref().unwrap(), "A discount is larger than its line");
        f.adjustments[0].target = ti::WHOLE_INVOICE;
        f.adjustments[0].amount = "1100.00".into();
        f.adjustments[0].rate = "19".into();
        assert_eq!(view(Language::Fr, &f).message.as_deref(), Some("La remise dépasse le montant des lignes à 19 % de TVA"));
    }

    #[test]
    fn tells_what_fatturapa_and_ksef_take() {
        let problem = |form: &Form| view(En, form).message.unwrap();
        let mut italian = form("ITALY");
        assert_eq!((italian.format, view(En, &italian).message), (Format::FatturaPa, None));
        italian.number = "TEST-20261208-1010101".into();
        assert_eq!(problem(&italian), "Invoice number: 1 to 20 letters, digits or - + _ /, with at least one digit");
        assert_eq!(view(En, &italian).number_hint, "1–20 letters, digits or - + _ /, with at least one digit");
        italian.number = "TEST-1".into();
        italian.lines[0].description = "Zażółć".into();
        assert_eq!(problem(&italian), "FatturaPA takes the letters of Western Europe only, and no € sign.");
        assert!(view(Language::De, &italian).message.unwrap().starts_with("FatturaPA akzeptiert nur"));
        let mut polish = form("POLAND");
        assert_eq!((polish.format, view(En, &polish).message), (Format::Ksef, None));
        polish.issue_date = "2049-01-01".into();
        assert_eq!(problem(&polish), "Issue date: use YYYY-MM-DD, from 2017 to 2048");
        assert_eq!(view(En, &polish).date_hint, "Use YYYY-MM-DD (2017–2048)");
        polish.format = Format::PeppolBis;
        assert_eq!(view(En, &polish).message, None);
    }

    #[test]
    fn creates_each_container() {
        let dir = std::env::temp_dir().join(format!("fakt-test-invoice-view-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (country, format, ext) in [
            ("FRANCE", "FACTURX_EN16931", "pdf"),
            ("GERMANY", "XRECHNUNG_CII", "xml"),
            ("BELGIUM", "PEPPOL_BIS", "xml"),
            ("AUSTRIA", "EBINTERFACE", "xml"),
            ("ITALY", "FATTURAPA", "xml"),
            ("POLAND", "KSEF", "xml"),
        ] {
            let mut f = form(country);
            f.format = Format::from_java_name(format).unwrap();
            let target = dir.join(format!("{country}.{ext}"));
            let made = create(En, &f, &target, &[]).unwrap();
            assert_eq!(made.announce, format!("Saved the test invoice as {country}.{ext}."));
            let doc = fakt_core::document::open(&target, true).unwrap();
            assert_eq!(doc.summary.invoice_id, "TEST-1");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn makes_numbers_from_the_local_time() {
        let n = new_number();
        assert!(n.starts_with("TEST-20") && n.len() == "TEST-20261208-101010".len(), "{n}");
        assert!(ti::is_valid_number(Format::PeppolBis, &n));
    }

    #[test]
    fn invalid_edit_keeps_totals_and_marks_each_field() {
        let mut f = form("FRANCE");
        let mut v = view(En, &f);
        let count = v.totals.len();
        f.lines[0].description.clear();
        f.lines[0].price.clear();
        v.refresh(En, &f);
        assert!(v.invalid.lines[0].description && v.invalid.lines[0].price);
        assert_eq!(v.totals.len(), count);
        assert!(v.totals.iter().all(|r| r.value == "—"));
        assert_eq!(v.message.as_deref(), Some("Description: 1 to 100 characters"));
        assert!(date(Format::PeppolBis, "2026-+1-02").is_none());
    }
    #[test]
    fn choices_and_defaults_cover_all_countries_and_languages() {
        for lang in Language::ALL {
            for &country in Country::ALL {
                let defaults = country_defaults(lang, country);
                let mut f = Form::new(country);
                for &format in defaults.formats {
                    f.format = format;
                    for credit in [true, false] {
                        f.credit_note = credit;
                        let state = view(lang, &f);
                        assert!(state.message.is_none(), "{:?}", state.message);
                        assert_eq!(state.extension, format.container().extension());
                        assert!(state.processes.iter().any(|(p, _)| *p == state.process));
                    }
                }
            }
        }
    }

    #[test]
    fn changes_country_and_keeps_line_relationships() {
        let mut f = form("FRANCE");
        f.add_line(En);
        f.add_adjustment(false);
        f.adjustments[0].target = 1;
        f.add_adjustment(true);
        f.adjustments[1].target = 2;
        f.remove_line(1);
        assert_eq!(f.adjustments.len(), 1);
        assert_eq!(f.adjustments[0].target, 1);
        f.change_country(Country::Germany);
        assert_eq!(f.lines[0].rate, "19");
        assert_eq!(f.adjustments[0].rate, "19");
        assert!(view(En, &f).message.is_none());
    }
}
