//! Lifts an invoice of a national format into the EN 16931 model that the pages are drawn from (`NationalPageReader`),
//! and keeps account of what it took. What has no place in that model is listed by its name instead, so the pages
//! never leave a value of the invoice out without saying so.

use std::collections::HashSet;
use std::fmt;
use std::sync::LazyLock;

use fakt_xpath::ast::ArithOp;
use fakt_xpath::{Atomic, Decimal as Number};
use helger_phlox::decimal::Decimal;
use helger_phlox::format::{self, DateStyle, Locale};
use helger_phlox::model::{Kind, Obj};
use java_compat::Date;
use roxmltree::{Node, NodeId};

use super::labels::{self, Texts};
use crate::identity::text_content;
use crate::national::{child, day, is_number};

const MAX_VALUE_LENGTH: usize = 2_000;
const TECHNICAL_NAMESPACES: [&str; 3] = ["http://www.w3.org/2000/xmlns/", "http://www.w3.org/2001/XMLSchema-instance", "http://www.w3.org/XML/1998/namespace"];
const SIGNATURE_NAMESPACE: &str = "http://www.w3.org/2000/09/xmldsig#";
/// How the fields end that hold a number to be written as in the language, in ebInterface. Any other digits may be an
/// identifier.
const NUMBER_ENDS: [&str; 7] = ["Amount", "Percent", "Percentage", "Payment", "ExchangeRate", "Weight", "Size"];
/// How they start in FatturaPA and KSeF.
const NUMBER_STARTS: [&str; 22] = [
    "Importo",
    "Aliquota",
    "Peso",
    "Spese",
    "Arrotondamento",
    "Capitale",
    "Sconto",
    "Penalita",
    "Kwota",
    "Kurs",
    "Suma",
    "Wartosc",
    "DoRozliczenia",
    "DoZaplaty",
    "Udzial",
    "P_9",
    "P_10",
    "P_11",
    "P_14",
    "P_15",
    "P_12_XII",
    "P_12Z_XII",
];

/// What the pages call the fields and codes of a format in one language (`NationalPageTexts`). A field without a name
/// there goes by its name in the XML, so every field can be shown, translated or not.
pub(super) struct PageTexts {
    texts: &'static Texts,
    locale: Locale,
    /// The country prefix of the format's keys.
    format: &'static str,
}

impl PageTexts {
    pub fn new(locale: Locale, format: &'static str) -> PageTexts {
        static TEXTS: LazyLock<[Texts; 5]> = LazyLock::new(|| {
            labels::read_all([
                include_str!("../../data/national-labels.properties"),
                include_str!("../../data/national-labels_fr.properties"),
                include_str!("../../data/national-labels_de.properties"),
                include_str!("../../data/national-labels_es.properties"),
                include_str!("../../data/national-labels_nl.properties"),
            ])
        });
        PageTexts { texts: &TEXTS[locale as usize], locale, format }
    }

    /// A text for all formats.
    pub fn common(&self, key: &str) -> String {
        self.texts.get(format!("all.{key}").as_str()).cloned().unwrap_or_else(|| key.into())
    }

    /// The name of a field, or its name in the XML.
    pub fn field(&self, name: &str) -> String {
        self.texts.get(format!("{}.{name}", self.format).as_str()).cloned().unwrap_or_else(|| name.into())
    }

