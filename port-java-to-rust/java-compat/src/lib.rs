//! Java value types that several ports share: `java.math.BigDecimal` and `java.time.LocalDate`,
//! with the JDK's arithmetic and the text forms Java prints; and its XML parser.

pub mod cii_date;
pub mod date;
pub mod decimal;
pub mod xml;

pub use date::Date;
pub use decimal::Decimal;

/// `String.equalsIgnoreCase`: the upper case of each character, or else the lower case of that, is the same. So the
/// Turkish dotted I equals an I, and the long s an s.
pub fn equals_ignore_case(a: &str, b: &str) -> bool {
    let upper = |c: char| {
        let mut all = c.to_uppercase();
        match (all.next(), all.next()) {
            (Some(one), None) => one,
            _ => c,
        }
    };
    let lower = |c: char| c.to_lowercase().next().unwrap_or(c);
    let mut b = b.chars();
    a.chars().all(|x| b.next().is_some_and(|y| upper(x) == upper(y) || lower(upper(x)) == lower(upper(y)))) && b.next().is_none()
}

#[test]
fn case_as_java_ignores_it() {
    assert!(equals_ignore_case("BAS\u{130}C", "basic") && equals_ignore_case("ba\u{17f}ic", "BASIC"));
    assert!(!equals_ignore_case("BASIC", "BASI") && !equals_ignore_case("BASI", "BASIC") && !equals_ignore_case("stra\u{df}e", "STRASSE"));
}

/// `String.trim ()`: what is at most a space goes, a no-break space stays.
pub fn trim(s: &str) -> &str {
    s.trim_matches(|c| c <= ' ')
}

/// `String.strip ()`.
pub fn strip(s: &str) -> &str {
    s.trim_matches(is_whitespace)
}

/// `String.isBlank ()`.
pub fn is_blank(s: &str) -> bool {
    s.chars().all(is_whitespace)
}

#[test]
fn trim_and_strip_differ_as_in_java() {
    assert_eq!((trim("\u{1}\u{a0}a\u{2003} "), strip("\u{1}\u{a0}a\u{2003} ")), ("\u{a0}a\u{2003}", "\u{1}\u{a0}a"));
    assert!(is_blank("\t\u{b}\u{1c}\u{1680}\u{2028}\u{3000}") && !is_blank("\u{85}") && !is_blank("\u{2007}") && !is_blank("\u{202f}"));
}

/// `Character.isWhitespace`.
pub fn is_whitespace(c: char) -> bool {
    matches!(c, '\u{1c}'..='\u{1f}') || (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}'))
}
