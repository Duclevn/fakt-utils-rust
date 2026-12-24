//! Reading XML: `XmlSupport` of the Java core.
//!
//! The Java parser refuses a DOCTYPE and external entities; roxmltree does the same by default.

use crate::{FaktError, Result};

mod strict;

/// The most XML the app reads or writes.
pub const MAX_XML_BYTES: usize = 10 * 1024 * 1024;
/// The largest invoice file the app opens.
pub const MAX_SOURCE_FILE_BYTES: u64 = 100 * 1024 * 1024;

/// Decodes XML bytes to text by their byte order mark or encoding declaration. It also reads what
/// [`XmlDocument::parse`] refuses, such as UTF-8 that declares "utf-16": the editor is where that gets repaired.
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
    let head = String::from_utf8_lossy(&bytes[..head_length(bytes)]).to_ascii_lowercase();
    if !declared_encoding_is_legal(&head) {
        let name = head.split("encoding").nth(1).and_then(|e| e.split(['"', '\'']).nth(1)).unwrap_or("");
        return Err(format!("Invalid encoding name \"{}\".", name.to_uppercase()));
    }
    let encoding = declared_encoding(&head).unwrap_or("utf-8");
    match encoding {
        "iso-8859-1" | "latin1" | "iso8859-1" | "iso_8859-1" | "iso8859_1" | "iso_8859_1" | "l1" | "iso-ir-100" | "ibm819" | "ibm-819" | "cp819" | "csisolatin1" | "us-ascii" | "ascii" => Ok(bytes.iter().map(|&b| b as char).collect()),
        "windows-1252" | "cp1252" => Ok(bytes.iter().map(|&b| cp1252(b)).collect()),
        e if other_encoding(e).is_some() => other_encoding(e)
            .and_then(|known| known.decode_without_bom_handling_and_without_replacement(bytes))
            .map(|text| text.into_owned())
            .ok_or_else(|| format!("The file holds bytes that are not {}.", e.to_uppercase())),
        _ => String::from_utf8(bytes.to_vec()).map_err(|e| {
            let at = e.utf8_error().valid_up_to();
            format!("Invalid byte {} of UTF-8 sequence at offset {at}.", bytes.get(at).copied().unwrap_or(0))
        }),
    }
}

/// The other encodings Java's parser reads, such as ISO-8859-15 and windows-1250. Latin-1, ASCII and
/// windows-1252 are read above (the web's tables take Latin-1 for windows-1252), and every "utf" name as UTF-8.
fn other_encoding(name: &str) -> Option<&'static encoding_rs::Encoding> {
    if name.starts_with("utf") {
        return None;
    }
    encoding_rs::Encoding::for_label(name.as_bytes())
        .filter(|e| e.is_ascii_compatible() && *e != encoding_rs::UTF_8 && *e != encoding_rs::WINDOWS_1252)
}

/// The encoding named by the XML declaration at the start of `head`, which is in lower case.
fn declared_encoding(head: &str) -> Option<&str> {
    let declaration = head.strip_prefix("<?xml")?.split("?>").next()?;
    declaration.split("encoding").nth(1)?.split(['"', '\'']).nth(1)
}

/// The start of `text` that an XML declaration can be in, in lower case.
fn head(text: &str) -> String {
    let mut end = head_length(text.as_bytes());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_ascii_lowercase()
}

/// How many bytes hold the XML declaration: up to its "?>", however far that is.
fn head_length(bytes: &[u8]) -> usize {
    let end = bytes.starts_with(b"<?xml").then(|| bytes.windows(2).position(|w| w == b"?>")).flatten();
    end.map_or(bytes.len().min(200), |at| at + 2)
}

/// The name of the encoding [`encode`] writes `text` in.
pub fn encoding_name(text: &str, mark: ByteOrderMark) -> String {
    match mark {
        ByteOrderMark::Utf8 => "UTF-8 (BOM)".into(),
        ByteOrderMark::Utf16Le => "UTF-16 LE".into(),
        ByteOrderMark::Utf16Be => "UTF-16 BE".into(),
        ByteOrderMark::None => match declared_encoding(&head(text)) {
            Some(name) if !name.starts_with("utf") => name.to_uppercase(),
            _ => "UTF-8".into(),
        },
    }
}

/// The byte order mark a file starts with. The text [`decode`] gives does not hold it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ByteOrderMark {
    #[default]
    None,
    Utf8,
    Utf16Le,
    Utf16Be,
}

impl ByteOrderMark {
    pub fn of(bytes: &[u8]) -> ByteOrderMark {
        match bytes {
            [0xEF, 0xBB, 0xBF, ..] => ByteOrderMark::Utf8,
            [0xFF, 0xFE, ..] => ByteOrderMark::Utf16Le,
            [0xFE, 0xFF, ..] => ByteOrderMark::Utf16Be,
            _ => ByteOrderMark::None,
        }
    }
}

