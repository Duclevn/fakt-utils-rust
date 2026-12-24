//! Conversion, anonymization and safe file targets. Pass all open paths,
//! including the source, to operations that produce new files.
use crate::Language;
use fakt_core::anonymize::{Anonymized, Review};
use fakt_core::target::{Staged, Target};
use fakt_core::{FaktError, Result};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Syntax {
    Cii,
    Ubl,
}
/// `selectedXmlSyntax`: "CII", "UBL", or `None` (a CDAR message, or neither).
pub fn syntax_of(xml: &[u8]) -> Option<Syntax> {
    classify(xml).0
}

fn classify(xml: &[u8]) -> (Option<Syntax>, bool) {
    let Ok(parsed) = fakt_core::xml::XmlDocument::parse(xml) else {
        return (None, false);
    };
    let doc = parsed.doc();
    let details = fakt_core::identity::determine_document_details(doc);
    let id = details.as_ref().map_or("", |d| d.syntax_id.as_str());
    if fakt_core::identity::is_cdar(doc, id) {
        return (None, true);
    }
    let syntax = if fakt_core::identity::is_cii(doc, id) {
        Some(Syntax::Cii)
    } else if fakt_core::convert::is_ubl_root(doc) {
        Some(Syntax::Ubl)
    } else {
        None
    };
    (syntax, false)
}

#[derive(Debug, Clone)]
pub struct ConversionReasons {
    pub syntax: Option<Syntax>,
    pub cdar: bool,
    pub ubl_to_cii: Option<String>,
    pub cii_to_ubl: Option<String>,
    pub to_facturx: Option<String>,
    pub to_xrechnung: Option<String>,
    pub anonymize: Option<String>,
    pub visualize: Option<String>,
}

/// `refreshConversionNotes`: why each Convert item is not available now (`None`: available).
/// `output`: an output tab is selected; `pdf_source`: the opened invoice is a PDF.
pub fn conversion_reasons(
    lang: Language,
    xml: &[u8],
    output: bool,
    pdf_source: bool,
) -> ConversionReasons {
    let (syntax, cdar) = classify(xml);
    reasons(lang, syntax, !output && cdar, output, pdf_source)
}

/// Avoid parsing again when the invoice has already been analyzed.
pub fn reasons_for(
    lang: Language,
    analysis: &fakt_core::analyze::XmlInvoiceAnalysis,
    output: bool,
    pdf_source: bool,
) -> ConversionReasons {
    let syntax = if analysis.cii {
        Some(Syntax::Cii)
    } else if analysis.ubl {
        Some(Syntax::Ubl)
    } else {
        None
    };
    reasons(lang, syntax, !output && analysis.cdar, output, pdf_source)
}

fn reasons(
    lang: Language,
    syntax: Option<Syntax>,
    cdar: bool,
    output: bool,
    pdf_source: bool,
) -> ConversionReasons {
    let (ubl, cii) = (syntax == Some(Syntax::Ubl), syntax == Some(Syntax::Cii));
    let shown = lang.text(if output {
        "this.output"
    } else {
        "the.open.xml"
    });
    let cdar_note = cdar.then_some(lang.text("convert.cdar"));
    let ubl_reason = cdar_note.map(str::to_string).or_else(|| {
        if ubl {
            None
        } else if cii {
            Some(lang.format("is.cii.available.when.it.is.ubl.format", &[shown]))
        } else {
            Some(lang.text("available.when.the.xml.is.ubl").into())
        }
    });
    let cii_reason = cdar_note.map(str::to_string).or_else(|| {
        if cii {
            None
        } else if ubl {
            Some(lang.format("is.ubl.available.when.it.is.cii.format", &[shown]))
        } else {
            Some(lang.text("available.when.the.xml.is.cii").into())
        }
    });
    let facturx_reason = cdar_note.map(str::to_string).or_else(|| {
        if !output && pdf_source {
            Some(lang.text("this.invoice.is.a.hybrid.pdf.already").into())
        } else if ubl || cii {
            None
        } else {
            Some(lang.text("available.when.the.xml.is.cii.or").into())
        }
    });

    ConversionReasons {
        syntax,
        cdar,
        ubl_to_cii: ubl_reason,
        cii_to_ubl: cii_reason,
        to_facturx: facturx_reason.clone(),
        to_xrechnung: facturx_reason,
        anonymize: syntax
            .is_none()
            .then(|| lang.text("available.for.a.cii.or.ubl.invoice").into()),
        visualize: cdar.then(|| lang.text("not.available.for.a.cdar.message").into()),
    }
}

