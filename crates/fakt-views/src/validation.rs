//! Clipboard text, rule set choices and 1-based element positions for raw reports.
use crate::Language;
use fakt_core::{
    Severity, ValidationIssue, ValidationLayer, ValidationProfile, ValidationReport,
    registry::RuleSetVersions,
    report::BASE_RULES_ONLY_CODE,
};
use regex::Regex;
use std::{path::Path, sync::LazyLock};
const NL: &str = if cfg!(windows) { "\r\n" } else { "\n" };

pub fn role_label(role: &str) -> String {
    static FATAL: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bfatal(?:[_ -]?error)?\b").unwrap());
    FATAL.replace_all(role, "ERROR").into_owned()
}

pub fn validation_set_label(lang: Language, layer: ValidationLayer) -> &'static str {
    use ValidationLayer::*;
    lang.text(match layer {
        Input | Xml => "input.xml.structure",
        Ddd => "invoice.profile.detection",
        Phive => "invoice.profile.rules",
        FrCtc | FrRfeXsd | FrRfeProfile | FrRfe | FrRfeExtended | FrRfeWarning => return "FR CTC",
        Kaltblut | Mustang => "factur.x.pdf.container",
        Save => "save.operation",
    })
}

/// What a finding says, in this language where the app itself wrote it.
pub fn message(lang: Language, issue: &ValidationIssue) -> std::borrow::Cow<'_, str> {
    if issue.code == BASE_RULES_ONLY_CODE {
        let specification = &issue.message[issue.message.find("urn:").unwrap_or(0)..];
        return lang.format("base.rules.only", &[specification]).into();
    }
    (&issue.message).into()
}

pub fn format_issue(lang: Language, issue: &ValidationIssue) -> String {
    let severity = lang.text(match issue.severity {
        Severity::Error | Severity::Fatal => "error",
        Severity::Warning => "warning",
        _ => "info",
    });
    let mut text = format!(
        "[{severity}] {} / {}",
        issue.layer.display_label(),
        issue.code
    );
    let trimmed = issue.code == "WORKER-REPORT-TRIMMED";
    let mut message = message(lang, issue).into_owned();
    if trimmed {
        let counts: Vec<_> = issue
            .message
            .split(|c: char| !c.is_ascii_digit())
            .filter(|v| !v.is_empty())
            .take(7)
            .collect();
        if counts.len() == 6 {
            message = lang.format("report.trimmed", &counts);
        }
    }
    for (key, value) in [
        ("validation.set", validation_set_label(lang, issue.layer)),
        ("description", &message),
        ("element.context", &issue.display_location()),
        ("raw.location", &issue.location),
        ("rule.artefact", &issue.artefact),
        ("validator.test", &issue.details.test),
        ("source.document", &issue.details.source_location),
        ("validator.flag.role", &role_label(&issue.details.role)),
        (
            "expected.allowed.values",
            if trimmed {
                lang.text("report.trimmed.help")
            } else {
                &issue.guidance
            },
        ),
    ] {
        if !value.trim().is_empty() {
            text.push_str(NL);
            text.push_str(&lang.format("label.value", &[lang.text(key), value]));
        }
    }
    text
}

