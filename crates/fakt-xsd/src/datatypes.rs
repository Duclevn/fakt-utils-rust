//! Built-in datatypes and facets.

use std::rc::Rc;

use crate::dates;
use crate::names::{is_name, is_name_char, is_ncname};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhiteSpace {
    Preserve,
    Replace,
    Collapse,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Builtin {
    AnySimpleType,
    String,
    NormalizedString,
    Token,
    Language,
    Name,
    NCName,
    Id,
    IdRef,
    IdRefs,
    Entity,
    NmToken,
    NmTokens,
    QName,
    AnyUri,
    Boolean,
    Decimal,
    Integer,
    NonNegativeInteger,
    PositiveInteger,
    NonPositiveInteger,
    NegativeInteger,
    Long,
    Int,
    Short,
    Byte,
    UnsignedLong,
    UnsignedInt,
    UnsignedShort,
    UnsignedByte,
    Double,
    Float,
    Date,
    Time,
    DateTime,
    Duration,
    GYear,
    GYearMonth,
    GMonth,
    GMonthDay,
    GDay,
    Base64Binary,
    HexBinary,
}

impl Builtin {
    pub const ALL: &'static [Builtin] = &[
        Builtin::AnySimpleType,
        Builtin::String,
        Builtin::NormalizedString,
        Builtin::Token,
        Builtin::Language,
        Builtin::Name,
        Builtin::NCName,
        Builtin::Id,
        Builtin::IdRef,
        Builtin::IdRefs,
        Builtin::Entity,
        Builtin::NmToken,
        Builtin::NmTokens,
        Builtin::QName,
        Builtin::AnyUri,
        Builtin::Boolean,
        Builtin::Decimal,
        Builtin::Integer,
        Builtin::NonNegativeInteger,
        Builtin::PositiveInteger,
        Builtin::NonPositiveInteger,
        Builtin::NegativeInteger,
        Builtin::Long,
        Builtin::Int,
        Builtin::Short,
        Builtin::Byte,
        Builtin::UnsignedLong,
        Builtin::UnsignedInt,
        Builtin::UnsignedShort,
        Builtin::UnsignedByte,
        Builtin::Double,
        Builtin::Float,
        Builtin::Date,
        Builtin::Time,
        Builtin::DateTime,
        Builtin::Duration,
        Builtin::GYear,
        Builtin::GYearMonth,
        Builtin::GMonth,
        Builtin::GMonthDay,
        Builtin::GDay,
        Builtin::Base64Binary,
        Builtin::HexBinary,
    ];

    pub fn name(self) -> &'static str {
        use Builtin::*;
        match self {
            AnySimpleType => "anySimpleType",
            String => "string",
            NormalizedString => "normalizedString",
            Token => "token",
            Language => "language",
            Name => "Name",
            NCName => "NCName",
            Id => "ID",
            IdRef => "IDREF",
            IdRefs => "IDREFS",
            Entity => "ENTITY",
            NmToken => "NMTOKEN",
            NmTokens => "NMTOKENS",
            QName => "QName",
            AnyUri => "anyURI",
            Boolean => "boolean",
            Decimal => "decimal",
            Integer => "integer",
            NonNegativeInteger => "nonNegativeInteger",
            PositiveInteger => "positiveInteger",
            NonPositiveInteger => "nonPositiveInteger",
            NegativeInteger => "negativeInteger",
            Long => "long",
            Int => "int",
            Short => "short",
            Byte => "byte",
            UnsignedLong => "unsignedLong",
            UnsignedInt => "unsignedInt",
            UnsignedShort => "unsignedShort",
            UnsignedByte => "unsignedByte",
            Double => "double",
            Float => "float",
            Date => "date",
            Time => "time",
            DateTime => "dateTime",
            Duration => "duration",
            GYear => "gYear",
            GYearMonth => "gYearMonth",
            GMonth => "gMonth",
            GMonthDay => "gMonthDay",
            GDay => "gDay",
            Base64Binary => "base64Binary",
            HexBinary => "hexBinary",
        }
    }

    pub fn white_space(self) -> WhiteSpace {
        match self {
            Builtin::String | Builtin::AnySimpleType => WhiteSpace::Preserve,
            Builtin::NormalizedString => WhiteSpace::Replace,
            _ => WhiteSpace::Collapse,
        }
    }

    /// Checks the lexical form of an already whitespace-normalized value.
    pub fn lexical_ok(self, v: &str) -> bool {
        use Builtin::*;
        match self {
            AnySimpleType | String | NormalizedString | Token => true,
            AnyUri => crate::uri::is_uri(v),
            Language => {
                let mut parts = v.split('-');
                let first = parts.next().unwrap_or("");
                (1..=8).contains(&first.len())
                    && first.chars().all(|c| c.is_ascii_alphabetic())
                    && parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
            }
            Name => is_name(v),
            NCName | Id | IdRef => is_ncname(v),
            // It names something of a DTD, which no document can have.
            Entity => false,
            IdRefs => !v.is_empty() && v.split(' ').all(is_ncname),
            NmToken => !v.is_empty() && v.chars().all(is_name_char),
            NmTokens => !v.is_empty() && v.split(' ').all(|t| t.chars().all(is_name_char)),
            QName => match v.split_once(':') {
                Some((prefix, local)) => is_ncname(prefix) && is_ncname(local),
                None => is_ncname(v),
            },
            Boolean => matches!(v, "true" | "false" | "1" | "0"),
            Decimal => decimal_ok(v),
            Integer => integer_value(v).is_some(),
            NonNegativeInteger | PositiveInteger | NonPositiveInteger | NegativeInteger | Long | Int | Short | Byte | UnsignedLong | UnsignedInt
            | UnsignedShort | UnsignedByte => integer_value(v).is_some() && !self.beyond(v),
            Double | Float => double_ok(v),
            Date => dates::is_date(v),
            Time => dates::is_time(v),
            DateTime => dates::is_date_time(v),
            Duration => dates::is_duration(v),
            GYear => dates::is_year(v),
            GYearMonth => dates::is_year_month(v),
            GMonth => dates::is_month(v),
            GMonthDay => dates::is_month_day(v),
            GDay => dates::is_day_of_month(v),
            Base64Binary => base64_ok(v),
            HexBinary => v.len().is_multiple_of(2) && v.chars().all(|c| c.is_ascii_hexdigit()),
        }
    }

    /// The least and the greatest value of a kind of integer.
    pub fn bounds(self) -> (Option<&'static str>, Option<&'static str>) {
        use Builtin::*;
        match self {
            NonNegativeInteger => (Some("0"), None),
            PositiveInteger => (Some("1"), None),
            NonPositiveInteger => (None, Some("0")),
            NegativeInteger => (None, Some("-1")),
            Long => (Some("-9223372036854775808"), Some("9223372036854775807")),
            Int => (Some("-2147483648"), Some("2147483647")),
            Short => (Some("-32768"), Some("32767")),
            Byte => (Some("-128"), Some("127")),
            UnsignedLong => (Some("0"), Some("18446744073709551615")),
            UnsignedInt => (Some("0"), Some("4294967295")),
            UnsignedShort => (Some("0"), Some("65535")),
            UnsignedByte => (Some("0"), Some("255")),
            _ => (None, None),
        }
    }

    /// Whether `v` is a whole number that this kind of integer does not reach.
    pub fn beyond(self, v: &str) -> bool {
        use std::cmp::Ordering::{Greater, Less};
        let (least, greatest) = self.bounds();
        let is = |bound: Option<&str>, side| bound.is_some_and(|b| compare_numbers(v, b) == Some(side));
        integer_value(v).is_some() && (is(least, Less) || is(greatest, Greater))
    }

    pub fn is_integer(self) -> bool {
        self == Builtin::Integer || self.bounds() != (None, None)
    }

    /// Whether ordering facets compare values of this type as numbers.
    pub fn is_numeric(self) -> bool {
        use Builtin::*;
        matches!(
            self,
            Decimal
                | Integer
                | NonNegativeInteger
                | PositiveInteger
                | NonPositiveInteger
                | NegativeInteger
                | Long
                | Int
                | Short
                | Byte
                | UnsignedLong
                | UnsignedInt
                | UnsignedShort
                | UnsignedByte
                | Double
                | Float
        )
    }

    /// Whether ordering facets compare values of this type as points in time.
    pub fn is_instant(self) -> bool {
        matches!(self, Builtin::Date | Builtin::DateTime | Builtin::GYear)
    }

    /// Whether the length facets count octets (binary types) rather than characters.
    pub fn length_in_octets(self) -> bool {
        matches!(self, Builtin::Base64Binary | Builtin::HexBinary)
    }
}

