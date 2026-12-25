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

/// Java Character.isWhitespace, used by String.strip().
pub fn is_whitespace(c: char) -> bool {
    matches!(c, '\u{1c}'..='\u{1f}') || (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}'))
}