pub fn format_validation_details(lang: Language, report: &ValidationReport) -> String {
    let summary = if lang == Language::En {
        report.summary()
    } else {
        format!(
            "{}, {}",
            lang.count("count.errors", report.blocking_count()),
            lang.count("count.warnings", report.warning_count())
        )
    };
    let mut text = format!("{}{summary}", lang.text("summary"));
    for issue in report
        .issues()
        .iter()
        .filter(|i| i.severity != Severity::Ok)
    {
        text.push_str(NL);
        text.push_str(NL);
        text.push_str(&format_issue(lang, issue));
    }
    text
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleOption {
    pub version: String,
    pub label: String,
}
pub fn rule_options(lang: Language, rules: &RuleSetVersions) -> Vec<RuleOption> {
    rules
        .versions
        .iter()
        .map(|v| {
            let suffix = if v == rules.latest_version() {
                lang.text("latest")
            } else if *v == rules.default_version {
                lang.text("default")
            } else {
                ""
            };
            RuleOption {
                version: v.clone(),
                label: format!("{}{suffix}", rules.name_of(v)),
            }
        })
        .collect()
}

/// The unmodified PDF is checked as a container. Its edited XML retains
/// the PDF's hybrid identity for rule selection but has its own system ID.
pub fn validate_invoice(
    doc: &fakt_core::document::FacturxDocument,
    edited: Option<&[u8]>,
    profile: ValidationProfile,
    version: &str,
) -> ValidationReport {
    let path = &doc.source_path;
    match (doc.source_type, edited) {
        (fakt_core::document::InvoiceSourceType::Pdf, None) => {
            fakt_core::pdf::validate_pdf(path, profile, version, None, None)
        }
        (fakt_core::document::InvoiceSourceType::Pdf, Some(xml)) => {
            fakt_core::validate::validate_xml_with_facturx_format(
                xml,
                "edited.xml",
                Some(path),
                profile,
                version,
            )
        }
        (fakt_core::document::InvoiceSourceType::Xml, _) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            fakt_core::validate_xml(edited.unwrap_or(&doc.original_xml), &name, profile, version)
        }
    }
}

/// The confirmation before a save always uses the default XML rules.
pub fn check_save(path: &Path, xml: &[u8]) -> ValidationReport {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let id = if name.to_ascii_lowercase().ends_with(".pdf") {
        "edited.xml"
    } else {
        &name
    };
    fakt_core::validate_xml(xml, id, ValidationProfile::Default, "")
}

pub fn locate_in(xml: &str, location: &str) -> Option<(usize, usize)> {
    locate_doc(&roxmltree::Document::parse(xml).ok()?, location)
}

pub fn locate_many(xml: &str, locations: &[impl AsRef<str>]) -> Vec<Option<(usize, usize)>> {
    let doc = roxmltree::Document::parse(xml).ok();
    locations
        .iter()
        .map(|loc| locate_doc(doc.as_ref()?, loc.as_ref()))
        .collect()
}

