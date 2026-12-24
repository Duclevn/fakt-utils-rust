//! Built-in datatypes and facets.

use std::rc::Rc;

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
            AnyUri => v.match_indices('%').all(|(i, _)| v.as_bytes().get(i+1..i+3).is_some_and(|s| s.iter().all(u8::is_ascii_hexdigit))),
            Language => {
                let mut parts = v.split('-');
                let first = parts.next().unwrap_or("");
                (1..=8).contains(&first.len())
                    && first.chars().all(|c| c.is_ascii_alphabetic())
                    && parts.all(|p| (1..=8).contains(&p.len()) && p.chars().all(|c| c.is_ascii_alphanumeric()))
            }
            Name => is_name(v),
            NCName | Id | IdRef | Entity => is_name(v) && !v.contains(':'),
            IdRefs => !v.is_empty() && v.split(' ').all(|t| is_name(t) && !t.contains(':')),
            NmToken => !v.is_empty() && v.chars().all(is_name_char),
            NmTokens => !v.is_empty() && v.split(' ').all(|t| !t.is_empty() && t.chars().all(is_name_char)),
            QName => {
                let mut it = v.splitn(2, ':');
                let a = it.next().unwrap_or("");
                match it.next() {
                    Some(b) => is_name(a) && !a.contains(':') && is_name(b) && !b.contains(':'),
                    None => is_name(a) && !a.contains(':'),
                }
            }
            Boolean => matches!(v, "true" | "false" | "1" | "0"),
            Decimal => decimal_ok(v),
            Integer => integer_value(v).is_some(),
            NonNegativeInteger => integer_value(v).is_some_and(|i| i >= 0),
            PositiveInteger => integer_value(v).is_some_and(|i| i > 0),
            NonPositiveInteger => integer_value(v).is_some_and(|i| i <= 0),
            NegativeInteger => integer_value(v).is_some_and(|i| i < 0),
            Long => integer_value(v).is_some_and(|i| i >= i64::MIN as i128 && i <= i64::MAX as i128),
            Int => integer_value(v).is_some_and(|i| i >= i32::MIN as i128 && i <= i32::MAX as i128),
            Short => integer_value(v).is_some_and(|i| i >= i16::MIN as i128 && i <= i16::MAX as i128),
            Byte => integer_value(v).is_some_and(|i| i >= i8::MIN as i128 && i <= i8::MAX as i128),
            UnsignedLong => integer_value(v).is_some_and(|i| i >= 0 && i <= u64::MAX as i128),
            UnsignedInt => integer_value(v).is_some_and(|i| i >= 0 && i <= u32::MAX as i128),
            UnsignedShort => integer_value(v).is_some_and(|i| i >= 0 && i <= u16::MAX as i128),
            UnsignedByte => integer_value(v).is_some_and(|i| i >= 0 && i <= u8::MAX as i128),
            Double | Float => double_ok(v),
            Date => date_ok(v),
            Time => time_ok(v),
            DateTime => match v.split_once('T') {
                Some((d, t)) => date_part_ok(d) && time_ok(t),
                None => false,
            },
            Duration => duration_ok(v),
            GYear => {
                let (b, _) = split_tz(v);
                b.len() >= 4 && b.trim_start_matches('-').chars().all(|c| c.is_ascii_digit()) && tz_ok(v)
            }
            GYearMonth => {
                let (b, _) = split_tz(v);
                b.len() >= 7 && b.rsplit_once('-').is_some_and(|(y, m)| y.len() >= 4 && m.len() == 2 && m.parse::<u8>().is_ok_and(|m| (1..=12).contains(&m))) && tz_ok(v)
            }
            GMonth | GMonthDay | GDay => v.starts_with("--") || v.starts_with("---"),
            Base64Binary => base64_ok(v),
            HexBinary => v.len() % 2 == 0 && v.chars().all(|c| c.is_ascii_hexdigit()),
        }
    }

    /// Whether ordering facets compare values of this type as numbers.
    pub fn is_numeric(self) -> bool {
        use Builtin::*;
        matches!(
            self,
            Decimal | Integer | NonNegativeInteger | PositiveInteger | NonPositiveInteger | NegativeInteger | Long | Int | Short | Byte | UnsignedLong | UnsignedInt | UnsignedShort | UnsignedByte | Double | Float
        )
    }

    /// Whether the length facets count octets (binary types) rather than characters.
    pub fn length_in_octets(self) -> bool {
        matches!(self, Builtin::Base64Binary | Builtin::HexBinary)
    }
}

fn is_name_start(c: char) -> bool {
    c.is_alphabetic() || c == '_' || c == ':'
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | ':' | '-' | '.' | '\u{B7}') || ('\u{300}'..='\u{36F}').contains(&c) || ('\u{203F}'..='\u{2040}').contains(&c)
}

fn is_name(v: &str) -> bool {
    let mut cs = v.chars();
    matches!(cs.next(), Some(c) if is_name_start(c)) && cs.all(is_name_char)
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
    if matches!(v, "INF" | "-INF" | "NaN" | "+INF") {
        return true;
    }
    let (mant, exp) = match v.find(['e', 'E']) {
        Some(i) => (&v[..i], Some(&v[i + 1..])),
        None => (v, None),
    };
    decimal_ok(mant) && exp.is_none_or(|e| integer_value(e).is_some())
}