/// A message names so many at most; the rest it counts.
pub const LISTED_LOSSES: usize = 8;

/// `lostContentList`: the first values as a bulleted list, the rest counted.
pub fn lost_content_list(lang: Language, lost: &[String]) -> String {
    listed(lang, lost, LISTED_LOSSES)
}

/// At most `most` lines.
fn listed(lang: Language, lost: &[String], most: usize) -> String {
    let shown = if lost.len() <= most { lost.len() } else { most - 1 };
    let mut text = format!("• {}", lost[..shown].join("\n• "));
    if shown < lost.len() {
        text.push_str("\n• ");
        text.push_str(&lang.format("and.more", &[&lang.integer(lost.len() - shown)]));
    }
    text
}

fn specification_name(specification: &str) -> String {
    let key = specification.to_lowercase();
    if let Some(i) = key.rfind("xrechnung_") {
        let version = &key[i + "xrechnung_".len()..];
        let mut parts = version.splitn(2, '.');
        let (major, minor) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
        let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
        if digits(major) && digits(minor) {
            return format!("XRechnung {version}");
        }
    }
    if key.ends_with(":extended") {
        "Factur-X EXTENDED".into()
    } else {
        "EN 16931".into()
    }
}

/// `facturxCopyText`: what the new PDF holds, its profile when that is XRECHNUNG, and the
/// specification it names when that is not the invoice's own.
pub fn facturx_copy_text(
    lang: Language,
    declared: &str,
    specification: &str,
    lost: &[String],
    xrechnung_checked: bool,
) -> String {
    let xrechnung = specification.to_lowercase().contains("xrechnung");

    let mut text = lang.text("its.pages.are.drawn.from.the.cii").to_owned();
    text.push_str(lang.text(if xrechnung_checked {
        "that.xml.meets.the.xrechnung.rules.the"
    } else {
        "it.has.not.been.validated.yet"
    }));
    if xrechnung {
        text.push_str(&lang.format("has.the.zugferd.profile.xrechnung.for.germany", &[]));
    }
    if !lost.is_empty() {
        text.push_str(&lang.format(
            "e.values.of.the.ubl.are.not.format",
            &[&lost_content_list(lang, lost)],
        ));
    }
    if specification == declared {
        text
    } else {
        lang.format(
            "pdf.names.format",
            &[&text, &specification_name(specification), declared],
        )
    }
}

/// The stem a default file name is made of: the name without its last extension.
pub fn stem(name: &str) -> String {
    match name.rfind('.') {
        Some(d) if d > 0 => name[..d].to_string(),
        _ => name.to_string(),
    }
}

/// `convertToPdf`'s default file name.
pub fn pdf_copy_name(source_name: &str, xrechnung: bool) -> String {
    // Java: sourceName.replaceFirst("\\.[^.]*$", "") also strips a leading-dot name.
    let base = match source_name.rfind('.') {
        Some(d) => &source_name[..d],
        _ => source_name,
    };
    format!(
        "{base}{}",
        if xrechnung {
            "-xrechnung.pdf"
        } else {
            "-facturx.pdf"
        }
    )
}

/// `chooseAnonymizedTarget`'s default file name.
pub fn anonymized_name(source_name: &str, prefer_pdf: bool) -> String {
    format!(
        "{}-anonymized{}",
        stem(source_name),
        if prefer_pdf { ".pdf" } else { ".xml" }
    )
}

/// The file chooser only confirmed replacement of the exact path it returned.
pub fn new_file_target(
    lang: Language,
    chosen: &Path,
    extension: &str,
    open_files: &[PathBuf],
) -> Result<PathBuf> {
    let mut target = std::path::absolute(chosen)?;
    let mut name = target
        .file_name()
        .ok_or(std::io::ErrorKind::InvalidInput)
        .map_err(std::io::Error::from)?
        .to_owned();
    if !name
        .to_string_lossy()
        .to_ascii_lowercase()
        .ends_with(extension)
    {
        name.push(extension);
        target.set_file_name(&name);
        if target.try_exists()? {
            return Err(FaktError::Facturx(
                lang.format(
                    "choose.another.file.name.format",
                    &[&name.to_string_lossy()],
                )
                .into(),
            ));
        }
    }
    for file in open_files {
        if std::path::absolute(file)? == target
            || same_file::is_same_file(file, &target).unwrap_or(false)
        {
            return Err(FaktError::Facturx(
                lang.text("choose.another.file.name.that.file.is").into(),
            ));
        }
    }
    Ok(target)
}

