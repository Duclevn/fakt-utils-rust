//! Choosing rule sets: `FacturxValidationRegistrySupport`, `VesRegistries` and `RuleSetVersions`
//! of the Java core.
//!
//! Validation runs the newest version of a rule set that is in force on the reference day: by
//! version order, the first whose validity has started. A release registered ahead of its start
//! date stays selectable but is not the default until that day.

use chrono::{Datelike, Local, NaiveDate};
use helger_phive_rules::{self as rules, VesDef};

use crate::report::{ValidationLayer, ValidationReport};
use crate::Severity;

pub const FRANCE_CTC_GROUP: &str = "fr.ctc";
pub const PINT_AE_GROUP: &str = "org.peppol.pint.ae";

/// Environment variable with an ISO date (yyyy-mm-dd) that replaces today as the reference day.
pub const REFERENCE_DATE_ENV: &str = "FAKT_UTILS_REFERENCE_DATE";

/// The day rule sets are chosen for: today (local time), unless [`REFERENCE_DATE_ENV`] holds a date.
pub fn reference_date() -> (u16, u8, u8) {
    if let Ok(v) = std::env::var(REFERENCE_DATE_ENV)
        && let Some(d) = parse_date(v.trim_matches(java_compat::is_whitespace))
    {
        return d;
    }
    today()
}

fn today() -> (u16, u8, u8) {
    let d = Local::now();
    (d.year() as u16, d.month() as u8, d.day() as u8)
}

fn today_utc() -> (u16, u8, u8) {
    let d = chrono::Utc::now();
    (d.year() as u16, d.month() as u8, d.day() as u8)
}

fn parse_date(s: &str) -> Option<(u16, u8, u8)> {
    let d = s.parse::<NaiveDate>().ok()?;
    (d.to_string() == s).then_some((d.year().try_into().ok()?, d.month() as u8, d.day() as u8))
}

/// The calendar year (UTC) of seconds since 1970.
pub fn civil_year_of(unix_seconds: i64) -> i64 {
    i64::from(civil_from_days(unix_seconds.div_euclid(86_400)).0)
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(z: i64) -> (u16, u8, u8) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y as u16, m as u8, d as u8)
}

/// Another value whenever a rule set starts to apply: what was validated before may be judged otherwise from then on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct RulesInForce([usize; 3]);

/// Which rule sets validation chooses from now, on each of the clocks it goes by.
pub fn rules_in_force() -> RulesInForce {
    RulesInForce([reference_date(), today(), today_utc()].map(|day| rules::all().iter().filter(|v| v.in_force_on(day)).count()))
}

/// The newest version of `newest_first` in force on `day`; the oldest when none is.
fn in_force(newest_first: &[&'static VesDef], day: (u16, u8, u8)) -> Option<&'static VesDef> {
    newest_first.iter().find(|v| v.in_force_on(day)).or(newest_first.last()).copied()
}

/// The version of a rule set validation runs by default.
pub fn latest_ves(group: &str, artifact: &str) -> Option<&'static VesDef> {
    if group.is_empty() || artifact.is_empty() {
        return None;
    }
    in_force(&rules::versions(group, artifact), reference_date())
}

pub fn latest_ves_id(group: &str, artifact: &str) -> String {
    latest_ves(group, artifact).map(VesDef::id).unwrap_or_default()
}

/// The national rule sets: the invoices of the Netherlands, Romania, Croatia, Serbia and the United Arab Emirates.
const NATIONAL: &[&str] =
    &["org.simplerinvoicing", "ro.gov.mfinante.cius-ro", "hr.gov.porezna.eracun", "rs.gov.mfin.srbdt", PINT_AE_GROUP];

/// Every version of a rule set to choose from, newest first. A national rule set offers its coming, current and
/// previous version only.
pub fn versions_of(group: &str, artifact: &str) -> Vec<&'static VesDef> {
    let versions = rules::versions(group, artifact);
    if NATIONAL.contains(&group) { offered(versions, reference_date()) } else { versions }
}

