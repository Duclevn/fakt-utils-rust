//! What Rust's rule sets say about documents, as tools/rule-parity/RuleSets.java says what Java's do.
//!
//! cargo run --release -p fakt-core --example rulesets -- LIST.tsv OUTPUT.tsv [THREADS]

use std::collections::BTreeSet;
use std::sync::atomic::{AtomicUsize, Ordering};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let list = std::fs::read_to_string(&args[1]).unwrap();
    let list: Vec<&str> = list.lines().collect();
    let next = AtomicUsize::new(0);
    let threads = args.get(3).map_or(2, |n| n.parse().unwrap());
    let mut lines: Vec<(usize, String)> = std::thread::scope(|scope| {
        let work = || {
            let mut out = Vec::new();
            while let at = next.fetch_add(1, Ordering::Relaxed)
                && let Some(line) = list.get(at)
            {
                let (set, file) = line.split_once('\t').unwrap();
                out.push((at, format!("{line}\t{}\n", answer(set, file))));
            }
            out
        };
        let started: Vec<_> = (0..threads).map(|_| std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(scope, work).unwrap()).collect();
        started.into_iter().flat_map(|t| t.join().unwrap()).collect()
    });
    lines.sort();
    std::fs::write(&args[2], lines.into_iter().map(|(_, line)| line).collect::<String>()).unwrap();
}

fn words(text: &str) -> String {
    text.split_ascii_whitespace().collect::<Vec<_>>().join(" ")
}

fn answer(set: &str, file: &str) -> String {
    let set = helger_phive_rules::all().iter().find(|v| v.id() == set).unwrap();
    let xml = match fakt_core::xml::XmlDocument::parse(&std::fs::read(file).unwrap()) {
        Ok(xml) => xml,
        Err(e) => return format!("exception {e}"),
    };
    match helger_phive::execute(set, xml.doc(), "test.xml") {
        Err(e) => format!("exception {}", words(&e.to_string())),
        Ok(steps) => {
            let told = steps.iter().map(|step| {
                let findings: BTreeSet<String> = step
                    .errors
                    .iter()
                    .map(|e| {
                        let level = format!("{:?}", e.level).to_lowercase().replace("fatalerror", "fatal_error");
                        format!("{level} {} {} {}", e.id.as_deref().unwrap_or("-"), e.field.as_deref().unwrap_or("-"), words(&e.text))
                    })
                    .collect();
                let state = format!("{:?}", step.validity).to_uppercase().replace("IGNORED", "NOT_APPLICABLE");
                format!("{state} \u{2016} {}", findings.into_iter().collect::<Vec<_>>().join(" \u{2016} "))
            });
            told.collect::<Vec<_>>().join("\t")
        }
    }
}
