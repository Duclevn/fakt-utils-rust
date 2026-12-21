//! `PhloxFormat` and the label resolver, for the en-GB locale the app uses.
//!
//! Amounts and percentages follow `NumberFormat.getCurrencyInstance` and `getPercentInstance` of
//! en-GB (grouping with `,`, the currency symbol before the number); dates follow the medium
//! style (`5 Mar 2018`).

use java_compat::{Date, Decimal};

use crate::data;

const NBSP: char = '\u{00A0}';

const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec"];
const MONTHS_LONG: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November",
    "December",
];
const WEEKDAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

/// `FormatStyle`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum DateStyle {
    Short,
    Medium,
    Long,
    Full,
}

impl DateStyle {
    pub fn parse(s: &str) -> DateStyle {
        match s {
            "short" => DateStyle::Short,
            "long" => DateStyle::Long,
            "full" => DateStyle::Full,
            _ => DateStyle::Medium,
        }
    }
}

fn year_of_era(y: i32) -> i32 {
    if y <= 0 { 1 - y } else { y }
}

/// `PDTFormatter.getFormatterDate (style, en-GB, PRINT).format (date)`.
pub fn date(d: &Date, style: DateStyle) -> String {
    let y = year_of_era(d.year);
    match style {
        DateStyle::Short => format!("{:02}/{:02}/{:04}", d.day, d.month, y),
        DateStyle::Medium => format!("{} {} {}", d.day, MONTHS_SHORT[d.month as usize - 1], y),
        DateStyle::Long => format!("{} {} {}", d.day, MONTHS_LONG[d.month as usize - 1], y),
        DateStyle::Full => {
            let dow = (d.epoch_day() + 3).rem_euclid(7) as usize;
            format!("{} {} {} {}", WEEKDAYS[dow], d.day, MONTHS_LONG[d.month as usize - 1], y)
        }
    }
}

/// The digits of `d` with at least `min` and at most `max` fraction digits, grouped by three.
fn number(d: &Decimal, min: u32, max: u32) -> (bool, String) {
    let stripped = d.stripped_scale().max(0) as u32;
    let scale = stripped.clamp(min, max.max(min));
    let v = d.set_scale_half_even(scale);
    let plain = v.to_plain_string();
    let (neg, plain) = match plain.strip_prefix('-') {
        Some(p) => (true, p.to_string()),
        None => (false, plain),
    };
    let (int, frac) = match plain.split_once('.') {
        Some((i, f)) => (i.to_string(), Some(f.to_string())),
        None => (plain, None),
    };
    let mut grouped = String::new();
    let digits: Vec<char> = int.chars().collect();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(*c);
    }
    if let Some(f) = frac {
        grouped.push('.');
        grouped.push_str(&f);
    }
    (neg && v.signum() != 0, grouped)
}

fn is_currency_symbol(c: char) -> bool {
    // \p{Sc}
    matches!(c, '$' | '¢' | '£' | '¤' | '¥' | '֏' | '؋' | '߾' | '߿' | '৲' | '৳' | '৻' | '૱' | '௹' | '฿' | '៛')
        || ('\u{20A0}'..='\u{20C0}').contains(&c)
        || matches!(c, '꠸' | '﷼' | '﹩' | '＄' | '￠' | '￡' | '￥' | '￦')
}

