//! What a conversion between UBL and CII left out: a port of the Java app's `ConversionLoss`.
//!
//! The converters map EN 16931 and drop the rest without a word, and the one to CII keeps only one
//! preceding invoice (BG-3), so the values of both documents are compared.

use std::collections::{HashMap, HashSet};

use crate::dom::{Document, Element, Node};
use crate::xml::XmlDocument;
use crate::Result;

/// Never converted. Their values, such as a line number, often occur elsewhere too, so the name decides.
const NEVER_CONVERTED: &[&str] =
    &["SubInvoiceLine", "SubCreditNoteLine", "BillingReferenceLine", "PrepaidPayment", "UBLExtensions", "ParentLineID", "ApplicableTradePaymentDiscountTerms"];
/// The invoice as a whole can refer to an earlier one; the same reference on a line is never converted.
const NEVER_ON_A_LINE: &[&str] = &["InvoiceLine/BillingReference", "CreditNoteLine/BillingReference", "SpecifiedLineTradeSettlement/InvoiceReferencedDocument"];
/// About the XML itself, or expressed by the element in the other syntax.
const NOT_CONTENT: &[&str] = &["UBLVersionID", "ProfileExecutionID", "AdditionalReferencedDocument/TypeCode"];
/// Fixed texts for elements that only one syntax requires: CII a project name, UBL a card network.
const PLACEHOLDERS: &[&str] = &["SpecifiedProcuringProject/Name: Project reference", "CardAccount/NetworkID: mapped-from-cii"];
const MAX_VALUE: usize = 60;

/// `Character.isWhitespace`.
fn java_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}')
        || (c.is_whitespace() && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{0085}'))
}

/// `String.strip ()`.
fn strip(s: &str) -> &str {
    s.trim_matches(java_whitespace)
}

/// `String.isBlank ()`.
fn is_blank(s: &str) -> bool {
    strip(s).is_empty()
}

/// `text.strip ().replaceAll ("\\s+", " ")`.
fn collapsed(text: &str) -> String {
    let mut out = String::new();
    let mut space = false;
    for c in strip(text).chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r') {
            space = true;
        } else {
            if space {
                out.push(' ');
                space = false;
            }
            out.push(c);
        }
    }
    out
}

fn is_ascii_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r')
}

/// Each element with the names of its parent and grandparent kept, as the walk needs them.
struct Ctx<'e> {
    element: &'e Element,
    /// The local name of the parent, where the parent itself has an element parent.
    name: String,
    /// The local name of the grandparent, where there is one.
    grandparent: Option<&'e str>,
    parent: Option<&'e Element>,
}

fn is_leaf(e: &Element) -> bool {
    !e.children.iter().any(|n| matches!(n, Node::Element(_)))
}

/// `getTextContent ()`: the text of every descendant, comments and instructions left out.
fn text_content(e: &Element) -> String {
    let mut s = String::new();
    fn add(e: &Element, s: &mut String) {
        for n in &e.children {
            match n {
                Node::Text(t) => s.push_str(t),
                Node::Element(c) => add(c, s),
                _ => {}
            }
        }
    }
    add(e, &mut s);
    s
}

/// The text with one space between words and between elements, also when the XML is not indented.
pub fn text(e: &Element) -> String {
    fn append(e: &Element, out: &mut String) {
        if is_leaf(e) {
            out.push_str(&text_content(e));
            out.push(' ');
            return;
        }
        for c in e.child_elements() {
            append(c, out);
        }
    }
    let mut out = String::new();
    append(e, &mut out);
    collapsed(&out)
}

fn is_never_converted(ctx: &Ctx) -> bool {
    let local = ctx.element.local.as_str();
    NEVER_CONVERTED.contains(&local)
        || NEVER_ON_A_LINE.contains(&ctx.name.as_str())
        || (local.ends_with("Indicator") && local != "ChargeIndicator" && ctx.name != "ChargeIndicator/Indicator")
}

/// Calls `visit` for every element in document order, without what is inside an element that is
/// never converted.
fn walk<'e>(root: &'e Element, visit: &mut dyn FnMut(&Ctx<'e>)) {
    fn go<'e>(e: &'e Element, parent: Option<&'e Element>, grandparent: Option<&'e Element>, visit: &mut dyn FnMut(&Ctx<'e>)) {
        let name = match (parent, grandparent) {
            (Some(p), Some(_)) => format!("{}/{}", p.local, e.local),
            _ => e.local.clone(),
        };
        let ctx = Ctx { element: e, name, grandparent: grandparent.map(|g| g.local.as_str()), parent };
        visit(&ctx);
        if is_never_converted(&ctx) {
            return;
        }
        for c in e.child_elements() {
            go(c, Some(e), parent, visit);
        }
    }
    go(root, None, None, visit);
}

/// The VAT date (BT-8) has other codes in UBL than in CII.
fn vat_date_code(code: &str) -> &str {
    match code {
        "3" => "5",
        "35" => "29",
        "432" => "72",
        other => other,
    }
}

