//! Items, atomic values and their conversions.

use std::cmp::Ordering;
use std::rc::Rc;

use crate::decimal::Decimal;
use num_bigint::BigInt;
use num_traits::{FromPrimitive, ToPrimitive, Zero};
use roxmltree::{Node, NodeType};

use crate::XPathError;
use crate::ast::AtomicType;

/// A node of the data model: a tree node, or an attribute of an element.
#[derive(Clone, Copy)]
pub struct XNode<'d> {
    pub node: Node<'d, 'd>,
    pub attr: Option<usize>,
}

impl PartialEq for XNode<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.node.id() == other.node.id() && self.attr == other.attr
    }
}
impl Eq for XNode<'_> {}

impl std::fmt::Debug for XNode<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "XNode({}{})", self.name(), self.attr.map(|a| format!("@{a}")).unwrap_or_default())
    }
}

impl<'d> XNode<'d> {
    pub fn new(node: Node<'d, 'd>) -> Self {
        XNode { node, attr: None }
    }

    /// Key that sorts nodes in document order (attributes right after their element).
    pub fn order_key(&self) -> (usize, usize) {
        (self.node.id().get() as usize, self.attr.map(|a| a + 1).unwrap_or(0))
    }

    pub fn is_attribute(&self) -> bool {
        self.attr.is_some()
    }

    pub fn is_element(&self) -> bool {
        self.attr.is_none() && self.node.is_element()
    }

    pub fn attribute(&self) -> Option<roxmltree::Attribute<'d, 'd>> {
        self.attr.and_then(|i| self.node.attributes().nth(i))
    }

    pub fn parent(&self) -> Option<XNode<'d>> {
        if self.attr.is_some() { Some(XNode::new(self.node)) } else { self.node.parent().map(XNode::new) }
    }

    pub fn root(&self) -> XNode<'d> {
        XNode::new(self.node.document().root())
    }

    pub fn namespace_uri(&self) -> &'d str {
        if let Some(a) = self.attribute() {
            a.namespace().unwrap_or("")
        } else if self.node.is_element() {
            self.node.tag_name().namespace().unwrap_or("")
        } else {
            ""
        }
    }

    pub fn local_name(&self) -> &'d str {
        if let Some(a) = self.attribute() {
            a.name()
        } else {
            match self.node.node_type() {
                NodeType::Element => self.node.tag_name().name(),
                NodeType::PI => self.node.pi().map(|p| p.target).unwrap_or(""),
                _ => "",
            }
        }
    }

    pub fn name(&self) -> String {
        let local = self.local_name();
        let ns = self.namespace_uri();
        // name() is the name as written. Two prefixes can stand for one namespace, and rules compare it.
        if self.attribute().is_none() && self.node.is_element() {
            let source = &self.node.document().input_text()[self.node.range()];
            if let Some(written) = source.strip_prefix('<').and_then(|s| s.split(|c: char| c.is_ascii_whitespace() || c == '/' || c == '>').next()) {
                return written.to_string();
            }
        }
        if ns.is_empty() {
            return local.to_string();
        }
        let holder = self.node;
        match holder.lookup_prefix(ns) {
            Some(p) if !p.is_empty() => format!("{p}:{local}"),
            _ => local.to_string(),
        }
    }

    pub fn string_value(&self) -> String {
        if let Some(a) = self.attribute() {
            return a.value().to_string();
        }
        match self.node.node_type() {
            NodeType::Root | NodeType::Element => {
                let mut s = String::new();
                for d in self.node.descendants() {
                    if d.is_text() {
                        s.push_str(d.text().unwrap_or(""));
                    }
                }
                s
            }
            NodeType::Text | NodeType::Comment => self.node.text().unwrap_or("").to_string(),
            NodeType::PI => self.node.pi().and_then(|p| p.value).unwrap_or("").to_string(),
        }
    }
}

/// The computer's offset from UTC, in minutes: XPath's implicit timezone, as Saxon takes it for Java.
pub fn implicit_timezone() -> i16 {
    static OFFSET: std::sync::OnceLock<i16> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(|| (chrono::Local::now().offset().local_minus_utc() / 60) as i16)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    /// Timezone offset in minutes, if given.
    pub tz: Option<i16>,
}