/// Of `newest_first` those not yet in force on `day`, the one in force and the one before it.
fn offered(mut newest_first: Vec<&'static VesDef>, day: (u16, u8, u8)) -> Vec<&'static VesDef> {
    if let Some(current) = newest_first.iter().position(|v| v.in_force_on(day)) {
        newest_first.truncate(current + 2);
    }
    newest_first
}

/// Splits `group:artifact:version`.
pub fn split_vesid(vesid: &str) -> Option<(&str, &str, &str)> {
    let mut p = vesid.splitn(3, ':');
    let (g, a, v) = (p.next()?, p.next()?, p.next()?);
    (!g.is_empty() && !a.is_empty() && !v.is_empty() && !v.contains(':')).then_some((g, a, v))
}

/// The rule set of a VESID: registered as such, or by the pseudo versions `latest` (the newest
/// version) and `latest-active` (the newest one not deprecated and in force), or a ZUGFeRD VESID
/// that phive maps to its Factur-X twin.
pub fn find_ves(vesid: &str) -> Option<&'static VesDef> {
    let (g, a, v) = split_vesid(vesid)?;
    match v {
        "latest" => return rules::versions(g, a).first().copied(),
        "latest-active" => {
            // PHIVE resolves the alias on the real clock before the reference-date fallback.
            // The registered start times are UTC midnight except France CTC
            // (local midnight). VesRegistries.inForce still uses local dates.
            let day = if g == FRANCE_CTC_GROUP { today() } else { today_utc() };
            return rules::versions(g, a).into_iter().find(|x| !x.deprecated && x.in_force_on(day));
        }
        _ => {}
    }
    if let Some(found) = rules::find(g, a, v) {
        return Some(found);
    }
    let mapped = zugferd_to_facturx_version(v)?;
    rules::find("fr.factur-x", a, mapped)
}

/// phive-rules-zugferd's ZUGFERD_TO_FACTURX_MAP (by version, whatever the group).
fn zugferd_to_facturx_version(v: &str) -> Option<&'static str> {
    const MAP: &[(&str, &str)] = &[
        ("2.0.1", "1.0.3"),
        ("2.1", "1.0.5"),
        ("2.2", "1.0.6"),
        ("2.3.2", "1.0.7-2"),
        ("2.3.3", "1.0.7-3"),
        ("2.4", "1.0.8"),
        ("2.5", "1.0.9"),
        ("2.5.2", "1.0.9-2"),
        ("2.5.2-ph1", "1.0.9-2-ph1"),
        ("2.6", "1.10"),
    ];
    let wanted = rules::Version::parse(v);
    MAP.iter().find(|(z, _)| rules::Version::parse(z) == wanted).map(|(_, f)| *f)
}

/// The rule set a validation ran and its registered versions, as the RULE-SET-VERSIONS finding
/// states them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleSetVersions {
    /// `group:artifact`.
    pub rule_set: String,
    pub used_version: String,
    /// Newest first; never empty.
    pub versions: Vec<String>,
    pub names: Vec<String>,
    pub default_version: String,
}

pub const RULE_SET_VERSIONS_CODE: &str = "RULE-SET-VERSIONS";
pub const UNAVAILABLE_CODE: &str = "RULE-SET-VERSION-UNAVAILABLE";
const VERSIONS_LEAD: &str = "Registered versions, newest first: ";
const DEFAULT_LEAD: &str = "Default version: ";

impl RuleSetVersions {
    pub fn new(rule_set: &str, used: &str, versions: Vec<String>, names: Vec<String>, default: Option<&str>) -> Self {
        let default_version = match default {
            Some(d) if versions.iter().any(|v| v == d) => d.to_string(),
            _ => versions[0].clone(),
        };
        let names = versions
            .iter()
            .enumerate()
            .map(|(i, v)| match names.get(i) {
                Some(n) if !n.trim().is_empty() && !n.contains(';') => n.trim().to_string(),
                _ => format!("{rule_set}:{v}"),
            })
            .collect();
        RuleSetVersions { rule_set: rule_set.to_string(), used_version: used.to_string(), versions, names, default_version }
    }

    pub fn name_of(&self, version: &str) -> String {
        match self.versions.iter().position(|v| v == version) {
            Some(i) => self.names[i].clone(),
            None => format!("{}:{version}", self.rule_set),
        }
    }