fn staged(bytes: &[u8], target: &Path) -> std::io::Result<tempfile::NamedTempFile> {
    let folder = target.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let mut file = tempfile::Builder::new()
        .prefix(".peppol-utils-output-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    file.write_all(bytes)?;
    Ok(file)
}

/// Stage beside an already checked target. Dropping the temporary file cleans up on failure.
pub(crate) fn write_generated_file(bytes: &[u8], target: &Path) -> std::io::Result<PathBuf> {
    let path = std::path::absolute(target)?;
    staged(bytes, &path)?.persist(&path).map_err(|e| e.error)?;
    Ok(path)
}

/// Where a generated file goes, as it was when the user chose it. Making the file takes time, and what
/// another program puts there meanwhile is not written over.
pub(crate) struct Place(Target);

impl Place {
    /// See [`new_file_target`].
    pub(crate) fn of(
        lang: Language,
        chosen: &Path,
        extension: &str,
        open_files: &[PathBuf],
    ) -> Result<Place> {
        let path = new_file_target(lang, chosen, extension, open_files)?;
        let target = Target::look(&path)?;
        // Again, now that it is known what is there: a link may have led elsewhere a moment ago.
        new_file_target(lang, chosen, extension, open_files)?;
        if open_files.iter().any(|open| target.leads_to(open)) {
            return Err(FaktError::Facturx(lang.text("choose.another.file.name.that.file.is").into()));
        }
        // The file dialog asked about the name the user gave, not about the one with the extension.
        if !target.is_new() && path != std::path::absolute(chosen)? {
            return Err(Place::taken(lang, &path));
        }
        Ok(Place(target))
    }

    fn taken(lang: Language, path: &Path) -> FaktError {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        FaktError::Facturx(lang.format("choose.another.file.name.format", &[&name]).into())
    }

    /// Not before it is sure that the folder is still the one the user chose.
    pub(crate) fn staged(&self, lang: Language, bytes: &[u8]) -> Result<Staged> {
        if !self.0.is_same()? {
            return Err(Place::taken(lang, self.0.path()));
        }
        Ok(Staged::beside(self.0.file(), bytes)?)
    }

    /// Gives the file its name. `may_write` is asked last: once it says so, the file is written.
    pub(crate) fn publish(
        self,
        lang: Language,
        file: Staged,
        may_write: &dyn Fn() -> bool,
    ) -> Result<PathBuf> {
        let path = self.0.path().to_path_buf();
        if !self.0.is_same()? {
            return Err(Place::taken(lang, &path));
        }
        if !may_write() {
            return Err(FaktError::Facturx("Stopped.".into()));
        }
        if self.0.put(file.path())? { Ok(path) } else { Err(Place::taken(lang, &path)) }
    }
}

#[derive(Debug, Clone)]
pub struct PdfCopy {
    pub path: PathBuf,
    pub title: &'static str,
    pub text: String,
    pub lost: Vec<String>,
    pub declared: String,
    pub specification: String,
    pub xrechnung_checked: bool,
    pub announce: String,
}

pub fn convert_to_pdf(
    lang: Language,
    xml: &[u8],
    target: &Path,
    xrechnung: bool,
    open_files: &[PathBuf],
) -> Result<PdfCopy> {
    convert_to_pdf_if(lang, xml, target, xrechnung, open_files, &|| true)
}

/// [`convert_to_pdf`], which asks `may_write` right before the file gets its name. Nothing is left behind
/// when it may not.
pub fn convert_to_pdf_if(
    lang: Language,
    xml: &[u8],
    target: &Path,
    xrechnung: bool,
    open_files: &[PathBuf],
    may_write: &dyn Fn() -> bool,
) -> Result<PdfCopy> {
    let place = Place::of(lang, target, ".pdf", open_files)?;
    let pdf = if xrechnung {
        fakt_core::facturx_pdf::convert_to_zugferd_xrechnung_in(xml, lang.of_pages())
    } else {
        fakt_core::facturx_pdf::convert_to_facturx_in(xml, lang.of_pages())
    }?;
    let declared = fakt_core::document::summarize(xml, &Default::default())?.guideline_id;
    let specification = if xrechnung {
        fakt_core::facturx_pdf::xrechnung_specification(&declared)
    } else {
        fakt_core::facturx_pdf::facturx_specification(&declared)
    }?;
    let file = place.staged(lang, &pdf)?;
    let mut lost = Vec::new();
    if syntax_of(xml) == Some(Syntax::Ubl) {
        let cii = fakt_core::pdf::extract_primary_xml(file.path())?;
        lost = fakt_core::convert::loss::content_lost_by_conversion(xml, &cii)?;
        // BT-24 has its own sentence.
        lost.retain(|v| !v.starts_with("CustomizationID: "));
    }
    let path = place.publish(lang, file, may_write)?;
    let announce = lang.format(
        "saved.the.pdf.as.format",
        &[&path.file_name().unwrap().to_string_lossy()],
    );
    let text = facturx_copy_text(lang, &declared, &specification, &lost, xrechnung);
    let title = lang.text(if xrechnung {
        "convert.to.zugferd.xrechnung.pdf"
    } else {
        "convert.to.factur.x.zugferd.pdf"
    });
    Ok(PdfCopy {
        path,
        title,
        text,
        lost,
        declared,
        specification,
        xrechnung_checked: xrechnung,
        announce,
    })
}

#[derive(Debug, Clone)]
pub struct Converted {
    pub xml: String,
    pub suggested_path: PathBuf,
    pub syntax: Syntax,
    pub title: &'static str,
    pub announce: &'static str,
    pub lost: Vec<String>,
    pub lost_title: String,
    pub lost_text: Option<String>,
}

/// What an invoice converted to `to` is called.
pub fn converted_title(lang: Language, to: Syntax) -> &'static str {
    lang.text(match to {
        Syntax::Cii => "converted.cii",
        Syntax::Ubl => "converted.ubl",
    })
}

