//! `fakt-utils` command line, mirroring the Java `FacturxCli`: results as one line of JSON on
//! standard output, failures as `{"error":"…"}` on standard error with exit code 2. `anonymize` is not in Java's.
//! The desktop app runs it too, when its first argument is a command.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fakt_core::anonymize::Place;
use fakt_core::registry::{RuleSetVersions, UNAVAILABLE_CODE};
use fakt_core::{FaktError, ValidationProfile, ValidationReport};

/// What follows the program's name.
const USAGE: [&str; 6] = [
    "inspect <invoice.pdf|invoice.xml>",
    "extract <invoice.pdf> <xmlOut>",
    "validate <invoice.pdf|invoice.xml> [--rule-set-version <version>]",
    "save <invoice.pdf|invoice.xml> <editedXml>",
    "anonymize <invoice.pdf|invoice.xml> <copy.xml|copy.pdf>",
    "--version",
];

/// Runs the command this process was started with.
pub fn run_command_line() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Standard error holds the failure as JSON and nothing else.
    std::panic::set_hook(Box::new(|_| {}));
    let done = on_a_thread(move || {
        let mut out = String::new();
        run(&args, &mut out).map(|()| out)
    });
    match done {
        Ok(out) => {
            let mut stdout = std::io::stdout().lock();
            if stdout.write_all(out.as_bytes()).and_then(|()| stdout.flush()).is_err() {
                eprintln!("{}", json_error("Could not write the result to standard output."));
                return ExitCode::from(2);
            }
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("{}", json_error(&message));
            ExitCode::from(2)
        }
    }
}

/// Deeply nested XML goes down the stack, and the first thread of a program has a small one on Windows.
const STACK: usize = 16 << 20;

/// A fault of the program, such as a damaged file can bring about in a library, is a failure like others.
fn on_a_thread<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let thread = std::thread::Builder::new().stack_size(STACK).spawn(work).map_err(|e| e.to_string())?;
    thread.join().unwrap_or_else(|fault| {
        let what = fault.downcast_ref::<String>().map(String::as_str).or_else(|| fault.downcast_ref::<&str>().copied());
        Err(format!("Internal error: {}", what.unwrap_or("unknown")))
    })
}

#[test]
fn a_fault_is_a_failure_like_others() {
    assert_eq!(on_a_thread(|| Ok(1)), Ok(1));
    assert_eq!(on_a_thread::<()>(|| panic!("no {}", "luck")), Err("Internal error: no luck".into()));
}

fn run(args: &[String], out: &mut String) -> Result<(), String> {
    match args.first().map(String::as_str) {
        None | Some("help" | "--help") => {
            let program = std::env::current_exe().ok().and_then(|p| Some(p.file_stem()?.to_string_lossy().into_owned()));
            let program = program.as_deref().unwrap_or("fakt-utils");
            out.push_str("Usage:\n");
            for usage in USAGE {
                out.push_str(&format!("  {program} {usage}\n"));
            }
            out.push('\n');
            Ok(())
        }
        Some("--version" | "version") => {
            out.push_str(&format!("Fakt-utils CLI {}\n", fakt_core::DISPLAY_VERSION));
            Ok(())
        }
        Some("inspect") => {
            require_argument_count(args, 2, "inspect <invoice.pdf|invoice.xml>")?;
            inspect(&require_path(args, 1)?, out)
        }
        Some("validate") => validate(&require_path(args, 1)?, &rule_set_version(args)?, out),
        Some("extract") => {
            require_argument_count(args, 3, "extract <invoice.pdf> <xmlOut>")?;
            extract(&require_path(args, 1)?, &require_path(args, 2)?, out)
        }
        Some("save") => {
            require_argument_count(args, 3, "save <invoice.pdf|invoice.xml> <editedXml>")?;
            save(&require_path(args, 1)?, &require_path(args, 2)?, out)
        }
        Some("anonymize") => {
            require_argument_count(args, 3, "anonymize <invoice.pdf|invoice.xml> <copy.xml|copy.pdf>")?;
            anonymize(&require_path(args, 1)?, &require_path(args, 2)?, out)
        }
        Some(other) => Err(format!("Unknown command: {other}")),
    }
}

