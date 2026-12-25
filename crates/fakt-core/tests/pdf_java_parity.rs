//! What the whole validation of a PDF says (the invoice, the BR-HYBRID rules and PDF/A), before and after
//! the rules of 2027 apply, as `tools/rule-parity/Verdicts.java` writes it for Java.

#[path = "../../../port-java-to-rust/verapdf/examples/unpack.rs"]
mod unpack;

use fakt_core::{Severity, ValidationProfile, pdf::validate_pdf, registry::REFERENCE_DATE_ENV};
use std::fmt::Write;

fn verdict(file: &std::path::Path) -> String {
    let report = validate_pdf(file, ValidationProfile::Default, "", None, None);
    let shown = report.issues().iter().filter(|i| i.severity != Severity::Info);
    let folder = format!("{}{}", file.parent().unwrap().display(), std::path::MAIN_SEPARATOR);
    let mut issues: Vec<String> = shown.map(|i| format!("{} {} {}", i.severity, i.code, i.location.replace(&folder, "FOLDER/"))).collect();
    issues.sort();
    format!("{}\t{}", if report.has_blocking_errors() { "invalid" } else { "valid" }, issues.join(" \u{2016} "))
}

// One test for both days: the day is a setting of the process.
#[test]
fn says_what_java_says() {
    let folder = tempfile::tempdir().unwrap();
    let cases = unpack::cases();
    for (name, pdf) in &cases {
        std::fs::write(folder.path().join(name), pdf).unwrap();
    }
    let mut wrong = String::new();
    for (day, java) in [
        ("2026-12-25", include_str!("data/pdf-verdicts-2026-12-25.tsv")),
        ("2027-01-04", include_str!("data/pdf-verdicts-2027-01-04.tsv")),
    ] {
        // Nothing else runs in this process.
        unsafe { std::env::set_var(REFERENCE_DATE_ENV, day) };
        assert_eq!(java.lines().count(), cases.len());
        for line in java.lines() {
            let (name, java) = line.split_once('\t').unwrap();
            let here = verdict(&folder.path().join(name));
            if here != java {
                writeln!(wrong, "{day} {name}\n  here {here}\n  Java {java}").unwrap();
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
