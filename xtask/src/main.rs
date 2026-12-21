//! Maintenance commands:
//! - `cargo xtask helger-status`: the upstream versions each port matches.
//! - `cargo xtask rules-pack <registry.json> <resource-dir>`: rebuilds the rule data of
//!   helger-phive-rules from a registry dump (see port-java-to-rust/helger-phive-rules/tools)
//!   and the unpacked `external/` resources of the phive-rules and schema jars.

mod rules_pack;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("helger-status") => {
            let upstream = include_str!("../../port-java-to-rust/UPSTREAM.toml");
            println!("Ported upstream versions (checking Maven Central comes next):\n\n{upstream}");
        }
        Some("rules-pack") if args.len() == 3 => {
            if let Err(e) = rules_pack::run(std::path::Path::new(&args[1]), std::path::Path::new(&args[2])) {
                eprintln!("rules-pack: {e}");
                std::process::exit(1);
            }
        }
        _ => eprintln!("Usage: cargo xtask helger-status | rules-pack <registry.json> <resource-dir>"),
    }
}
