//! Reading and writing invoices so that a text nobody changed keeps its bytes.

use crate::why::Why;
use fakt_core::pdf::{LoadedPdf, read_source};
use fakt_core::xml::{self, ByteOrderMark, EncodeError, MAX_XML_BYTES};
pub use fakt_core::target::{OnDisk, Staged, Target, same_file};
use fakt_core::{FaktError, pdf_save};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Nobody reads this: what was stopped tells nobody.
pub fn stopped() -> Why {
    Why::told("It was stopped.")
}

/// An invoice as the editor holds it.
#[derive(Debug)]
pub struct Loaded {
    pub text: String,
    pub mark: ByteOrderMark,
    pub pdf: Option<Arc<LoadedPdf>>,
    pub file: OnDisk,
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Reads an invoice. The text of an XML file need not be well-formed: the editor is where that gets repaired.
pub fn read(path: &Path, stop: &dyn Fn() -> bool) -> Result<Loaded, Why> {
    if is_pdf(path) {
        let bytes = read_source(path)?;
        if stop() {
            return Err(stopped());
        }
        let pdf = LoadedPdf::new(path.to_path_buf(), bytes)?;
        let mark = ByteOrderMark::of(&pdf.xml);
        let text = xml::decode(&pdf.xml).map_err(|e| Why::said("app.pdf.xml.unreadable", &[&e.to_string()]))?;
        return Ok(Loaded { text, mark, file: OnDisk::new(path.to_path_buf(), &pdf.bytes), pdf: Some(Arc::new(pdf)) });
    }
    let bytes = xml::read_xml_file(path)?;
    if bytes.starts_with(b"%PDF-") {
        return Err(Why::said("app.pdf.by.another.name", &[]));
    }
    let mark = ByteOrderMark::of(&bytes);
    let text = xml::decode(&bytes).map_err(|e| Why::said("app.xml.unreadable", &[&e.to_string()]))?;
    match xml::encode(&text, mark) {
        Ok(back) if back == bytes => Ok(Loaded { text, mark, pdf: None, file: OnDisk::new(path.to_path_buf(), &bytes) }),
        Err(e @ EncodeError::Encoding(_)) => Err(Why::told(e)),
        _ => Err(Why::said("app.bytes.do.not.fit", &[])),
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
pub fn to_bytes(text: &str, mark: ByteOrderMark) -> Result<Vec<u8>, Why> {
    let bytes = xml::encode(text, mark).map_err(|e| match e {
        EncodeError::Character { character, at, encoding } => {
            let line = text[..at].matches('\n').count() + 1;
            Why::said("app.not.in.the.encoding", &[&line.to_string(), &character.to_string(), &encoding.to_string()])
        }
        other => Why::told(other),
    })?;
    if bytes.len() > MAX_XML_BYTES {
        return Err(too_large());
    }
    Ok(bytes)
}

pub fn too_large() -> Why {
    Why::said("app.xml.too.large", &[&(MAX_XML_BYTES / (1024 * 1024)).to_string()])
}

/// The file a chosen name stands for: with `extension` when it has none. The save dialog asked about
/// replacing the name the user gave, not the one with the extension added, so that one must not exist.
pub fn target_of(chosen: &Path, extension: &str) -> Result<PathBuf, Why> {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_path_buf());
    let is_pdf = is_pdf(&chosen);
    match chosen.extension() {
        Some(_) if is_pdf != (extension == "pdf") => Err(Why::said("app.choose.a.name.ending", &[extension])),
        Some(_) => Ok(chosen),
        None => {
            let target = chosen.with_extension(extension);
            if target.exists() {
                return Err(taken(&target));
            }
            Ok(target)
        }
    }
}
pub fn taken(target: &Path) -> Why {
    Why::said("app.name.taken", &[&target.file_name().unwrap_or_default().to_string_lossy()])
}

/// Why a file was not written.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// The PDF is signed, and no signature survives the edit.
    Signed,
    /// Another program wrote to the file after the user was asked about it.
    Touched,
    Other(Why),
}

impl From<FaktError> for NotSaved {
    fn from(e: FaktError) -> Self {
        match e {
            FaktError::SignedPdfSave { .. } => NotSaved::Signed,
            other => NotSaved::Other(other.into()),
        }
    }
}
impl From<std::io::Error> for NotSaved {
    fn from(e: std::io::Error) -> Self {
        NotSaved::Other(e.into())
    }
}

/// Writes a whole file, or leaves what was there.
pub fn write(target: &Target, bytes: &[u8]) -> Result<(), NotSaved> {
    publish(target, Staged::beside(target.file(), bytes)?)
}

fn publish(target: &Target, staged: Staged) -> Result<(), NotSaved> {
    if target.is_same()? && target.put(staged.path())? { Ok(()) } else { Err(NotSaved::Touched) }
}

/// How the invoice goes into its PDF.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Embed {
    /// A signature in the PDF stops it.
    Keep,
    /// Takes all signatures out.
    Unsigned,
}

/// Writes `pdf` with `xml` as its invoice to `target`, and gives what was written, as it reads from the disk,
/// with the validator's report on it. Nothing is written unless that file can be opened again.
pub fn write_pdf(pdf: &LoadedPdf, xml: &[u8], target: &Target, embed: Embed, allow_invalid: bool) -> Result<(LoadedPdf, fakt_core::report::ValidationReport), NotSaved> {
    use pdf_save::SaveOptions;
    // Whatever the validator makes of a broken signature: it is broken once anything changes.
    if embed == Embed::Keep && pdf_save::is_signed(&pdf.bytes)? {
        return Err(NotSaved::Signed);
    }
    let staged = Staged::beside(target.file(), &pdf.bytes)?;
    let options = if allow_invalid { SaveOptions::ALLOW_INVALID_XML } else { SaveOptions::STRICT };
    let (staged, mut report) = match embed {
        Embed::Keep => {
            let report = pdf_save::overwrite_pdf(staged.path(), xml, options)?.report;
            (staged, report)
        }
        Embed::Unsigned => {
            let unsigned = Staged::beside(target.file(), b"")?;
            let report = pdf_save::save_unsigned_facturx_copy(staged.path(), xml, unsigned.path(), SaveOptions::ALLOW_INVALID_SCHEMATRON)?.report;
            (unsigned, report)
        }
    };
    // Nobody but the app knows the file by the name it had until now.
    report.rename_source(pdf_save::is_save_temp, &target.path().file_name().unwrap_or_default().to_string_lossy());
    let written = LoadedPdf::new(target.path().to_path_buf(), std::fs::read(staged.path())?)?;
    if written.xml != xml {
        return Err(NotSaved::Other(Why::said("app.pdf.lost.the.invoice", &[])));
    }
    publish(target, staged)?;
    Ok((written, report))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_that_comes_right_before_the_write_stays() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("new.xml");
        let target = Target::look(&path).unwrap();
        let staged = Staged::beside(&path, b"ours").unwrap();
        assert!(target.is_same().unwrap());
        std::fs::write(&path, "theirs").unwrap();
        assert!(!target.put(staged.path()).unwrap());
        drop(staged);
        assert_eq!(std::fs::read(&path).unwrap(), b"theirs");
        std::fs::remove_file(&path).unwrap();
        write(&target, b"ours").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"ours");
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1, "nothing is left");
    }
}
