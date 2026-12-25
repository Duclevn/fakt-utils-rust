//! Maintenance commands:
//! - `cargo xtask rules-pack <registry.json> <resource-dir> [<out-dir>]`: makes the rule data of helger-phive-rules
//!   from a registry dump (see port-java-to-rust/helger-phive-rules/tools) and the unpacked `external/` and
//!   `schemas/` resources of the phive-rules and schema jars. `tools/upstream/upstream.mjs data` calls it.

mod rules_pack;

use std::path::{Path, PathBuf};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("rules-pack") if args.len() == 3 || args.len() == 4 => {
            let here = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../port-java-to-rust/helger-phive-rules");
            let out = args.get(3).map_or(here, PathBuf::from);
            if let Err(e) = rules_pack::run(Path::new(&args[1]), Path::new(&args[2]), &out) {
                eprintln!("rules-pack: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("Usage: cargo xtask rules-pack <registry.json> <resource-dir> [<out-dir>]");
            std::process::exit(2);
        }
    }
}