    /// What a code of that field means, or `None`.
    pub fn meaning(&self, field: &str, code: &str) -> Option<&'static str> {
        self.texts.get(format!("{}.{field}.{}", self.format, code.replace(' ', "_")).as_str()).map(String::as_str)
    }

    /// What a code of that field means followed by the code, or the code alone.
    pub fn value(&self, field: &str, code: &str) -> String {
        self.meaning(field, code).map_or_else(|| code.into(), |meaning| format!("{meaning} ({code})"))
    }

    pub fn date(&self, date: Option<Date>) -> String {
        date.map(|d| format::date(&d, DateStyle::Medium, self.locale)).unwrap_or_default()
    }

    /// With its own digits, save zeros after the second decimal, and the decimal sign of the language.
    pub fn number(&self, number: &Decimal) -> String {
        format::plain_number(number, number.scale().min(2), self.locale)
    }

    pub fn money(&self, amount: Option<&Decimal>, currency: &str) -> String {
        amount.map(|a| java_compat::strip(&format!("{currency} {}", self.number(a))).to_string()).unwrap_or_default()
    }

    fn written(&self, name: &str, value: &str) -> String {
        if value.encode_utf16().count() > MAX_VALUE_LENGTH {
            let mut length = 0;
            let cut = value.chars().take_while(|c| {
                length += c.len_utf16();
                length <= MAX_VALUE_LENGTH
            });
            return cut.collect::<String>() + " ...";
        }
        // A time stays as it is written.
        if value.len() == 10
            && let Some(day) = day(value)
        {
            return self.date(Some(day));
        }
        let is_number = NUMBER_ENDS.iter().any(|end| name.ends_with(end)) || NUMBER_STARTS.iter().any(|start| name.starts_with(start));
        if is_number && let Some(number) = decimal(value) {
            return self.number(&number);
        }
        self.value(name, value)
    }
}

/// A value without a place of its own, with its name in the language of the pages.
pub(super) struct Entry {
    pub name: String,
    pub value: String,
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name, self.value)
    }
}

/// An element that may be missing.
pub(super) type Element<'a> = Option<Node<'a, 'a>>;

pub(super) struct PageReader {
    pub texts: PageTexts,
    /// Yes and no fields. A no says nothing and is left out.
    flags: &'static [&'static str],
    /// Elements that only group others: what is left in one goes by the names of its children.
    groups: &'static [&'static str],
    elements: HashSet<NodeId>,
    /// By their element and their place in it.
    attributes: HashSet<(NodeId, usize)>,
}

