//! Reading a schema-valid document as JAXB unmarshals it.
//!
//! The converters read their source through JAXB classes. [`X`] gives the same values from a
//! [`crate::dom`] tree: a missing element is absent (`null`), text is the element's character
//! content, and a value is cleaned as the JAXB adapter of its schema type cleans it
//! (`normalizedString` replaces tabs and line breaks by spaces, `token` and `language` also
//! collapse spaces, numbers and dates are parsed after trimming).

use crate::date::Date;
use fakt_xpath::Decimal;
use crate::dom::{Element, Node};

/// An element of the source, or nothing.
#[derive(Clone, Copy)]
pub struct X<'a>(pub Option<&'a Element>);

impl<'a> X<'a> {
    pub fn of(e: &'a Element) -> X<'a> {
        X(Some(e))
    }

    pub fn none() -> X<'a> {
        X(None)
    }

    pub fn is_some(self) -> bool {
        self.0.is_some()
    }

    pub fn is_none(self) -> bool {
        self.0.is_none()
    }

    pub fn element(self) -> Option<&'a Element> {
        self.0
    }

    /// The first child element with this local name (JAXB keeps the one property of that name).
    pub fn c(self, local: &str) -> X<'a> {
        X(self.0.and_then(|e| e.child_elements().find(|c| c.local == local)))
    }

    /// The child elements with this local name.
    pub fn all(self, local: &str) -> Vec<X<'a>> {
        match self.0 {
            Some(e) => e.child_elements().filter(|c| c.local == local).map(X::of).collect(),
            None => Vec::new(),
        }
    }

    /// `hasXEntries ()`.
    pub fn has(self, local: &str) -> bool {
        self.c(local).is_some()
    }

    /// The character content as is (`xsd:string`).
    pub fn raw(self) -> Option<String> {
        self.0.map(|e| {
            let mut s = String::new();
            for n in &e.children {
                if let Node::Text(t) = n {
                    s.push_str(t);
                }
            }
            s
        })
    }

    /// The value of an identifier or code (`xsd:normalizedString`).
    pub fn norm(self) -> Option<String> {
        self.raw().map(|s| normalize(&s))
    }

    /// The value of a text or name (`xsd:string`).
    pub fn text(self) -> Option<String> {
        self.raw()
    }

    /// An attribute value as `xsd:normalizedString`.
    pub fn attr(self, name: &str) -> Option<String> {
        self.attr_raw(name).map(|s| normalize(&s))
    }

    /// An attribute value as `xsd:token` or `xsd:language`.
    pub fn attr_token(self, name: &str) -> Option<String> {
        self.attr_raw(name).map(|s| collapse(&s))
    }

    /// An attribute value as `xsd:string` or `xsd:anyURI`.
    pub fn attr_raw(self, name: &str) -> Option<String> {
        self.0.and_then(|e| e.attribute(name).map(str::to_string))
    }

    /// A decimal value (`xsd:decimal`); `None` where it is absent or not a number.
    pub fn dec(self) -> Option<Decimal> {
        self.raw().and_then(|s| parse_decimal(&s))
    }

    /// A date (`xsd:date`), without its time zone.
    pub fn date(self) -> Option<Date> {
        self.raw().and_then(|s| parse_date(s.trim()))
    }

    /// A boolean (`xsd:boolean`).
    pub fn boolean(self) -> Option<bool> {
        match self.raw()?.trim_matches(is_xml_space) {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        }
    }

    /// Binary content (`xsd:base64Binary`).
    pub fn base64(self) -> Option<Vec<u8>> {
        self.raw().map(|s| decode_base64(&s))
    }
}

fn is_xml_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// `NormalizedStringAdapter`: tab, line feed and carriage return become spaces.
pub fn normalize(s: &str) -> String {
    s.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect()
}

/// `CollapsedStringAdapter`: white space runs become one space, trimmed.
pub fn collapse(s: &str) -> String {
    s.split(is_xml_space).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// JAXB's `DatatypeConverterImpl._parseDecimal`: trimmed, an optional leading `+`.
pub fn parse_decimal(s: &str) -> Option<Decimal> {
    let s = s.trim_matches(is_xml_space);
    if s.is_empty() || s.contains(['e', 'E']) {
        return None;
    }
    Decimal::parse(s)
}

/// An `xsd:date` lexical value (`2026-12-08`, with an optional zone), as the local date.
pub fn parse_date(s: &str) -> Option<Date> {
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s),
    };
    let date = s.get(..10)?;
    let zone = &s[10..];
    if !(zone.is_empty() || zone == "Z" || (zone.len() == 6 && (zone.starts_with('+') || zone.starts_with('-')) && &zone[3..4] == ":")) {
        return None;
    }
    let date = Date::parse(date)?;
    if neg { Date::new(-date.year, date.month, date.day) } else { Some(date) }
}

/// Decodes base64 as JAXB does, skipping characters outside the alphabet.
pub fn decode_base64(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0;
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        } as u32;
        buf = (buf << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    out
}

/// Base64 without line breaks, as JAXB prints `xsd:base64Binary`.
pub fn encode_base64(data: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (b[0] as u32) << 16 | (b[1] as u32) << 8 | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_round_trip() {
        for s in ["", "a", "ab", "abc", "abcd", "hello world!"] {
            assert_eq!(decode_base64(&encode_base64(s.as_bytes())), s.as_bytes());
        }
        assert_eq!(decode_base64("aGVs\nbG8="), b"hello");
    }

    #[test]
    fn decimals_as_jaxb_reads_them() {
        assert_eq!(parse_decimal(" +450.000 ").unwrap().to_plain_string(), "450.000");
        assert!(parse_decimal("abc").is_none());
    }
}
