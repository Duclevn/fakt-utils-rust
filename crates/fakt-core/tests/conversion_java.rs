//! The conversions of altered invoices against what Java made of them: tools/rule-parity/Conversions.java writes the
//! last column of data/conversions.tsv. tools/rule-parity/mutations.mjs --convert compares many more.

use fakt_core::convert::{convert_cii_to_ubl_content, convert_ubl_to_cii_content};
use std::collections::HashMap;
use std::path::Path;

const DATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/");

/// Each edit is `old=>new`, where `a…b` stands for all from an `a` to the next `b`.
fn edit(xml: &str, edits: &str) -> String {
    let mut xml = xml.to_string();
    for edit in edits.split(" ;; ").filter(|e| !e.is_empty()) {
        let edit = edit.replace("\\n", "\n");
        let (old, new) = edit.split_once("=>").unwrap();
        let (from, to) = old.split_once('…').unwrap_or((old, ""));
        let start = xml.find(from).unwrap();
        let end = start + xml[start..].find(to).unwrap() + to.len();
        xml.replace_range(start..end.max(start + from.len()), new);
    }
    xml
}

fn convert(xml: &str) -> fakt_core::Result<String> {
    let made = if xml.contains("CrossIndustryInvoice") {
        convert_cii_to_ubl_content(Path::new("invoice.xml"), xml.as_bytes())?.xml
    } else {
        convert_ubl_to_cii_content(Path::new("invoice.xml"), xml.as_bytes())?.xml
    };
    Ok(String::from_utf8(made).unwrap().replace('\r', ""))
}

#[test]
fn converts_and_refuses_as_java_does() {
    let ubl = std::fs::read_to_string(format!("{DATA}complete-ubl-invoice.xml")).unwrap().replace('\r', "");
    let mut bases = HashMap::from([("cii", convert(&ubl).unwrap()), ("ubl", ubl)]);
    let table = std::fs::read_to_string(format!("{DATA}conversions.tsv")).unwrap();
    let mut differences = Vec::new();
    for line in table.lines() {
        let [base, edits, expected] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("{line}") };
        let source = edit(&bases[base], edits);
        if let Some(name) = expected.strip_prefix("base ") {
            bases.insert(name, source);
            continue;
        }
        let answer = match convert(&source) {
            Ok(made) => {
                let known = convert(&bases[base]).unwrap();
                let known: Vec<&str> = known.lines().collect();
                let added: Vec<&str> = made.lines().filter(|l| !known.contains(l)).map(str::trim).collect();
                format!("converted: {}", added.join(" "))
            }
            Err(e) => format!("refused: {}", e.code().map_or("UNSPECIFIED", |c| c.name())),
        };
        // An empty date makes JAXB leave out the rest of the group it is in: the delivery with its address, the end of
        // the period. Rust leaves out only the date.
        let java_loses_the_group = matches!(edits, "20260107=>" | "20260105=>");
        if answer != if java_loses_the_group { "converted: " } else { expected } {
            differences.push(format!("{base} {edits}\n  Java {expected}\n  Rust {answer}"));
        }
    }
    assert!(table.lines().count() > 50 && differences.is_empty(), "{}", differences.join("\n"));
}