impl Date {
    pub fn parse(s: &str) -> Option<Date> {
        let s = s.trim_matches([' ', '\t', '\r', '\n']);
        let (neg, body) = match s.strip_prefix('-') {
            Some(r) => (true, r),
            None => (false, s),
        };
        let (ymd, tz) = split_timezone(body)?;
        let mut parts = ymd.splitn(3, '-');
        let y = parts.next()?;
        let m = parts.next()?;
        let d = parts.next()?;
        if y.len() < 4
            || y.len() > 4 && y.starts_with('0')
            || m.len() != 2
            || d.len() != 2
            || !(y.bytes().chain(m.bytes()).chain(d.bytes())).all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let year: i32 = y.parse().ok()?;
        let year = if neg { -year } else { year };
        let month: u8 = m.parse().ok()?;
        let day: u8 = d.parse().ok()?;
        if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
            return None;
        }
        Some(Date { year, month, day, tz })
    }

    fn days(&self) -> i64 {
        // Days since 1970-01-01 (proleptic Gregorian).
        let y = self.year as i64 - if self.month <= 2 { 1 } else { 0 };
        let era = if y >= 0 { y } else { y - 399 } / 400;
        let yoe = y - era * 400;
        let m = self.month as i64;
        let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + self.day as i64 - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146097 + doe - 719468
    }

    /// Minutes since the epoch at the start of the day, in UTC. A date without a timezone is in the
    /// [`implicit_timezone`].
    pub fn instant(&self) -> i64 {
        self.days() * 1440 - self.tz.unwrap_or_else(implicit_timezone) as i64
    }

    pub fn to_string(&self) -> String {
        let mut s = if self.year < 0 {
            format!("-{:04}-{:02}-{:02}", -self.year, self.month, self.day)
        } else {
            format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
        };
        match self.tz {
            None => {}
            Some(0) => s.push('Z'),
            Some(t) => s.push_str(&format!("{}{:02}:{:02}", if t < 0 { '-' } else { '+' }, t.abs() / 60, t.abs() % 60)),
        }
        s
    }
}

/// A date or time without its timezone, and that in minutes. Saxon takes up to 14:59.
fn split_timezone(text: &str) -> Option<(&str, Option<i16>)> {
    if let Some(rest) = text.strip_suffix('Z') {
        return Some((rest, Some(0)));
    }
    let bytes = text.as_bytes();
    if bytes.len() <= 10 || !matches!(bytes[bytes.len() - 6], b'+' | b'-') || bytes[bytes.len() - 3] != b':' {
        return Some((text, None));
    }
    let (rest, zone) = text.split_at(text.len() - 6);
    let number = |digits: &str| digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse::<i16>().ok())?;
    let (hours, minutes) = (number(zone.get(1..3)?)?, number(zone.get(4..6)?)?);
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    (hours <= 14 && minutes <= 59).then_some((rest, Some(sign * (hours * 60 + minutes))))
}

fn is_time(text: &str) -> bool {
    let time = split_timezone(text.trim_matches([' ', '\t', '\r', '\n'])).map_or("", |(time, _)| time);
    // Without this a second timezone could follow.
    time.bytes().all(|b| b.is_ascii_digit() || matches!(b, b':' | b'.')) && fakt_xsd::dates::is_time(time)
}