impl PageReader {
    pub fn new(texts: PageTexts, flags: &'static [&'static str], groups: &'static [&'static str]) -> PageReader {
        PageReader { texts, flags, groups, elements: HashSet::new(), attributes: HashSet::new() }
    }

    /// The text of a child that the page shows, or empty.
    pub fn text(&mut self, parent: Element<'_>, name: &str) -> String {
        self.own(child(parent, name))
    }

    pub fn own(&mut self, element: Element<'_>) -> String {
        self.elements.extend(element.map(|e| e.id()));
        text_content(element)
    }

    pub fn attribute(&mut self, element: Element<'_>, name: &str) -> String {
        let Some(element) = element else { return String::new() };
        let own = element.tag_name().namespace();
        let place = |ns| element.attributes().position(|a| a.name() == name && a.namespace() == ns);
        let Some(place) = place(None).or_else(|| place(own)) else { return String::new() };
        self.attributes.insert((element.id(), place));
        java_compat::strip(element.attributes().nth(place).map_or("", |a| a.value())).into()
    }

    /// The number a child holds. Any other text stays for [`Self::rest`].
    pub fn number(&mut self, parent: Element<'_>, name: &str) -> Option<Decimal> {
        let element = child(parent, name)?;
        let number = decimal(&text_content(Some(element)))?;
        self.elements.insert(element.id());
        Some(number)
    }

    /// The day a child holds. Any other text stays for [`Self::rest`].
    pub fn date(&mut self, parent: Element<'_>, name: &str) -> Option<Date> {
        let element = child(parent, name)?;
        let day = day(&text_content(Some(element)))?;
        self.elements.insert(element.id());
        Some(day)
    }

    /// The day a child holds, written in the language.
    pub fn day(&mut self, parent: Element<'_>, name: &str) -> String {
        let day = self.date(parent, name);
        self.texts.date(day)
    }

    /// Leaves an element out of the pages on purpose, with all it holds.
    pub fn leave_out(&mut self, element: Element<'_>) {
        for inner in element.into_iter().flat_map(|e| e.descendants()).filter(Node::is_element) {
            self.elements.insert(inner.id());
            self.attributes.extend((0..inner.attributes().count()).map(|place| (inner.id(), place)));
        }
    }

    /// What the page has not shown of an element yet, one entry for each child.
    pub fn rest(&mut self, element: Element<'_>) -> Vec<Entry> {
        let mut entries = Vec::new();
        let Some(element) = element.filter(|e| e.tag_name().namespace() != Some(SIGNATURE_NAMESPACE)) else { return entries };
        // Java keeps them in the order of their names as written.
        let written = |a: &roxmltree::Attribute<'_, '_>| element.document().input_text()[a.range_qname()].to_string();
        let mut attributes: Vec<_> = element.attributes().enumerate().collect();
        attributes.sort_by_key(|(_, a)| written(a));
        for (place, attribute) in attributes {
            if !TECHNICAL_NAMESPACES.contains(&attribute.namespace().unwrap_or_default()) {
                let is_new = self.attributes.insert((element.id(), place));
                entries.extend(self.entry(is_new, attribute.name(), attribute.value()));
            }
        }
        for child in element.children().filter(Node::is_element) {
            let name = child.tag_name().name();
            if child.children().any(|n| n.is_element()) {
                let value = listed(&self.rest(Some(child)));
                if !value.is_empty() {
                    entries.push(Entry { name: self.texts.field(name), value });
                }
            } else {
                let attributes = self.rest(Some(child));
                let is_new = self.elements.insert(child.id());
                entries.extend(self.entry(is_new, name, &text_content(Some(child))));
                let of = self.texts.field(name);
                entries.extend(attributes.into_iter().map(|a| Entry { name: format!("{of}, {}", a.name), value: a.value }));
            }
        }
        entries
    }

    fn entry(&self, is_new: bool, name: &str, text: &str) -> Option<Entry> {
        let value = java_compat::strip(text);
        if !is_new || value.is_empty() {
            return None;
        }
        let said = match value {
            "0" | "2" | "false" if self.flags.contains(&name) => return None,
            "1" | "true" | "SI" if self.flags.contains(&name) => self.texts.common("yes"),
            _ => self.texts.written(name, value),
        };
        Some(Entry { name: self.texts.field(name), value: said })
    }

    /// What is left of an element, in one text.
    pub fn left(&mut self, element: Element<'_>) -> String {
        listed(&self.rest(element))
    }

    /// Lists the rest of an element as notes: one for the values of the element itself, one for each group in it.
    pub fn notes(&mut self, invoice: &mut Obj, element: Element<'_>) {
        let Some(element) = element else { return };
        for group in element.children().filter(|c| c.children().any(|n| n.is_element())) {
            let name = group.tag_name().name();
            if self.groups.contains(&name) {
                self.notes(invoice, Some(group));
            } else {
                let rest = self.left(Some(group));
                note(invoice, &self.texts.field(name), rest);
            }
        }
        let rest = listed(&self.rest(Some(element)));
        note(invoice, &self.texts.field(element.tag_name().name()), rest);
    }
}

pub(super) fn listed(entries: &[Entry]) -> String {
    entries.iter().map(Entry::to_string).collect::<Vec<_>>().join("; ")
}

pub(super) fn note(invoice: &mut Obj, subject: &str, text: String) {
    if !text.is_empty() {
        let mut note = Obj::new(Kind::InvoiceNote);
        note.set("subjectCode", subject);
        note.set("content", text);
        invoice.push("invoiceNotes", note);
    }
}

pub(super) fn terms(owner: &mut Obj, entries: Vec<Entry>) {
    for entry in entries {
        term(owner, &entry.name, entry.value);
    }
}

pub(super) fn term(owner: &mut Obj, name: &str, value: String) {
    if !value.is_empty() {
        owner.add_term(name, value);
    }
}

pub(super) fn attributes(item: &mut Obj, entries: Vec<Entry>) {
    for entry in entries {
        let mut attribute = Obj::new(Kind::ItemAttribute);
        attribute.set("name", entry.name);
        attribute.set("value", entry.value);
        item.push("attributes", attribute);
    }
}

/// The parts that say something, with a dot between them.
pub(super) fn dotted<const N: usize>(parts: [String; N]) -> String {
    joined(" · ", parts)
}

