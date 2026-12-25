//! Prints what the port says of PDFs, one line for each finding: file, code and place. Compare with `PdfA.java`.
//! Arguments: files or folders, and "as=3a" to take all for PDF/A-3a.

use std::path::Path;

fn main() {
    let mut files: Vec<std::path::PathBuf> = Vec::new();
    let mut flavour = None;
    for arg in std::env::args().skip(1) {
        if let Some(f) = arg.strip_prefix("as=") {
            flavour = Some(f.to_string());
            continue;
        }
        let path = Path::new(&arg);
        if path.is_dir() {
            let inside = std::fs::read_dir(path).expect("a folder").map(|e| e.expect("an entry").path());
            files.extend(inside.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf"))));
        } else {
            files.push(path.to_path_buf());
        }
    }
    files.sort();
    for file in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let bytes = std::fs::read(&file).expect("a file");
        let findings = flavour.as_deref().map_or_else(|| verapdf::validate(&bytes), |f| verapdf::validate_as(&bytes, f));
        println!("{name}\t{}", findings.len());
        for f in findings {
            println!("{name}\t{}\t{}\t{}", f.code, f.location.as_deref().unwrap_or(""), f.message);
        }
    }
}
