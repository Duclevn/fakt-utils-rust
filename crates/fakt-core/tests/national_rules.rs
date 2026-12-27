//! Ported from `NationalRuleSetTest` and `NationalSpecificationTest` of the Java core: the Dutch, Romanian, Croatian
//! and Serbian rule sets, and the invoices whose own specification (BT-24) has no rule set in the app.

use fakt_core::registry::{REFERENCE_DATE_ENV, RuleSetVersions};
use fakt_core::report::BASE_RULES_ONLY_CODE;
use fakt_core::{ValidationProfile, ValidationReport};
use std::sync::{Mutex, MutexGuard};

const EN16931: &str = "urn:cen.eu:en16931:2017";
const NETHERLANDS: &str = "urn:cen.eu:en16931:2017#compliant#urn:fdc:nen.nl:nlcius:v1.0";
const ROMANIA: &str = "urn:cen.eu:en16931:2017#compliant#urn:efactura.mfinante.ro:CIUS-RO:1.0.1";
const CROATIA: &str = "urn:cen.eu:en16931:2017#compliant#urn:mfin.gov.hr:cius-2025:1.0#conformant#urn:mfin.gov.hr:ext-2025:1.0";
const SERBIA: &str = "urn:cen.eu:en16931:2017#compliant#urn:mfin.gov.rs:srbdt:2022";
const SERBIAN_EXTENSION: &str = "urn:cen.eu:en16931:2017#compliant#urn:mfin.gov.rs:srbdt:2022#conformant#urn:mfin.gov.rs:srbdtext:2022";
const PORTUGAL: &str = "urn:cen.eu:en16931:2017#compliant#urn:feap.gov.pt:CIUS-PT:2.1.1";

static DAY: Mutex<()> = Mutex::new(());

/// The day the rule sets are chosen for, for as long as the answer is held.
fn on(day: &str) -> MutexGuard<'static, ()> {
    let guard = DAY.lock().unwrap_or_else(|e| e.into_inner());
    // SAFETY: every test of this file holds DAY while it validates.
    unsafe { std::env::set_var(REFERENCE_DATE_ENV, day) };
    guard
}

fn ubl(specification: &str) -> String {
    let xml = include_str!("data/complete-ubl-invoice.xml");
    let from = xml.find("<cbc:CustomizationID>").unwrap() + "<cbc:CustomizationID>".len();
    let to = from + xml[from..].find('<').unwrap();
    format!("{}{specification}{}", &xml[..from], &xml[to..])
}

fn credit_note(specification: &str) -> String {
    ubl(specification)
        .replace("Invoice", "CreditNote")
        .replace("CreditNotedQuantity", "CreditedQuantity")
        .replace(">380<", ">381<")
        .replace("  <cbc:DueDate>2026-02-03</cbc:DueDate>\n", "")
}

fn cii(specification: &str) -> String {
    include_str!("data/anonymize-cii.xml").replace(EN16931, specification)
}

fn validate_by(xml: &str, version: &str) -> ValidationReport {
    fakt_core::validate_xml(xml.as_bytes(), "invoice.xml", ValidationProfile::Default, version)
}

fn validate(xml: &str) -> ValidationReport {
    validate_by(xml, "")
}

fn is_fatal(report: &ValidationReport) -> bool {
    report.issues().iter().any(|i| i.fatal())
}

fn has_notice(report: &ValidationReport) -> bool {
    report.issues().iter().any(|i| i.code == BASE_RULES_ONLY_CODE)
}

fn versions(xml: &str) -> RuleSetVersions {
    let report = validate(xml);
    assert!(!is_fatal(&report) && !has_notice(&report), "{:?}", report.issues());
    RuleSetVersions::of(&report).unwrap()
}

fn assert_versions(xml: &str, rule_set: &str, used: &str, offered: &[&str]) {
    let v = versions(xml);
    assert_eq!((v.rule_set.as_str(), v.used_version.as_str(), v.default_version.as_str()), (rule_set, used, used));
    assert_eq!(v.versions, offered, "{rule_set}");
}

