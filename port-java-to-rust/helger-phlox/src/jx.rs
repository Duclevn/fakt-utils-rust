//! Reading a document as JAXB unmarshals it without a schema (`setUseSchema (false)`): an
//! element is matched by namespace and local name, others are skipped; a single-valued property
//! keeps the last occurrence and a list keeps all; a value is cleaned by the adapter of its schema
//! type (`token` collapses white space, `normalizedString` turns line breaks into spaces) and a
//! number or date that does not parse is `null`.

use crate::decimal::Decimal;
use java_compat::Date;
use roxmltree::Node;

/// An element of the source, or nothing (`null`).
#[derive(Clone, Copy)]
pub struct J<'a, 'i>(pub Option<Node<'a, 'i>>);

/// How JAXB cleans a string value.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Ws {
    /// `xsd:string`: as is.
    Keep,
    /// `xsd:normalizedString`.
    Replace,
    /// `xsd:token`.
    Collapse,
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

pub fn clean(s: &str, ws: Ws) -> String {
    match ws {
        Ws::Keep => s.to_string(),
        Ws::Replace => s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect(),
        Ws::Collapse => s.split(is_xml_space).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" "),
    }
}

impl<'a, 'i> J<'a, 'i> {
    pub fn of(n: Node<'a, 'i>) -> Self {
        J(Some(n))
    }

    pub fn none() -> Self {
        J(None)
    }

    pub fn is_some(self) -> bool {
        self.0.is_some()
    }

    pub fn is_none(self) -> bool {
        self.0.is_none()
    }

    fn matches(n: &Node, ns: &str, local: &str) -> bool {
        n.is_element() && n.tag_name().name() == local && n.tag_name().namespace().unwrap_or("") == ns
    }

    /// A single-valued child property: the last matching child.
    pub fn c(self, ns: &str, local: &str) -> Self {
        J(self.0.and_then(|e| e.children().rfind(|c| Self::matches(c, ns, local))))
    }

    /// A list property.
    pub fn all(self, ns: &str, local: &str) -> Vec<Self> {
        match self.0 {
            Some(e) => e.children().filter(|c| Self::matches(c, ns, local)).map(J::of).collect(),
            None => Vec::new(),
        }
    }

    /// The character content before each child element and after the last one. JAXB sets the value again for each of
    /// them, except for white space before a child.
    fn texts(self) -> Option<Vec<String>> {
        let mut texts = vec![String::new()];
        for c in self.0?.children() {
            if c.is_element() {
                if texts.last().is_some_and(|t| t.chars().all(is_xml_space)) {
                    texts.pop();
                }
                texts.push(String::new());
            } else if c.is_text() {
                texts.last_mut()?.push_str(c.text().unwrap_or(""));
            }
        }
        Some(texts)
    }

    /// The character content; of a value with an element in it, what follows the last one.
    pub fn raw(self) -> Option<String> {
        self.texts()?.pop()
    }

    pub fn value(self, ws: Ws) -> Option<String> {
        self.raw().map(|s| clean(&s, ws))
    }

    pub fn attr(self, name: &str, ws: Ws) -> Option<String> {
        self.0.and_then(|e| e.attribute(name)).map(|s| clean(s, ws))
    }

    /// An `xsd:decimal` value: `null` when it does not parse. A text that is no number leaves the one before it.
    pub fn dec(self) -> Option<Decimal> {
        let set = |value, s: String| if s.chars().all(is_xml_space) { None } else { parse_decimal(&s).or(value) };
        self.texts()?.into_iter().fold(None, set)
    }

    /// An `xsd:date` value as the local date.
    pub fn date(self) -> Option<Date> {
        self.raw().and_then(|s| parse_date(s.trim_matches(is_xml_space)))
    }

    /// An `xsd:boolean` value is true.
    pub fn is_true(self) -> bool {
        self.raw().is_some_and(|s| matches!(s.trim_matches(is_xml_space), "true" | "1"))
    }

    /// `xsd:base64Binary`.
    pub fn base64(self) -> Option<Vec<u8>> {
        self.raw().map(|s| decode_base64(&s))
    }
}

/// JAXB's `_parseDecimal`: trimmed, an optional leading `+`.
pub fn parse_decimal(s: &str) -> Option<Decimal> {
    let s = s.trim_matches(is_xml_space);
    Decimal::parse(s)
}

/// An `xsd:date` lexical value (`2026-12-08`, with an optional zone), as the local date.
pub fn parse_date(s: &str) -> Option<Date> {
    let (sign, unsigned) = s.split_at(usize::from(s.starts_with(['+', '-'])));
    let (year, rest) = unsigned.split_at(unsigned.find('-')?);
    let zone = rest.get(6..)?;
    if zone != "Z" {
        parse_zone(zone)?;
    }
    if !year.bytes().all(|b| b.is_ascii_digit()) || year.len() < 4 || (year.len() == 4) != (sign != "+") && sign != "-" {
        return None;
    }
    // The month and the day of a leap year, and then those of this one.
    let date = Date::parse(&format!("2000{}", &rest[..6]))?;
    let year: i32 = year.parse().ok()?;
    Date::new(if sign == "-" { -year } else { year }, date.month, date.day)
}

/// The offset of a date or time: none, or `+hh:mm`. Java's offsets end at 18 hours, and the adapter leaves out a
/// greater one: `Some(None)`.
fn parse_zone(zone: &str) -> Option<Option<&str>> {
    if zone.is_empty() {
        return Some(None);
    }
    let b = zone.as_bytes();
    let number = |i: usize| (b[i].is_ascii_digit() && b[i + 1].is_ascii_digit()).then(|| (b[i] - b'0') * 10 + b[i + 1] - b'0');
    if b.len() != 6 || !matches!(b[0], b'+' | b'-') || b[3] != b':' {
        return None;
    }
    let (hour, minute) = (number(1)?, number(4)?);
    (hour < 24 && minute < 60).then_some((hour < 18 || (hour, minute) == (18, 0)).then_some(zone))
}

