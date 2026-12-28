//! Saves an invoice into a copy of every PDF of a folder, as tools/rule-parity/Saves.java has Java do it.
//!
//! cargo run --release -p fakt-core --example saves -- FOLDER EDIT.xml SAVED_FOLDER OUTPUT.tsv

use fakt_core::pdf_save::{SaveOptions, overwrite_pdf};
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let edited = std::fs::read(&args[2]).unwrap();
    let saved = Path::new(&args[3]);
    std::fs::create_dir_all(saved).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&args[1]).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "pdf")).collect();
    files.sort();
    let mut out = String::new();
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy();
        let copy = saved.join(&*name);
        std::fs::copy(&file, &copy).unwrap();
        let answer = match overwrite_pdf(&copy, &edited, SaveOptions::default()) {
            Ok(_) => "saved".to_string(),
            Err(e) => {
                std::fs::remove_file(&copy).unwrap();
                if std::env::var_os("SAY").is_some() {
                    eprintln!("{name}: {e}");
                }
                format!("refused\t{}", e.code().map_or("UNSPECIFIED", |c| c.name()))
            }
        };
        out += &format!("{name}\t{answer}\n");
    }
    std::fs::write(&args[4], out).unwrap();
}
