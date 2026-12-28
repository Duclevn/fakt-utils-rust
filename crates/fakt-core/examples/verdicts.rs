//! What Rust says about every invoice of a folder, as tools/rule-parity/Verdicts.java says what Java does.
//!
//! cargo run --release -p fakt-core --example verdicts -- FOLDER OUTPUT.tsv [THREADS] [convert]
//!
//! PDFs in the folder are validated as the app does it. FAKT_UTILS_REFERENCE_DATE sets the day.

use fakt_core::{Severity, ValidationProfile, validate_xml};
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut files: Vec<_> =
        std::fs::read_dir(&args[1]).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "xml" || e == "pdf")).collect();
    files.sort();
    let next = AtomicUsize::new(0);
    let answer = if args.len() > 4 { converted } else { verdict };
    let threads = args.get(3).map_or(2, |n| n.parse().unwrap());
    let mut lines: Vec<(usize, String)> = std::thread::scope(|scope| {
        let work = || {
            let mut out = Vec::new();
            while let at = next.fetch_add(1, Ordering::Relaxed)
                && let Some(file) = files.get(at)
            {
                out.push((at, answer(file)));
            }
            out
        };
        let started: Vec<_> = (0..threads).map(|_| std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work).unwrap()).collect();
        started.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    lines.sort();
    std::fs::write(&args[2], lines.into_iter().map(|(_, line)| line + "\n").collect::<String>()).unwrap();
}

fn converted(file: &std::path::Path) -> String {
    let name = file.file_name().unwrap().to_string_lossy();
    let xml = std::fs::read(file).unwrap();
    let is_cii = String::from_utf8_lossy(&xml[..xml.len().min(5000)]).contains("CrossIndustryInvoice");
    let made = if is_cii {
        fakt_core::convert::convert_cii_to_ubl_content(file, &xml).map(|r| r.xml)
    } else {
        fakt_core::convert::convert_ubl_to_cii_content(file, &xml).map(|r| r.xml)
    };
    match made {
        Ok(xml) => format!(
            "{name}\tconverted\t{}",
            String::from_utf8(xml).unwrap().replace('\\', "\\\\").replace('\r', "\\r").replace('\n', "\\n").replace('\t', "\\t")
        ),
        Err(e) => format!(
            "{name}\trefused\t{}\t{}",
            e.code().map_or("UNSPECIFIED", |c| c.name()),
            e.to_string().split_ascii_whitespace().collect::<Vec<_>>().join(" ")
        ),
    }
}

fn verdict(file: &std::path::Path) -> String {
    let name = file.file_name().unwrap().to_string_lossy();
    if name.ends_with(".pdf") {
        return pdf_verdict(file);
    }
    let profile = if name.starts_with("ctc-") { ValidationProfile::FranceCtc } else { ValidationProfile::Default };
    let report = validate_xml(&std::fs::read(file).unwrap(), "test.xml", profile, "");
    let issues = report.issues().iter().filter(|i| i.blocking() || i.severity == Severity::Warning || i.code == "RULES-NOT-RUN");
    let text = |i: &fakt_core::ValidationIssue| {
        format!("{} {} {} {} {}", i.layer.name(), i.severity, i.code, i.location, i.message.split_ascii_whitespace().collect::<Vec<_>>().join(" "))
    };
    let verdict = if report.has_blocking_errors() { "invalid" } else { "valid" };
    format!("{name}\t{verdict}\t{}", issues.map(text).collect::<Vec<_>>().join(" \u{2016} "))
}

/// The issues of a PDF by severity, code and place; the messages of the PDF/A layer have tests of their own.
fn pdf_verdict(file: &std::path::Path) -> String {
    let name = file.file_name().unwrap().to_string_lossy();
    let report = fakt_core::pdf::validate_pdf(file, ValidationProfile::Default, "", None, None);
    let shown = report.issues().iter().filter(|i| i.severity != Severity::Info);
    let mut issues: Vec<String> = shown.map(|i| format!("{} {} {}", i.severity, i.code, i.location)).collect();
    issues.sort();
    let verdict = if report.has_blocking_errors() { "invalid" } else { "valid" };
    format!("{name}\t{verdict}\t{}", issues.join(" \u{2016} "))
}