fn split_tz(v: &str) -> (&str, &str) {
    if let Some(b) = v.strip_suffix('Z') {
        return (b, "Z");
    }
    if v.len() > 6 {
        let i = v.len() - 6;
        if let Some(t) = v.get(i..) && (t.starts_with('+') || t.starts_with('-')) && t.as_bytes()[3] == b':' {
            return (&v[..i], t);
        }
    }
    (v, "")
}

fn tz_ok(v: &str) -> bool {
    let (_, tz) = split_tz(v);
    if tz.is_empty() || tz == "Z" {
        return true;
    }
    let h: Option<u8> = tz.get(1..3).and_then(|x| x.parse().ok());
    let m: Option<u8> = tz.get(4..6).and_then(|x| x.parse().ok());
    matches!((h, m), (Some(h), Some(m)) if h < 14 && m < 60 || h == 14 && m == 0)
}

fn date_part_ok(d: &str) -> bool {
    let body = d.strip_prefix('-').unwrap_or(d);
    let mut it = body.rsplitn(3, '-');
    let (Some(day), Some(mon), Some(year)) = (it.next(), it.next(), it.next()) else { return false };
    if year.len() < 4 || mon.len() != 2 || day.len() != 2 {
        return false;
    }
    if (year.len() > 4 && year.starts_with('0')) || year == "0000" ||
        !mon.bytes().chain(day.bytes()).all(|c| c.is_ascii_digit()) {
        return false;
    }
    let (Ok(y), Ok(m), Ok(dd)) = (year.parse::<i64>(), mon.parse::<u8>(), day.parse::<u8>()) else { return false };
    if !(1..=12).contains(&m) || dd < 1 {
        return false;
    }
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let max = match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if leap { 29 } else { 28 }
        }
    };
    dd <= max && year.bytes().all(|c| c.is_ascii_digit())
}

fn date_ok(v: &str) -> bool {
    let (b, _) = split_tz(v);
    date_part_ok(b) && tz_ok(v)
}

fn time_ok(v: &str) -> bool {
    let (b, _) = split_tz(v);
    let mut it = b.splitn(3, ':');
    let (Some(h), Some(m), Some(s)) = (it.next(), it.next(), it.next()) else { return false };
    let (sec, frac) = s.split_once('.').unwrap_or((s, "0"));
    if h.len() != 2 || m.len() != 2 || sec.len() != 2 || frac.is_empty() || !frac.bytes().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let (Ok(h), Ok(m), Ok(sec)) = (h.parse::<u8>(), m.parse::<u8>(), sec.parse::<u8>()) else { return false };
    let ok = (h < 24 && m < 60 && sec < 60) || (h == 24 && m == 0 && sec == 0 && frac.bytes().all(|c| c == b'0'));
    ok && tz_ok(v)
}

fn duration_ok(v: &str) -> bool {
    let b = v.strip_prefix('-').unwrap_or(v);
    let Some(rest) = b.strip_prefix('P') else { return false };
    if rest.is_empty() || rest.ends_with('T') {
        return false;
    }
    let (date, time) = rest.split_once('T').unwrap_or((rest, ""));
    let parts_ok = |s: &str, units: &[char]| {
        let mut last = 0;
        let mut num = String::new();
        for c in s.chars() {
            if c.is_ascii_digit() || c == '.' {
                num.push(c);
            } else {
                let Some(i) = units.iter().position(|u| *u == c) else { return false };
                if num.is_empty() || i < last || (num.contains('.') && c != 'S') {
                    return false;
                }
                last = i + 1;
                num.clear();
            }
        }
        num.is_empty()
    };
    parts_ok(date, &['Y', 'M', 'D']) && parts_ok(time, &['H', 'M', 'S'])
}

fn base64_ok(v: &str) -> bool {
    let s: String = v.chars().filter(|c| *c != ' ').collect();
    if s.len() % 4 != 0 {
        return false;
    }
    let pad = s.chars().rev().take_while(|c| *c == '=').count();
    pad <= 2 && s[..s.len() - pad].chars().all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/')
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
                let joined = alts.iter().map(|p| format!("(?:{})", translate_xsd_regex(p))).collect::<Vec<_>>().join("|");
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
fn translate_xsd_regex(p: &str) -> String {
    let mut out = String::new();
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('s') => out.push_str(r"[\x20\t\r\n]"),
                Some('S') => out.push_str(r"[^\x20\t\r\n]"),
                Some('i') => out.push_str(r"[\p{L}_:]"),
                Some('I') => out.push_str(r"[^\p{L}_:]"),
                Some('c') => out.push_str(r"[\p{L}\p{N}._:\-\u{B7}]"),
                Some('C') => out.push_str(r"[^\p{L}\p{N}._:\-\u{B7}]"),
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => out.push_str(r"\\"),
            },
            '^' | '$' => {
                out.push('\\');
                out.push(c);
            }
            o => out.push(o),
        }
    }
    out
}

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

pub fn digits(v: &str) -> (usize, usize) {
    let b = v.trim_start_matches(['+', '-']);
    let (int, frac) = b.split_once('.').unwrap_or((b, ""));
    let int = int.trim_start_matches('0');
    let frac = frac.trim_end_matches('0');
    let total = (int.len() + frac.len()).max(1);
    (total, frac.len())
}
