//! `fakt-utils` command line, mirroring the Java `FacturxCli`.

use std::process::ExitCode;

const USAGE: &str = "\
Usage:
  fakt-utils inspect <invoice.pdf|invoice.xml>
  fakt-utils extract <invoice.pdf> <xmlOut>
  fakt-utils validate <invoice.pdf|invoice.xml> [--rule-set-version <version>]
  fakt-utils save <invoice.pdf|invoice.xml> <editedXml>
  fakt-utils --version";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        None | Some("--help" | "-h") => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some("--version") => {
            println!("fakt-utils {}", fakt_core::VERSION);
            ExitCode::SUCCESS
        }
        Some(cmd @ ("inspect" | "extract" | "validate" | "save")) => {
            eprintln!("{}", fakt_core::FaktError::NotImplemented(match cmd {
                "inspect" => "inspect",
                "extract" => "extract",
                "validate" => "validate",
                _ => "save",
            }));
            ExitCode::from(2)
        }
        Some(other) => {
            eprintln!("Unknown command: {other}\n{USAGE}");
            ExitCode::from(2)
        }
    }
}
