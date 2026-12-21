//! Maintenance commands: `cargo xtask helger-status`, `cargo xtask helger-sync <crate> <version>`.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("helger-status") => {
            let upstream = include_str!("../../port-java-to-rust/UPSTREAM.toml");
            println!("Ported upstream versions (checking Maven Central comes next):\n\n{upstream}");
        }
        Some("helger-sync") => eprintln!("helger-sync: not implemented yet"),
        _ => eprintln!("Usage: cargo xtask helger-status | helger-sync <crate> <version>"),
    }
}
