//! veraPDF's findings in 322 PDFs, with their places and messages, as `tools/PdfA.java` prints them.
//!
//! The order is not compared: within one object Java's depends on identity hash codes.

#[path = "../examples/unpack.rs"]
mod unpack;

use std::collections::HashMap;
use std::fmt::Write;

fn compare(expected: &str, flavour: Option<&str>) {
    let mut java: HashMap<&str, Vec<&str>> = HashMap::new();
    for line in expected.lines() {
        let (name, rest) = line.split_once('\t').unwrap();
        let findings = java.entry(name).or_default();
        // The first line of a file has the number of findings.
        if rest.contains('\t') {
            findings.push(rest);
        }
    }
    let mut wrong = String::new();
    for (name, pdf) in unpack::cases() {
        let found = flavour.map_or_else(|| verapdf::validate(&pdf), |f| verapdf::validate_as(&pdf, f));
        let mut found: Vec<String> = found.into_iter().map(|f| format!("{}\t{}\t{}", f.code, f.location.unwrap_or_default(), f.message)).collect();
        let mut java = java.remove(name.as_str()).unwrap();
        found.sort();
        java.sort();
        if found != java {
            let only = |a: &[String], b: &[&str]| a.iter().find(|f| !b.contains(&f.as_str())).cloned();
            writeln!(wrong, "{name}: {} findings, Java {}; only here: {:?}", found.len(), java.len(), only(&found, &java)).unwrap();
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
    assert!(java.is_empty());
}

#[test]
fn finds_what_java_finds() {
    compare(include_str!("cases.tsv"), None);
}

#[test]
fn finds_what_java_finds_as_level_a() {
    compare(include_str!("cases-3a.tsv"), Some("3a"));
}