fn decimal_ok(v: &str) -> bool {
    let b = v.strip_prefix(['+', '-']).unwrap_or(v);
    if b.is_empty() || b == "." {
        return false;
    }
    let mut dots = 0;
    for c in b.chars() {
        if c == '.' {
            dots += 1;
        } else if !c.is_ascii_digit() {
            return false;
        }
    }
    dots <= 1
}

pub fn integer_value(v: &str) -> Option<i128> {
    let b = v.strip_prefix(['+', '-']).unwrap_or(v);
    if b.is_empty() || !b.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    v.strip_prefix('+').unwrap_or(v).parse().ok().or(Some(if v.starts_with('-') { i128::MIN } else { i128::MAX }))
}

fn double_ok(v: &str) -> bool {
    if matches!(v, "INF" | "-INF" | "NaN") {
        return true;
    }
    let (mant, exp) = match v.find(['e', 'E']) {
        Some(i) => (&v[..i], Some(&v[i + 1..])),
        None => (v, None),
    };
    decimal_ok(mant) && exp.is_none_or(|e| integer_value(e).is_some())
}

fn base64_ok(v: &str) -> bool {
    let s: String = v.chars().filter(|c| *c != ' ').collect();
    if !s.len().is_multiple_of(4) {
        return false;
    }
    let data = s.trim_end_matches('=');
    // The bits of the last character that belong to no octet must be zero.
    let rest_is_zero = match s.len() - data.len() {
        0 => true,
        1 => data.ends_with(|c| "AEIMQUYcgkosw048".contains(c)),
        2 => data.ends_with(['A', 'Q', 'g', 'w']),
        _ => false,
    };
    rest_is_zero && data.chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
}

