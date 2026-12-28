//! The line of every finding, for `tools/line-parity/audit.mjs`: file, layer, severity, code, message, place
//! and line of each, for the XML files of a folder.

use fakt_app::findings::Findings;
use fakt_core::{ValidationProfile, validate_xml};

fn main() {
    let folder = std::env::args().nth(1).expect("a folder");
    let mut files: Vec<_> =
        std::fs::read_dir(folder).expect("a folder").map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "xml")).collect();
    files.sort();
    let one_line = |s: &str| s.replace('\t', "\\t").replace('\n', "\\n").replace('\r', "\\r");
    for file in files {
        // Only texts the editor shows as they are.
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let report = validate_xml(text.as_bytes(), &name, ValidationProfile::Default, "");
        let found = Findings::new(report, &text, Default::default(), &|| false).expect("nobody stops it");
        for (i, finding) in found.items.iter().enumerate() {
            let issue = found.issue(i);
            println!(
                "{name}\t{}\t{}\t{}\t{}\t{}\t{}",
                issue.layer.name(),
                issue.severity,
                issue.code,
                one_line(&issue.message),
                one_line(&issue.location),
                finding.line.unwrap_or(0)
            );
        }
    }
}