/// An `xsd:time` lexical value: the `toString ()` of the `OffsetTime`, or of the `LocalTime`
/// when there is no zone (`false`).
pub fn parse_time(s: &str) -> Option<(String, bool)> {
    let s = s.trim_matches(is_xml_space);
    let (time, zone) = s.find(['Z', 'z', '+', '-']).map_or((s, ""), |i| s.split_at(i));
    let number = |t: &str| (t.len() == 2 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse::<u32>().ok()).flatten();
    let parts: Vec<&str> = time.splitn(3, ':').collect();
    // The seconds may only be missing where there is no zone.
    let (h, m, sec) = match parts[..] {
        [h, m, sec] => (number(h)?, number(m)?, sec),
        [h, m] if zone.is_empty() => (number(h)?, number(m)?, "00"),
        _ => return None,
    };
    let (secs, frac) = sec.split_once('.').unwrap_or((sec, ""));
    let sv = number(secs)?;
    if h > 23 || m > 59 || sv > 59 || frac.len() > 9 || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let nanos: u64 = format!("{frac:0<9}").parse().ok()?;
    let mut out = format!("{h:02}:{m:02}");
    if sv > 0 || nanos > 0 {
        out.push_str(&format!(":{sv:02}"));
        if nanos > 0 {
            if nanos.is_multiple_of(1_000_000) {
                out.push_str(&format!(".{:03}", nanos / 1_000_000));
            } else if nanos.is_multiple_of(1000) {
                out.push_str(&format!(".{:06}", nanos / 1000));
            } else {
                out.push_str(&format!(".{nanos:09}"));
            }
        }
    }
    if zone.eq_ignore_ascii_case("Z") {
        return Some((out + "Z", true));
    }
    Some(match parse_zone(zone)? {
        None => (out, false),
        Some("+00:00" | "-00:00") => (out + "Z", true),
        Some(zone) => (out + zone, true),
    })
}

/// Decodes base64 as JAXB does: characters outside the alphabet are skipped, and so is what does not fill four.
pub fn decode_base64(s: &str) -> Vec<u8> {
    const PADDING: u32 = 127;
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut four = Vec::with_capacity(4);
    for b in s.bytes() {
        four.push(u32::from(match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => 127,
            _ => continue,
        }));
        if let [a, b, c, d] = four[..] {
            out.push((a << 2 | b >> 4) as u8);
            if c != PADDING {
                out.push((b << 4 | c >> 2) as u8);
            }
            if d != PADDING {
                out.push((c << 6 | d) as u8);
            }
            four.clear();
        }
    }
    out
}

/// phlox's `str`: trimmed (Java `trim`), `None` when empty.
pub fn str_opt(s: Option<String>) -> Option<String> {
    let s = s?;
    let t = s.trim_matches(|c: char| c <= ' ');
    (!t.is_empty()).then(|| t.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unescape(s: &str) -> String {
        let s = s.strip_prefix('[').and_then(|s| s.strip_suffix(']')).unwrap();
        let mut parts = s.split("\\u");
        let mut units: Vec<u16> = parts.next().unwrap().encode_utf16().collect();
        for part in parts {
            units.push(u16::from_str_radix(&part[..4], 16).unwrap());
            units.extend(part[4..].encode_utf16());
        }
        String::from_utf16(&units).unwrap()
    }

    /// tools/rule-parity/Values.java writes the file: what JAXB makes of each content of an element.
    #[test]
    fn reads_the_values_jaxb_reads() {
        let mut lines = 0;
        for line in include_str!("../tests/values.tsv").lines() {
            let columns: Vec<&str> = line.split('\t').collect();
            let xml = format!("<v>{}</v>", unescape(columns[1]));
            let doc = roxmltree::Document::parse(&xml).unwrap();
            let v = J::of(doc.root_element());
            let or_null = |v: Option<String>| v.unwrap_or("null".into());
            match columns[0].split_once('.').unwrap() {
                ("cii", _) => {
                    assert_eq!(or_null(v.dec().map(|d| d.to_plain_string())), columns[2], "{line}");
                    assert_eq!(v.value(Ws::Collapse).unwrap(), unescape(columns[3]), "{line}");
                    assert_eq!(v.value(Ws::Keep).unwrap(), unescape(columns[4]), "{line}");
                }
                (_, "time") => assert_eq!(or_null(v.raw().and_then(|s| parse_time(&s)).map(|(t, _)| t)), columns[2], "{line}"),
                (_, "date" | "mdate") => {
                    // Java's date keeps its zone.
                    let date = columns[2].trim_end_matches('Z');
                    let date = date.get(..date.len().wrapping_sub(6)).filter(|_| date.contains(':')).unwrap_or(date);
                    assert_eq!(or_null(v.date().map(|d| d.to_string())), date, "{line}");
                }
                (_, "bool" | "mbool") => assert_eq!(v.is_true(), columns[2] == "true", "{line}"),
                (_, "b64") => {
                    let hex: String = v.base64().unwrap().iter().map(|b| format!("{b:02x}")).collect();
                    assert_eq!(hex, columns[2].trim_matches('l').replace("nu", ""), "{line}");
                }
                other => panic!("{other:?}"),
            }
            lines += 1;
        }
        assert!(lines > 150);
    }
}
