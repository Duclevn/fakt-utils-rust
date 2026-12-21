use std::fmt::Write as _;

fn main() {
    // About > Libraries: the crates this build is made of, read from the workspace's Cargo.lock.
    let lock = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    println!("cargo:rerun-if-changed={}", lock.display());
    let text = std::fs::read_to_string(&lock).unwrap_or_default();
    let mut list = String::new();
    let (mut name, mut version) = (String::new(), String::new());
    for line in text.lines().chain(std::iter::once("")) {
        if let Some(v) = line.strip_prefix("name = ") {
            name = v.trim_matches('"').to_string();
        } else if let Some(v) = line.strip_prefix("version = ") {
            version = v.trim_matches('"').to_string();
        } else if line.trim().is_empty() && !name.is_empty() {
            let _ = writeln!(list, "{name} {version}");
            name.clear();
            version.clear();
        }
    }
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("libraries.txt");
    std::fs::write(out, list).unwrap();
    tauri_build::build()
}
