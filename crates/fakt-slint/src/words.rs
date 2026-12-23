//! What the program itself says in the window. Texts that never change are in the `.slint` files; these
//! depend on what happened. They are together so that they can be translated together.

use crate::files::After;
use fakt_app::{NotSaved, Task};
use fakt_views::Language;
use fakt_views::actions::Syntax;
use slint::{SharedString, format};
use std::path::Path;

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// "2 errors, 1 warning"
pub fn counts(errors: usize, warnings: usize) -> String {
    let some = |n: usize, one: &str, many: &str| match n {
        0 => None,
        1 => Some(std::format!("1 {one}")),
        n => Some(std::format!("{n} {many}")),
    };
    let parts: Vec<String> = [some(errors, "error", "errors"), some(warnings, "warning", "warnings")].into_iter().flatten().collect();
    if parts.is_empty() { "No errors or warnings".into() } else { parts.join(", ") }
}

/// A question or a message, with its buttons. A button without words is not there.
#[derive(Default)]
pub struct Ask {
    pub title: String,
    pub message: String,
    pub yes: String,
    pub no: String,
    pub cancel: String,
    /// "No" can do harm.
    pub risky: bool,
    /// What only some want to read.
    pub details: String,
}

pub fn told(title: String, message: String) -> Ask {
    Ask { title, message, yes: "OK".into(), ..Ask::default() }
}

/// One question for all that would be lost.
pub fn save_first(lang: Language, after: &After, names: &[String]) -> Ask {
    let title = match after {
        After::CloseOne(_) => "close.this.generated.xml.without.saving",
        After::Close => "closing.the.invoice",
        After::Open(_) | After::Show(_) => "opening.another.invoice",
        After::Quit => "closing.format",
    };
    let message = match (after, names) {
        (After::CloseOne(_), _) => lang.text("choose.save.to.select.an.output.file").into(),
        (_, [name]) => lang.format("unsaved.single", &[name]),
        _ => lang.format("unsaved.several", &[&names.join(", ")]),
    };
    Ask {
        title: lang.format(title, &["Fakt-utils"]),
        message,
        yes: lang.text("save").into(),
        no: lang.text("discard").into(),
        cancel: lang.text("cancel").into(),
        risky: true,
        ..Ask::default()
    }
}

/// The user leaves although something is still under way.
pub fn busy(lang: Language) -> Ask {
    Ask {
        title: lang.text("operation.in.progress").into(),
        message: std::format!("{} {}", lang.text("an.operation.is.still.in.progress"), lang.text("exiting.cancels.the.operation.any.unsaved.changes")),
        no: lang.text("exit.and.cancel").into(),
        cancel: lang.text("keep.working").into(),
        risky: true,
        ..Ask::default()
    }
}

pub fn replace(name: &str, touched: bool, pdf: bool) -> Ask {
    let what = if pdf { std::format!("Saving puts the edited invoice into {name}.") } else { std::format!("Saving replaces {name}.") };
    let touched = if touched { "\n\nAnother program changed this file since Fakt-utils read it. Those changes would be lost." } else { "" };
    Ask {
        title: "Replace the original invoice?".into(),
        message: std::format!("{what} No backup is made. To keep the original, choose Save as.{touched}"),
        yes: "Save changes".into(),
        no: "Save as…".into(),
        cancel: "Cancel".into(),
        ..Ask::default()
    }
}

pub fn invalid(errors: usize, warnings: usize, pdf: bool) -> Ask {
    let what = if pdf {
        "Save anyway accepts these findings. The XML must still be readable, and the PDF must pass the checks of its Factur-X container."
    } else {
        "Save anyway writes the XML as it is, even when it is not well-formed. Such a file is good for tests only."
    };
    Ask {
        title: "Save an invalid invoice?".into(),
        message: std::format!("Validation found {}.\n\n{what}", counts(errors, warnings)),
        yes: "Review findings".into(),
        no: "Save anyway".into(),
        cancel: "Cancel".into(),
        risky: true,
        ..Ask::default()
    }
}

pub fn signed() -> Ask {
    Ask {
        title: "The PDF's signature cannot survive the change".into(),
        message: "The PDF is signed, and a signature is only good for the file as it was. You can save a separate copy without any signatures. It is meant for tests, and has to be signed again before real use. The signed invoice stays as it is.".into(),
        no: "Save unsigned test copy…".into(),
        cancel: "Cancel".into(),
        risky: true,
        ..Ask::default()
    }
}

pub fn repair() -> Ask {
    Ask {
        title: "Rebuild the hybrid PDF container?".into(),
        message: "The invoice in the PDF stays as it is. Its Factur-X metadata and attachment are built anew, the new PDF is validated, and it is written to a separate file. The original is not changed.".into(),
        yes: "Create repaired copy…".into(),
        cancel: "Cancel".into(),
        ..Ask::default()
    }
}

/// Every value that was lost, where the message names only the first ones.
pub fn all(lost: &[String]) -> String {
    if lost.len() > fakt_views::actions::LISTED_LOSSES { lost.join("\n") } else { String::new() }
}

/// Something did not work: why in short, what to do now, and the whole of it for who wants to read it.
fn failure(lang: Language, title: String, next: &str, why: &str) -> Ask {
    const MOST: usize = 200;
    let why = why.trim();
    let first = why.lines().next().unwrap_or_default();
    let mut short: String = first.chars().take(MOST).collect();
    if short.len() < first.len() {
        short = short.trim_end().to_string() + "…";
    }
    let details = if short == why { String::new() } else { why.into() };
    let message = [&*short, lang.text(next)].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
    Ask { details, ..told(title, message) }
}

