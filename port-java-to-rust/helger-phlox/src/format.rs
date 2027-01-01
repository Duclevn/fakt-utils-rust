//! `PhloxFormat` and the label resolver, for the locales the app uses: en-GB, fr, de, es and nl.
//!
//! Amounts and percentages follow `NumberFormat.getCurrencyInstance` and `getPercentInstance` of the
//! locale (en-GB: grouping with `,`, the currency symbol before the number), dates its styles.

use crate::decimal::Decimal;
use java_compat::Date;

use crate::{data, i18n};

const NBSP: char = '\u{00A0}';

/// `java.util.Locale`, as far as the invoice is drawn differently for it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Locale {
    #[default]
    EnGb,
    Fr,
    De,
    Es,
    Nl,
}

/// What a language has different from English.
pub struct Texts {
    pub labels: &'static [(&'static str, &'static str)],
    pub codes: &'static [(&'static str, &'static str, &'static str)],
    pub symbols: &'static [(&'static str, &'static str)],
}

/// The names of months and days, from Monday.
struct Calendar {
    short: [&'static str; 12],
    long: [&'static str; 12],
    days: [&'static str; 7],
}

static ENGLISH: Calendar = Calendar {
    short: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sept", "Oct", "Nov", "Dec"],
    long: ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
    days: ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"],
};
static FRENCH: Calendar = Calendar {
    short: ["janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.", "déc."],
    long: ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"],
    days: ["lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi", "dimanche"],
};
static GERMAN: Calendar = Calendar {
    // A German date of medium length has the month's number.
    short: [""; 12],
    long: ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"],
    days: ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"],
};
static SPANISH: Calendar = Calendar {
    short: ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"],
    long: ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
    days: ["lunes", "martes", "miércoles", "jueves", "viernes", "sábado", "domingo"],
};
static DUTCH: Calendar = Calendar {
    short: ["jan", "feb", "mrt", "apr", "mei", "jun", "jul", "aug", "sep", "okt", "nov", "dec"],
    long: ["januari", "februari", "maart", "april", "mei", "juni", "juli", "augustus", "september", "oktober", "november", "december"],
    days: ["maandag", "dinsdag", "woensdag", "donderdag", "vrijdag", "zaterdag", "zondag"],
};

impl Locale {
    /// `Locale.toLanguageTag`.
    pub fn tag(self) -> &'static str {
        match self {
            Locale::EnGb => "en-GB",
            Locale::Fr => "fr",
            Locale::De => "de",
            Locale::Es => "es",
            Locale::Nl => "nl",
        }
    }

    /// Nothing for English, which `data` has.
    fn texts(self) -> Option<&'static Texts> {
        match self {
            Locale::EnGb => None,
            Locale::Fr => Some(&i18n::FR),
            Locale::De => Some(&i18n::DE),
            Locale::Es => Some(&i18n::ES),
            Locale::Nl => Some(&i18n::NL),
        }
    }

    fn calendar(self) -> &'static Calendar {
        match self {
            Locale::EnGb => &ENGLISH,
            Locale::Fr => &FRENCH,
            Locale::De => &GERMAN,
            Locale::Es => &SPANISH,
            Locale::Nl => &DUTCH,
        }
    }

    /// Between groups of three digits, and before the fraction.
    fn separators(self) -> (char, char) {
        match self {
            Locale::EnGb => (',', '.'),
            Locale::Fr => ('\u{202F}', ','),
            Locale::De | Locale::Es | Locale::Nl => ('.', ','),
        }
    }
}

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

/// `PDTFormatter.getFormatterDate (style, locale, PRINT).format (date)`.
pub fn date(date: &Date, style: DateStyle, locale: Locale) -> String {
    use DateStyle::*;
    let (d, m, y, yy) = (date.day, date.month, year_of_era(date.year), year_of_era(date.year) % 100);
    let calendar = locale.calendar();
    let (short, long) = (calendar.short[m as usize - 1], calendar.long[m as usize - 1]);
    let day = calendar.days[(date.epoch_day() + 3).rem_euclid(7) as usize];
    match (locale, style) {
        (Locale::EnGb | Locale::Fr, Short) => format!("{d:02}/{m:02}/{y:04}"),
        (Locale::De, Short) => format!("{d:02}.{m:02}.{yy:02}"),
        (Locale::Es, Short) => format!("{d}/{m}/{yy:02}"),
        (Locale::Nl, Short) => format!("{d:02}-{m:02}-{y:04}"),
        (Locale::De, Medium) => format!("{d:02}.{m:02}.{y}"),
        (_, Medium) => format!("{d} {short} {y}"),
        (Locale::EnGb | Locale::Fr | Locale::Nl, Long) => format!("{d} {long} {y}"),
        (Locale::De, Long) => format!("{d}. {long} {y}"),
        (Locale::Es, Long) => format!("{d} de {long} de {y}"),
        (Locale::EnGb, Full) => format!("{day}, {d} {long} {y}"),
        (Locale::Fr | Locale::Nl, Full) => format!("{day} {d} {long} {y}"),
        (Locale::De, Full) => format!("{day}, {d}. {long} {y}"),
        (Locale::Es, Full) => format!("{day}, {d} de {long} de {y}"),
    }
}

