//! EN 16931 terms and the validation table's Element column.
use crate::Language;
use fakt_core::ValidationIssue;
use regex::Regex;
use std::{collections::HashMap, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Syntax {
    Cii,
    Invoice,
    CreditNote,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Term {
    pub id: String,
    /// In English, as the messages of rules have it.
    pub name: String,
    lower: String,
    cii: String,
    invoice: String,
    credit: String,
}

impl Term {
    /// Conventional prefixes. A credit note has no dedicated element for some terms.
    pub fn path(&self, syntax: Syntax) -> Option<&str> {
        let path = match syntax {
            Syntax::Cii => &self.cii,
            Syntax::Invoice => &self.invoice,
            Syntax::CreditNote => &self.credit,
        };
        (!path.is_empty()).then_some(path.as_str())
    }
    /// "BT-34 Seller electronic address", with the name that the invoice pages of the language have.
    pub fn label(&self, lang: Language) -> String {
        let local = if lang == Language::En { None } else { fakt_core::visualize::term_name(&self.id, lang.of_pages()) };
        format!("{} {}", self.id, local.as_deref().unwrap_or(&self.name).trim()).trim().to_string()
    }
}

type Order = HashMap<String, Vec<String>>;
struct Table {
    terms: HashMap<String, Term>,
    // None marks a path shared by different terms.
    paths: HashMap<String, Option<String>>,
    cii: Order,
    ubl: Order,
}

static TABLE: LazyLock<Table> = LazyLock::new(|| {
    let mut json: serde_json::Value = serde_json::from_str(include_str!("../en16931-bt-paths.json")).unwrap();
    let mut terms = HashMap::new();
    let mut paths = HashMap::new();
    for (id, row) in json["terms"].as_object().unwrap() {
        let name = row["name"].as_str().unwrap();
        let invoice = row["ubl"].as_str().unwrap();
        let term = Term {
            id: id.clone(),
            name: name.into(),
            lower: name.to_lowercase(),
            cii: row["cii"].as_str().unwrap().into(),
            invoice: invoice.into(),
            credit: row["ublCreditNote"].as_str().map(str::to_owned).unwrap_or_else(|| invoice.replacen("/Invoice/", "/CreditNote/", 1)),
        };
        for syntax in [Syntax::Cii, Syntax::Invoice, Syntax::CreditNote] {
            if let Some(path) = term.path(syntax) {
                let key = path.trim_start_matches('/').split('/').map(local).collect::<Vec<_>>().join("/");
                let entry = paths.entry(key).or_insert_with(|| Some(id.clone()));
                if entry.as_ref() != Some(id) {
                    *entry = None;
                }
            }
        }
        terms.insert(id.clone(), term);
    }
    Table { terms, paths, cii: serde_json::from_value(json["ciiOrder"].take()).unwrap(), ubl: serde_json::from_value(json["ublOrder"].take()).unwrap() }
});

pub(crate) fn local(name: &str) -> &str {
    name.split_once(':').map_or(name, |(_, part)| part)
}

pub(crate) fn order(syntax: Syntax, parent: &str) -> &'static [String] {
    let orders = match syntax {
        Syntax::Cii => &TABLE.cii,
        _ => &TABLE.ubl,
    };
    orders.get(parent).map_or(&[], Vec::as_slice)
}

pub fn term(id: &str) -> Option<&'static Term> {
    TABLE.terms.get(id)
}

fn unique<T: PartialEq>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.all(|value| value == first).then_some(first)
}

fn only_id(text: &str) -> Option<u16> {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"BT-[0-9]{1,3}").unwrap());
    unique(ID.find_iter(text).filter_map(|m| {
        let before = text.as_bytes()[..m.start()].last();
        let after = text.as_bytes().get(m.end());
        if before.is_some_and(u8::is_ascii_alphanumeric) || after.is_some_and(u8::is_ascii_digit) {
            return None;
        }
        m.as_str()[3..].parse().ok()
    }))
}