fn inspect(invoice: &Path, out: &mut String) -> Result<(), String> {
    let d = fakt_core::document::open(invoice, true).map_err(message)?;
    let (s, r) = (&d.summary, &d.validation_report);
    out.push_str(&format!(
        "{{\"source\":\"{}\",\"type\":\"{}\",\"format\":\"{}\",\"pages\":{},\"invoiceId\":\"{}\",\"seller\":\"{}\",\"buyer\":\"{}\",\"currency\":\"{}\",\"grandTotal\":\"{}\",\"syntax\":\"{}\",\"profile\":\"{}\",\"guideline\":\"{}\",\"vesId\":\"{}\",\"validation\":\"{}\",\"fatalCount\":{},\"errorCount\":{},\"blockingCount\":{},\"warningCount\":{}}}\n",
        escape(&d.source_path.display().to_string()),
        d.source_type.name(),
        escape(d.format_name()),
        d.pdf_page_count,
        escape(&s.invoice_id),
        escape(&s.seller_name),
        escape(&s.buyer_name),
        escape(&s.currency),
        escape(&s.grand_total),
        escape(&s.syntax_id),
        escape(&s.profile_name),
        escape(&s.guideline_id),
        escape(&s.ves_id),
        escape(&r.summary()),
        r.fatal_count(),
        r.error_count(),
        r.blocking_count(),
        r.warning_count(),
    ));
    Ok(())
}

/// Refuses more arguments than `usage` takes, before any file is read.
fn require_argument_count(args: &[String], count: usize, usage: &str) -> Result<(), String> {
    match args.get(count) {
        Some(extra) => Err(format!("Unexpected argument: {extra}. Usage: {usage}")),
        None => Ok(()),
    }
}

fn validate(invoice: &Path, rule_set_version: &str, out: &mut String) -> Result<(), String> {
    let name = invoice.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let lower = name.to_lowercase();
    let report = if lower.ends_with(".pdf") {
        fakt_core::pdf::validate_pdf(invoice, ValidationProfile::Default, rule_set_version, None, None)
    } else if lower.ends_with(".xml") {
        let xml = fakt_core::xml::read_xml_file(invoice).map_err(message)?;
        fakt_core::validate_xml(&xml, &name, ValidationProfile::Default, rule_set_version)
    } else {
        return Err("Open a Factur-X .pdf file or a standalone .xml invoice using CII, UBL, ebInterface, FatturaPA or KSeF syntax.".into());
    };
    // A version the rule set does not register is a mistake in the command line, not a finding.
    if let Some(issue) = report.issues().iter().find(|i| i.code == UNAVAILABLE_CODE) {
        return Err(issue.message.clone());
    }
    print_report(&report, out);
    Ok(())
}

fn extract(pdf: &Path, output: &Path, out: &mut String) -> Result<(), String> {
    if same_file(pdf, output) {
        return Err("The output file is the input PDF; choose another name for the XML.".into());
    }
    let xml = fakt_core::pdf::extract_primary_xml(pdf).map_err(message)?;
    let wrote = fakt_core::document::save_xml_without_validation(output, &xml).map_err(message)?;
    out.push_str(&format!("{{\"wrote\":\"{}\"}}\n", escape(&wrote.display().to_string())));
    Ok(())
}

fn save(invoice: &Path, edited: &Path, out: &mut String) -> Result<(), String> {
    // The strict save validates the edited XML; the original's own report is not needed.
    let document = fakt_core::document::open(invoice, false).map_err(message)?;
    let xml = fakt_core::xml::read_xml_file(edited).map_err(message)?;
    let result = fakt_core::document::save_invoice(&document, &xml).map_err(message)?;
    let r = &result.report;
    out.push_str(&format!(
        "{{\"wrote\":\"{}\",\"fatalCount\":{},\"errorCount\":{},\"blockingCount\":{},\"warningCount\":{}}}\n",
        escape(&result.output_path.display().to_string()),
        r.fatal_count(),
        r.error_count(),
        r.blocking_count(),
        r.warning_count()
    ));
    Ok(())
}

/// Never over a file that is there: nobody is asked about it here.
fn anonymize(invoice: &Path, copy: &Path, out: &mut String) -> Result<(), String> {
    let has_end = |path: &Path, end: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(end));
    let pdf = has_end(copy, "pdf");
    if !pdf && !has_end(copy, "xml") {
        return Err("Name the anonymized copy .xml, or .pdf for a Factur-X PDF drawn from the anonymized CII XML.".into());
    }
    if copy.exists() {
        return Err(format!("{} exists already; choose another name for the anonymized copy.", copy.display()));
    }
    let xml = if has_end(invoice, "pdf") { fakt_core::pdf::extract_primary_xml(invoice) } else { fakt_core::xml::read_xml_file(invoice) }.map_err(message)?;
    let made = if pdf { fakt_core::facturx_pdf::anonymize_to_facturx(&xml) } else { fakt_core::anonymize::anonymize_xml(&xml) }.map_err(message)?;
    let copy = std::path::absolute(copy).map_err(|e| e.to_string())?;
    fakt_core::atomic::write_new(&copy, &made.bytes).map_err(|e| format!("Could not save the anonymized copy: {e}"))?;
    let places =
        |found: &[Place]| found.iter().map(|p| format!("{{\"line\":{},\"element\":\"{}\"}}", p.line, escape(&p.element))).collect::<Vec<_>>().join(",");
    let note = if made.review.is_empty() {
        ""
    } else {
        "Not everything could be anonymized. Check these places of the copy's XML by hand before you share it: a value of the original is still there (kept), or an unknown extension was copied as it is (extensions)."
    };
    out.push_str(&format!(
        "{{\"wrote\":\"{}\",\"note\":\"{}\",\"kept\":[{}],\"extensions\":[{}]}}\n",
        escape(&copy.display().to_string()),
        escape(note),
        places(&made.review.kept),
        places(&made.review.extensions)
    ));
    Ok(())
}

