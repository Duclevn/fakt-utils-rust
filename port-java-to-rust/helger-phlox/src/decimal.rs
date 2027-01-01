//! The number of a `BigDecimal` as the invoice writes it, with all its digits. Phlox only compares numbers and writes
//! them out, so nothing is ever rounded or refused for its length.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decimal {
    negative: bool,
    /// Without zeros in front; empty for zero.
    whole: String,
    /// With the zeros at its end: `2.0` and `2.00` are written as they are.
    fraction: String,
}

impl Decimal {
    /// Plain notation, such as `-12.50`, `+3`, `.5` and `7.`, with the digits of any script, as `BigDecimal` reads it.
    pub fn parse(text: &str) -> Option<Decimal> {
        let text = &text.chars().map(ascii_digit).collect::<String>();
        let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
        let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
        if whole.is_empty() && fraction.is_empty() || !whole.bytes().chain(fraction.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut number = Decimal { negative: false, whole: whole.trim_start_matches('0').into(), fraction: fraction.into() };
        number.negative = text.starts_with('-') && !number.is_zero();
        Some(number)
    }

    pub fn is_zero(&self) -> bool {
        self.whole.is_empty() && self.needed_scale() == 0
    }
    pub fn is_negative(&self) -> bool {
        self.negative
    }

    /// The digits after the point.
    pub fn scale(&self) -> usize {
        self.fraction.len()
    }

    /// The digits after the point without the zeros at their end.
    pub fn needed_scale(&self) -> usize {
        self.fraction.trim_end_matches('0').len()
    }

    /// The digits before the point, and after it as many as there are to be: zeros are added or left out there, and
    /// no other digit is lost.
    pub fn digits(&self, least_scale: usize) -> (&str, String) {
        let whole = if self.whole.is_empty() { "0" } else { &self.whole };
        let fraction = &self.fraction[..self.needed_scale()];
        (whole, format!("{fraction:0<least_scale$}"))
    }

    /// `toPlainString()`.
    pub fn to_plain_string(&self) -> String {
        let (sign, point) = (if self.negative { "-" } else { "" }, if self.fraction.is_empty() { "" } else { "." });
        format!("{sign}{}{point}{}", self.digits(0).0, self.fraction)
    }

    pub fn compare(&self, other: &Decimal) -> Ordering {
        let size = |d: &Decimal| (d.whole.len(), d.whole.clone(), d.fraction[..d.needed_scale()].to_string());
        match (self.negative, other.negative) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => size(self).cmp(&size(other)),
            (true, true) => size(other).cmp(&size(self)),
        }
    }
}

/// The digit that `Character.digit` sees in `c`, or `c` itself. Those beyond U+FFFF are two characters to Java, and
/// no digits.
fn ascii_digit(c: char) -> char {
    const ZEROS: [u32; 36] = [
        0x660, 0x6f0, 0x7c0, 0x966, 0x9e6, 0xa66, 0xae6, 0xb66, 0xbe6, 0xc66, 0xce6, 0xd66, 0xde6, 0xe50, 0xed0, 0xf20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946,
        0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0, 0xa9f0, 0xaa50, 0xabf0, 0xff10,
    ];
    let digit = ZEROS.iter().find_map(|zero| char::from_digit((c as u32).checked_sub(*zero)?, 10));
    digit.unwrap_or(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_every_digit() {
        let d = |text: &str| Decimal::parse(text).unwrap();
        for text in ["0", "-12.50", "99999999999999999999.1234567890123456789", "0.00000000000000000000000000000000000000001", "100"] {
            assert_eq!(d(text).to_plain_string(), text);
        }
        for (text, plain) in [("+3", "3"), (".5", "0.5"), ("7.", "7"), ("-0.00", "0.00"), ("0000000000000000000000000000000000000000012.5", "12.5")] {
            assert_eq!(d(text).to_plain_string(), plain);
        }
        assert!(["", "+", ".", "1,5", "1e3", "--1", " 1"].iter().all(|text| Decimal::parse(text).is_none()));
        assert_eq!(d("12.5000").digits(2), ("12", "50".into()));
        assert_eq!(d("12.345").digits(2), ("12", "345".into()));
        assert_eq!(d("1.000").compare(&d("1")), Ordering::Equal);
        for order in [["-2", "-1.5"], ["-1", "0"], ["9.99", "10"], ["0.1", "0.11"], ["-1", "1"], ["1", "1.01"]] {
            assert_eq!(d(order[0]).compare(&d(order[1])), Ordering::Less, "{order:?}");
        }
    }
}
