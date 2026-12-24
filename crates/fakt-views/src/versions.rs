//! Rule-set picker and result bar for a completed validation.
use crate::{
    Language,
    core_messages::text,
    validation::{RuleOption, rule_options},
};
use fakt_core::{ValidationReport, registry::RuleSetVersions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelativeVersion {
    Older,
    Default,
    Newer,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Versions {
    pub options: Vec<RuleOption>,
    pub selected: usize,
    pub default: usize,
    pub relative: RelativeVersion,
    /// Caption beside the version picker.
    pub caption: &'static str,
    /// Name of the version that actually ran, with its relative age.
    pub result_label: String,
    /// Its name alone.
    pub used_name: String,
}

impl Versions {
    /// Returns None if the report does not identify a rule set.
    pub fn from_report(lang: Language, report: &ValidationReport) -> Option<Self> {
        let rules = RuleSetVersions::of(report)?;
        let index = |v: &str| rules.versions.iter().position(|version| version == v);
        let selected = index(&rules.used_version)?;
        let default = index(&rules.default_version)?;
        // Registration order is authoritative even for non-numeric version names.
        let (relative, caption, suffix) = match selected.cmp(&default) {
            std::cmp::Ordering::Greater => (
                RelativeVersion::Older,
                "rule.set.older",
                text(lang, "older"),
            ),
            std::cmp::Ordering::Less => (
                RelativeVersion::Newer,
                "rule.set.newer",
                text(lang, "newer"),
            ),
            std::cmp::Ordering::Equal => (RelativeVersion::Default, "rule.set", ""),
        };
        Some(Self {
            options: rule_options(lang, &rules),
            selected,
            default,
            relative,
            caption: text(lang, caption),
            result_label: rules.used_name() + suffix,
            used_name: rules.used_name(),
        })
    }
    pub fn show_picker(&self) -> bool {
        self.options.len() > 1
    }

    /// Value for Rules.version. Auto (empty) means the default in force, which
    /// can differ from the newest registration. Selecting the current row is a no-op.
    pub fn request(&self, index: usize) -> Option<&str> {
        let option = self.options.get(index)?;
        if index == self.selected {
            None
        } else if index == self.default {
            Some("")
        } else {
            Some(&option.version)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn report(used: &str, versions: &[&str]) -> ValidationReport {
        let mut report = ValidationReport::new();
        RuleSetVersions::new(
            "g:a",
            used,
            versions.iter().map(|v| v.to_string()).collect(),
            versions.iter().map(|v| format!("Rules {v}")).collect(),
            Some("2026.5"),
        )
        .add_to(&mut report, "a.xml");
        report
    }
    #[test]
    fn latest_can_be_in_the_future() {
        let versions = ["2026.11", "2026.5", "2025.11"];
        let list = Versions::from_report(Language::En, &report("2026.5", &versions)).unwrap();
        assert!(list.show_picker());
        assert_eq!(list.options[0].label, "Rules 2026.11 (latest)");
        assert_eq!(list.options[1].label, "Rules 2026.5 (default)");
        assert_eq!(list.result_label, "Rules 2026.5");
        assert_eq!(list.request(0), Some("2026.11"));
        assert_eq!(list.request(1), None);
        assert_eq!(list.request(2), Some("2025.11"));
        assert_eq!(list.request(3), None);
        let future = Versions::from_report(Language::De, &report("2026.11", &versions)).unwrap();
        assert_eq!(future.caption, "Regelwerk (neuer)");
        assert_eq!(future.request(1), Some(""));
        let older = Versions::from_report(Language::En, &report("2025.11", &versions)).unwrap();
        assert_eq!(older.result_label, "Rules 2025.11 (older)");
        assert_eq!(older.request(1), Some(""));
    }
    #[test]
    fn single_version_has_no_picker() {
        assert!(Versions::from_report(Language::En, &ValidationReport::new()).is_none());
        let list = Versions::from_report(Language::En, &report("a", &["a"])).unwrap();
        assert!(!list.show_picker());
        assert_eq!(list.options[0].label, "Rules a (latest)");
    }
}