/// `[+-]?(?:\d{1,30}(?:\.\d{0,20})?|\.\d{1,20})`, as `new BigDecimal (text).stripTrailingZeros ().toPlainString ()`.
fn plain_number(text: &str) -> Option<String> {
    let (neg, body) = match text.as_bytes().first() {
        Some(b'-') => (true, &text[1..]),
        Some(b'+') => (false, &text[1..]),
        _ => (false, text),
    };
    let (int, frac) = match body.split_once('.') {
        Some((i, f)) => (i, Some(f)),
        None => (body, None),
    };
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    let ok = match frac {
        None => (1..=30).contains(&int.len()) && digits(int),
        Some(f) if int.is_empty() => (1..=20).contains(&f.len()) && digits(f),
        Some(f) => (1..=30).contains(&int.len()) && digits(int) && f.len() <= 20 && digits(f),
    };
    if !ok {
        return None;
    }
    let frac = frac.unwrap_or("").trim_end_matches('0');
    let int = int.trim_start_matches('0');
    let int = if int.is_empty() { "0" } else { int };
    if int == "0" && frac.is_empty() {
        return Some("0".into());
    }
    let mut s = String::new();
    if neg {
        s.push('-');
    }
    s.push_str(int);
    if !frac.is_empty() {
        s.push('.');
        s.push_str(frac);
    }
    Some(s)
}

fn is_numeric_element(local: &str) -> bool {
    ["Amount", "Quantity", "Percent", "Numeric", "Rate"].iter().any(|s| local.ends_with(s))
}

fn is_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b[4] == b'-' && b[7] == b'-' && b.iter().enumerate().all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
}

fn normalized(local: &str, text: &str) -> String {
    if local.ends_with("BinaryObject") {
        return text.chars().filter(|c| !is_ascii_space(*c)).collect();
    }
    if local.ends_with("Date") && is_iso_date(text) {
        return text.replace('-', "");
    }
    if is_numeric_element(local)
        && let Some(n) = plain_number(text)
    {
        return n;
    }
    collapsed(text)
}

fn values(leaf: &Element) -> Vec<String> {
    let content = text_content(leaf);
    let mut text = strip(&content).to_string();
    let mut out = Vec::new();
    if leaf.local == "DescriptionCode" {
        text = vat_date_code(&text).to_string();
    }
    // UBL keeps the subject code of a note (BT-21) in its text: #([^#]+)#(.*)
    if let Some(rest) = text.strip_prefix('#')
        && let Some(end) = rest.find('#')
        && end > 0
    {
        out.push(rest[..end].to_string());
        text = rest[end + 1..].to_string();
    }
    if !is_blank(&text) && text != "true" && text != "false" {
        out.push(normalized(&leaf.local, &text));
    }
    out
}

/// Whether `kept` still holds every one of `values`; if so, they are taken from it.
fn take_all(kept: &mut HashMap<String, i64>, values: &[String]) -> bool {
    let mut wanted: HashMap<&str, i64> = HashMap::new();
    for v in values {
        *wanted.entry(v).or_default() += 1;
    }
    if wanted.iter().any(|(v, n)| kept.get(*v).copied().unwrap_or(0) < *n) {
        return false;
    }
    for (v, n) in wanted {
        *kept.entry(v.to_string()).or_default() -= n;
    }
    true
}

fn shown(text: &str) -> String {
    if text.chars().count() <= MAX_VALUE {
        text.to_string()
    } else {
        format!("{}…", text.chars().take(MAX_VALUE).collect::<String>())
    }
}

/// CII requires a project name (BT-11 has none), and a conversion from UBL repeats the project ID in it.
fn is_project_name_copy(ctx: &Ctx) -> bool {
    if ctx.name != "SpecifiedProcuringProject/Name" {
        return false;
    }
    match ctx.parent.and_then(|p| p.child_elements().find(|c| c.local == "ID")) {
        Some(id) => text(id) == text(ctx.element),
        None => false,
    }
}

fn parse(xml: &[u8]) -> Result<Document> {
    let parsed = XmlDocument::parse(xml)?;
    Ok(Document::from_roxmltree(parsed.doc()))
}

