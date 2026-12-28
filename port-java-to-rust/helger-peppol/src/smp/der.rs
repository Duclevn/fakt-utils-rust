//! A small DER reader: enough of ASN.1 for X.509 certificates, CRLs and OCSP answers.

use std::time::{Duration, SystemTime};

pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;
pub const INTEGER: u8 = 0x02;
pub const BIT_STRING: u8 = 0x03;
pub const OCTET_STRING: u8 = 0x04;
pub const NULL: u8 = 0x05;
pub const OID: u8 = 0x06;
pub const ENUMERATED: u8 = 0x0A;
pub const BOOLEAN: u8 = 0x01;
pub const UTC_TIME: u8 = 0x17;
pub const GENERALIZED_TIME: u8 = 0x18;

/// One tag-length-value, with the bytes it was read from.
#[derive(Debug, Clone, Copy)]
pub struct Tlv<'a> {
    pub tag: u8,
    pub value: &'a [u8],
    pub raw: &'a [u8],
}

impl<'a> Tlv<'a> {
    /// The elements inside a constructed value.
    pub fn children(&self) -> Reader<'a> {
        Reader { rest: self.value }
    }

    /// Context tag number for a `[n]` tag, constructed or primitive.
    pub fn context(&self) -> Option<u8> {
        (self.tag & 0xC0 == 0x80).then_some(self.tag & 0x1F)
    }
}

/// Reads elements one after the other.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    pub rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(input: &'a [u8]) -> Reader<'a> {
        Reader { rest: input }
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    pub fn peek_tag(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    pub fn next(&mut self) -> Option<Tlv<'a>> {
        let (tlv, rest) = read(self.rest)?;
        self.rest = rest;
        Some(tlv)
    }

    /// The next element, which must have this tag.
    pub fn expect(&mut self, tag: u8) -> Option<Tlv<'a>> {
        (self.peek_tag()? == tag).then(|| self.next()).flatten()
    }

    /// The next element if it has this tag.
    pub fn optional(&mut self, tag: u8) -> Option<Tlv<'a>> {
        if self.peek_tag() == Some(tag) { self.next() } else { None }
    }
}

/// Reads one element: definite lengths only, single-byte tags only, as DER has them.
pub fn read(input: &[u8]) -> Option<(Tlv<'_>, &[u8])> {
    let tag = *input.first()?;
    if tag & 0x1F == 0x1F {
        return None;
    }
    let first = *input.get(1)? as usize;
    let (len, header) = if first < 0x80 {
        (first, 2)
    } else {
        let count = first & 0x7F;
        if count == 0 || count > 4 {
            return None;
        }
        let mut len = 0usize;
        for i in 0..count {
            len = (len << 8) | *input.get(2 + i)? as usize;
        }
        (len, 2 + count)
    };
    let end = header.checked_add(len)?;
    if end > input.len() {
        return None;
    }
    Some((Tlv { tag, value: &input[header..end], raw: &input[..end] }, &input[end..]))
}

/// The dotted form of an object identifier.
pub fn oid_string(value: &[u8]) -> String {
    let mut parts = Vec::new();
    let mut acc: u128 = 0;
    let mut first = true;
    for &b in value {
        acc = (acc << 7) | (b & 0x7F) as u128;
        if b & 0x80 == 0 {
            if first {
                let (a, rest) = if acc < 40 {
                    (0, acc)
                } else if acc < 80 {
                    (1, acc - 40)
                } else {
                    (2, acc - 80)
                };
                parts.push(a.to_string());
                parts.push(rest.to_string());
                first = false;
            } else {
                parts.push(acc.to_string());
            }
            acc = 0;
        }
    }
    parts.join(".")
}

/// The DER content bytes of an object identifier given in dotted form.
pub fn oid_bytes(dotted: &str) -> Vec<u8> {
    let arcs: Vec<u128> = dotted.split('.').filter_map(|p| p.parse().ok()).collect();
    let mut out = Vec::new();
    if arcs.len() < 2 {
        return out;
    }
    let mut push = |mut v: u128| {
        let mut tmp = vec![(v & 0x7F) as u8];
        v >>= 7;
        while v > 0 {
            tmp.push(((v & 0x7F) as u8) | 0x80);
            v >>= 7;
        }
        tmp.reverse();
        out.extend(tmp);
    };
    push(arcs[0] * 40 + arcs[1]);
    for &a in &arcs[2..] {
        push(a);
    }
    out
}