pub(super) fn joined<const N: usize>(separator: &str, parts: [String; N]) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(separator)
}

pub(super) fn some(text: String) -> Option<String> {
    Some(text).filter(|t| !t.is_empty())
}

pub(super) fn decimal(value: &str) -> Option<Decimal> {
    is_number(value).then(|| Decimal::parse(value))?
}

fn number(value: &Decimal) -> Number {
    Number::parse(&value.to_plain_string()).expect("a number")
}

fn calculated(one: Number, op: ArithOp, other: Number) -> Number {
    match one.arithmetic(op, other) {
        Ok(Atomic::Dec(result)) => result,
        _ => unreachable!("nothing is divided here"),
    }
}

fn plain(value: &Number) -> Decimal {
    Decimal::parse(&value.plain()).expect("a number")
}

pub(super) fn plus(one: &Decimal, other: &Decimal) -> Decimal {
    plain(&calculated(number(one), ArithOp::Add, number(other)))
}

pub(super) fn minus(one: &Decimal, other: &Decimal) -> Decimal {
    plain(&calculated(number(one), ArithOp::Sub, number(other)))
}

/// So many percent of it, rounded half up to two decimals as `BigDecimal` does: away from zero.
pub(super) fn percent_of(base: &Decimal, percent: &Decimal) -> Decimal {
    let hundredth = Number::parse("0.01").expect("a number");
    let exact = calculated(calculated(number(base), ArithOp::Mul, number(percent)), ArithOp::Mul, hundredth);
    let is_negative = exact.signum() < 0;
    let rounded = plain(&exact.abs().round(2, fakt_xpath::Round::Nearest));
    if is_negative { minus(&zero(), &rounded) } else { rounded }
}

pub(super) fn zero() -> Decimal {
    Decimal::parse("0").expect("a number")
}

/// The sum of the numbers that are there, or `None` when there is none.
pub(super) fn sum(list: &[helger_phlox::model::Value], field: &str) -> Option<Decimal> {
    total(list.iter().filter_map(|v| v.as_obj()?.dec(field).cloned()))
}

pub(super) fn total(numbers: impl Iterator<Item = Decimal>) -> Option<Decimal> {
    numbers.reduce(|sum, n| plus(&sum, &n))
}

/// As the checks count it.
pub(super) fn counted(number: &Number) -> Decimal {
    Decimal::parse(&number.to_plain_string()).expect("a number")
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANGUAGES: [Locale; 5] = [Locale::EnGb, Locale::Fr, Locale::De, Locale::Es, Locale::Nl];

    #[test]
    fn every_language_names_the_same_fields() {
        let keys = |l| PageTexts::new(l, "at").texts.keys().copied().collect::<HashSet<_>>();
        for locale in LANGUAGES {
            assert_eq!(keys(locale), keys(Locale::EnGb), "{locale:?}");
            assert!(PageTexts::new(locale, "at").texts.values().all(|t| !t.trim().is_empty() && !t.contains('\u{fffd}')), "{locale:?}");
        }
    }

    #[test]
    fn numbers_keep_their_digits() {
        let d = |t: &str| decimal(t).unwrap();
        let german = PageTexts::new(Locale::De, "at");
        for (number, said) in [("1234.5", "1.234,5"), ("5", "5"), ("5.000", "5,00"), ("0.12345", "0,12345"), ("-1000", "-1.000")] {
            assert_eq!(german.number(&d(number)), said);
        }
        for (base, percent, amount) in [("10.10", "5", "0.51"), ("-10.10", "5", "-0.51"), ("100", "3.333", "3.33")] {
            assert_eq!(percent_of(&d(base), &d(percent)).to_plain_string(), amount);
        }
        assert!(["1e3", "", ".", "1,5"].iter().all(|t| decimal(t).is_none()));
        assert_eq!(day("2026-12-20+01:00"), Date::new(2026, 12, 20));
        assert!(["2026-02-30", "20 foo", "2026-12-1"].iter().all(|t| day(t).is_none()));
    }
}
