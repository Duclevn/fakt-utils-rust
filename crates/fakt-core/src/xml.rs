//! Reading XML: `XmlSupport` of the Java core. What the Java parser takes is in [`java_compat::xml`].

use crate::{FaktError, Result};
pub use java_compat::xml::{ByteOrderMark, EncodeError, declared_encoding_is_legal, decode, encode, encoding_name, named_encoding};

/// The most XML the app reads or writes.
pub const MAX_XML_BYTES: usize = 10 * 1024 * 1024;
/// The largest invoice file the app opens.
pub const MAX_SOURCE_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Parsed XML that owns its text.
pub struct XmlDocument(java_compat::xml::XmlDocument);

impl XmlDocument {
    /// Parses XML bytes; the error is "XML is not well-formed: …".
    pub fn parse(bytes: &[u8]) -> Result<XmlDocument> {
        java_compat::xml::XmlDocument::parse(bytes).map(XmlDocument).map_err(|e| facturx!(MALFORMED_XML, "XML is not well-formed: {}", e))
    }

    pub fn doc(&self) -> &roxmltree::Document<'static> {
        self.0.doc()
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
                return Err(facturx!(SOURCE_LIMIT, "Invoice file exceeds the {} MiB limit.", MAX_SOURCE_FILE_BYTES / (1024 * 1024)));
            }
            if m.len() as usize > MAX_XML_BYTES {
                return Err(xml_file_limit());
            }
        }
        _ => {
            let abs = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
            return Err(facturx!(FILE_MISSING, "Invoice file does not exist or is not a regular file: {}", abs.display()));
        }
    }
    let bytes = std::fs::read(path).map_err(|e| facturx!(READ_XML, "Could not read XML file: {}", e))?;
    if bytes.len() > MAX_XML_BYTES {
        return Err(xml_file_limit());
    }
    Ok(bytes)
}

fn xml_file_limit() -> FaktError {
    facturx!(XML_LIMIT, "XML file exceeds the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024))
}