/// A BIT STRING's bytes, without its unused-bits count.
pub fn bit_string(value: &[u8]) -> Option<&[u8]> {
    value.split_first().map(|(_, rest)| rest)
}

/// A signed INTEGER in decimal, as `BigInteger.toString (10)` gives it.
pub fn integer_decimal(value: &[u8]) -> String {
    if value.is_empty() {
        return "0".into();
    }
    let negative = value[0] & 0x80 != 0;
    let mut magnitude: Vec<u8> = if negative {
        // Two's complement: invert and add one.
        let mut v: Vec<u8> = value.iter().map(|b| !b).collect();
        for b in v.iter_mut().rev() {
            let (r, carry) = b.overflowing_add(1);
            *b = r;
            if !carry {
                break;
            }
        }
        v
    } else {
        value.to_vec()
    };
    // Repeated division by 10 of a big-endian magnitude.
    let mut digits = Vec::new();
    while magnitude.iter().any(|&b| b != 0) {
        let mut rem = 0u32;
        for b in magnitude.iter_mut() {
            let cur = (rem << 8) | *b as u32;
            *b = (cur / 10) as u8;
            rem = cur % 10;
        }
        digits.push(b'0' + rem as u8);
    }
    if digits.is_empty() {
        digits.push(b'0');
    }
    if negative {
        digits.push(b'-');
    }
    digits.reverse();
    String::from_utf8(digits).unwrap_or_default()
}

/// The bit length of a non-negative INTEGER, as `BigInteger.bitLength ()`.
pub fn integer_bit_length(value: &[u8]) -> u32 {
    let trimmed: &[u8] = {
        let start = value.iter().position(|&b| b != 0).unwrap_or(value.len());
        &value[start..]
    };
    match trimmed.first() {
        None => 0,
        Some(&b) => (trimmed.len() as u32 - 1) * 8 + (8 - b.leading_zeros()),
    }
}

/// A UTCTime or GeneralizedTime (UTC, `Z`).
pub fn time(tlv: &Tlv) -> Option<SystemTime> {
    let s = std::str::from_utf8(tlv.value).ok()?;
    let s = s.strip_suffix('Z')?;
    let (year, rest) = match tlv.tag {
        UTC_TIME => {
            let yy: i64 = s.get(0..2)?.parse().ok()?;
            (if yy >= 50 { 1900 + yy } else { 2000 + yy }, s.get(2..)?)
        }
        GENERALIZED_TIME => (s.get(0..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    let num = |r: std::ops::Range<usize>| -> Option<i64> { rest.get(r)?.parse().ok() };
    let (month, day, hour, minute) = (num(0..2)?, num(2..4)?, num(4..6)?, num(6..8)?);
    let (second, fraction) = if rest.len() >= 10 { (num(8..10)?, rest.get(10..).unwrap_or("")) } else { (0, "") };
    let nanos = fraction.strip_prefix('.').map_or(0, |f| {
        let digits: String = f.chars().take(9).collect();
        format!("{digits:0<9}").parse::<u64>().unwrap_or(0)
    });
    let days = days_from_civil(year, month, day);
    let secs = days * 86_400 + hour * 3600 + minute * 60 + second;
    if secs >= 0 {
        Some(SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64) + Duration::from_nanos(nanos))
    } else {
        Some(SystemTime::UNIX_EPOCH - Duration::from_secs((-secs) as u64))
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date.
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Writes one element.
pub fn write(tag: u8, value: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let len = value.len();
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes: Vec<u8> = len.to_be_bytes().iter().copied().skip_while(|&b| b == 0).collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
    out.extend_from_slice(value);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decimal_and_bit_length() {
        assert_eq!("0", integer_decimal(&[0]));
        assert_eq!("255", integer_decimal(&[0, 0xFF]));
        assert_eq!("-1", integer_decimal(&[0xFF]));
        assert_eq!("72623859790382856", integer_decimal(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]));
        assert_eq!(2048, integer_bit_length(&[&[0u8][..], &[0x80; 256][..]].concat()));
        assert_eq!("1.2.840.113549.1.1.11", oid_string(&oid_bytes("1.2.840.113549.1.1.11")));
    }
}
