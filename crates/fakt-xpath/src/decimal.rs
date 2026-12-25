//! XPath decimals are finite base-ten numbers. Keep all digits until an
//! operation explicitly rounds, including when evaluating numeric literals.
use num_bigint::BigInt;
use num_traits::{Signed, Zero};
use std::cmp::Ordering;

/// As Java's BigDecimal, a number has a scale, which can be negative: 1E2 is not 100 when it is written or divided by.
#[derive(Clone, Debug)]
pub struct Decimal {
    coefficient: BigInt,
    scale: i64,
}

fn power(n: i64) -> BigInt {
    BigInt::from(10).pow(n.max(0) as u32)
}

impl From<BigInt> for Decimal {
    fn from(coefficient: BigInt) -> Self {
        Self {
            coefficient,
            scale: 0,
        }
    }
}

impl std::ops::Neg for Decimal {
    type Output = Self;
    fn neg(self) -> Self {
        Self {
            coefficient: -self.coefficient,
            ..self
        }
    }
}

impl PartialEq for Decimal {
    fn eq(&self, other: &Self) -> bool {
        self.compare(other) == Ordering::Equal
    }
}

impl std::ops::Add for Decimal {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        let scale = self.scale.max(other.scale);
        Self { coefficient: self.scaled(scale) + other.scaled(scale), scale }
    }
}

impl Decimal {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim_matches([' ', '\t', '\r', '\n']);
        let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
        let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        let digits = [whole, fraction].concat();
        if !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut coefficient = BigInt::parse_bytes(digits.as_bytes(), 10)?;
        if text.starts_with('-') {
            coefficient = -coefficient;
        }
        Some(Self {
            coefficient,
            scale: fraction.len().try_into().ok()?,
        })
    }

    pub fn signum(&self) -> i32 {
        self.coefficient.cmp(&BigInt::zero()) as i32
    }

    /// The number the double `x` is exactly, as BigDecimal's constructor takes it.
    pub fn from_double(x: f64) -> Option<Self> {
        if !x.is_finite() {
            return None;
        }
        let bits = x.abs().to_bits();
        let exponent = (bits >> 52) as i32;
        let fraction = bits & ((1 << 52) - 1);
        let (mut mantissa, mut exponent) = if exponent == 0 { (fraction, -1074) } else { (fraction | 1 << 52, exponent - 1075) };
        while mantissa != 0 && mantissa % 2 == 0 {
            (mantissa, exponent) = (mantissa / 2, exponent + 1);
        }
        let mut coefficient = BigInt::from(mantissa);
        if x < 0.0 {
            coefficient = -coefficient;
        }
        if mantissa == 0 || exponent >= 0 {
            return Some((coefficient << exponent.max(0)).into());
        }
        let scale = i64::from(-exponent);
        Some(Self { coefficient: coefficient * BigInt::from(5).pow(scale as u32), scale })
    }

    /// Without zeros at its end, as every decimal of Saxon.
    pub fn stripped(mut self) -> Self {
        if self.is_zero() {
            return BigInt::zero().into();
        }
        let digits = self.coefficient.to_string();
        let zeros = (digits.len() - digits.trim_end_matches('0').len()) as i64;
        self.coefficient /= power(zeros);
        self.scale -= zeros;
        self
    }

    /// Like BigDecimal.toPlainString, retain the lexical scale even for zero.
    pub fn to_plain_string(&self) -> String {
        if self.scale <= 0 {
            return (&self.coefficient * power(-self.scale)).to_string();
        }
        let mut digits = self.coefficient.to_string();
        let sign = usize::from(self.coefficient.is_negative());
        let scale = self.scale as usize;
        digits.insert_str(
            sign,
            &"0".repeat((scale + 1 + sign).saturating_sub(digits.len())),
        );
        digits.insert(digits.len() - scale, '.');
        digits
    }

    pub fn plain(&self) -> String {
        if self.scale <= 0 || self.is_zero() {
            return (&self.coefficient * power(-self.scale)).to_string();
        }
        self.to_plain_string()
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }

    pub fn is_zero(&self) -> bool {
        self.coefficient.is_zero()
    }

    pub fn abs(mut self) -> Self {
        self.coefficient = self.coefficient.abs();
        self
    }

    fn scaled(&self, scale: i64) -> BigInt {
        if self.scale == scale {
            self.coefficient.clone()
        } else {
            &self.coefficient * power(scale - self.scale)
        }
    }

    pub fn compare(&self, other: &Self) -> Ordering {
        let scale = self.scale.max(other.scale);
        self.scaled(scale).cmp(&other.scaled(scale))
    }

    pub fn integer(&self) -> BigInt {
        &self.coefficient * power(-self.scale) / power(self.scale)
    }

    pub fn round(self, places: i64, mode: Round) -> Self {
        let drop = self.scale.saturating_sub(places);
        if drop <= 0 {
            return self;
        }
        if drop as u64 > self.coefficient.bits() + 1 && matches!(mode, Round::Even | Round::Nearest)
        {
            return BigInt::zero().into();
        }
        let factor = power(drop);
        let mut q = &self.coefficient / &factor;
        let remainder = &self.coefficient % &factor;
        let up = match mode {
            Round::Floor => remainder.is_negative(),
            Round::Ceiling => remainder.is_positive(),
            Round::Even | Round::Nearest => match (remainder.abs() * 2u8).cmp(&factor) {
                Ordering::Less => false,
                Ordering::Greater => true,
                Ordering::Equal => match mode {
                    Round::Even => q.bit(0),
                    _ => remainder.is_positive(),
                },
            },
        };
        if up {
            q += remainder.signum();
        }
        if places < 0 {
            q *= power(places.saturating_neg());
        }
        Self {
            coefficient: q,
            scale: places.max(0),
        }
    }

    pub fn arithmetic(
        self,
        op: crate::ast::ArithOp,
        other: Self,
    ) -> Result<crate::Atomic, crate::XPathError> {
        use crate::ast::ArithOp::*;
        use crate::{Atomic, XPathError};
        if matches!(op, Div | IDiv | Mod) && other.is_zero() {
            return Err(XPathError::Arithmetic("division by zero".into()));
        }
        let mut scale = self.scale.max(other.scale);
        let coefficient = match op {
            Add => self.scaled(scale) + other.scaled(scale),
            Sub => self.scaled(scale) - other.scaled(scale),
            Mod => self.scaled(scale) % other.scaled(scale),
            IDiv => return Ok(Atomic::Int(self.scaled(scale) / other.scaled(scale))),
            Mul => {
                scale = self.scale + other.scale;
                self.coefficient * other.coefficient
            }
            Div => {
                // Saxon 13 Calculator.internalDecimalDivide uses HALF_DOWN.
                scale = 18 + (self.scale - other.scale).max(0);
                let x = self.scaled(other.scale + scale);
                let y = other.coefficient;
                let mut q = &x / &y;
                if (&x % &y).abs() * 2u8 > y.abs() {
                    q += x.signum() * y.signum();
                }
                q
            }
        };
        Ok(Atomic::Dec(Self { coefficient, scale }.stripped()))
    }
}

pub enum Round {
    Nearest,
    Even,
    Floor,
    Ceiling,
}