#[test]
fn offers_the_coming_the_current_and_the_previous_version() {
    let _day = on("2026-12-27");
    assert_versions(&ubl(NETHERLANDS), "org.simplerinvoicing:invoice", "2.0.3-13", &["2.0.3-14", "2.0.3-13", "2.0.3-12"]);
    assert_versions(&credit_note(NETHERLANDS), "org.simplerinvoicing:creditnote", "2.0.3-13", &["2.0.3-14", "2.0.3-13", "2.0.3-12"]);
    assert_versions(&cii(NETHERLANDS), "org.simplerinvoicing:nlcius-cii", "1.0.3-13", &["1.0.3-14", "1.0.3-13", "1.0.3-12"]);
    for (specification, group, used, offered) in [
        (ROMANIA, "ro.gov.mfinante.cius-ro", "1.0.9", &["1.0.9", "1.0.8"][..]),
        (CROATIA, "hr.gov.porezna.eracun", "1.0.4", &["1.0.4", "1.0.3"]),
        (SERBIA, "rs.gov.mfin.srbdt", "1", &["1"]),
        (SERBIAN_EXTENSION, "rs.gov.mfin.srbdt", "1", &["1"]),
    ] {
        assert_versions(&ubl(specification), &format!("{group}:ubl-invoice"), used, offered);
        assert_versions(&credit_note(specification), &format!("{group}:ubl-creditnote"), used, offered);
    }
}

#[test]
fn the_dutch_release_of_2027_becomes_the_default_on_its_first_day() {
    for (day, used, offered) in [
        ("2027-02-21", ["2.0.3-13", "1.0.3-13"], 3),
        ("2027-02-22", ["2.0.3-14", "1.0.3-14"], 2),
    ] {
        let _day = on(day);
        for (xml, used) in [ubl(NETHERLANDS), cii(NETHERLANDS)].iter().zip(used) {
            let v = versions(xml);
            assert_eq!((v.used_version.as_str(), v.versions.len()), (used, offered), "{day}");
        }
    }
}

#[test]
fn every_offered_version_runs() {
    let _day = on("2026-12-27");
    for xml in [ubl(NETHERLANDS), cii(NETHERLANDS), ubl(ROMANIA), ubl(CROATIA), ubl(SERBIA), credit_note(ROMANIA), credit_note(CROATIA)] {
        for version in versions(&xml).versions {
            let report = validate_by(&xml, &version);
            assert!(!is_fatal(&report), "{version} {:?}", report.issues());
            assert_eq!(version, RuleSetVersions::of(&report).unwrap().used_version);
        }
    }
}

#[test]
fn a_national_set_keeps_the_en16931_version_it_is_built_on() {
    let runs = |group: &str, base: &str| {
        for v in fakt_core::registry::versions_of(group, "ubl-invoice") {
            let resources: Vec<_> = v.executors.iter().map(|e| e.resource()).collect();
            assert!(resources[1].contains(&format!("/{base}/ubl/")), "{resources:?}");
        }
    };
    runs("ro.gov.mfinante.cius-ro", "1.3.8");
    runs("rs.gov.mfin.srbdt", "1.3.8");
    runs("hr.gov.porezna.eracun", "1.3.15");
}

#[test]
fn reports_broken_national_rules() {
    let _day = on("2026-12-27");
    let first_country = |xml: String, country: &str| {
        let from = xml.find("<cbc:IdentificationCode>").unwrap() + "<cbc:IdentificationCode>".len();
        format!("{}{country}{}", &xml[..from], &xml[from + 2..])
    };
    // The Dutch rules are for Dutch sellers only.
    for (xml, prefix) in [(first_country(ubl(NETHERLANDS), "NL"), "BR-NL-"), (ubl(ROMANIA), "BR-RO-"), (ubl(CROATIA), "HR-"), (ubl(SERBIA), "RSR-")] {
        let report = validate(&xml);
        assert!(report.issues().iter().any(|i| i.blocking() && i.code.starts_with(prefix)), "{prefix} {:?}", report.issues());
    }
}