/// Each lost value once, as "parent/element: value", in the order of `source`. Each value of the
/// converted document accounts for one value of `source`: a value the source holds twice and the
/// result only once is lost once, also when it is the same text as a value that was kept.
pub fn find(source: &[u8], converted: &[u8]) -> Result<Vec<String>> {
    let converted = parse(converted)?;
    let source = parse(source)?;
    let mut kept: HashMap<String, i64> = HashMap::new();
    let mut currencies = HashSet::new();
    let mut tax_currencies = HashSet::new();
    let mut agencies = HashSet::new();
    // Each identifier with its scheme: the same scheme on another one says nothing about this one.
    let mut schemes: HashMap<(String, String), i64> = HashMap::new();
    let mut texts = HashSet::new();
    if let Some(root) = converted.root() {
        walk(root, &mut |ctx| {
            let e = ctx.element;
            if matches!(e.local.as_str(), "InvoiceCurrencyCode" | "DocumentCurrencyCode") {
                currencies.insert(text(e));
            }
            if matches!(ctx.name.as_str(), "TaxTotal/TaxAmount" | "SpecifiedTradeSettlementHeaderMonetarySummation/TaxTotalAmount")
                && let Some(currency) = e.attribute("currencyID")
            {
                tax_currencies.insert(currency.to_owned());
            }
            if let Some(agency) = e.attribute("schemeAgencyID") {
                agencies.insert(agency.to_owned());
            }
            // The DOM lists the namespace declarations among the attributes.
            for (_, uri) in &e.declarations {
                *kept.entry(collapsed(uri)).or_default() += 1;
            }
            for a in &e.attributes {
                *kept.entry(collapsed(&a.value)).or_default() += 1;
            }
            if is_leaf(e) {
                texts.insert(text(e));
                if let Some(scheme) = e.attribute("schemeID") {
                    *schemes.entry((text(e), collapsed(scheme))).or_default() += 1;
                }
                for v in values(e) {
                    *kept.entry(v).or_default() += 1;
                }
            }
        });
    }
    let mut keys: HashSet<String> = HashSet::new();
    let mut lost: Vec<String> = Vec::new();
    // The Java value comparison ignores these qualifiers. Preserve the order
    // of its list, then append the unmapped qualifiers in document order.
    let mut qualifiers = Vec::new();
    let mut put = |key: String, value: String, lost: &mut Vec<String>| {
        if keys.insert(key) {
            lost.push(value);
        }
    };
    if let Some(root) = source.root() {
        walk(root, &mut |ctx| {
            let e = ctx.element;
            let name = &ctx.name;
            if is_never_converted(ctx) {
                // An indicator counts only when it is set: "false" says what its absence says.
                let value = text(e);
                if !e.local.ends_with("Indicator") || value != "false" && value != "0" {
                    put(format!("{name}: {value}"), format!("{name}: {}", shown(&value)), &mut lost);
                }
                return;
            }
            let currency_codes = if matches!(name.as_str(), "TaxTotal/TaxAmount" | "SpecifiedTradeSettlementHeaderMonetarySummation/TaxTotalAmount") {
                &tax_currencies
            } else {
                &currencies
            };
            for (key, retained) in [("currencyID", currency_codes), ("schemeAgencyID", &agencies)] {
                if let Some(value) = e.attribute(key)
                    && !is_blank(value) && !retained.contains(value)
                {
                    put(format!("{name} {key}: {value}"), format!("{name} {key}: {}", shown(value)), &mut qualifiers);
                }
            }
            let scheme = e.attribute("schemeID").unwrap_or("");
            // SEPA marks the creditor identifier (BT-90), which has an element of its own in CII; VA and
            // FC mark the tax registrations (BT-31, BT-32), which UBL tells apart by their tax scheme.
            // The type of a referenced document (BT-18-1) is an element in CII and a scheme in UBL.
            let mut is_kept = || {
                let left = schemes.get_mut(&(text(e), collapsed(scheme))).filter(|n| **n > 0);
                left.map(|n| *n -= 1).is_some() || texts.contains(&collapsed(scheme))
            };
            if !is_blank(scheme) && scheme != "SEPA" && name != "SpecifiedTaxRegistration/ID" && !is_kept() {
                put(format!("{name} schemeID: {scheme}"), format!("{name} schemeID: {}", shown(scheme)), &mut lost);
            }
            if is_leaf(e) {
                let t = text(e);
                let tax_registration_scheme = name == "TaxScheme/ID" && ctx.grandparent == Some("PartyTaxScheme");
                let implicit_reference = name == "AdditionalReferencedDocument/TypeCode";
                if (implicit_reference && !matches!(t.as_str(), "50" | "130" | "916")
                    || tax_registration_scheme && !matches!(t.as_str(), "VAT" | "FC" | "LOC"))
                    && !is_blank(&t) && !kept.contains_key(&t)
                {
                    put(format!("{name}: {t}"), format!("{name}: {}", shown(&t)), &mut qualifiers);
                }
                if !NOT_CONTENT.contains(&e.local.as_str())
                    && !NOT_CONTENT.contains(&name.as_str())
                    && !tax_registration_scheme
                    && !PLACEHOLDERS.contains(&format!("{name}: {t}").as_str())
                    && !is_project_name_copy(ctx)
                    && !take_all(&mut kept, &values(e))
                {
                    put(format!("{name}: {t}"), format!("{name}: {}", shown(&t)), &mut lost);
                }
            }
        });
    }
    lost.extend(qualifiers);
    Ok(lost)
}

/// `FacturxService.contentLostByConversion`.
pub fn content_lost_by_conversion(source: &[u8], converted: &[u8]) -> Result<Vec<String>> {
    crate::document::require_xml_within_limit(source)?;
    crate::document::require_xml_within_limit(converted)?;
    find(source, converted)
}
