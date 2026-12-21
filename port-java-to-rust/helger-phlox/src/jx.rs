//! Reading a document as JAXB unmarshals it without a schema (`setUseSchema (false)`): an
//! element is matched by namespace and local name, others are skipped; a single-valued property
//! keeps the last occurrence and a list keeps all; a value is cleaned by the adapter of its schema
//! type (`token` collapses white space, `normalizedString` turns line breaks into spaces) and a
//! number or date that does not parse is `null`.

use java_compat::{Date, Decimal};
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
        J(self.0.and_then(|e| e.children().filter(|c| Self::matches(c, ns, local)).last()))
    }

    /// A list property.
    pub fn all(self, ns: &str, local: &str) -> Vec<Self> {
        match self.0 {
            Some(e) => e.children().filter(|c| Self::matches(c, ns, local)).map(J::of).collect(),
            None => Vec::new(),
        }
    }

    /// The character content.
    pub fn raw(self) -> Option<String> {
        self.0.map(|e| {
            let mut s = String::new();
            for c in e.children() {
                if c.is_text() {
                    s.push_str(c.text().unwrap_or(""));
                }
            }
            s
        })
    }

    pub fn value(self, ws: Ws) -> Option<String> {
        self.raw().map(|s| clean(&s, ws))
    }

    pub fn attr(self, name: &str, ws: Ws) -> Option<String> {
        self.0.and_then(|e| e.attribute(name)).map(|s| clean(s, ws))
    }

    /// An `xsd:decimal` value: `null` when it does not parse.
    pub fn dec(self) -> Option<Decimal> {
        self.raw().and_then(|s| parse_decimal(&s))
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
    if s.is_empty() || s.contains(['e', 'E']) {
        return None;
    }
    s.parse().ok()
}

/// An `xsd:date` lexical value (`2026-12-08`, with an optional zone), as the local date.
pub fn parse_date(s: &str) -> Option<Date> {
    if s.starts_with('-') {
        return None;
    }
    let date = s.get(..10)?;
    let zone = &s[10..];
    if !(zone.is_empty()
        || zone == "Z"
        || (zone.len() == 6 && (zone.starts_with('+') || zone.starts_with('-')) && &zone[3..4] == ":"))
    {
        return None;
    }
    Date::parse(date)
}

/// An `xsd:time` lexical value: the `toString ()` of the `OffsetTime`, or of the `LocalTime`
/// when there is no zone (`false`).
pub fn parse_time(s: &str) -> Option<(String, bool)> {
    let s = s.trim_matches(is_xml_space);
    let (time, zone) = match s.find(['Z', '+']).or_else(|| s.rfind('-').filter(|i| *i >= 8)) {
        Some(i) => (&s[..i], Some(&s[i..])),
        None => (s, None),
    };
    let mut p = time.splitn(3, ':');
    let h: u32 = p.next()?.parse().ok()?;
    let m: u32 = p.next()?.parse().ok()?;
    let sec = p.next()?;
    let (secs, frac) = match sec.split_once('.') {
        Some((a, b)) => (a, Some(b)),
        None => (sec, None),
    };
    let sv: u32 = secs.parse().ok()?;
    if h > 23 || m > 59 || sv > 59 || secs.len() != 2 {
        return None;
    }
    let mut nanos: u64 = 0;
    if let Some(f) = frac {
        if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits: String = f.chars().take(9).collect();
        nanos = format!("{digits:0<9}").parse().ok()?;
    }
    let mut out = format!("{h:02}:{m:02}");
    if sv > 0 || nanos > 0 {
        out.push_str(&format!(":{sv:02}"));
        if nanos > 0 {
            if nanos % 1_000_000 == 0 {
                out.push_str(&format!(".{:03}", nanos / 1_000_000));
            } else if nanos % 1000 == 0 {
                out.push_str(&format!(".{:06}", nanos / 1000));
            } else {
                out.push_str(&format!(".{nanos:09}"));
            }
        }
    }
    match zone {
        None => Some((out, false)),
        Some("Z") => Some((out + "Z", true)),
        Some(z) => {
            if z == "+00:00" || z == "-00:00" {
                Some((out + "Z", true))
            } else if z.len() == 6 && &z[3..4] == ":" {
                Some((out + z, true))
            } else {
                None
            }
        }
    }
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

/// phlox's `str`: trimmed (Java `trim`), `None` when empty.
pub fn str_opt(s: Option<String>) -> Option<String> {
    let s = s?;
    let t = s.trim_matches(|c: char| c <= ' ');
    (!t.is_empty()).then(|| t.to_string())
}
