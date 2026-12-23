//! Reading and writing XML files so that a text nobody changed keeps its bytes.

use fakt_core::xml::{self, ByteOrderMark, EncodeError, MAX_XML_BYTES};
use std::path::{Path, PathBuf};

/// A file as the editor holds it.
#[derive(Debug, PartialEq, Eq)]
pub struct Loaded {
    pub text: String,
    pub mark: ByteOrderMark,
}

/// Reads an XML file. The text need not be well-formed: the editor is where that gets repaired.
pub fn read(path: &Path) -> Result<Loaded, String> {
    let is_pdf = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if is_pdf {
        return Err("This version opens XML invoices. PDF invoices come in a later step.".into());
    }
    let bytes = xml::read_xml_file(path).map_err(|e| e.to_string())?;
    if bytes.starts_with(b"%PDF-") {
        return Err("This file is a PDF, not an XML invoice. PDF invoices come in a later step.".into());
    }
    let mark = ByteOrderMark::of(&bytes);
    let text = xml::decode(&bytes).map_err(|e| format!("The file is not readable as XML text: {e}"))?;
    match xml::encode(&text, mark) {
        Ok(back) if back == bytes => Ok(Loaded { text, mark }),
        Err(e @ EncodeError::Encoding(_)) => Err(e.to_string()),
        _ => Err("The file has bytes that do not fit its encoding, so it could not be saved again as it is.".into()),
    }
}

/// The most text, in the editor's own bytes, that surely fits the limit once written.
pub fn text_limit(mark: ByteOrderMark) -> usize {
    match mark {
        ByteOrderMark::None => MAX_XML_BYTES,
        ByteOrderMark::Utf8 => MAX_XML_BYTES - 3,
        // Every byte of the editor's UTF-8 becomes at most two.
        ByteOrderMark::Utf16Le | ByteOrderMark::Utf16Be => MAX_XML_BYTES / 2 - 1,
    }
}

/// The bytes of a text, within the limit; or what the user can do about it.
pub fn to_bytes(text: &str, mark: ByteOrderMark) -> Result<Vec<u8>, String> {
    let bytes = xml::encode(text, mark).map_err(|e| match e {
        EncodeError::Character { character, at, encoding } => {
            let line = text[..at].matches('\n').count() + 1;
            format!("Line {line} has the character \"{character}\", which {encoding} does not have. Replace it, or change the encoding in the first line to UTF-8.")
        }
        other => other.to_string(),
    })?;
    if bytes.len() > MAX_XML_BYTES {
        return Err(format!("The XML is larger than the {} MB limit.", MAX_XML_BYTES / (1024 * 1024)));
    }
    Ok(bytes)
}

/// The file a chosen name stands for: with `.xml` when it has no extension. The save dialog asked about
/// replacing the name the user gave, not the one with `.xml` added, so that one must not exist.
pub fn target_of(chosen: &Path) -> Result<PathBuf, String> {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_path_buf());
    match chosen.extension() {
        Some(e) if e.eq_ignore_ascii_case("pdf") => Err("Choose a name that ends in .xml.".into()),
        Some(_) => Ok(chosen),
        None => {
            let target = chosen.with_extension("xml");
            if target.exists() {
                let name = target.file_name().unwrap_or_default().to_string_lossy().into_owned();
                return Err(format!("{name} exists already. Choose that name to replace it."));
            }
            Ok(target)
        }
    }
}

/// Whether two paths name one file, however they are written.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}
