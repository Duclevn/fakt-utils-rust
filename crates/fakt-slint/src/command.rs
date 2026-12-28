//! Tells a command for the command line from an invoice to open in the window.

use std::ffi::OsStr;
use std::path::Path;

/// Whether the first argument is a command. A mistyped one is too: a script must get an error and an exit code,
/// not a window. The desktop names files with their whole path, which no command has.
pub fn is_command(first: Option<&OsStr>) -> bool {
    let Some(first) = first else { return false };
    let text = first.to_string_lossy().trim().to_lowercase();
    // Finder once passed -psn_<number> to every app it started.
    !(text.is_empty() || text.ends_with(".pdf") || text.ends_with(".xml") || text.starts_with("-psn_") || Path::new(first).is_absolute())
}

#[test]
fn commands_run_and_files_open_in_the_window() {
    for command in ["inspect", "extract", "validate", "save", "anonymize", "help", "--help", "--version", "validte"] {
        assert!(is_command(Some(command.as_ref())), "{command}");
    }
    let whole = if cfg!(windows) { "C:\\invoices\\notes.txt" } else { "/invoices/notes.txt" };
    for file in ["invoice.pdf", "invoices/Réf 1.XML", " invoice.PDF ", "missing.xml", "", " ", "-psn_0_1", whole] {
        assert!(!is_command(Some(file.as_ref())), "{file}");
    }
    assert!(!is_command(None));
}