/// Prefer an explicit identifier. Only a unique, whole English name can substitute for one.
pub fn named(code: &str, message: &str) -> Option<&'static Term> {
    if let Some(number) = only_id(code).or_else(|| only_id(message)) {
        return term(&format!("BT-{number}"));
    }
    if message.trim().is_empty() {
        return None;
    }
    let text = message.to_lowercase();
    let found: Vec<_> = TABLE
        .terms
        .values()
        .filter(|t| {
            t.lower.len() >= 6
                && text.match_indices(&t.lower).any(|(at, name)| {
                    !text[..at].chars().next_back().is_some_and(char::is_alphanumeric)
                        && !text[at + name.len()..].chars().next().is_some_and(char::is_alphanumeric)
                })
        })
        .collect();
    unique(found.iter().copied().filter(|t| !found.iter().any(|other| other.lower.len() > t.lower.len() && other.lower.contains(&t.lower))))
}

pub(crate) struct Step<'a> {
    pub name: &'a str,
    pub position: usize,
}

pub(crate) struct Path<'a> {
    pub steps: Vec<Step<'a>>,
    attribute: Option<&'a str>,
}

impl<'a> Path<'a> {
    // XmlLocationFinder accepts the default namespace spelled "/:Invoice"
    // and quoted namespace predicates containing slashes.
    pub fn parse(location: &'a str) -> Option<Self> {
        static STEP: LazyLock<Regex> = LazyLock::new(|| {
            let name = r"[A-Za-z_][A-Za-z0-9_.-]*";
            let predicate = r#"\[(?:[^\]'"]|'[^']*'|"[^"]*")*\]"#;
            Regex::new(&format!(r"/((?:(?:\*|{name})?:)?{name})((?:{predicate})*)")).unwrap()
        });
        static POSITION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*([0-9]+)\s*\]").unwrap());
        static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/@[A-Za-z_][A-Za-z0-9_.:-]*$").unwrap());
        let location = location.trim();
        if !location.starts_with('/') {
            return None;
        }
        let attr = ATTR.find(location);
        let path = &location[..attr.map_or(location.len(), |m| m.start())];
        let mut steps = Vec::new();
        let mut offset = 0;
        for capture in STEP.captures_iter(path) {
            let whole = capture.get(0)?;
            if whole.start() != offset {
                return None;
            }
            offset = whole.end();
            let position = match POSITION.captures_iter(&capture[2]).last() {
                Some(n) => n[1].parse().ok()?,
                None => 1,
            };
            steps.push(Step { name: capture.get(1)?.as_str(), position });
        }
        (!steps.is_empty() && offset == path.len()).then_some(Self { steps, attribute: attr.map(|m| &m.as_str()[2..]) })
    }

    fn term(&self) -> Option<&'static Term> {
        let key = self.steps.iter().map(|s| local(s.name)).collect::<Vec<_>>().join("/");
        term(TABLE.paths.get(&key)?.as_deref()?)
    }
}

/// Lookup by absolute validator XPath alone. Positions and prefixes do not disambiguate shared paths.
pub fn at_path(location: &str) -> Option<&'static Term> {
    Path::parse(location)?.term()
}

/// The target of an existing element, including the attribute inferred from a test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub term: Option<&'static Term>,
    pub breadcrumb: String,
    pub attribute: Option<String>,
}

impl Target {
    pub fn of(issue: &ValidationIssue) -> Option<Self> {
        static ATTRIBUTE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"@[A-Za-z_][A-Za-z0-9_.-]*").unwrap());
        let path = Path::parse(&issue.location)?;
        let attribute = path.attribute.or_else(|| unique(ATTRIBUTE.find_iter(&issue.details.test).map(|m| &m.as_str()[1..])));
        let mut crumbs = path.steps[path.steps.len().saturating_sub(2)..]
            .iter()
            .map(|s| s.name.strip_prefix("*:").or_else(|| s.name.strip_prefix(':')).unwrap_or(s.name))
            .collect::<Vec<_>>()
            .join(" › ");
        if let Some(attr) = attribute {
            crumbs.push_str(" › @");
            crumbs.push_str(attr);
        }
        Some(Self { term: path.term(), breadcrumb: crumbs, attribute: attribute.map(str::to_owned) })
    }
}

/// For an absent element use its ghost's term label instead, even without an XPath.
pub fn column(lang: Language, issue: &ValidationIssue) -> String {
    column_for(lang, issue, named(&issue.code, &issue.message))
}

/// A column's text in another language; `None` where it names no term.
pub fn column_in(from: Language, to: Language, column: &str) -> Option<String> {
    let term = term(column.split(' ').next()?)?;
    Some(term.label(to) + column.strip_prefix(&term.label(from))?)
}

