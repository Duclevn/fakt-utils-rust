//! What the program itself says in the window about what happened. The texts are in `fakt-views`' tables, and
//! those that never change in the `.slint` files.

use crate::Weight;
use crate::app::rules_name;
use crate::files::After;
use fakt_app::why::Why;
use fakt_app::{Document, NotSaved, Task};
use fakt_core::validate::ValidationProfile;
use fakt_views::Language;
use fakt_views::actions::Syntax;
use std::path::Path;

pub fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned()
}

/// "2 errors, 1 warning"; nothing when there are none.
fn counts(lang: Language, errors: usize, warnings: usize) -> String {
    let of = |key: &str, n: usize| (n > 0).then(|| lang.count(key, n));
    [of("count.errors", errors), of("count.warnings", warnings)].into_iter().flatten().collect::<Vec<_>>().join(", ")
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
    /// Enter cancels, because yes may write over what another program wrote.
    pub careful: bool,
    /// What only some want to read.
    pub details: String,
    pub weight: Weight,
}

pub fn told(title: String, message: String) -> Ask {
    Ask { title, message, yes: "OK".into(), ..Ask::default() }
}

/// What the button that validates does, and by which rules.
pub fn validate_tip(lang: Language, d: &Document) -> String {
    let rules = d.rules();
    let what = match (rules.profile, rules.version.as_str()) {
        (ValidationProfile::Default, "") => lang.format("validation.version", &[lang.text("latest.version")]),
        (ValidationProfile::Default, version) => lang.format("validation.version", &[&lang.format("version.number", &[version])]),
        (profile, version) => {
            let release = if version.is_empty() { String::new() } else { lang.format("release.number", &[version]) };
            lang.format("validate.the.current.xml.with.the.format", &[rules_name(profile)]) + &release
        }
    };
    let more = lang.text(if d.facts().is_cdar() { "a.cdar.message.is.validated.only.by" } else { "choosing.a.rule.set.from.the.arrow" });
    format!("{what} ({}). {more}", lang.format("or.shortcuts", &["F5", &lang.keys("Ctrl+Enter")]))
}

/// One question for all that would be lost. `replaced`: the file that Save writes over first, without asking again.
pub fn save_first(lang: Language, after: &After, names: &[String], replaced: Option<&str>) -> Ask {
    let title = match after {
        After::CloseOne(_) => "close.this.generated.xml.without.saving",
        After::Close => "closing.the.invoice",
        After::Open(_) | After::Show(_) => "opening.another.invoice",
        After::Quit => "closing.format",
    };
    let mut message = match (after, names) {
        (After::CloseOne(_), _) if replaced.is_none() => lang.text("choose.save.to.select.an.output.file").into(),
        (_, [name]) => lang.format("unsaved.single", &[name]),
        _ => lang.format("unsaved.several", &[&names.join(", ")]),
    };
    if let Some(name) = replaced {
        message += &format!(" {}", lang.format("app.saving.replaces", &[name]));
    }
    Ask {
        title: lang.format(title, &["Fakt-utils"]),
        message,
        yes: lang.text("save").into(),
        no: lang.text("discard").into(),
        cancel: lang.text("cancel").into(),
        risky: true,
        weight: Weight::Warning,
        ..Ask::default()
    }
}

/// How the validation the user asked for ended. Of a failed one only that: findings from before are not its own.
/// With several tabs it says which one it is about.
pub fn outcome(lang: Language, d: &Document) -> Option<String> {
    let outcome = match d.failure() {
        Some(why) => lang.format("validation.failure", &[&in_short(lang, why).0]),
        None => {
            let f = d.findings()?;
            let name = if d.rules().profile == ValidationProfile::FranceCtc { "France CTC" } else { "Auto" };
            let counts = format!("{}, {}", lang.count("count.errors", f.errors), lang.count("count.warnings", f.warnings));
            lang.format("validation.finished.format", &[name, &counts])
        }
    };
    Some(if d.made().is_some() { lang.format("label.value", &[&d.title(), &outcome]) } else { outcome })
}

/// The user leaves although something is still under way.
pub fn busy(lang: Language) -> Ask {
    Ask {
        title: lang.text("operation.in.progress").into(),
        message: format!("{} {}", lang.text("an.operation.is.still.in.progress"), lang.text("exiting.cancels.the.operation.any.unsaved.changes")),
        no: lang.text("exit.and.cancel").into(),
        cancel: lang.text("keep.working").into(),
        risky: true,
        weight: Weight::Warning,
        ..Ask::default()
    }
}