fn days_in_month(y: i32, m: u8) -> u8 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 {
                29
            } else {
                28
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Atomic {
    Untyped(Rc<str>),
    Str(Rc<str>),
    Bool(bool),
    Int(BigInt),
    Dec(Decimal),
    Dbl(f64),
    Date(Date),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item<'d> {
    Node(XNode<'d>),
    Atomic(Atomic),
}

pub type Seq<'d> = Vec<Item<'d>>;

impl<'d> Item<'d> {
    pub fn atomize(&self) -> Atomic {
        match self {
            Item::Node(n) => Atomic::Untyped(Rc::from(n.string_value().as_str())),
            Item::Atomic(a) => a.clone(),
        }
    }

    pub fn string_value(&self) -> String {
        match self {
            Item::Node(n) => n.string_value(),
            Item::Atomic(a) => a.to_xs_string(),
        }
    }
}

pub fn format_double(d: f64) -> String {
    if d.is_nan() {
        return "NaN".into();
    }
    if d.is_infinite() {
        return if d > 0.0 { "INF".into() } else { "-INF".into() };
    }
    if d == 0.0 {
        return if d.is_sign_negative() { "-0".into() } else { "0".into() };
    }
    let a = d.abs();
    if (1e-6..1e6).contains(&a) {
        let s = format!("{d}");
        // Rust prints shortest round-trip form without exponent in this range.
        return s;
    }
    // Canonical form: mantissa with one digit before the point, then E and the exponent.
    let s = format!("{d:E}");
    let (mant, exp) = s.split_once('E').unwrap();
    let mant = if mant.contains('.') { mant.to_string() } else { format!("{mant}.0") };
    format!("{mant}E{exp}")
}

pub fn format_decimal(d: &Decimal) -> String {
    d.plain()
}

impl Atomic {
    pub fn str(s: &str) -> Atomic {
        Atomic::Str(Rc::from(s))
    }

    pub fn is_numeric(&self) -> bool {
        matches!(self, Atomic::Int(_) | Atomic::Dec(_) | Atomic::Dbl(_))
    }

    pub fn is_stringlike(&self) -> bool {
        matches!(self, Atomic::Str(_) | Atomic::Untyped(_))
    }

    pub fn to_xs_string(&self) -> String {
        match self {
            Atomic::Untyped(s) | Atomic::Str(s) => s.to_string(),
            Atomic::Bool(b) => b.to_string(),
            Atomic::Int(i) => i.to_string(),
            Atomic::Dec(d) => format_decimal(d),
            Atomic::Dbl(d) => format_double(*d),
            Atomic::Date(d) => d.to_string(),
        }
    }

    pub fn to_double(&self) -> f64 {
        match self {
            Atomic::Int(i) => i.to_f64().unwrap_or(f64::NAN),
            Atomic::Dec(d) => d.plain().parse().unwrap_or(f64::NAN),
            Atomic::Dbl(d) => *d,
            Atomic::Bool(b) => {
                if *b {
                    1.0
                } else {
                    0.0
                }
            }
            Atomic::Untyped(s) | Atomic::Str(s) => parse_double(s).unwrap_or(f64::NAN),
            Atomic::Date(_) => f64::NAN,
        }
    }

    /// Casts to the given type, following XPath 2.0 casting rules for the types the rules use.
    pub fn cast(&self, t: AtomicType) -> Result<Atomic, XPathError> {
        let fail = || XPathError::Cast(format!("cannot cast '{}' to {:?}", self.to_xs_string(), t));
        Ok(match t {
            AtomicType::AnyAtomic => self.clone(),
            AtomicType::String => Atomic::Str(Rc::from(self.to_xs_string().as_str())),
            AtomicType::UntypedAtomic => Atomic::Untyped(Rc::from(self.to_xs_string().as_str())),
            AtomicType::Boolean => match self {
                Atomic::Bool(b) => Atomic::Bool(*b),
                Atomic::Untyped(s) | Atomic::Str(s) => match s.trim_matches([' ', '\t', '\r', '\n']) {
                    "true" | "1" => Atomic::Bool(true),
                    "false" | "0" => Atomic::Bool(false),
                    _ => return Err(fail()),
                },
                Atomic::Int(i) => Atomic::Bool(!i.is_zero()),
                Atomic::Dec(d) => Atomic::Bool(!d.is_zero()),
                Atomic::Dbl(d) => Atomic::Bool(*d != 0.0 && !d.is_nan()),
                Atomic::Date(_) => return Err(fail()),
            },
            AtomicType::Double | AtomicType::Float => match self {
                Atomic::Untyped(s) | Atomic::Str(s) => Atomic::Dbl(parse_double(s).ok_or_else(fail)?),
                Atomic::Date(_) => return Err(fail()),
                other => Atomic::Dbl(other.to_double()),
            },
            AtomicType::Decimal => match self {
                Atomic::Untyped(s) | Atomic::Str(s) => decimal_of(s).ok_or_else(fail)?,
                Atomic::Int(i) => Atomic::Dec(i.clone().into()),
                Atomic::Dec(d) => Atomic::Dec(d.clone()),
                Atomic::Dbl(d) => Atomic::Dec(Decimal::from_double(*d).ok_or_else(fail)?),
                Atomic::Bool(b) => Atomic::Dec(BigInt::from(*b).into()),
                Atomic::Date(_) => return Err(fail()),
            },
            AtomicType::Integer => match self {
                Atomic::Untyped(s) | Atomic::Str(s) => Atomic::Int(parse_integer(s).ok_or_else(fail)?),
                Atomic::Int(i) => Atomic::Int(i.clone()),
                Atomic::Dec(d) => Atomic::Int(d.integer()),
                Atomic::Dbl(d) => {
                    if !d.is_finite() {
                        return Err(fail());
                    }
                    Atomic::Int(BigInt::from_f64(*d).ok_or_else(fail)?)
                }
                Atomic::Bool(b) => Atomic::Int(BigInt::from(*b)),
                Atomic::Date(_) => return Err(fail()),
            },
            AtomicType::IntegerWithin(min, max) => match self.cast(AtomicType::Integer)? {
                Atomic::Int(i) if min.is_none_or(|min| i >= min.into()) && max.is_none_or(|max| i <= max.into()) => Atomic::Int(i),
                _ => return Err(fail()),
            },
            AtomicType::Date => match self {
                Atomic::Untyped(s) | Atomic::Str(s) => Atomic::Date(Date::parse(s).ok_or_else(fail)?),
                Atomic::Date(d) => Atomic::Date(*d),
                _ => return Err(fail()),
            },
            AtomicType::Time => return Err(XPathError::Unsupported("values of xs:time".into())),
        })
    }

    pub fn is_castable(&self, t: AtomicType) -> bool {
        match (t, self) {
            (AtomicType::Time, Atomic::Untyped(s) | Atomic::Str(s)) => is_time(s),
            _ => self.cast(t).is_ok(),
        }
    }
}

pub fn parse_double(s: &str) -> Option<f64> {
    let t = s.trim_matches([' ', '\t', '\r', '\n']);
    match t {
        "INF" | "+INF" => return Some(f64::INFINITY),
        "-INF" => return Some(f64::NEG_INFINITY),
        "NaN" => return Some(f64::NAN),
        _ => {}
    }
    let ok = !t.is_empty() && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-')) && t.chars().any(|c| c.is_ascii_digit());
    if !ok {
        return None;
    }
    t.parse::<f64>().ok()
}

/// The decimal in `s`, which is an integer when it looks like a short one, as in Saxon.
fn decimal_of(s: &str) -> Option<Atomic> {
    let parsed = Decimal::parse(s)?;
    let digits = s.trim_matches([' ', '\t', '\r', '\n']).trim_start_matches('+');
    Some(if digits.contains('.') || digits.len() >= 16 { Atomic::Dec(parsed.stripped()) } else { Atomic::Int(parsed.integer()) })
}

pub fn parse_integer(s: &str) -> Option<BigInt> {
    let t = s.trim_matches([' ', '\t', '\r', '\n']);
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    if body.is_empty() || !body.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    t.strip_prefix('+').unwrap_or(t).parse().ok()
}

/// Compares two atomic values that already have comparable types.
pub fn compare_atomic(a: &Atomic, b: &Atomic) -> Result<Option<Ordering>, XPathError> {
    use Atomic::*;
    Ok(match (a, b) {
        (Str(x) | Untyped(x), Str(y) | Untyped(y)) => Some(x.as_ref().cmp(y.as_ref())),
        (Bool(x), Bool(y)) => Some(x.cmp(y)),
        (Date(x), Date(y)) => Some(x.instant().cmp(&y.instant())),
        (Int(x), Int(y)) => Some(x.cmp(y)),
        (Int(_) | Dec(_), Int(_) | Dec(_)) => {
            let x = to_dec(a)?;
            let y = to_dec(b)?;
            Some(x.compare(&y))
        }
        (x, y) if x.is_numeric() && y.is_numeric() => x.to_double().partial_cmp(&y.to_double()),
        _ => {
            return Err(XPathError::Type(format!("cannot compare {} with {}", type_name(a), type_name(b))));
        }
    })
}

pub fn to_dec(a: &Atomic) -> Result<Decimal, XPathError> {
    match a {
        Atomic::Int(i) => Ok(i.clone().into()),
        Atomic::Dec(d) => Ok(d.clone()),
        other => match other.cast(AtomicType::Decimal)? {
            Atomic::Int(i) => Ok(i.into()),
            Atomic::Dec(d) => Ok(d),
            _ => unreachable!(),
        },
    }
}

pub fn type_name(a: &Atomic) -> &'static str {
    match a {
        Atomic::Untyped(_) => "xs:untypedAtomic",
        Atomic::Str(_) => "xs:string",
        Atomic::Bool(_) => "xs:boolean",
        Atomic::Int(_) => "xs:integer",
        Atomic::Dec(_) => "xs:decimal",
        Atomic::Dbl(_) => "xs:double",
        Atomic::Date(_) => "xs:date",
    }
}
