//! Reading and writing invoices so that a text nobody changed keeps its bytes.

use fakt_core::pdf::{LoadedPdf, read_source};
use fakt_core::xml::{self, ByteOrderMark, EncodeError, MAX_XML_BYTES};
use fakt_core::{FaktError, atomic, pdf_save};
use std::hash::Hasher;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Nobody reads this: what was stopped tells nobody.
pub const STOPPED: &str = "It was stopped.";

/// An invoice as the editor holds it.
#[derive(Debug)]
pub struct Loaded {
    pub text: String,
    pub mark: ByteOrderMark,
    pub pdf: Option<Arc<LoadedPdf>>,
    pub file: OnDisk,
}

/// A file, and what it held when this app read or wrote it last.
#[derive(Debug, Clone)]
pub struct OnDisk {
    pub path: PathBuf,
    size: u64,
    digest: u64,
}

impl OnDisk {
    pub fn new(path: PathBuf, bytes: &[u8]) -> OnDisk {
        let (size, digest) = digest(bytes).expect("bytes can be read");
        OnDisk { path, size, digest }
    }
    /// What the file holds now; nothing when there is none.
    fn look(path: &Path) -> std::io::Result<Option<OnDisk>> {
        match std::fs::File::open(path) {
            Ok(file) => digest(file).map(|(size, digest)| Some(OnDisk { path: path.to_path_buf(), size, digest })),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }
    /// Told by what is in it, not by its date: programs that sync or restore files can keep that.
    fn is_same(&self, other: &OnDisk) -> bool {
        (self.size, self.digest) == (other.size, other.digest)
    }
}

fn digest(mut from: impl Read) -> std::io::Result<(u64, u64)> {
    let (mut hasher, mut part, mut size) = (std::hash::DefaultHasher::new(), vec![0; 1 << 16], 0);
    loop {
        match from.read(&mut part) {
            Ok(0) => return Ok((size, hasher.finish())),
            Ok(n) => {
                hasher.write(&part[..n]);
                size += n as u64;
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
}

/// A file to write to, as it was when the user was asked about it. It is written only while it is still so.
#[derive(Debug)]
pub struct Target {
    path: PathBuf,
    /// Where the bytes go: a link stays, and what it leads to is written.
    file: PathBuf,
    /// The folder it is in, whatever links lead there; nothing where the system cannot tell.
    folder: Option<PathBuf>,
    found: Option<OnDisk>,
}

impl Target {
    pub fn look(path: &Path) -> std::io::Result<Target> {
        let is_link = std::fs::symlink_metadata(path).is_ok_and(|m| m.is_symlink());
        let file = if is_link { path.canonicalize()? } else { path.to_path_buf() };
        let folder = file.parent().and_then(|f| f.canonicalize().ok());
        Ok(Target { path: path.to_path_buf(), file, folder, found: OnDisk::look(path)? })
    }
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn is_new(&self) -> bool {
        self.found.is_none()
    }
    /// Whether it was `other` that the path stood for when it was looked at.
    pub fn leads_to(&self, other: &Path) -> bool {
        match (&self.folder, self.file.file_name()) {
            (Some(folder), Some(name)) => same_file(&folder.join(name), other),
            _ => false,
        }
    }
    /// Whether it holds what the app read or wrote last.
    pub fn is_still(&self, file: &OnDisk) -> bool {
        self.found.as_ref().is_some_and(|f| f.is_same(file))
    }
    /// Whether it is as it was: the same file, with the same in it.
    fn is_same(&self) -> std::io::Result<bool> {
        let now = Target::look(&self.path)?;
        Ok(now.file == self.file
            && now.folder == self.folder
            && match (&self.found, &now.found) {
                (None, None) => true,
                (Some(then), Some(now)) => then.is_same(now),
                _ => false,
            })
    }
    fn publish(&self, staged: Staged) -> Result<(), NotSaved> {
        if !self.is_same()? {
            return Err(NotSaved::Touched);
        }
        let mut is_touched = false;
        let replaced = atomic::replace_with(&staged.0, &self.file, |file, backup| {
            std::fs::copy(file, backup)?;
            // The copy can take its time on a network drive. The new file goes in right after this.
            is_touched = !self.is_same()?;
            if is_touched { Err(std::io::Error::other("another program wrote to the file")) } else { Ok(()) }
        });
        if is_touched { Err(NotSaved::Touched) } else { Ok(replaced?) }
    }
}

pub fn is_pdf(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

/// Reads an invoice. The text of an XML file need not be well-formed: the editor is where that gets repaired.
pub fn read(path: &Path, stop: &dyn Fn() -> bool) -> Result<Loaded, String> {
    if is_pdf(path) {
        let bytes = read_source(path).map_err(|e| e.to_string())?;
        if stop() {
            return Err(STOPPED.into());
        }
        let pdf = LoadedPdf::new(path.to_path_buf(), bytes).map_err(|e| e.to_string())?;
        let mark = ByteOrderMark::of(&pdf.xml);
        let text = xml::decode(&pdf.xml).map_err(|e| format!("The invoice in the PDF is not readable as XML text: {e}"))?;
        return Ok(Loaded { text, mark, file: OnDisk::new(path.to_path_buf(), &pdf.bytes), pdf: Some(Arc::new(pdf)) });
    }
    let bytes = xml::read_xml_file(path).map_err(|e| e.to_string())?;
    if bytes.starts_with(b"%PDF-") {
        return Err("This file is a PDF, but its name does not end in .pdf. Rename it, then open it again.".into());
    }
    let mark = ByteOrderMark::of(&bytes);
    let text = xml::decode(&bytes).map_err(|e| format!("The file is not readable as XML text: {e}"))?;
    match xml::encode(&text, mark) {
        Ok(back) if back == bytes => Ok(Loaded { text, mark, pdf: None, file: OnDisk::new(path.to_path_buf(), &bytes) }),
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

/// The file a chosen name stands for: with `extension` when it has none. The save dialog asked about
/// replacing the name the user gave, not the one with the extension added, so that one must not exist.
pub fn target_of(chosen: &Path, extension: &str) -> Result<PathBuf, String> {
    let chosen = std::path::absolute(chosen).unwrap_or_else(|_| chosen.to_path_buf());
    let is_pdf = is_pdf(&chosen);
    match chosen.extension() {
        Some(_) if is_pdf != (extension == "pdf") => Err(format!("Choose a name that ends in .{extension}.")),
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
pub fn taken(target: &Path) -> String {
    format!("{} exists already. Choose that name to replace it.", target.file_name().unwrap_or_default().to_string_lossy())
}

/// Whether two paths name one file, however they are written.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Why a file was not written.
#[derive(Debug, PartialEq, Eq)]
pub enum NotSaved {
    /// The PDF is signed, and no signature survives the edit.
    Signed,
    /// Another program wrote to the file after the user was asked about it.
    Touched,
    Other(String),
}

impl From<FaktError> for NotSaved {
    fn from(e: FaktError) -> Self {
        match e {
            FaktError::SignedPdfSave { .. } => NotSaved::Signed,
            other => NotSaved::Other(other.to_string()),
        }
    }
}
impl From<std::io::Error> for NotSaved {
    fn from(e: std::io::Error) -> Self {
        NotSaved::Other(e.to_string())
    }
}

/// A temporary file beside the one it is to become. It goes away unless it is published.
struct Staged(PathBuf);

impl Staged {
    fn beside(target: &Path, bytes: &[u8]) -> std::io::Result<Staged> {
        let staged = Staged(pdf_save::create_save_temp_pdf(target).map_err(|e| std::io::Error::other(e.to_string()))?);
        let mut file = std::fs::File::options().write(true).open(&staged.0)?;
        std::io::Write::write_all(&mut file, bytes)?;
        file.sync_all()?;
        Ok(staged)
    }
}
impl Drop for Staged {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Writes a whole file, or leaves what was there.
pub fn write(target: &Target, bytes: &[u8]) -> Result<(), NotSaved> {
    target.publish(Staged::beside(&target.file, bytes)?)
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
    let staged = Staged::beside(&target.file, &pdf.bytes)?;
    let options = if allow_invalid { SaveOptions::ALLOW_INVALID_XML } else { SaveOptions::STRICT };
    let (staged, report) = match embed {
        Embed::Keep => {
            let report = pdf_save::overwrite_pdf(&staged.0, xml, options)?.report;
            (staged, report)
        }
        Embed::Unsigned => {
            let unsigned = Staged::beside(&target.file, b"")?;
            let report = pdf_save::save_unsigned_facturx_copy(&staged.0, xml, &unsigned.0, SaveOptions::ALLOW_INVALID_SCHEMATRON)?.report;
            (unsigned, report)
        }
    };
    let written = LoadedPdf::new(target.path.clone(), std::fs::read(&staged.0)?)?;
    if written.xml != xml {
        return Err(NotSaved::Other("The new PDF would not give back this invoice, so nothing was written.".into()));
    }
    target.publish(staged)?;
    Ok((written, report))
}