    pub fn used_name(&self) -> String {
        self.name_of(&self.used_version)
    }
    pub fn latest_version(&self) -> &str {
        &self.versions[0]
    }
    pub fn default_used(&self) -> bool {
        self.default_version == self.used_version
    }
    pub fn latest_used(&self) -> bool {
        self.latest_version() == self.used_version
    }
    /// Whether the version used comes after the default in the newest-first list.
    pub fn older_than_default(&self) -> bool {
        let at = |v: &str| self.versions.iter().position(|x| x == v);
        matches!((at(&self.used_version), at(&self.default_version)), (Some(u), Some(d)) if u > d)
    }
    pub fn used_vesid(&self) -> String {
        format!("{}:{}", self.rule_set, self.used_version)
    }

    pub fn add_to(&self, report: &mut ValidationReport, system_id: &str) {
        let latest_used = self.latest_used();
        let default_used = self.default_used();
        let mut m = format!("Validated with {} ({})", self.used_name(), self.used_vesid());
        if default_used {
            if !latest_used {
                m += &format!(
                    ", the version in force for this document; {} is registered but is not the default",
                    self.name_of(self.latest_version())
                );
            }
        } else {
            m += &format!(", chosen instead of the default, {}", self.name_of(&self.default_version));
        }
        m += &format!(". {DEFAULT_LEAD}{}. {VERSIONS_LEAD}", self.default_version);
        for (i, v) in self.versions.iter().enumerate() {
            if i > 0 {
                m += "; ";
            }
            m += &format!("{v} = {}", self.names[i]);
        }
        m.push('.');
        report.add_with_artefact(Severity::Info, ValidationLayer::Phive, RULE_SET_VERSIONS_CODE, &m, system_id, &self.used_vesid());
    }

    /// The rule set and versions a report states, if any.
    pub fn of(report: &ValidationReport) -> Option<RuleSetVersions> {
        let issue = report.issues().iter().find(|i| i.severity == Severity::Info && i.code == RULE_SET_VERSIONS_CODE)?;
        let id = issue.artefact.trim();
        let message = &issue.message;
        let (rule_set, used) = id.rsplit_once(':')?;
        if !rule_set.contains(':') || used.is_empty() {
            return None;
        }
        let lead = message.find(VERSIONS_LEAD)?;
        let list = message.trim();
        let list = &list[lead + VERSIONS_LEAD.len()..];
        let list = list.strip_suffix('.').unwrap_or(list);
        let (mut versions, mut names) = (Vec::new(), Vec::new());
        for entry in list.split("; ") {
            let (v, n) = entry.split_once(" = ").unwrap_or((entry, ""));
            if !v.trim().is_empty() {
                versions.push(v.trim().to_string());
                names.push(n.trim().to_string());
            }
        }
        if !versions.iter().any(|v| v == used) {
            return None;
        }
        let default = message.find(DEFAULT_LEAD).filter(|&d| d < lead).map(|d| {
            let v = message[d + DEFAULT_LEAD.len()..lead].trim();
            v.strip_suffix('.').unwrap_or(v).to_string()
        });
        Some(RuleSetVersions::new(rule_set, used, versions, names, default.as_deref()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_808), (2026, 12, 21));
        assert_eq!(parse_date("2027-02-29"), None);
        assert_eq!(parse_date("2028-02-29"), Some((2028, 2, 29)));
        assert_eq!(parse_date("2027-1-4"), None);
        assert_eq!(parse_date("2027-01-04"), Some((2027, 1, 4)));
    }

    #[test]
    fn pseudo_and_mapped_versions() {
        assert_eq!(find_ves("eu.cen.en16931:cii:latest").map(|v| v.group), Some("eu.cen.en16931"));
        assert_eq!(find_ves("de.zugferd:en16931:2.5").map(VesDef::id).as_deref(), Some("de.zugferd:en16931:2.5"));
        assert_eq!(find_ves("x.y:en16931:2.5").map(VesDef::id).as_deref(), Some("fr.factur-x:en16931:1.0.9"));
        assert!(find_ves("nope").is_none());
    }
}