#[test]
fn names_the_rule_set_in_the_document_summary() {
    let _day = on("2026-12-27");
    let report = validate(&ubl(NETHERLANDS));
    let vesid = report.issues().iter().find(|i| i.code == "VESID").unwrap();
    assert_eq!(vesid.message, "org.simplerinvoicing:invoice:2.0.3-13");
}

fn findings(report: &ValidationReport) -> Vec<String> {
    let told = report.issues().iter().filter(|i| (i.blocking() || i.warning()) && i.code != BASE_RULES_ONLY_CODE);
    told.map(|i| format!("{} {}", i.code, i.location)).collect()
}

#[test]
fn a_cius_without_rules_here_runs_the_en16931_rules_and_says_so() {
    let _day = on("2026-12-27");
    let mut cases = vec![(cii(EN16931), cii(ROMANIA), ROMANIA), (cii(EN16931), cii(CROATIA), CROATIA), (cii(EN16931), cii(SERBIA), SERBIA)];
    for own in [PORTUGAL, "urn:cen.eu:en16931:2017#compliant#urn:example.org:cius:1.0"] {
        cases.extend([(ubl(EN16931), ubl(own), own), (credit_note(EN16931), credit_note(own), own), (cii(EN16931), cii(own), own)]);
    }
    for (plain, national, specification) in cases {
        let (expected, report) = (validate(&plain), validate(&national));
        assert_eq!(findings(&expected), findings(&report), "{specification}");
        assert!(!is_fatal(&report), "{:?}", report.issues());
        let notice = report.issues().iter().find(|i| i.code == BASE_RULES_ONLY_CODE).unwrap();
        assert!(notice.warning());
        assert_eq!(notice.message, format!("Only the EN 16931 rules were checked. Fakt-utils has no rule set for {specification}"));
        let rules = RuleSetVersions::of(&report);
        assert_eq!(RuleSetVersions::of(&expected), rules);
        assert!(rules.unwrap().rule_set.starts_with("eu.cen.en16931:"));
    }
}

#[test]
fn reports_a_broken_en16931_rule_of_a_cius() {
    let _day = on("2026-12-27");
    let xml = ubl(PORTUGAL);
    let from = xml.find("<cbc:PayableAmount").unwrap();
    let from = from + xml[from..].find('>').unwrap() + 1;
    let to = from + xml[from..].find('<').unwrap();
    let report = validate(&format!("{}99999.00{}", &xml[..from], &xml[to..]));
    assert!(report.issues().iter().any(|i| i.blocking() && i.code == "BR-CO-16"), "{:?}", report.issues());
}

#[test]
fn never_judges_other_specifications_by_the_en16931_rules() {
    let _day = on("2026-12-27");
    for specification in [
        // An extension may allow what EN 16931 forbids, PINT is not based on it, and 2026 has no rules yet.
        "urn:cen.eu:en16931:2017#conformant#urn:UBL.BE:1.0.0.20180214",
        "urn:cen.eu:en16931:2017#compliant#urn:example.org:cius#conformant#urn:example.org:extension",
        "urn:cen.eu:en16931:2017#compliant#urn:efactura.mfinante.ro:CIUS-RO:1.0.1#conformant#urn:example.org:extension",
        "urn:peppol:pint:billing-1@eu-1",
        "urn:cen.eu:en16931:2026",
    ] {
        let report = validate(&ubl(specification));
        assert!(is_fatal(&report) && !has_notice(&report), "{specification} {:?}", report.issues());
    }
}

#[test]
fn a_specification_with_its_own_rules_has_no_notice() {
    let _day = on("2026-12-27");
    for specification in [EN16931, "urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0"] {
        assert!(!has_notice(&validate(&ubl(specification))), "{specification}");
    }
}