/// XmlLocationFinder counts same-local-name siblings and ignores namespace predicates.
fn locate_doc(doc: &roxmltree::Document<'_>, location: &str) -> Option<(usize, usize)> {
    static STEP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"/(?:(?:\*|[A-Za-z_][\w.-]*)?:)?([A-Za-z_][\w.-]*)((?:\[(?:[^\]'"]|'[^']*'|"[^"]*")*\])*)"#).unwrap()
    });
    static POSITION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*([0-9]+)\s*\]").unwrap());
    static ATTR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/@[A-Za-z_][\w.:-]*$").unwrap());
    let path = ATTR.replace(location.trim(), "");
    let mut node = doc.root();
    let mut offset = 0;
    for step in STEP.captures_iter(&path) {
        let whole = step.get(0)?;
        if whole.start() != offset {
            return None;
        }
        offset = whole.end();
        let index = match POSITION.captures_iter(&step[2]).last() {
            Some(c) => c[1].parse::<usize>().ok()?,
            None => 1,
        };
        node = node
            .children()
            .filter(|n| n.is_element() && n.tag_name().name() == &step[1])
            .nth(index.checked_sub(1)?)?;
    }
    if offset != path.len() || node.is_root() {
        return None;
    }
    let pos = doc.text_pos_at(node.range().start);
    Some((pos.row as usize, pos.col as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_reports_and_rule_version_suffixes() {
        let mut report = ValidationReport::new();
        report.add(Severity::Fatal, ValidationLayer::Xml, "bad", "Invoice", "");
        report.add(Severity::Ok, ValidationLayer::Xml, "ok", "unused", "");
        let rules = RuleSetVersions::new(
            "test",
            "1",
            vec!["2".into(), "1".into()],
            vec!["New".into(), "Old".into()],
            Some("1"),
        );
        for lang in Language::ALL {
            let text = format_validation_details(lang, &report);
            assert!(text.contains("Invoice") && !text.contains("unused"));
            let options = rule_options(lang, &rules);
            assert!(options[0].label.ends_with(lang.text("latest")));
            assert!(options[1].label.ends_with(lang.text("default")));
        }
    }

    #[test]
    fn says_in_every_language_that_only_the_base_rules_ran() {
        let specification = "urn:cen.eu:en16931:2017#compliant#urn:feap.gov.pt:CIUS-PT:2.1.1";
        let mut issue = fakt_core::report::ValidationIssue::new(
            fakt_core::Severity::Warning,
            fakt_core::report::ValidationLayer::Phive,
            BASE_RULES_ONLY_CODE,
            &format!("no rules of its own: {specification}"),
            "invoice.xml",
        );
        assert_eq!(message(Language::En, &issue), format!("Only the EN 16931 rules were checked. Fakt-utils has no rule set for {specification}"));
        for lang in [Language::Fr, Language::De, Language::Es, Language::Nl] {
            let text = message(lang, &issue);
            assert!(text.contains(specification) && !text.contains("no rules"), "{text}");
            assert!(format_issue(lang, &issue).contains(&*text));
        }
        issue.code = "BR-01".into();
        assert_eq!(message(Language::De, &issue), issue.message);
    }

    #[test]
    fn reads_fatal_roles_as_error() {
        assert_eq!(role_label("FATAL_ERROR"), "ERROR");
        assert_eq!(role_label("fatal"), "ERROR");
        assert_eq!(role_label("Fatal error"), "ERROR");
        assert_eq!(role_label("warning"), "warning");
        assert_eq!(role_label("fatality"), "fatality");
        assert_eq!(role_label(""), "");
    }

    #[test]
    fn formats_a_finding_with_its_fields() {
        let mut issue = fakt_core::report::ValidationIssue::new(
            fakt_core::Severity::Fatal,
            fakt_core::report::ValidationLayer::Phive,
            "BR-01",
            "An invoice shall have a specification identifier.",
            "/rsm:CrossIndustryInvoice[1]",
        );
        issue.details.role = "FATAL_ERROR".into();
        let text = format_issue(Language::En, &issue);
        let lines: Vec<&str> = text.split(NL).collect();
        assert_eq!(
            lines,
            [
                "[Error] PHIVE / BR-01",
                "Validation set: Invoice profile rules",
                "Description: An invoice shall have a specification identifier.",
                "Element / context: /rsm:CrossIndustryInvoice[1]",
                "Raw location: /rsm:CrossIndustryInvoice[1]",
                "Validator flag / role: ERROR",
            ]
        );
    }

    #[test]
    fn matches_local_names_and_quoted_predicates() {
        let xml = "<r xmlns:a='urn:a'><a:x/>\n<x/></r>";
        assert_eq!(
            locate_many(
                xml,
                &["/r/a:x[namespace-uri()='http://a'][2]", "/r/x[0]", "/r//x"]
            ),
            [Some((2, 1)), None, None]
        );
        assert_eq!(role_label("İ fatal-error fatality"), "İ ERROR fatality");
    }
    #[test]
    fn locates_elements_by_prefixed_and_default_namespace_paths() {
        let xml = "<Invoice xmlns=\"urn:i\" xmlns:cbc=\"urn:c\">\n  <cbc:ID>1</cbc:ID>\n  <cbc:Note>a</cbc:Note>\n  <cbc:Note>b</cbc:Note>\n</Invoice>";
        assert_eq!(locate_in(xml, "/:Invoice[1]/cbc:Note[2]"), Some((4, 3)));
        assert_eq!(
            locate_in(xml, "/:Invoice[1]/cbc:ID[1]/@schemeID"),
            Some((2, 3))
        );
        assert_eq!(locate_in(xml, "/:Invoice[1]/cbc:Missing[1]"), None);
    }
}
