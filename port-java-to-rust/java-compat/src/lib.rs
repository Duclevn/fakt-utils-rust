//! Java value types that several ports share: `java.math.BigDecimal` and `java.time.LocalDate`,
//! with the JDK's arithmetic and the text forms Java prints.

pub mod date;
pub mod decimal;

pub use date::Date;
pub use decimal::Decimal;

/// Java Character.isWhitespace, used by String.strip().
pub fn is_whitespace(c: char) -> bool {
    matches!(c, '\u{1c}'..='\u{1f}') || (c.is_whitespace() && !matches!(c, '\u{85}' | '\u{a0}' | '\u{2007}' | '\u{202f}'))
}