/// The digits of `d` with at least `min` fraction digits, grouped by three. The callers of the Java code let
/// `NumberFormat` write as many as there are.
fn number(d: &Decimal, min: u32, locale: Locale) -> (bool, String) {
    let (group, point) = locale.separators();
    let (int, frac) = d.digits(min as usize);
    let mut grouped = String::new();
    let digits: Vec<char> = int.chars().collect();
    for (i, c) in digits.iter().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(group);
        }
        grouped.push(*c);
    }
    if !frac.is_empty() {
        grouped.push(point);
        grouped.push_str(&frac);
    }
    (d.is_negative(), grouped)
}

/// A number that is no amount, with at least `min` fraction digits.
pub fn plain_number(d: &Decimal, min: usize, locale: Locale) -> String {
    let (is_negative, digits) = number(d, min as u32, locale);
    if is_negative { format!("-{digits}") } else { digits }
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
        if matched == 0 && i + 3 < chars.len() && chars[i..i + 3].iter().all(|c| is_upper_letter(*c)) && is_decimal_digit(chars[i + 3]) {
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
    c.is_ascii_digit() || (c.is_numeric() && !c.is_ascii() && unicode_nd(c))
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
/// (GBP for en-GB, none without a country) for a code `Currency.getInstance` refuses.
fn currency(code: Option<&str>, locale: Locale) -> (&'static str, Option<u32>) {
    if let Some(c) = code
        && let Ok(i) = data::CURRENCIES.binary_search_by(|(k, _, _)| (*k).cmp(c))
    {
        let (_, digits, symbol) = data::CURRENCIES[i];
        let own = locale.texts().and_then(|t| t.symbols.binary_search_by(|(k, _)| (*k).cmp(c)).ok().map(|i| t.symbols[i].1));
        return (own.unwrap_or(symbol), (digits >= 0).then_some(digits as u32));
    }
    (if locale == Locale::EnGb { "£" } else { "¤" }, Some(2))
}

/// `PhloxFormat.amount`.
pub fn amount(a: &Decimal, currency_code: Option<&str>, locale: Locale) -> String {
    let (symbol, digits) = currency(currency_code, locale);
    let (neg, n) = number(a, digits.unwrap_or(2), locale);
    let minus = if neg { "-" } else { "" };
    let text = match locale {
        Locale::EnGb => format!("{minus}{symbol}{n}"),
        Locale::Fr | Locale::De | Locale::Es => format!("{minus}{n} {symbol}"),
        Locale::Nl => format!("{symbol} {minus}{n}"),
    };
    keep_together(&text)
}

/// `PhloxFormat.percent`.
pub fn percent(rate: &Decimal, locale: Locale) -> String {
    let (neg, n) = number(rate, 2, locale);
    let space = if matches!(locale, Locale::EnGb | Locale::Nl) { "" } else { " " };
    keep_together(&format!("{}{n}{space}%", if neg { "-" } else { "" }))
}

/// `IPhloxLabelResolver`: names that come before phlox's own, which stay where there is `None`.
pub trait Names {
    /// By the key of a label or the id of a term.
    fn label(&self, key: &str) -> Option<String>;
    /// By the code list and the code.
    fn code(&self, list: &str, code: &str) -> Option<String>;
}

/// The labels of `phlox-labels_en.properties` and its translations; the key itself where there is none.
pub fn label(key: &str, locale: Locale) -> String {
    let labels = locale.texts().map_or(data::LABELS, |t| t.labels);
    match labels.binary_search_by(|(k, _)| (*k).cmp(key)) {
        Ok(i) => labels[i].1.to_string(),
        Err(_) => key.to_string(),
    }
}

/// `getCodeLabel`: the name of a code, or the code.
pub fn code_label(list: &str, code: &str, locale: Locale) -> String {
    let list: String = list.chars().filter(|c| *c != '.').collect();
    if let Some(texts) = locale.texts()
        && let Ok(i) = texts.codes.binary_search_by(|(l, c, _)| (*l, *c).cmp(&(list.as_str(), code)))
    {
        return texts.codes[i].2.to_string();
    }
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
    data::CODE_LISTS.iter().find(|(k, _)| *k == list).is_some_and(|(_, e)| e.binary_search_by(|(k, _)| (*k).cmp(code)).is_ok())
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
        Decimal::parse(s).unwrap()
    }

    #[test]
    fn amounts() {
        assert_eq!(amount(&d("15387.08"), Some("EUR"), Locale::EnGb), "€\u{a0}15,387.08");
        assert_eq!(amount(&d("-5"), Some("EUR"), Locale::EnGb), "-€\u{a0}5.00");
        assert_eq!(amount(&d("12.345"), Some("SEK"), Locale::EnGb), "SEK\u{a0}12.345");
        assert_eq!(amount(&d("12.3400"), Some("USD"), Locale::EnGb), "US$\u{a0}12.34");
        assert_eq!(amount(&d("12"), Some("XYZ"), Locale::EnGb), "£\u{a0}12.00");
        assert_eq!(amount(&d("12.5"), Some("JPY"), Locale::EnGb), "JP¥\u{a0}12.5");
        assert_eq!(amount(&d("99999999999999999999.12345678901234567890"), Some("EUR"), Locale::EnGb), "€\u{a0}99,999,999,999,999,999,999.1234567890123456789");
        assert_eq!(amount(&d("1234567"), None, Locale::EnGb), "£\u{a0}1,234,567.00");
    }

    #[test]
    fn percents_and_dates() {
        assert_eq!(percent(&d("19"), Locale::EnGb), "19.00%");
        assert_eq!(percent(&d("7.125"), Locale::EnGb), "7.125%");
        assert_eq!(date(&Date::new(2018, 3, 5).unwrap(), DateStyle::Medium, Locale::EnGb), "5 Mar 2018");
        assert_eq!(date(&Date::new(2018, 9, 15).unwrap(), DateStyle::Medium, Locale::EnGb), "15 Sept 2018");
    }

    /// tests/java has what `PhloxDump formats` of Java printed.
    #[test]
    fn formats_are_those_of_java() {
        let java = [
            (Locale::EnGb, include_str!("../tests/java/formats-en-GB.tsv")),
            (Locale::Fr, include_str!("../tests/java/formats-fr.tsv")),
            (Locale::De, include_str!("../tests/java/formats-de.tsv")),
            (Locale::Es, include_str!("../tests/java/formats-es.tsv")),
            (Locale::Nl, include_str!("../tests/java/formats-nl.tsv")),
        ];
        for (locale, lines) in java {
            for line in lines.lines() {
                let ours = match line.split('\t').collect::<Vec<_>>()[..] {
                    ["date", style, m, day, _] => {
                        let day = Date::new(2018, m.parse().unwrap(), day.parse().unwrap()).unwrap();
                        date(&day, DateStyle::parse(&style.to_lowercase()), locale)
                    }
                    ["amount", code, value, _] => amount(&d(value), Some(code), locale),
                    ["percent", value, _] => percent(&d(value), locale),
                    _ => panic!("{line}"),
                };
                assert_eq!(ours, line.rsplit('\t').next().unwrap(), "{locale:?} {line}");
            }
        }
    }

    #[test]
    fn labels_and_codes_are_translated() {
        assert_eq!(label("BT-1", Locale::Fr), "Numéro de facture");
        assert_eq!(code_label("country", "DE", Locale::Es), "Alemania");
        assert_eq!(code_label("unit", "HUR", Locale::De), "Stunde");
        // What Java has in English only.
        assert_eq!(code_label("vatexemption", "vatex-eu-ae", Locale::De), code_label("vatexemption", "VATEX-EU-AE", Locale::EnGb));
        for locale in [Locale::Fr, Locale::De, Locale::Es, Locale::Nl] {
            let t = locale.texts().unwrap();
            assert!(t.labels.is_sorted() && t.codes.is_sorted() && t.symbols.is_sorted());
            assert_eq!(t.labels.len(), data::LABELS.len());
        }
    }
}
