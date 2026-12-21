//! Reading XML: `XmlSupport` of the Java core.
//!
//! The Java parser refuses a DOCTYPE and external entities; roxmltree does the same by default.

use crate::{FaktError, Result};

/// The most XML the app reads or writes.
pub const MAX_XML_BYTES: usize = 10 * 1024 * 1024;
/// The largest invoice file the app opens.
pub const MAX_SOURCE_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Decodes XML bytes to text by their byte order mark or encoding declaration.
pub fn decode(bytes: &[u8]) -> std::result::Result<String, String> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return String::from_utf8(rest.to_vec()).map_err(|e| format!("Invalid byte {} of {}-byte UTF-8 sequence.", e.utf8_error().valid_up_to() + 1, 1));
    }
    if bytes.starts_with(b"\xFF\xFE") || bytes.starts_with(b"\xFE\xFF") {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        return String::from_utf16(&units).map_err(|e| e.to_string());
    }
    let head = &bytes[..bytes.len().min(200)];
    let head = String::from_utf8_lossy(head).to_ascii_lowercase();
    if !declared_encoding_is_legal(&head) {
        let name = head.split("encoding").nth(1).and_then(|e| e.split(['"', '\'']).nth(1)).unwrap_or("");
        return Err(format!("Invalid encoding name \"{}\".", name.to_uppercase()));
    }
    let encoding = head
        .strip_prefix("<?xml")
        .and_then(|d| d.split("?>").next())
        .and_then(|d| d.split("encoding").nth(1))
        .and_then(|e| e.split(['"', '\'']).nth(1))
        .unwrap_or("utf-8")
        .to_string();
    match encoding.as_str() {
        "iso-8859-1" | "latin1" | "iso8859-1" | "us-ascii" | "ascii" => Ok(bytes.iter().map(|&b| b as char).collect()),
        "windows-1252" | "cp1252" => Ok(bytes.iter().map(|&b| cp1252(b)).collect()),
        _ => String::from_utf8(bytes.to_vec()).map_err(|e| {
            let at = e.utf8_error().valid_up_to();
            format!("Invalid byte {} of UTF-8 sequence at offset {at}.", bytes.get(at).copied().unwrap_or(0))
        }),
    }
}

/// Whether the encoding an XML declaration names, if any, is a legal `EncName`
/// (`[A-Za-z] ([A-Za-z0-9._] | '-')*`); the Java parser refuses the document otherwise.
pub fn declared_encoding_is_legal(text: &str) -> bool {
    let text = text.trim_start_matches('\u{FEFF}');
    let Some(decl) = text.strip_prefix("<?xml").and_then(|d| d.split("?>").next()) else { return true };
    let Some(after) = decl.split("encoding").nth(1) else { return true };
    let Some(name) = after.split(['"', '\'']).nth(1) else { return true };
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–',
        '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    if (0x80..0xA0).contains(&b) { HIGH[(b - 0x80) as usize] } else { b as char }
}

/// Parsed XML that owns its text.
pub struct XmlDocument {
    // The document borrows `text`, which is leaked for the life of the process only through this
    // struct: both are dropped together.
    doc: roxmltree::Document<'static>,
    _text: Box<str>,
}

impl XmlDocument {
    /// Parses XML bytes; the error is "XML is not well-formed: …".
    pub fn parse(bytes: &[u8]) -> Result<XmlDocument> {
        let text = decode(bytes).map_err(|e| FaktError::Facturx(format!("XML is not well-formed: {e}")))?;
        let text: Box<str> = text.into_boxed_str();
        // SAFETY: `doc` borrows the heap buffer of `text`, which never moves or changes while
        // this struct lives, and `doc` is dropped no later than `text`.
        let static_text: &'static str = unsafe { &*(text.as_ref() as *const str) };
        let doc = roxmltree::Document::parse_with_options(static_text, roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: u32::MAX, ..Default::default() })
            .map_err(|e| FaktError::Facturx(format!("XML is not well-formed: {}", parse_message(&e))))?;
        Ok(XmlDocument { doc, _text: text })
    }

    pub fn doc(&self) -> &roxmltree::Document<'static> {
        &self.doc
    }
}

fn parse_message(e: &roxmltree::Error) -> String {
    match e {
        roxmltree::Error::DtdDetected => {
            "DOCTYPE is disallowed when the feature \"http://apache.org/xml/features/disallow-doctype-decl\" set to true.".into()
        }
        other => other.to_string(),
    }
}

/// The string value of `expr` as XPath 1.0 gives it (the first node of a node set), trimmed;
/// empty when it fails. `expr` may be wrapped in `string(...)`.
pub fn text<'d>(doc: &'d roxmltree::Document<'d>, expr: &str) -> String {
    let inner = expr.strip_prefix("string(").and_then(|e| e.strip_suffix(')')).unwrap_or(expr);
    let ns = fakt_xpath::Namespaces::new();
    match fakt_xpath::evaluate(doc, inner, &ns) {
        Ok(seq) => seq.first().map(|i| i.string_value()).unwrap_or_default().trim_matches(|c: char| c <= ' ').to_string(),
        Err(_) => String::new(),
    }
}

/// The number `expr` (a `count(...)`) gives, as an integer; 0 when it fails.
pub fn count<'d>(doc: &'d roxmltree::Document<'d>, expr: &str) -> usize {
    let ns = fakt_xpath::Namespaces::new();
    match fakt_xpath::evaluate(doc, expr, &ns) {
        Ok(seq) => seq.first().map(|i| i.string_value()).and_then(|s| s.parse::<f64>().ok()).map(|f| f as usize).unwrap_or(0),
        Err(_) => 0,
    }
}

/// Reads an XML file of at most [`MAX_XML_BYTES`].
pub fn read_xml_file(path: &std::path::Path) -> Result<Vec<u8>> {
    let meta = std::fs::metadata(path);
    match meta {
        Ok(m) if m.is_file() => {
            if m.len() > MAX_SOURCE_FILE_BYTES {
                return Err(FaktError::Facturx(format!("Invoice file exceeds the {} MiB limit.", MAX_SOURCE_FILE_BYTES / (1024 * 1024))));
            }
            if m.len() as usize > MAX_XML_BYTES {
                return Err(FaktError::Facturx(xml_file_limit()));
            }
        }
        _ => {
            let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
            return Err(FaktError::Facturx(format!("Invoice file does not exist or is not a regular file: {}", abs.display())));
        }
    }
    let bytes = std::fs::read(path).map_err(|e| FaktError::Facturx(format!("Could not read XML file: {e}")))?;
    if bytes.len() > MAX_XML_BYTES {
        return Err(FaktError::Facturx(xml_file_limit()));
    }
    Ok(bytes)
}

fn xml_file_limit() -> String {
    format!("XML file exceeds the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024))
}