pub(crate) fn column_for(lang: Language, issue: &ValidationIssue, named_term: Option<&Term>) -> String {
    let Some(target) = Target::of(issue) else {
        return "—".into();
    };
    let Some(term) = named_term.or(target.term) else {
        return target.breadcrumb;
    };
    let mut label = term.label(lang);
    if let Some(attr) = target.attribute {
        label.push_str(" · @");
        label.push_str(&attr);
    }
    label
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_core::{Severity, ValidationLayer};

    #[test]
    fn every_bundled_path_resolves_and_only_absent_elements_get_ghosts() {
        use crate::ghosts::Source;
        let mut count = 0;
        for term in TABLE.terms.values() {
            for syntax in [Syntax::Cii, Syntax::Invoice, Syntax::CreditNote] {
                let Some(path) = term.path(syntax) else {
                    continue;
                };
                assert_eq!(at_path(path), Some(term), "{path}");
                let (parents, leaf) = path.rsplit_once('/').unwrap();
                let mut xml: String = parents.split('/').skip(1).map(|s| format!("<{s}>\n")).collect();
                let missing = Source::new(&xml).place(term, parents).unwrap();
                assert_eq!(missing.tag, format!("<{leaf}>"));
                assert_eq!(missing.offset, xml.len());
                xml.push_str(&missing.tag);
                assert!(Source::new(&xml).place(term, parents).is_none());
                count += 1;
            }
        }
        assert_eq!(count, 374);
    }

    #[test]
    fn identifiers_names_and_ambiguity() {
        assert_eq!(TABLE.terms.len(), 125);
        assert_eq!(named("BR-FR-13_BT-34", "BT-1"), term("BT-34"));
        assert_eq!(named("", "BT-008 and BT-8"), term("BT-8"));
        assert_eq!(named("XBT-34", "BT-3456"), None);
        assert_eq!(named("", "Seller electronic address MUST be provided"), term("BT-34"));
        assert_eq!(named("", "Seller name and Buyer name"), None);
        assert_eq!(named("", "BT-8 and BT-9"), None);
        assert_eq!(named("", "äSeller name"), None);
        assert_eq!(term("BT-11").unwrap().path(Syntax::CreditNote), None);
    }

    #[test]
    fn seller_in_both_syntaxes_and_credit_note() {
        let cii = "/rsm:CrossIndustryInvoice/rsm:SupplyChainTradeTransaction/ram:ApplicableHeaderTradeAgreement/ram:SellerTradeParty/ram:Name";
        let ubl = "/:Invoice[1]/*:AccountingSupplierParty/cac:Party/cac:PartyLegalEntity/cbc:RegistrationName";
        for path in [cii, ubl, &ubl.replace(":Invoice[1]", "CreditNote")] {
            assert_eq!(at_path(path).unwrap().label(Language::En), "BT-27 Seller name");
            assert_eq!(at_path(path).unwrap().label(Language::De), "BT-27 Name Verkäufer");
        }
        assert_eq!(at_path("/CreditNote/cbc:CreditNoteTypeCode"), term("BT-3"));
        assert_eq!(at_path("/Invoice//ID"), None);
        assert_eq!(at_path("/Invoice[namespace-uri()='http://a']/ID"), term("BT-1"));
    }

    #[test]
    fn column_prefers_rule_and_attribute_then_falls_back_to_crumbs() {
        let mut i =
            ValidationIssue::new(Severity::Error, ValidationLayer::Phive, "X", "", "/Invoice/cac:AccountingSupplierParty/cac:Party/cbc:EndpointID/@schemeID");
        let column = |i: &ValidationIssue| column(Language::En, i);
        assert_eq!(column(&i), "BT-34 Seller electronic address · @schemeID");
        let french = column_in(Language::En, Language::Fr, &column(&i)).unwrap();
        assert_eq!(french, "BT-34 Adresse électronique du vendeur · @schemeID");
        assert_eq!(column_in(Language::Fr, Language::En, &french).unwrap(), column(&i));
        assert_eq!(column_in(Language::En, Language::Fr, "cac:Party › Name"), None);
        i.location = "/Invoice/cac:Party/*:Name".into();
        i.details.test = "contains(@schemeID,@schemeID)".into();
        assert_eq!(column(&i), "cac:Party › Name › @schemeID");
        i.details.test = "@name or @id".into();
        i.message = "BT-27".into();
        assert_eq!(column(&i), "BT-27 Seller name");
        i.location = "invoice.pdf".into();
        assert_eq!(column(&i), "—");
    }
}
