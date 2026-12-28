//! `fakt-utils anonymize`: the copy, and what it says is left to check by hand.

use std::path::Path;
use std::process::{Command, Output};

fn run(args: &[&Path]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_fakt-utils-cli")).arg("anonymize").args(args).output().unwrap()
}

#[test]
fn a_copy_is_made_and_what_stays_is_told_without_its_value() {
    let dir = tempfile::tempdir().unwrap();
    let data = concat!(env!("CARGO_MANIFEST_DIR"), "/../fakt-core/tests/data/anonymize-cii.xml");
    let name = "Ateliers Dupont SARL";
    let xml = std::fs::read_to_string(data).unwrap();
    let source = dir.path().join("in.xml");
    std::fs::write(&source, &xml).unwrap();
    let copy = dir.path().join("out.xml");
    let done = run(&[&source, &copy]);
    let told = String::from_utf8(done.stdout).unwrap();
    assert!(done.status.success() && told.ends_with(",\"note\":\"\",\"kept\":[],\"extensions\":[]}\n"), "{told}");
    assert!(!std::fs::read_to_string(&copy).unwrap().contains(name));

    // Not over what is there.
    let again = run(&[&source, &copy]);
    assert_eq!(again.status.code(), Some(2));
    assert!(String::from_utf8(again.stderr).unwrap().contains("exists already"));

    let end = "</rsm:CrossIndustryInvoice>";
    let odd = xml.replace("Consulting service", &format!("Service for {name}")).replace(end, &format!("<x:Own xmlns:x='urn:own'>1</x:Own>{end}"));
    std::fs::write(&source, odd).unwrap();
    for file in ["odd.xml", "odd.pdf"] {
        let copy = dir.path().join(file);
        let done = run(&[&source, &copy]);
        let told = String::from_utf8(done.stdout).unwrap();
        // The PDF's own check may refuse what the XML may hold.
        if file == "odd.pdf" && !done.status.success() {
            assert!(!copy.exists());
            continue;
        }
        assert!(done.status.success() && copy.exists(), "{told}");
        assert!(told.contains("by hand") && told.contains("ram:Name") && told.contains("x:Own") && !told.contains("Dupont"), "{told}");
    }
    assert_eq!(run(&[&source, &dir.path().join("copy.txt")]).status.code(), Some(2));
}