pub fn convert_syntax(lang: Language, xml: &[u8], source: &Path, to: Syntax) -> Result<Converted> {
    let (converted, suggested_path, from, target, announce) = match to {
        Syntax::Cii => {
            let r = fakt_core::convert::convert_ubl_to_cii_content(source, xml)?;
            (
                r.xml,
                r.suggested_output_path,
                "UBL",
                "CII",
                "converted.ubl.to.cii.review.or.save",
            )
        }
        Syntax::Ubl => {
            let r = fakt_core::convert::convert_cii_to_ubl_content(source, xml)?;
            (
                r.xml,
                r.suggested_output_path,
                "CII",
                "UBL",
                "converted.cii.to.ubl.review.or.save",
            )
        }
    };
    let lost = fakt_core::convert::loss::content_lost_by_conversion(xml, &converted)?;
    let lost_text = (!lost.is_empty()).then(|| {
        lang.format(
            "these.values.of.the.format",
            &[from, target, &lost_content_list(lang, &lost), target],
        )
    });
    Ok(Converted {
        xml: fakt_core::xml::decode(&converted).map_err(|e| FaktError::Facturx(e.into()))?,
        suggested_path,
        syntax: to,
        title: converted_title(lang, to),
        announce: lang.text(announce),
        lost,
        lost_title: lang.format("the.format", &[target]),
        lost_text,
    })
}

#[derive(Debug, Clone)]
pub struct AnonymizedCopy {
    pub path: PathBuf,
    pub pdf: bool,
    pub announce: String,
    /// What the user has to look at by hand, when there is something.
    pub check: Option<CopyCheck>,
}

/// Says where an anonymized copy may still tell who is who.
#[derive(Debug, Clone)]
pub struct CopyCheck {
    pub title: &'static str,
    pub text: String,
    /// Every place, where `text` names only the first ones.
    pub places: String,
}

impl CopyCheck {
    fn new(lang: Language, name: &str, review: &Review, pdf: bool) -> Option<CopyCheck> {
        /// More would be no help to anybody.
        const MOST: usize = 1000;
        /// There are two lists, and the window can be low.
        const LISTED: usize = 4;
        if review.is_empty() {
            return None;
        }
        let mut text = lang.format("anonymize.check.text", &[name]);
        let mut places = Vec::new();
        for (key, found) in [("anonymize.check.kept", &review.kept), ("anonymize.check.extensions", &review.extensions)] {
            if found.is_empty() {
                continue;
            }
            let told: Vec<String> = found.iter().map(|p| lang.format("label.value", &[&lang.format("line.format", &[&p.line.to_string()]), &p.element])).collect();
            text.push_str(&format!("\n\n{}\n{}", lang.text(key), listed(lang, &told, LISTED)));
            if told.len() > LISTED {
                places.push(lang.text(key).to_string());
                places.extend(told.iter().take(MOST).cloned());
                if told.len() > MOST {
                    places.push(lang.format("and.more", &[&lang.integer(told.len() - MOST)]));
                }
            }
        }
        if pdf {
            text.push_str("\n\n");
            text.push_str(lang.text("anonymize.check.pdf"));
        }
        Some(CopyCheck { title: lang.text("anonymize.check.title"), text, places: places.join("\n") })
    }
}