/// Octets a base64 or hex value decodes to.
pub fn octet_length(b: Builtin, v: &str) -> usize {
    match b {
        Builtin::HexBinary => v.len() / 2,
        _ => {
            let s: String = v.chars().filter(|c| *c != ' ').collect();
            let pad = s.chars().rev().take_while(|c| *c == '=').count();
            s.len() / 4 * 3 - pad
        }
    }
}

pub const FACET_NAMES: &[&str] = &[
    "enumeration",
    "pattern",
    "length",
    "minLength",
    "maxLength",
    "minInclusive",
    "maxInclusive",
    "minExclusive",
    "maxExclusive",
    "totalDigits",
    "fractionDigits",
    "whiteSpace",
];

#[derive(Debug, Clone, Default)]
pub struct Facets {
    pub enumeration: Option<Vec<String>>,
    /// Patterns of one derivation step are alternatives; steps are all required.
    pub patterns: Vec<(Vec<String>, Rc<regex::Regex>)>,
    pub length: Option<usize>,
    pub min_length: Option<usize>,
    pub max_length: Option<usize>,
    pub min_inclusive: Option<String>,
    pub max_inclusive: Option<String>,
    pub min_exclusive: Option<String>,
    pub max_exclusive: Option<String>,
    pub total_digits: Option<usize>,
    pub fraction_digits: Option<usize>,
    pub white_space: Option<WhiteSpace>,
    pub(crate) pending_patterns: Vec<String>,
}