/// Why a text cannot be written in the encoding it declares.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EncodeError {
    /// `at` is the character's byte offset in the text.
    #[error("The character \"{character}\" cannot be written in {encoding}, the encoding the XML declares.")]
    Character { character: char, at: usize, encoding: String },
    #[error("The encoding the XML declares, {0}, is not supported for text beyond ASCII.")]
    Encoding(String),
    #[error("The XML's encoding declaration is not correct.")]
    Declaration,
}

/// Writes `text` as bytes the way [`decode`] reads them: after `mark`, or without one in the encoding the
/// XML declaration names. What this returns always decodes to `text` again.
pub fn encode(text: &str, mark: ByteOrderMark) -> std::result::Result<Vec<u8>, EncodeError> {
    let utf16 = |bom: [u8; 2], bytes: fn(u16) -> [u8; 2]| {
        let mut out = Vec::with_capacity(2 + text.len() * 2);
        out.extend(bom);
        out.extend(text.encode_utf16().flat_map(bytes));
        out
    };
    let bytes = match mark {
        ByteOrderMark::Utf8 => [b"\xEF\xBB\xBF", text.as_bytes()].concat(),
        ByteOrderMark::Utf16Le => utf16([0xFF, 0xFE], u16::to_le_bytes),
        ByteOrderMark::Utf16Be => utf16([0xFE, 0xFF], u16::to_be_bytes),
        ByteOrderMark::None => {
            let head = head(text);
            let encoding = declared_encoding(&head).unwrap_or("utf-8");
            let single = |byte: fn(char) -> Option<u8>| -> std::result::Result<Vec<u8>, EncodeError> {
                text.char_indices()
                    .map(|(at, c)| byte(c).ok_or_else(|| EncodeError::Character { character: c, at, encoding: encoding.to_uppercase() }))
                    .collect()
            };
            match encoding {
                "iso-8859-1" | "latin1" | "iso8859-1" | "iso_8859-1" | "iso8859_1" | "iso_8859_1" | "l1" | "iso-ir-100" | "ibm819" | "ibm-819" | "cp819" | "csisolatin1" => single(|c| u8::try_from(c as u32).ok())?,
                "us-ascii" | "ascii" => single(|c| u8::try_from(c as u32).ok().filter(u8::is_ascii))?,
                "windows-1252" | "cp1252" => single(cp1252_byte)?,
                // `decode` reads these as UTF-8: .NET writes "utf-16" into files that are not.
                e if e.starts_with("utf") || text.is_ascii() => text.as_bytes().to_vec(),
                e if other_encoding(e).is_some() => {
                    let known = other_encoding(e).expect("checked by the guard");
                    let (bytes, _, unmappable) = known.encode(text);
                    if unmappable {
                        let mut one = [0; 4];
                        let (at, character) = text.char_indices().find(|(_, c)| known.encode(c.encode_utf8(&mut one)).2).expect("one is unmappable");
                        return Err(EncodeError::Character { character, at, encoding: encoding.to_uppercase() });
                    }
                    bytes.into_owned()
                }
                e => return Err(EncodeError::Encoding(e.to_uppercase())),
            }
        }
    };
    // A text that starts like a byte order mark, or has a broken declaration, would not come back the same.
    if decode(&bytes).as_deref() == Ok(text) { Ok(bytes) } else { Err(EncodeError::Declaration) }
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

/// The characters of windows-1252 from 0x80 to 0x9F; the others are those of Latin-1.
const CP1252_HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–',
    '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

fn cp1252(b: u8) -> char {
    if (0x80..0xA0).contains(&b) { CP1252_HIGH[(b - 0x80) as usize] } else { b as char }
}

fn cp1252_byte(c: char) -> Option<u8> {
    match CP1252_HIGH.iter().position(|h| *h == c) {
        Some(i) => Some(0x80 + i as u8),
        None => u8::try_from(c as u32).ok().filter(|b| !(0x80..0xA0).contains(b)),
    }
}

/// The most levels of elements a document can have.
pub(crate) const MAX_XML_DEPTH: usize = 1000;

pub(crate) fn is_deeper_than(doc: &roxmltree::Document<'_>, most: usize) -> bool {
    let (mut node, mut depth) = (doc.root(), 0);
    loop {
        if let Some(child) = node.first_child() {
            (node, depth) = (child, depth + 1);
            if depth > most {
                return true;
            }
            continue;
        }
        while node.next_sibling().is_none() {
            let Some(parent) = node.parent() else { return false };
            (node, depth) = (parent, depth - 1);
        }
        let Some(next) = node.next_sibling() else { return false };
        node = next;
    }
}

/// Parsed XML that owns its text.
pub struct XmlDocument {
    // The document borrows `text`, which is leaked for the life of the process only through this
    // struct: both are dropped together.
    doc: roxmltree::Document<'static>,
    _text: Box<str>,
}

impl XmlDocument {
    /// Parses XML bytes; the error is "XML is not well-formed: …", or that it is too deep: most of what works
    /// on a document calls itself for each level.
    pub fn parse(bytes: &[u8]) -> Result<XmlDocument> {
        let parsed = XmlDocument::parse_any_depth(bytes)?;
        if is_deeper_than(parsed.doc(), MAX_XML_DEPTH) {
            return Err(FaktError::Facturx(format!("The XML has elements more than {MAX_XML_DEPTH} levels deep. No invoice format has that.").into()));
        }
        Ok(parsed)
    }

    pub(crate) fn parse_any_depth(bytes: &[u8]) -> Result<XmlDocument> {
        let malformed = |e: String| facturx!(MALFORMED_XML, "XML is not well-formed: {}", e);
        let mut text = decode(bytes).map_err(malformed)?;
        strict::check_source(bytes, &text).map_err(malformed)?;
        // roxmltree knows only a space there. The length stays, and with it every place in the text.
        if text.starts_with("<?xml") && matches!(text.as_bytes().get(5), Some(b'\t' | b'\r' | b'\n')) {
            text.replace_range(5..6, " ");
        }
        let text: Box<str> = text.into_boxed_str();
        // SAFETY: `doc` borrows the heap buffer of `text`, which never moves or changes while
        // this struct lives, and `doc` is dropped no later than `text`.
        let static_text: &'static str = unsafe { &*(text.as_ref() as *const str) };
        let doc = roxmltree::Document::parse_with_options(static_text, roxmltree::ParsingOptions { allow_dtd: false, nodes_limit: u32::MAX, ..Default::default() })
            .map_err(|e| malformed(parse_message(&e)))?;
        strict::check_parsed(&doc, static_text).map_err(malformed)?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encode_gives_the_bytes_decode_read() {
        let mut files: Vec<Vec<u8>> = vec![
            b"<a>x\r\ny\n</a>".to_vec(),
            "<?xml version='1.0' encoding='UTF-8'?>\n<a>ł€</a>".into(),
            "\u{feff}<a>é</a>\r\n".into(),
            "<?xml version=\"1.0\" encoding=\"utf-16\"?><a>é, as .NET writes it</a>".into(),
            b"<?xml version=\"1.0\" encoding=\"ISO-8859-15\"?><a/>".to_vec(),
        ];
        for name in ["ISO-8859-1", "windows-1252"] {
            let mut all = format!("<?xml version=\"1.0\" encoding=\"{name}\"?><a>").into_bytes();
            all.extend(0x20..=0xFFu8);
            files.push(all);
        }
        for le in [true, false] {
            let text = "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-16\"?><a>é漢😀</a>";
            files.push(text.encode_utf16().flat_map(|u| if le { u.to_le_bytes() } else { u.to_be_bytes() }).collect());
        }
        for bytes in files {
            let text = decode(&bytes).unwrap();
            assert_eq!(encode(&text, ByteOrderMark::of(&bytes)).as_ref(), Ok(&bytes), "{text}");
        }
    }

    #[test]
    fn ascii_holds_ascii_only() {
        let text = "<?xml version='1.0' encoding='US-ASCII'?><a>e</a>";
        assert_eq!(encode(text, ByteOrderMark::None).unwrap(), text.as_bytes());
        assert!(matches!(encode(&text.replace(">e<", ">é<"), ByteOrderMark::None), Err(EncodeError::Character { character: 'é', .. })));
    }

    #[test]
    fn encode_refuses_what_would_not_come_back() {
        let latin = "<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><a>€</a>";
        assert_eq!(
            encode(latin, ByteOrderMark::None),
            Err(EncodeError::Character { character: '€', at: latin.find('€').unwrap(), encoding: "ISO-8859-1".into() })
        );
        assert_eq!(encode(latin, ByteOrderMark::Utf8).unwrap().len(), latin.len() + 3);
        let latin9 = "<?xml version=\"1.0\" encoding=\"ISO-8859-15\"?><a>é€</a>";
        let bytes = encode(latin9, ByteOrderMark::None).unwrap();
        assert!(bytes.windows(2).any(|w| w == [0xE9, 0xA4]));
        assert_eq!(decode(&bytes).as_deref(), Ok(latin9));
        let other = "<?xml version=\"1.0\" encoding=\"x-unknown\"?><a>é</a>";
        assert_eq!(encode(other, ByteOrderMark::None), Err(EncodeError::Encoding("X-UNKNOWN".into())));
        assert_eq!(encode("<?xml version=\"1.0\" encoding=\"-\"?><a/>", ByteOrderMark::None), Err(EncodeError::Declaration));
        assert_eq!(encode("\u{feff}\u{feff}<a/>", ByteOrderMark::None), Err(EncodeError::Declaration));
    }
}
