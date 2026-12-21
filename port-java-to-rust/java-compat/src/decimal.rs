//! A decimal number with a scale, as Java's `BigDecimal` keeps it (`2`, `2.0` and `2.00` differ in
//! how they are written but compare equal).

use std::cmp::Ordering;
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy)]
pub struct Decimal {
    unscaled: i128,
    scale: u32,
}

impl Decimal {
    pub const ZERO: Decimal = Decimal { unscaled: 0, scale: 0 };

    pub fn new(unscaled: i128, scale: u32) -> Decimal {
        Decimal { unscaled, scale }
    }

    pub fn scale(&self) -> u32 {
        self.scale
    }

    pub fn signum(&self) -> i32 {
        self.unscaled.signum() as i32
    }

    fn rescaled(&self, scale: u32) -> i128 {
        self.unscaled * 10i128.pow(scale - self.scale)
    }

    pub fn add(&self, other: &Decimal) -> Decimal {
        let scale = self.scale.max(other.scale);
        Decimal { unscaled: self.rescaled(scale) + other.rescaled(scale), scale }
    }

    pub fn subtract(&self, other: &Decimal) -> Decimal {
        self.add(&other.negate())
    }

    pub fn negate(&self) -> Decimal {
        Decimal { unscaled: -self.unscaled, scale: self.scale }
    }

    pub fn multiply(&self, other: &Decimal) -> Decimal {
        Decimal { unscaled: self.unscaled * other.unscaled, scale: self.scale + other.scale }
    }

    /// `movePointLeft(n)` for a value with a non-negative scale.
    pub fn move_point_left(&self, n: u32) -> Decimal {
        Decimal { unscaled: self.unscaled, scale: self.scale + n }
    }

    /// `setScale(scale, RoundingMode.HALF_UP)`.
    pub fn set_scale_half_up(&self, scale: u32) -> Decimal {
        if scale >= self.scale {
            return Decimal { unscaled: self.rescaled(scale), scale };
        }
        let div = 10i128.pow(self.scale - scale);
        let q = self.unscaled / div;
        let r = self.unscaled % div;
        let q = if r.abs() * 2 >= div { q + self.unscaled.signum() } else { q };
        Decimal { unscaled: q, scale }
    }

    /// `setScale(scale, RoundingMode.HALF_EVEN)`.
    pub fn set_scale_half_even(&self, scale: u32) -> Decimal {
        if scale >= self.scale {
            return Decimal { unscaled: self.rescaled(scale), scale };
        }
        let div = 10i128.pow(self.scale - scale);
        let q = self.unscaled / div;
        let r = (self.unscaled % div).abs();
        let up = r * 2 > div || (r * 2 == div && q % 2 != 0);
        Decimal { unscaled: if up { q + self.unscaled.signum() } else { q }, scale }
    }

    /// The unscaled value.
    pub fn unscaled(&self) -> i128 {
        self.unscaled
    }

    /// `setScale(scale)` with no rounding: `None` where a digit would be lost.
    pub fn set_scale_exact(&self, scale: u32) -> Option<Decimal> {
        let d = self.set_scale_half_up(scale);
        (d.cmp(self) == Ordering::Equal).then_some(d)
    }

    /// The scale of `stripTrailingZeros()` (negative for multiples of ten).
    pub fn stripped_scale(&self) -> i64 {
        if self.unscaled == 0 {
            return 0;
        }
        let mut u = self.unscaled;
        let mut s = self.scale as i64;
        while u % 10 == 0 {
            u /= 10;
            s -= 1;
        }
        s
    }

    /// `stripTrailingZeros()`, kept at a scale of at least 0.
    pub fn strip_trailing_zeros(&self) -> Decimal {
        let mut d = *self;
        while d.scale > 0 && d.unscaled % 10 == 0 {
            d.unscaled /= 10;
            d.scale -= 1;
        }
        if d.unscaled == 0 {
            d.scale = 0;
        }
        d
    }

    /// `toPlainString()`.
    pub fn to_plain_string(&self) -> String {
        let neg = self.unscaled < 0;
        let digits = self.unscaled.unsigned_abs().to_string();
        let s = self.scale as usize;
        let body = if s == 0 {
            digits
        } else if digits.len() > s {
            format!("{}.{}", &digits[..digits.len() - s], &digits[digits.len() - s..])
        } else {
            format!("0.{}{}", "0".repeat(s - digits.len()), digits)
        };
        if neg { format!("-{body}") } else { body }
    }

    pub fn to_f64(&self) -> f64 {
        self.unscaled as f64 / 10f64.powi(self.scale as i32)
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Decimal {}

impl PartialOrd for Decimal {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Decimal {
    fn cmp(&self, other: &Self) -> Ordering {
        let scale = self.scale.max(other.scale);
        self.rescaled(scale).cmp(&other.rescaled(scale))
    }
}

impl fmt::Display for Decimal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_plain_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseDecimalError;

impl FromStr for Decimal {
    type Err = ParseDecimalError;

    /// The plain notation `new BigDecimal(String)` accepts (`-12.50`, `+3`, `.5`, `7.`), and an
    /// exponent (`1E+3`).
    fn from_str(s: &str) -> Result<Decimal, ParseDecimalError> {
        let (mantissa, exp) = match s.find(['e', 'E']) {
            Some(i) => (&s[..i], s[i + 1..].parse::<i64>().map_err(|_| ParseDecimalError)?),
            None => (s, 0),
        };
        let (neg, m) = match mantissa.as_bytes().first() {
            Some(b'-') => (true, &mantissa[1..]),
            Some(b'+') => (false, &mantissa[1..]),
            _ => (false, mantissa),
        };
        let (int, frac) = m.split_once('.').unwrap_or((m, ""));
        if int.is_empty() && frac.is_empty() || !int.bytes().chain(frac.bytes()).all(|b| b.is_ascii_digit()) {
            return Err(ParseDecimalError);
        }
        let digits = format!("{int}{frac}");
        if digits.len() > 36 {
            return Err(ParseDecimalError);
        }
        let mut unscaled: i128 = if digits.is_empty() { 0 } else { digits.parse().map_err(|_| ParseDecimalError)? };
        let mut scale = frac.len() as i64 - exp;
        while scale < 0 {
            unscaled = unscaled.checked_mul(10).ok_or(ParseDecimalError)?;
            scale += 1;
        }
        Ok(Decimal { unscaled: if neg { -unscaled } else { unscaled }, scale: scale as u32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Decimal {
        s.parse().unwrap()
    }

    #[test]
    fn behaves_like_big_decimal() {
        assert_eq!(d("2").multiply(&d("450.00")).set_scale_half_up(2).to_plain_string(), "900.00");
        assert_eq!(d("1.125").multiply(&d("3.3333")).set_scale_half_up(2).to_plain_string(), "3.75");
        assert_eq!(d("12.5").set_scale_exact(2).unwrap().to_plain_string(), "12.50");
        assert_eq!(d("886.50").multiply(&d("20")).move_point_left(2).set_scale_half_up(2).to_plain_string(), "177.30");
        assert_eq!(d("-0.005").set_scale_half_up(2).to_plain_string(), "-0.01");
        assert_eq!(d("5.50"), d("5.5"));
        assert_eq!(d("0.00100").stripped_scale(), 3);
        assert_eq!(d("100").stripped_scale(), -2);
        assert_eq!(d(".5").to_plain_string(), "0.5");
    }
}
