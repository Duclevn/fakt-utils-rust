//! Certificates, CRLs, OCSP answers, signatures, dates and NAPTR rules that a check nearly like the JDK's gets wrong.
//! `tools/java-oracle/SmpCases.java` writes the files and what Java makes of each.

use std::time::{Duration, SystemTime};

use helger_peppol::smp::client::XmlDateTime;
use helger_peppol::smp::dsig::{self, KeySelector};
use helger_peppol::smp::naptr;
use helger_peppol::smp::pkix::{self, CheckResult, RevocationFetcher, TlsAnchor};
use helger_peppol::smp::x509::Certificate;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/smp-cases");

fn read(name: &str) -> Option<Vec<u8>> {
    std::fs::read(format!("{FIXTURES}/{name}")).ok()
}

fn cases(kind: &str) -> Vec<(String, String)> {
    let table = String::from_utf8(read("expected.tsv").unwrap()).unwrap();
    let lines = table.lines().filter_map(|l| l.strip_prefix(kind)?.strip_prefix('\t'));
    lines.map(|l| l.rsplit_once('\t').map_or((l.to_string(), String::new()), |(a, b)| (a.to_string(), b.to_string()))).collect()
}

fn now() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(cases("now")[0].0.parse().unwrap())
}

/// The server of the oracle: a file by its name, whatever the request adds to the path.
struct Files;

impl RevocationFetcher for Files {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        let path = url.get("http://127.0.0.1:18765/".len()..).unwrap_or_default();
        read(path.split('/').next().unwrap()).ok_or_else(|| "not found".into())
    }

    fn post(&self, url: &str, _: &str, _: &[u8]) -> Result<Vec<u8>, String> {
        self.get(url)
    }
}

/// Every case that differs, so that one run shows all of them.
fn compare(kind: &str, least: usize, answer: impl Fn(&str) -> String) {
    let cases = cases(kind);
    assert!(cases.len() >= least, "{kind}: {}", cases.len());
    let wrong: Vec<String> = cases
        .iter()
        .map(|(name, java)| (name, java, answer(name)))
        .filter(|(_, java, rust)| *java != rust)
        .map(|(n, j, r)| format!("{n}: Java {j}, Rust {r}"))
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn verdict(good: bool) -> String {
    if good { "good" } else { "refused" }.into()
}

#[test]
fn trusts_the_signing_certificates_java_trusts() {
    let trust = [read("ca.der").unwrap()];
    compare("smp", 70, |name| {
        let der = read(&format!("{name}.der")).unwrap();
        verdict(pkix::check_certificate(&Certificate::parse(&der).unwrap(), &trust, now(), &Files) == CheckResult::Valid)
    });
}

#[test]
fn trusts_the_servers_java_trusts() {
    let ca = read("ca.der").unwrap();
    let ca = Certificate::parse(&ca).unwrap();
    let anchors = [TlsAnchor { name: ca.subject.to_vec(), spki: ca.spki.to_vec() }];
    compare("tls", 12, |name| {
        let (server, above) = (read(&format!("{name}.der")).unwrap(), read(&format!("{name}-above.der")).unwrap());
        let stapled = read(&format!("{name}-stapled.der")).unwrap_or_default();
        verdict(pkix::check_tls_chain(&server, &[&above], &anchors, &stapled, now(), &Files))
    });
}

struct Anyone;

impl KeySelector for Anyone {
    fn check(&self, _: &Certificate) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn accepts_the_signatures_java_accepts() {
    compare("xml", 25, |name| {
        let text = String::from_utf8(read(&format!("{name}.xml")).unwrap()).unwrap();
        verdict(dsig::check_signatures(&roxmltree::Document::parse(&text).unwrap(), &Anyone).is_ok())
    });
}

#[test]
fn reads_the_dates_java_reads() {
    compare("date", 35, |text| {
        XmlDateTime::parse(text).map_or("none".into(), |d| {
            // Without an offset the time is the system's own; far from today it still has to be a time.
            d.to_instant();
            format!("{} {} {}", d.local_seconds, d.nanos, d.offset_seconds.map_or("local".into(), |o| o.to_string()))
        })
    });
}

#[test]
fn applies_naptr_rules_as_java_does() {
    compare("naptr", 20, |rule| naptr::applied_regex(rule, "abc.iso6523.example.eu").unwrap_or("null".into()));
}