pub fn anonymized_copy(
    lang: Language,
    xml: &[u8],
    target: &Path,
    prefer_pdf: bool,
    open_files: &[PathBuf],
) -> Result<AnonymizedCopy> {
    anonymized_copy_if(lang, xml, target, prefer_pdf, open_files, &|| true)
}

/// [`anonymized_copy`], which asks `may_write` right before the file gets its name.
pub fn anonymized_copy_if(
    lang: Language,
    xml: &[u8],
    target: &Path,
    prefer_pdf: bool,
    open_files: &[PathBuf],
    may_write: &dyn Fn() -> bool,
) -> Result<AnonymizedCopy> {
    let name = target
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let pdf = name.ends_with(".pdf") || (!name.ends_with(".xml") && prefer_pdf);
    if pdf && syntax_of(xml) != Some(Syntax::Cii) {
        return Err(FaktError::Facturx(
            lang.text("a.factur.x.pdf.carries.cii.xml").into(),
        ));
    }
    let place = Place::of(lang, target, if pdf { ".pdf" } else { ".xml" }, open_files)?;
    let Anonymized { bytes, review } = if pdf {
        fakt_core::facturx_pdf::anonymize_to_facturx_in(xml, lang.of_pages())
    } else {
        fakt_core::anonymize::anonymize_xml(xml)
    }?;
    let file = place.staged(lang, &bytes)?;
    let path = place.publish(lang, file, may_write)?;
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let mut announce = lang.format("saved.an.anonymized.copy.as.format", &[&name]);
    announce.push_str(if pdf {
        lang.text("factur.x.pdf.drawn.from.the.anonymized")
    } else {
        "."
    });
    Ok(AnonymizedCopy {
        check: CopyCheck::new(lang, &name, &review, pdf),
        path,
        pdf,
        announce,
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    use Language::En;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn lists_at_most_eight_lost_values() {
        assert_eq!(lost_content_list(En, &s(&["a", "b"])), "• a\n• b");
        let eight = s(&["1", "2", "3", "4", "5", "6", "7", "8"]);
        assert_eq!(lost_content_list(En, &eight).lines().count(), 8);
        let nine = s(&["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        assert!(lost_content_list(En, &nine).ends_with("• 7\n• and 2 more"));
    }

    #[test]
    fn what_came_to_the_place_meanwhile_is_not_written_over() {
        let dir = std::env::temp_dir().join(format!("fakt-place-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let place = |name: &str| Place::of(En, &dir.join(name), ".pdf", &[]).unwrap();
        let (new, old) = (dir.join("new.pdf"), dir.join("old.pdf"));

        // It was free when the user chose it.
        let p = place("new");
        let file = p.staged(En, b"ours").unwrap();
        std::fs::write(&new, "theirs").unwrap();
        let why = p.publish(En, file, &|| true).unwrap_err().to_string();
        assert!(why.contains("new.pdf exists already"), "{why}");
        // Between the last look and the write.
        std::fs::remove_file(&new).unwrap();
        let p = place("new");
        let file = p.staged(En, b"ours").unwrap();
        let comes = || std::fs::write(&new, "theirs").is_ok();
        assert!(p.publish(En, file, &comes).is_err());
        assert_eq!(std::fs::read(&new).unwrap(), b"theirs");

        // The user agreed to replace it as it was.
        std::fs::write(&old, "old").unwrap();
        let p = place("old.pdf");
        let file = p.staged(En, b"ours").unwrap();
        std::fs::write(&old, "theirs").unwrap();
        assert!(p.publish(En, file, &|| true).is_err());
        let p = place("old.pdf");
        let file = p.staged(En, b"ours").unwrap();
        // A program that syncs files can keep the date, and the size may be the same.
        let when = std::fs::metadata(&old).unwrap().modified().unwrap();
        std::fs::write(&old, "THEIRS").unwrap();
        std::fs::File::options().write(true).open(&old).unwrap().set_modified(when).unwrap();
        assert!(p.publish(En, file, &|| true).is_err());
        assert_eq!(std::fs::read(&old).unwrap(), b"THEIRS");
        std::fs::write(&old, "theirs").unwrap();
        let p = place("old.pdf");
        let file = p.staged(En, b"no").unwrap();
        assert!(p.publish(En, file, &|| false).is_err());
        assert_eq!(std::fs::read(&old).unwrap(), b"theirs");
        let p = place("old.pdf");
        let file = p.staged(En, b"ours").unwrap();
        p.publish(En, file, &|| true).unwrap();
        assert_eq!(std::fs::read(&old).unwrap(), b"ours");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "nothing is left");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder that leads to another. Nothing where the system does not let this user make one.
    fn link(to: &Path, link: &Path) -> Option<()> {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, link).ok()?;
        #[cfg(windows)]
        std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([link, to])
            .output()
            .ok()
            .filter(|o| o.status.success())?;
        Some(())
    }
    fn unlink(link: &Path) {
        if cfg!(windows) { std::fs::remove_dir(link) } else { std::fs::remove_file(link) }.unwrap();
    }

    #[test]
    fn a_folder_that_leads_elsewhere_meanwhile_is_not_written_to() {
        let dir = folder("folder-link");
        let (a, b, alias) = (dir.join("a"), dir.join("b"), dir.join("alias"));
        let when = std::time::SystemTime::now();
        for folder in [&a, &b] {
            std::fs::create_dir(folder).unwrap();
            let file = std::fs::File::create(folder.join("in.xml")).unwrap();
            (&file).write_all(b"open").unwrap();
            file.set_modified(when).unwrap();
        }
        let open = [a.join("in.xml")];
        for is_staged in [false, true] {
            if link(&b, &alias).is_none() {
                return;
            }
            let place = Place::of(En, &alias.join("in.xml"), ".xml", &open).unwrap();
            let before = is_staged.then(|| place.staged(En, b"ours").unwrap());
            unlink(&alias);
            link(&a, &alias).unwrap();
            let staged = before.map_or_else(|| place.staged(En, b"ours"), Ok);
            assert!(staged.is_err() || place.publish(En, staged.unwrap(), &|| true).is_err());
            for folder in [&a, &b] {
                assert_eq!(std::fs::read(folder.join("in.xml")).unwrap(), b"open");
                assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1, "nothing is left");
            }
            unlink(&alias);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn copy_text_names_another_specification() {
        let en = "urn:cen.eu:en16931:2017";
        assert_eq!(
            facturx_copy_text(En, en, en, &[], false),
            "Its pages are drawn from the CII XML it carries. It has not been validated yet."
        );
        let peppol = "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0";
        assert!(facturx_copy_text(En,peppol, en, &[], false)
            .ends_with("The PDF names EN 16931 as its specification (BT-24). The invoice names urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0."));
        let xr = "urn:cen.eu:en16931:2017#compliant#urn:xeinkauf.de:kosit:xrechnung_3.0";
        let text = facturx_copy_text(En, xr, xr, &s(&["Note: a"]), true);
        assert!(
            text.contains(
                "That XML meets the XRechnung rules; the PDF has not been validated yet."
            )
        );
        assert!(text.contains("It has the ZUGFeRD profile XRECHNUNG, for Germany"));
        assert!(text.ends_with("These values of the UBL are not in the PDF:\n\n• Note: a"));
        assert!(facturx_copy_text(En,en, xr, &[], true).ends_with("The PDF names XRechnung 3.0 as its specification (BT-24). The invoice names urn:cen.eu:en16931:2017."));
        let ext = "urn:cen.eu:en16931:2017#conformant#urn:factur-x.eu:1p0:extended";
        assert!(
            facturx_copy_text(En, en, ext, &[], false).contains("The PDF names Factur-X EXTENDED")
        );
    }

    #[test]
    fn default_names_follow_the_java_app() {
        assert_eq!(
            pdf_copy_name("invoice.ubl.xml", false),
            "invoice.ubl-facturx.pdf"
        );
        assert_eq!(pdf_copy_name("invoice", true), "invoice-xrechnung.pdf");
        assert_eq!(anonymized_name("a.pdf", true), "a-anonymized.pdf");
        assert_eq!(anonymized_name("a.b.xml", false), "a.b-anonymized.xml");
        assert_eq!(anonymized_name(".hidden", false), ".hidden-anonymized.xml");
    }

    #[test]
    fn new_file_target_adds_the_extension_and_spares_open_files() {
        let dir = std::env::temp_dir().join(format!("fakt-actions-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("taken.pdf"), b"x").unwrap();
        assert_eq!(
            new_file_target(En, &dir.join("new"), ".pdf", &[]).unwrap(),
            dir.join("new.pdf")
        );
        assert!(
            new_file_target(En, &dir.join("taken"), ".pdf", &[])
                .unwrap_err()
                .to_string()
                .contains("taken.pdf exists already")
        );
        assert!(
            new_file_target(En, &dir.join("taken.pdf"), ".pdf", &[dir.join("taken.pdf")])
                .unwrap_err()
                .to_string()
                .contains("open in Fakt-utils")
        );
        let written = write_generated_file(b"abc", &dir.join("taken.pdf")).unwrap();
        assert_eq!(std::fs::read(written).unwrap(), b"abc");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn cdar_excludes_conversion_and_visualization() {
        let xml = b"<CrossDomainAcknowledgementAndResponse/>";
        let state = conversion_reasons(En, xml, false, false);
        assert!(state.cdar && state.visualize.is_some());
        assert_eq!(state.ubl_to_cii, state.to_facturx);
        assert_eq!(
            state.to_xrechnung.as_deref(),
            Some("not available for a CDAR message")
        );
        assert_eq!(state.syntax, None);
    }
    #[test]
    fn conversion_reasons_follow_the_selected_syntax() {
        let cii = br#"<rsm:CrossIndustryInvoice xmlns:rsm="urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100"/>"#;
        let r = conversion_reasons(En, cii, false, true);
        assert_eq!(r.syntax, Some(Syntax::Cii));
        assert_eq!(
            r.ubl_to_cii.as_deref().unwrap(),
            "the open XML is CII; available when it is UBL"
        );
        assert!(r.cii_to_ubl.is_none());
        assert_eq!(
            r.to_facturx.as_deref().unwrap(),
            "this invoice is a hybrid PDF already"
        );
        let r = conversion_reasons(En, cii, true, true);
        assert!(r.to_facturx.is_none());
        assert_eq!(
            r.ubl_to_cii.as_deref().unwrap(),
            "this output is CII; available when it is UBL"
        );
        let r = conversion_reasons(En, b"<x/>", false, false);
        assert_eq!(
            r.to_facturx.as_deref().unwrap(),
            "available when the XML is CII or UBL"
        );
        assert_eq!(
            r.anonymize.as_deref().unwrap(),
            "Available for a CII or UBL invoice"
        );
    }

    fn test_ubl(
        country: fakt_core::test_invoice::Country,
        format: fakt_core::test_invoice::Format,
    ) -> Vec<u8> {
        use fakt_core::test_invoice::*;
        let date = fakt_core::date::Date::new(2026, 12, 8);
        TestInvoice::new(
            country,
            format,
            processes(country, format, false)[0],
            false,
            "TEST-1",
            date,
            "TEST-0",
            date,
            country.sample_lines(),
            vec![],
        )
        .unwrap()
        .to_ubl()
    }

    fn folder(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("fakt-views-actions-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn converts_ubl_to_a_facturx_pdf_and_back_to_ubl_through_cii() {
        use fakt_core::test_invoice::{Country, Format};
        let dir = folder("convert");
        let ubl = test_ubl(Country::France, Format::FacturxEn16931);
        let source = dir.join("invoice.xml");
        std::fs::write(&source, &ubl).unwrap();

        let copy = convert_to_pdf(En, &ubl, &dir.join("invoice-facturx.pdf"), false, &[]).unwrap();
        assert_eq!(copy.path.file_name().unwrap(), "invoice-facturx.pdf");
        assert!(copy.text.starts_with(
            "Its pages are drawn from the CII XML it carries. It has not been validated yet."
        ));
        let pdf = dir.join("invoice-facturx.pdf");
        let carried = fakt_core::pdf::extract_primary_xml(&pdf).unwrap();
        assert_eq!(syntax_of(&carried), Some(Syntax::Cii));
        // Only the PDF is left in the folder: no staged file stays behind.
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        assert_eq!(names, ["invoice-facturx.pdf", "invoice.xml"]);

        let cii = convert_syntax(En, &ubl, &source, Syntax::Cii).unwrap();
        assert_eq!(cii.title, "Converted CII");
        assert_eq!(cii.suggested_path, dir.join("invoice.cii.xml"));
        let back = convert_syntax(En, cii.xml.as_bytes(), &source, Syntax::Ubl).unwrap();
        assert_eq!(back.suggested_path, dir.join("invoice.ubl.xml"));
        assert_eq!(syntax_of(back.xml.as_bytes()), Some(Syntax::Ubl));
        assert_eq!(
            back.announce,
            "Converted CII to UBL. Review or save the result from the Converted UBL tab."
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn makes_a_zugferd_xrechnung_pdf() {
        use fakt_core::test_invoice::{Country, Format};
        let dir = folder("xrechnung");
        let ubl = test_ubl(Country::Germany, Format::XrechnungUbl);
        let copy = convert_to_pdf(En, &ubl, &dir.join("x-xrechnung.pdf"), true, &[]).unwrap();
        assert_eq!(copy.title, "Convert to ZUGFeRD XRECHNUNG PDF");
        assert!(
            copy.text
                .contains("It has the ZUGFeRD profile XRECHNUNG, for Germany")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn anonymized_copies_as_xml_and_as_facturx_pdf() {
        use fakt_core::test_invoice::{Country, Format};
        let dir = folder("anonymize");
        let ubl = test_ubl(Country::France, Format::FacturxEn16931);
        let xml = anonymized_copy(En, &ubl, &dir.join("a-anonymized.xml"), false, &[]).unwrap();
        assert_eq!(
            xml.announce,
            "Saved an anonymized copy as a-anonymized.xml."
        );
        assert_ne!(std::fs::read(dir.join("a-anonymized.xml")).unwrap(), ubl);
        assert!(xml.check.is_none(), "{xml:?}");
        assert_eq!(
            anonymized_copy(En, &ubl, &dir.join("b.pdf"), true, &[])
                .unwrap_err()
                .to_string(),
            "A Factur-X PDF carries CII XML; save the anonymized copy of a UBL invoice as .xml."
        );
        let cii = fakt_core::convert::convert_ubl_to_cii_content(Path::new("a.xml"), &ubl)
            .unwrap()
            .xml;
        let pdf = anonymized_copy(En, &cii, &dir.join("a-anonymized.pdf"), true, &[]).unwrap();
        assert_eq!(
            pdf.announce,
            "Saved an anonymized copy as a-anonymized.pdf (Factur-X PDF drawn from the anonymized XML)."
        );
        assert_eq!(
            syntax_of(&fakt_core::pdf::extract_primary_xml(&dir.join("a-anonymized.pdf")).unwrap()),
            Some(Syntax::Cii)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What could not be made anonymous is told in every language, and never by its value.
    #[test]
    fn a_copy_says_what_to_check_by_hand() {
        let dir = folder("anonymize-check");
        let name = "Ateliers Dupont SARL";
        let cii = include_str!("../../fakt-core/tests/data/anonymize-cii.xml").replace("Consulting service", &format!("Service for {name}"));
        for lang in Language::ALL {
            for (file, pdf) in [("copy.xml", false), ("copy.pdf", true)] {
                let copy = anonymized_copy(lang, cii.as_bytes(), &dir.join(format!("{}-{file}", lang.code())), pdf, &[]).unwrap();
                let check = copy.check.expect("the name is in the item's name");
                assert!(!check.text.contains(name) && check.text.contains("ram:SpecifiedTradeProduct \u{203a} ram:Name"), "{}", check.text);
                assert_eq!(check.text.contains(lang.text("anonymize.check.pdf")), pdf);
                assert!(check.places.is_empty(), "all of it is in the text");
            }
        }
        let many: Vec<_> = (1..=1500).map(|line| fakt_core::anonymize::Place { line, element: "x:Y".into() }).collect();
        let check = CopyCheck::new(En, "a.xml", &Review { kept: many, extensions: vec![] }, false).unwrap();
        assert_eq!(check.text.lines().skip(3).collect::<Vec<_>>(), ["• Line 1: x:Y", "• Line 2: x:Y", "• Line 3: x:Y", "• and 1,497 more"]);
        assert_eq!(check.places.lines().count(), 1002);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn refuses_hard_links_to_open_invoices() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("original.xml");
        let link = dir.path().join("alias.xml");
        std::fs::write(&source, "x").unwrap();
        std::fs::hard_link(&source, &link).unwrap();
        assert!(new_file_target(En, &link, ".xml", &[source]).is_err());
    }
}
