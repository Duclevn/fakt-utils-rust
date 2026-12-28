//! What a script goes by: the output, the exit code, and that one line of JSON tells what went wrong.

use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fakt-utils-cli")).args(args).output().unwrap()
}

#[test]
fn a_result_goes_to_the_output_and_a_failure_to_the_error_output() {
    let invoice = concat!(env!("CARGO_MANIFEST_DIR"), "/../fakt-core/tests/data/complete-ubl-invoice.xml");
    for (args, says) in [
        (&["validate", invoice][..], "\"ruleSet\":{\"id\":"),
        (&["inspect", invoice], "\"type\":\"XML\""),
        (&["--help"], "  fakt-utils-cli validate <invoice"),
        (&[], "Usage:"),
        (&["--version"], fakt_core::DISPLAY_VERSION),
    ] {
        let done = run(args);
        assert_eq!(done.status.code(), Some(0), "{args:?}");
        let told = String::from_utf8(done.stdout).unwrap();
        assert!(told.contains(says), "{args:?}: {told}");
    }
    for (args, says) in
        [(&["validte", invoice][..], "Unknown command: validte"), (&["validate"], "Missing required argument"), (&["inspect", "missing.xml"], "does not exist")]
    {
        let done = run(args);
        assert_eq!((done.status.code(), done.stdout.len()), (Some(2), 0), "{args:?}");
        let told = String::from_utf8(done.stderr).unwrap();
        assert!(told.starts_with("{\"error\":\"") && told.contains(says), "{args:?}: {told}");
    }
}

/// The app validates on a thread with a large stack, a command on the one the system gives.
#[test]
fn deeply_nested_xml_does_not_end_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("deep.xml");
    for depth in [90, 200, 20_000] {
        std::fs::write(&file, format!("{}{}", "<a>".repeat(depth), "</a>".repeat(depth))).unwrap();
        assert_eq!(run(&["validate", file.to_str().unwrap()]).status.code(), Some(0), "{depth}");
    }
}
