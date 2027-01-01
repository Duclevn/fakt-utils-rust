//! Regular expressions of XML Schema and XPath, written for the `regex` crate.

use crate::names;

/// Translates `pattern`, or says what is wrong with it. In a schema a pattern has no anchors; in XPath `^` and `$` are.
///
/// `dot_all` is XPath's flag `s` and `extended` its flag `x`, which drops white space outside classes. Rust's own flag
/// `x` would also drop it inside them, and start comments at `#`.
pub fn translate(pattern: &str, is_xpath: bool, dot_all: bool, extended: bool) -> Result<String, String> {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    let mut depth = 0;
    // Saxon has the characters of names of XML's fifth edition, and the JDK's validator those before.
    const START: &str = r":A-Z_a-z\xC0-\xD6\xD8-\xF6\xF8-\x{2FF}\x{370}-\x{37D}\x{37F}-\x{1FFF}\x{200C}\x{200D}\x{2070}-\x{218F}\x{2C00}-\x{2FEF}\x{3001}-\x{D7FF}\x{F900}-\x{FDCF}\x{FDF0}-\x{FFFD}\x{10000}-\x{EFFFF}";
    let name = |later: bool| match (is_xpath, later) {
        (false, later) => names::class(later),
        (true, false) => START.to_string(),
        (true, true) => format!(r"{START}\-.0-9\xB7\x{{300}}-\x{{36F}}\x{{203F}}\x{{2040}}"),
    };
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some('s') => out.push_str(r"[\x20\t\r\n]"),
                Some('S') => out.push_str(r"[^\x20\t\r\n]"),
                Some('w') => out.push_str(r"[^\p{P}\p{Z}\p{C}]"),
                Some('W') => out.push_str(r"[\p{P}\p{Z}\p{C}]"),
                Some('i') => out.push_str(&format!("[{}]", name(false))),
                Some('I') => out.push_str(&format!("[^{}]", name(false))),
                Some('c') => out.push_str(&format!("[{}]", name(true))),
                Some('C') => out.push_str(&format!("[^{}]", name(true))),
                Some(o) if o == '$' && !is_xpath || !r"dDpPnrt\|.?*+(){}-[]^$".contains(o) => return Err(format!("\\{o} is not supported")),
                Some(o @ ('p' | 'P')) => {
                    let category: String = chars.by_ref().take_while(|c| *c != '}').collect();
                    match category.strip_prefix('{') {
                        Some(category) if (1..=2).contains(&category.len()) => out.push_str(&format!("\\{o}{{{category}}}")),
                        // The blocks that FatturaPA names.
                        Some("IsBasicLatin") => out.push_str(if o == 'p' { r"[\x00-\x7F]" } else { r"[^\x00-\x7F]" }),
                        Some("IsLatin-1Supplement") => out.push_str(if o == 'p' { r"[\x80-\xFF]" } else { r"[^\x80-\xFF]" }),
                        _ => return Err(format!("\\{o}{category}}} is not supported")),
                    }
                }
                Some(o) => {
                    out.push('\\');
                    out.push(o);
                }
                None => return Err("incomplete escape".into()),
            },
            '[' => {
                depth += 1;
                out.push('[');
            }
            ']' if depth == 0 => return Err("']' without '['".into()),
            ']' => {
                depth -= 1;
                out.push(']');
            }
            ' ' | '\n' | '\t' | '\r' if extended && depth == 0 => {}
            // One class without another.
            '-' if depth > 0 && chars.peek() == Some(&'[') => out.push_str("--"),
            // Rust has operators of these.
            '&' | '~' if depth > 0 => {
                out.push('\\');
                out.push(c);
            }
            '.' if depth == 0 && !dot_all => out.push_str(r"[^\n\r]"),
            '^' | '$' if depth == 0 && !is_xpath => {
                out.push('\\');
                out.push(c);
            }
            '{' if depth == 0 => {
                out.push('{');
                loop {
                    match chars.next() {
                        Some('}') => break out.push('}'),
                        Some(c @ ('0'..='9' | ',')) => out.push(c),
                        _ => return Err("wrong quantifier".into()),
                    }
                }
            }
            '}' if depth == 0 => return Err("'}' without '{'".into()),
            o => out.push(o),
        }
    }
    Ok(out)
}