pub fn failed(lang: Language, why: String) -> Ask {
    let next = lang.text("try.again.if.it.keeps.failing.keep").into();
    Ask { details: why, ..told(lang.text("fakt.utils.ran.into.an.internal.error").into(), next) }
}
pub fn not_opened(lang: Language, path: &Path, why: String) -> Ask {
    failure(lang, std::format!("{} was not opened", name_of(path)), "check.that.the.file.is.a.readable", &why)
}
pub fn not_saved(lang: Language, why: String) -> Ask {
    failure(lang, "The invoice was not saved".into(), "check.that.the.target.folder.is.writable", &why)
}
/// What the app was to make came to nothing.
pub fn not_made(lang: Language, task: &Task, why: String) -> Ask {
    let of = |key: &str| lang.format("operation.failed", &[lang.text(key)]);
    let title = match task {
        Task::Converting(Syntax::Cii) => lang.text("ubl.to.cii.failed").into(),
        Task::Converting(Syntax::Ubl) => lang.text("cii.to.ubl.failed").into(),
        Task::ConvertingToPdf(true) => of("convert.to.zugferd.xrechnung.pdf"),
        Task::ConvertingToPdf(false) => of("convert.to.factur.x.zugferd.pdf"),
        Task::Anonymizing => lang.text("save.anonymized.copy.failed").into(),
        Task::CreatingTestInvoice => lang.text("new.test.invoice.failed").into(),
        Task::CheckingForUpdates => lang.text("check.for.updates.failed").into(),
        Task::Opening(_) => lang.text("open.failed").into(),
        Task::CheckingSave | Task::Saving(_) => lang.text("save.failed").into(),
    };
    failure(lang, title, "review.the.technical.details.if.you.need", &why)
}
pub fn why_not_saved(why: NotSaved) -> String {
    match why {
        NotSaved::Signed => "The PDF is signed.".into(),
        NotSaved::Touched => "Another program changed the file just now. Nothing was written over it. Save again to decide what to do.".into(),
        NotSaved::Other(why) => why,
    }
}
pub fn file_not_saved(lang: Language, path: &Path, why: String) -> Ask {
    failure(lang, std::format!("{} was not saved", name_of(path)), "check.that.the.target.folder.is.writable", &why)
}

pub fn opening(path: &Path) -> SharedString {
    format!("Opening {}…", name_of(path))
}
pub fn saving(path: &Path) -> SharedString {
    format!("Saving {}…", name_of(path))
}
pub const CHECKING_SAVE: &str = "Checking the invoice before it is saved…";

pub fn opened(path: &Path) -> SharedString {
    format!("Opened {}.", path.display())
}
pub fn saved(path: &Path, counts: Option<String>) -> SharedString {
    match counts {
        Some(counts) => format!("Saved {}. {counts}.", path.display()),
        None => format!("Saved {}.", path.display()),
    }
}

pub const TOO_LONG: &str = "Not inserted: the XML would be larger than the 10 MB limit.";
pub const NOT_COPIED: &str = "The text could not be put on the clipboard. Another program may be using it; try again.";
pub const NOTHING_TO_SAVE: &str = "There are no changes to save.";
pub const CHANGED_MEANWHILE: &str = "Not saved: the text changed meanwhile. Save again.";
pub const OUT_OF_DATE: &str = "Out of date: the XML changed since validation.\n";

pub const OPENING_PDF: &str = "Opening the PDF…";
pub const PDF_NOT_SHOWN: &str = "The pages of this PDF cannot be shown here. The invoice in it can still be edited and validated.";
pub const PAGE_NOT_SHOWN: &str = "A page of the PDF could not be shown.";
pub const DRAWING: &str = "Drawing the invoice…";
pub fn not_drawn(why: &str) -> SharedString {
    format!("The invoice could not be drawn from its XML.\n\n{why}")
}
pub fn no_viewer(why: &str) -> SharedString {
    format!("No PDF viewer could be opened: {why}")
}
pub const IN_VIEWER: &str = "The PDF opens in your PDF viewer. Print it from there.";

pub const NO_MATCHES: &str = "No matches";
pub const ERROR: &str = "Error";
pub const WARNING: &str = "Warning";
pub const NOT_IN_TEXT: &str = "No place in the XML: the element is not in the text.";
pub const NO_ELEMENT: &str = "No place in the XML: the validator reported no element for this finding.";

#[cfg(test)]
mod tests {
    use super::Language;

    /// A key without a text would show "?".
    #[test]
    fn every_text_the_window_asks_for_exists() {
        let known = |key: &str| Language::ALL.iter().all(|lang| lang.find(key).is_some_and(|text| !text.is_empty()));
        let is_key = |text: &str| text.split('.').count() > 2 && text.split('.').all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()));
        let mut seen = 0;
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            let source = std::fs::read_to_string(file.unwrap().path()).unwrap();
            let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
            let asked = [".text(\"", ".format(\"", ".count(\""].into_iter().flat_map(|call| source.split(call).skip(1)).map(|rest| rest.split('"').next().unwrap());
            for key in asked.chain(source.split('"').filter(|text| is_key(text))) {
                assert!(known(key) || known(&format!("{key}.many")), "{key}");
                seen += 1;
            }
        }
        assert!(seen > 200, "{seen}");
    }
}
