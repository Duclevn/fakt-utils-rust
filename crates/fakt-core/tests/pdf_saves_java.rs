//! Which PDFs take an edited invoice, as `tools/rule-parity/Saves.java` writes it for Java. That Java then finds
//! what Rust saved valid is for a comparison by hand: `examples/saves.rs`, then `Verdicts.java` on its folder.

#[path = "../../../port-java-to-rust/verapdf/examples/unpack.rs"]
mod unpack;

use fakt_core::pdf_save::{SaveOptions, overwrite_pdf};
use fakt_core::{ValidationProfile, pdf::validate_pdf};
use std::fmt::Write;

#[test]
fn saves_what_java_saves() {
    // The answers are from before the rules of 2027. Nothing else runs in this process.
    unsafe { std::env::set_var(fakt_core::registry::REFERENCE_DATE_ENV, "2026-12-25") };
    let edited = include_str!("../../../tools/feature-parity/base.xml").replace("INV-2026-0042", "EDIT-542");
    let folder = tempfile::tempdir().unwrap();
    let mut wrong = String::new();
    let java: std::collections::HashMap<&str, &str> = include_str!("data/pdf-saves.tsv").lines().map(|l| l.split_once('\t').unwrap()).collect();
    let mut count = 0;
    for (name, pdf) in unpack::cases() {
        let Some(java) = java.get(name.as_str()) else { continue };
        count += 1;
        let file = folder.path().join(&name);
        std::fs::write(&file, &pdf).unwrap();
        let here = match overwrite_pdf(&file, edited.as_bytes(), SaveOptions::STRICT) {
            Ok(_) if validate_pdf(&file, ValidationProfile::Default, "", None, None).has_blocking_errors() => "saved invalid".to_string(),
            Ok(_) => "saved".to_string(),
            Err(e) => {
                assert_eq!(std::fs::read(&file).unwrap(), pdf, "{name} is refused and yet changed");
                format!("refused\t{}", e.code().map_or("UNSPECIFIED", |c| c.name()))
            }
        };
        if here != *java {
            writeln!(wrong, "{name}: here {here}, Java {java}").unwrap();
        }
    }
    assert_eq!(count, java.len());
    assert!(wrong.is_empty(), "{wrong}");
}