pub fn replace(lang: Language, name: &str, touched: bool, pdf: bool) -> Ask {
    let what = lang.format(if pdf { "app.saving.into.pdf" } else { "app.saving.replaces" }, &[name]);
    let mut message = format!("{what} {}", lang.text("app.no.backup"));
    if touched {
        message = format!("{message}\n\n{}", lang.text("app.touched.by.another"));
    }
    Ask {
        title: lang.text("replace.the.original.invoice").into(),
        message,
        careful: touched,
        yes: lang.text("save.changes").into(),
        no: lang.text("app.save.as").into(),
        cancel: lang.text("cancel").into(),
        ..Ask::default()
    }
}

pub fn invalid(lang: Language, errors: usize, warnings: usize, pdf: bool) -> Ask {
    let what = lang.text(if pdf { "saving.anyway.allows.xml.schema.profile.or" } else { "saving.anyway.writes.the.edited.standalone.xml" });
    Ask {
        title: lang.text("save.invalid.invoice").into(),
        message: format!("{}\n\n{what}", lang.format("validation.found.format", &[&counts(lang, errors, warnings)])),
        yes: lang.text("review.findings").into(),
        no: lang.text("save.anyway").into(),
        cancel: lang.text("cancel").into(),
        risky: true,
        weight: Weight::Warning,
        ..Ask::default()
    }
}

pub fn signed(lang: Language) -> Ask {
    Ask {
        title: lang.text("app.signed.title").into(),
        message: lang.text("app.signed.text").into(),
        no: lang.text("app.save.unsigned").into(),
        cancel: lang.text("cancel").into(),
        risky: true,
        weight: Weight::Warning,
        ..Ask::default()
    }
}

pub fn repair(lang: Language) -> Ask {
    Ask {
        title: lang.text("rebuild.the.hybrid.pdf.container").into(),
        message: lang.text("app.repair.text").into(),
        yes: lang.text("app.create.repaired").into(),
        cancel: lang.text("cancel").into(),
        ..Ask::default()
    }
}

/// Every value that was lost, where the message names only the first ones.
pub fn all(lost: &[String]) -> String {
    if lost.len() > fakt_views::actions::LISTED_LOSSES { lost.join("\n") } else { String::new() }
}

/// Something did not work: why in short, what to do now, and the whole of it for who wants to read it.
fn failure(lang: Language, title: String, next: &str, why: &Why) -> Ask {
    let (short, details) = in_short(lang, why);
    let message = [&*short, lang.text(next)].into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join("\n\n");
    Ask { details, weight: Weight::Error, ..told(title, message) }
}

/// The first line of why something did not work, and the whole of it when there is more.
pub fn in_short(lang: Language, why: &Why) -> (String, String) {
    const MOST: usize = 200;
    let (short, all) = (why.short(lang), why.say(lang));
    let first = short.trim().lines().next().unwrap_or_default();
    let mut short: String = first.chars().take(MOST).collect();
    if short.len() < first.len() {
        short = short.trim_end().to_string() + "…";
    }
    let details = if short == all.trim() { String::new() } else { all };
    (short, details)
}

pub fn failed(lang: Language, why: String) -> Ask {
    let next = lang.text("try.again.if.it.keeps.failing.keep").into();
    Ask { details: why, weight: Weight::Error, ..told(lang.text("fakt.utils.ran.into.an.internal.error").into(), next) }
}
pub fn not_opened(lang: Language, path: &Path, why: &Why) -> Ask {
    failure(lang, lang.format("app.not.opened", &[&name_of(path)]), "check.that.the.file.is.a.readable", why)
}
pub fn not_saved(lang: Language, why: NotSaved) -> Ask {
    failure(lang, lang.text("app.invoice.not.saved").into(), "check.that.the.target.folder.is.writable", &why_not_saved(why))
}
pub fn file_not_saved(lang: Language, path: &Path, why: NotSaved) -> Ask {
    failure(lang, lang.format("app.not.saved", &[&name_of(path)]), "check.that.the.target.folder.is.writable", &why_not_saved(why))
}
fn why_not_saved(why: NotSaved) -> Why {
    match why {
        NotSaved::Signed => Why::said("app.signed.short", &[]),
        NotSaved::Touched => Why::said("app.touched.just.now", &[]),
        NotSaved::Other(why) => why,
    }
}
/// What the app was to make came to nothing.
pub fn not_made(lang: Language, task: &Task, why: &Why) -> Ask {
    let of = |key: &str| lang.format("operation.failed", &[lang.text(key)]);
    let title = match task {
        Task::Converting(Syntax::Cii) => lang.text("ubl.to.cii.failed").into(),
        Task::Converting(Syntax::Ubl) => lang.text("cii.to.ubl.failed").into(),
        Task::ConvertingToPdf(true) => of("convert.to.zugferd.xrechnung.pdf"),
        Task::ConvertingToPdf(false) => of("convert.to.factur.x.zugferd.pdf"),
        Task::Formatting => lang.text("pretty.print.failed").into(),
        Task::Anonymizing => lang.text("save.anonymized.copy.failed").into(),
        Task::CreatingTestInvoice => lang.text("new.test.invoice.failed").into(),
        Task::CheckingForUpdates => lang.text("check.for.updates.failed").into(),
        Task::Opening(_) => lang.text("open.failed").into(),
        Task::CheckingSave | Task::Saving(_) => lang.text("save.failed").into(),
    };
    failure(lang, title, "review.the.technical.details.if.you.need", why)
}