impl Facets {
    pub fn add(&mut self, facet: &str, v: &str) -> Result<(), String> {
        let num = |v: &str| v.trim_ascii().parse::<usize>().map_err(|_| format!("bad {facet} value '{v}'"));
        match facet {
            "enumeration" => self.enumeration.get_or_insert_with(Vec::new).push(v.to_string()),
            "pattern" => {
                self.pending_patterns.push(v.to_string());
                let alts = self.pending_patterns.clone();
                let alternatives: Result<Vec<_>, _> = alts.iter().map(|p| Ok(format!("(?:{})", crate::regexp::translate(p, false, false, false)?))).collect();
                let joined = alternatives.map_err(|e: String| format!("pattern '{v}': {e}"))?.join("|");
                let re = regex::Regex::new(&format!("^(?:{joined})$")).map_err(|e| format!("pattern '{v}': {e}"))?;
                // All patterns of one restriction are alternatives, so one regex holds them.
                self.patterns = vec![(alts, Rc::new(re))];
            }
            "length" => self.length = Some(num(v)?),
            "minLength" => self.min_length = Some(num(v)?),
            "maxLength" => self.max_length = Some(num(v)?),
            "minInclusive" => self.min_inclusive = Some(v.to_string()),
            "maxInclusive" => self.max_inclusive = Some(v.to_string()),
            "minExclusive" => self.min_exclusive = Some(v.to_string()),
            "maxExclusive" => self.max_exclusive = Some(v.to_string()),
            "totalDigits" => self.total_digits = Some(num(v)?),
            "fractionDigits" => self.fraction_digits = Some(num(v)?),
            "whiteSpace" => {
                self.white_space = Some(match v {
                    "preserve" => WhiteSpace::Preserve,
                    "replace" => WhiteSpace::Replace,
                    "collapse" => WhiteSpace::Collapse,
                    _ => return Err(format!("bad whiteSpace value '{v}'")),
                })
            }
            "simpleType" | "annotation" => {}
            other => return Err(format!("unsupported facet xs:{other}")),
        }
        Ok(())
    }
}

/// XML Schema regular expressions are implicitly anchored and know `\i`, `\c` and class subtraction.
pub fn normalize(v: &str, ws: WhiteSpace) -> String {
    match ws {
        WhiteSpace::Preserve => v.to_string(),
        WhiteSpace::Replace => v.chars().map(|c| if matches!(c, '\t' | '\n' | '\r') { ' ' } else { c }).collect(),
        WhiteSpace::Collapse => v.split([' ', '\t', '\n', '\r']).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" "),
    }
}

pub fn compare_numbers(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    // Only floating-point types can have exponents or special values.
    let (a, b) = (a.trim_ascii(), b.trim_ascii());
    if !decimal_ok(a) || !decimal_ok(b) {
        return a.parse::<f64>().ok()?.partial_cmp(&b.parse::<f64>().ok()?);
    }
    fn parts(v: &str) -> (bool, &str, &str) {
        let unsigned = v.trim_start_matches(['+', '-']);
        let (i, f) = unsigned.split_once('.').unwrap_or((unsigned, ""));
        let (i, f) = (i.trim_start_matches('0'), f.trim_end_matches('0'));
        (v.starts_with('-') && !(i.is_empty() && f.is_empty()), i, f)
    }
    let (neg, i, f) = parts(a);
    let (other_neg, j, g) = parts(b);
    let magnitude = (i.len(), i, f).cmp(&(j.len(), j, g));
    Some(other_neg.cmp(&neg).then(if neg { magnitude.reverse() } else { magnitude }))
}

/// Compares two values of a type that has an order; of the dates and times those that `check_facets` lets through.
pub fn compare(of: Option<Builtin>, a: &str, b: &str) -> Option<std::cmp::Ordering> {
    if of.is_some_and(Builtin::is_instant) { dates::compare(a, b.trim_ascii()) } else { compare_numbers(a, b) }
}

/// A bound or a value of an enumeration as Xerces writes it in an error.
pub fn canonical(b: Builtin, v: &str) -> String {
    let v = v.trim_ascii();
    if !(b == Builtin::Decimal || b.is_integer()) || !decimal_ok(v) {
        return v.to_string();
    }
    let unsigned = v.trim_start_matches(['+', '-']);
    let (int, frac) = unsigned.split_once('.').unwrap_or((unsigned, ""));
    let (int, frac) = (int.trim_start_matches('0'), frac.trim_end_matches('0'));
    let sign = if v.starts_with('-') && !(int.is_empty() && frac.is_empty()) { "-" } else { "" };
    let or_zero = |s: &str| if s.is_empty() { "0".to_string() } else { s.to_string() };
    if b.is_integer() { format!("{sign}{}", or_zero(int)) } else { format!("{sign}{}.{}", or_zero(int), or_zero(frac)) }
}

pub fn digits(v: &str) -> (usize, usize) {
    let b = v.trim_start_matches(['+', '-']);
    let (int, frac) = b.split_once('.').unwrap_or((b, ""));
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    let total = (int.len() + frac.len()).max(1);
    (total, frac.len())
}