/// `_keepTogether`: spaces become no-break spaces, and a no-break space joins a currency to the
/// number after it.
fn keep_together(s: &str) -> String {
    let chars: Vec<char> = s.chars().map(|c| if is_space_separator(c) { NBSP } else { c }).collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        // (\p{Sc}+|\p{Lu}{3})(?=\p{Nd})
        let mut matched = 0;
        if is_currency_symbol(chars[i]) {
            let mut j = i;
            while j < chars.len() && is_currency_symbol(chars[j]) {
                j += 1;
            }
            // a greedy run backtracks to any shorter run followed by a digit; only the full run
            // can be, since the next character of a shorter run is a symbol
            if j < chars.len() && is_decimal_digit(chars[j]) {
                matched = j - i;
            }
        }
        if matched == 0
            && i + 3 < chars.len()
            && chars[i..i + 3].iter().all(|c| is_upper_letter(*c))
            && is_decimal_digit(chars[i + 3])
        {
            matched = 3;
        }
        if matched > 0 {
            out.extend(&chars[i..i + matched]);
            out.push(NBSP);
            i += matched;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn is_upper_letter(c: char) -> bool {
    c.is_uppercase() && c.is_alphabetic()
}

/// `Character.isDigit`.
pub fn is_decimal_digit(c: char) -> bool {
    c.to_digit(10).is_some() || (c.is_numeric() && !c.is_ascii() && unicode_nd(c))
}

fn unicode_nd(c: char) -> bool {
    // the decimal digit blocks that matter for formatted numbers (Arabic-Indic and the like)
    matches!(c, '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}' | '\u{0966}'..='\u{096F}' | '\u{FF10}'..='\u{FF19}')
}

/// `Character.getType (c) == SPACE_SEPARATOR`.
pub fn is_space_separator(c: char) -> bool {
    matches!(c, ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' | '\u{3000}')
}

/// The symbol and fraction digits `NumberFormat` uses for a currency code; the locale's currency
/// (GBP) for a code `Currency.getInstance` refuses.
fn currency(code: Option<&str>) -> (String, Option<u32>) {
    if let Some(c) = code
        && let Ok(i) = data::CURRENCIES.binary_search_by(|(k, _, _)| (*k).cmp(c))
    {
        let (_, digits, symbol) = data::CURRENCIES[i];
        return (symbol.to_string(), (digits >= 0).then_some(digits as u32));
    }
    ("£".to_string(), Some(2))
}

/// `PhloxFormat.amount`.
pub fn amount(a: &Decimal, currency_code: Option<&str>) -> String {
    let (symbol, digits) = currency(currency_code);
    let (min, max) = match digits {
        Some(d) => (d, d),
        None => (2, 2),
    };
    let max = max.max(a.stripped_scale().max(0) as u32);
    let (neg, n) = number(a, min, max);
    let text = format!("{}{}{}", if neg { "-" } else { "" }, symbol, n);
    keep_together(&text)
}

/// `PhloxFormat.percent`.
pub fn percent(rate: &Decimal) -> String {
    let max = 2u32.max(rate.stripped_scale().max(0) as u32);
    let (neg, n) = number(rate, 2, max);
    keep_together(&format!("{}{}%", if neg { "-" } else { "" }, n))
}

/// The labels of `phlox-labels_en.properties`; the key itself where there is none.
pub fn label(key: &str) -> String {
    match data::LABELS.binary_search_by(|(k, _)| (*k).cmp(key)) {
        Ok(i) => data::LABELS[i].1.to_string(),
        Err(_) => key.to_string(),
    }
}

/// `getCodeLabel`: the English name of a code, or the code.
pub fn code_label(list: &str, code: &str) -> String {
    let list: String = list.chars().filter(|c| *c != '.').collect();
    if list == "vatpointdate" {
        return match code {
            "3" | "5" => "Invoice document issue date time".to_string(),
            "35" | "29" => "Delivery date/time, actual".to_string(),
            "432" | "72" => "Paid to date".to_string(),
            _ => code.to_string(),
        };
    }
    if let Ok(i) = data::CODE_LISTS.binary_search_by(|(k, _)| (*k).cmp(&list)) {
        let entries = data::CODE_LISTS[i].1;
        if let Ok(j) = entries.binary_search_by(|(k, _)| (*k).cmp(code)) {
            return entries[j].1.to_string();
        }
        // EEN16931VATEXCode looks codes up ignoring case
        if list == "vatexemption"
            && let Some((_, l)) = entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(code))
        {
            return l.to_string();
        }
    }
    code.to_string()
}

/// Whether a code list has the code (`containsID`).
pub fn is_code(list: &str, code: &str) -> bool {
    data::CODE_LISTS
        .iter()
        .find(|(k, _)| *k == list)
        .is_some_and(|(_, e)| e.binary_search_by(|(k, _)| (*k).cmp(code)).is_ok())
}

/// `EN16931CodeLists.mapDueDateTypeCodeCIIToUBL`.
pub fn due_date_type_code_cii_to_ubl(code: &str) -> String {
    match code {
        "5" => "3",
        "29" => "35",
        "72" => "432",
        other => other,
    }
    .to_string()
}

/// `EEN16931InvoiceTypeCode.getFromIDOrNull`: whether a BT-3 code is known, and whether it is a
/// credit note.
pub fn invoice_type_code(code: &str) -> Option<bool> {
    let list = data::CODE_LISTS.iter().find(|(k, _)| *k == "doctype")?.1;
    list.binary_search_by(|(k, _)| (*k).cmp(code)).ok()?;
    Some(data::CREDIT_NOTE_TYPE_CODES.contains(&code))
}

/// `EN16931CodeLists.isPaymentMeansCodeDirectDebit`.
pub fn is_direct_debit(code: Option<&str>) -> bool {
    code.is_some_and(|c| data::DIRECT_DEBIT_CODES.contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn amounts() {
        assert_eq!(amount(&d("15387.08"), Some("EUR")), "€\u{a0}15,387.08");
        assert_eq!(amount(&d("-5"), Some("EUR")), "-€\u{a0}5.00");
        assert_eq!(amount(&d("12.345"), Some("SEK")), "SEK\u{a0}12.345");
        assert_eq!(amount(&d("12.3400"), Some("USD")), "US$\u{a0}12.34");
        assert_eq!(amount(&d("12"), Some("XYZ")), "£\u{a0}12.00");
        assert_eq!(amount(&d("12.5"), Some("JPY")), "JP¥\u{a0}12.5");
        assert_eq!(amount(&d("1234567"), None), "£\u{a0}1,234,567.00");
    }

    #[test]
    fn percents_and_dates() {
        assert_eq!(percent(&d("19")), "19.00%");
        assert_eq!(percent(&d("7.125")), "7.125%");
        assert_eq!(date(&Date::new(2018, 3, 5).unwrap(), DateStyle::Medium), "5 Mar 2018");
        assert_eq!(date(&Date::new(2018, 9, 15).unwrap(), DateStyle::Medium), "15 Sept 2018");
    }
}