pub fn saved(lang: Language, path: &Path, found: Option<(usize, usize)>) -> String {
    let path = path.display().to_string();
    match found {
        Some((0, 0)) => lang.format("saved.format", &[&path, lang.text("no.errors.or.warnings").trim_end_matches('.')]),
        Some((errors, warnings)) => lang.format("saved.format", &[&path, &counts(lang, errors, warnings)]),
        None => lang.format("saved.file", &[&path]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_app::{Arrived, News, Session};
    use fakt_editor::{Command, Measure};
    use std::sync::mpsc::{Receiver, channel};

    struct Plain;
    impl Measure for Plain {
        fn width(&self, shown: &str) -> f32 {
            shown.len() as f32
        }
    }

    fn validated(session: &mut Session, arriving: &Receiver<Arrived>) -> String {
        session.validate();
        while !matches!(session.accept(arriving.recv().unwrap()), News::Validated(_)) {}
        outcome(Language::En, session.document().unwrap()).unwrap()
    }

    /// With what was found before a failure it would announce no errors in a text that cannot even be saved.
    #[test]
    fn a_failed_validation_is_not_told_as_finished() {
        let folder = std::env::temp_dir().join(format!("fakt-utils-words-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("ascii.xml");
        std::fs::write(&file, include_str!("../../fakt-core/tests/data/minimal-cii.xml").replacen("UTF-8", "US-ASCII", 1)).unwrap();
        let (send, arriving) = channel();
        let mut session = Session::new(move |a| drop(send.send(a)));
        assert!(session.open(&file));
        let News::Opened(document) = session.accept(arriving.recv().unwrap()) else { panic!("not opened") };
        std::fs::remove_dir_all(&folder).unwrap();
        session.show(*document);
        let told = validated(&mut session, &arriving);
        assert!(told.starts_with("Auto validation finished: "), "{told}");

        let view = &mut session.document_mut().unwrap().view;
        let at = view.buffer.text().find("</ram:ID>").unwrap();
        view.buffer.set_caret(at, false);
        view.apply(&Command::Type("é".into()), &Plain);
        session.text_changed();
        let told = validated(&mut session, &arriving);
        assert!(told.starts_with("Validation could not run: Line ") && told.contains("US-ASCII"), "{told}");

        let tip = validate_tip(Language::En, session.document().unwrap());
        assert!(
            tip.starts_with("Validate the current XML with the latest version of the rules for its detected syntax and profile (F5 or ")
                && tip.contains("+Enter). Choosing "),
            "{tip}"
        );

        // What Save does to a converted invoice that was saved before is said by the name of its file, whatever
        // makes the user leave it.
        let one = ["first.xml".to_string()];
        let two = [one[0].clone(), "second.xml".to_string()];
        let close = After::CloseOne(session.document().unwrap().id());
        for after in [&close, &After::Close, &After::Open(None), &After::Quit] {
            for names in [&one[..], &two] {
                let message = |replaced| save_first(Language::En, after, names, replaced).message;
                assert!(message(Some("first.xml")).contains("first.xml") && message(Some("first.xml")).ends_with(" Saving replaces first.xml."));
                assert!(!message(None).contains("replaces"));
            }
        }
        assert!(save_first(Language::En, &close, &one, None).message.starts_with("Choose Save to select an output file"));
    }

    /// A key without a text would show "?".
    #[test]
    fn every_text_the_window_asks_for_exists() {
        let known = |key: &str| Language::ALL.iter().all(|lang| lang.find(key).is_some_and(|text| !text.is_empty()));
        let is_key = |text: &str| {
            text.split('.').count() > 2 && text.split('.').all(|word| !word.is_empty() && word.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()))
        };
        let mut seen = 0;
        for file in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src")).unwrap() {
            // `src/bin` has no window.
            let file = file.unwrap().path();
            if file.is_dir() {
                continue;
            }
            let source = std::fs::read_to_string(file).unwrap().replace("\r\n", "\n");
            let source = source.split("#[cfg(test)]\nmod tests").next().unwrap();
            let asked =
                [".text(\"", ".format(\"", ".count(\""].into_iter().flat_map(|call| source.split(call).skip(1)).map(|rest| rest.split('"').next().unwrap());
            for key in asked.chain(source.split('"').filter(|text| is_key(text))) {
                assert!(known(key) || known(&format!("{key}.many")), "{key}");
                seen += 1;
            }
        }
        assert!(seen > 200, "{seen}");
    }
}