fn same_file(first: &Path, second: &Path) -> bool {
    if first.exists()
        && second.exists()
        && let (Ok(a), Ok(b)) = (std::fs::canonicalize(first), std::fs::canonicalize(second))
    {
        return a == b;
    }
    let norm = |p: &Path| std::path::absolute(p).map(|a| a.components().collect::<PathBuf>()).unwrap_or_else(|_| p.to_path_buf());
    norm(first) == norm(second)
}

fn message(e: FaktError) -> String {
    e.to_string()
}

/// The optional `--rule-set-version <version>` after the invoice; empty when absent.
fn rule_set_version(args: &[String]) -> Result<String, String> {
    if args.len() <= 2 {
        return Ok(String::new());
    }
    if args.len() == 4 && args[2] == "--rule-set-version" {
        let version = args[3].trim_matches(java_compat::is_whitespace);
        if !version.is_empty() {
            return Ok(version.to_string());
        }
    }
    Err("Unknown validate option. Usage: validate <invoice> [--rule-set-version <version>]".into())
}

#[test]
fn version_option_uses_java_strip() {
    let parse = |v: &str| rule_set_version(&["validate".into(), "test.xml".into(), "--rule-set-version".into(), v.into()]);
    assert_eq!(parse(" \t2026.5\u{2003}").unwrap(), "2026.5");
    assert!(parse("\u{2003}").is_err());
    for space in ['\u{a0}', '\u{2007}', '\u{202f}'] {
        let value = format!("2026.5{space}");
        assert_eq!(parse(&value).unwrap(), value);
    }
}

fn require_path(args: &[String], index: usize) -> Result<PathBuf, String> {
    args.get(index).map(PathBuf::from).ok_or_else(|| "Missing required argument.".to_string())
}

fn print_report(report: &ValidationReport, out: &mut String) {
    let mut s = format!(
        "{{\"fatalCount\":{},\"errorCount\":{},\"blockingCount\":{},\"warningCount\":{},\"summary\":\"{}\",\"issues\":[",
        report.fatal_count(),
        report.error_count(),
        report.blocking_count(),
        report.warning_count(),
        escape(&report.summary())
    );
    for (i, issue) in report.issues().iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s += &format!(
            "{{\"severity\":\"{}\",\"layer\":\"{}\",\"validationLib\":\"{}\",\"code\":\"{}\",\"message\":\"{}\",\"location\":\"{}\",\"artefact\":\"{}\",\"sourceLocation\":\"{}\",\"guidance\":\"{}\",\"test\":\"{}\",\"role\":\"{}\"}}",
            issue.severity,
            issue.layer.name(),
            escape(issue.layer.display_label()),
            escape(&issue.code),
            escape(&issue.message),
            escape(&issue.location),
            escape(&issue.artefact),
            escape(&issue.details.source_location),
            escape(&issue.guidance),
            escape(&issue.details.test),
            escape(&issue.details.role),
        );
    }
    s.push(']');
    if let Some(v) = RuleSetVersions::of(report) {
        s += &format!(
            ",\"ruleSet\":{{\"id\":\"{}\",\"name\":\"{}\",\"version\":\"{}\",\"latestVersion\":\"{}\",\"defaultVersion\":\"{}\",\"versions\":[{}],\"names\":[{}]}}",
            escape(&v.rule_set),
            escape(&v.used_name()),
            escape(&v.used_version),
            escape(v.latest_version()),
            escape(&v.default_version),
            v.versions.iter().map(|x| format!("\"{}\"", escape(x))).collect::<Vec<_>>().join(","),
            v.names.iter().map(|x| format!("\"{}\"", escape(x))).collect::<Vec<_>>().join(","),
        );
    }
    s.push_str("}\n");
    out.push_str(&s);
}

fn json_error(message: &str) -> String {
    format!("{{\"error\":\"{}\"}}", escape(message))
}

/// JSON string escaping as the Java CLI does it: everything outside printable ASCII becomes
/// `\uXXXX` (UTF-16 units), so the output survives any console code page.
fn escape(value: &str) -> String {
    let mut s = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => s.push_str("\\\\"),
            '"' => s.push_str("\\\""),
            '\u{8}' => s.push_str("\\b"),
            '\u{c}' => s.push_str("\\f"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            ' '..='~' => s.push(c),
            _ => {
                let mut units = [0u16; 2];
                for u in c.encode_utf16(&mut units) {
                    s += &format!("\\u{u:04x}");
                }
            }
        }
    }
    s
}
