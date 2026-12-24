//! Grouped validation rows and clipboard text. Indices always refer to the original report.
use crate::{Language, core_messages, validation};
use fakt_core::{ValidationLayer, ValidationReport};
use std::collections::BTreeMap;

/// Declaration order is also the order of the set filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ValidationSet {
    InputXml,
    Profile,
    InvoiceRules,
    FranceCtc,
    PdfContainer,
    Save,
}

impl From<ValidationLayer> for ValidationSet {
    fn from(layer: ValidationLayer) -> Self {
        use ValidationLayer::*;
        match layer {
            Input | Xml => Self::InputXml,
            Ddd => Self::Profile,
            Phive => Self::InvoiceRules,
            FrCtc | FrRfeXsd | FrRfeProfile | FrRfe | FrRfeExtended | FrRfeWarning => {
                Self::FranceCtc
            }
            Kaltblut | Mustang => Self::PdfContainer,
            Save => Self::Save,
        }
    }
}
impl ValidationSet {
    pub fn label(self, lang: Language) -> &'static str {
        use ValidationLayer::*;
        validation::validation_set_label(
            lang,
            match self {
                Self::InputXml => Input,
                Self::Profile => Ddd,
                Self::InvoiceRules => Phive,
                Self::FranceCtc => FrCtc,
                Self::PdfContainer => Kaltblut,
                Self::Save => Save,
            },
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub set: ValidationSet,
    pub indices: Vec<usize>,
    pub errors: usize,
    pub warnings: usize,
}

impl Group {
    pub fn header(&self, lang: Language) -> String {
        let mut parts = Vec::new();
        if self.errors > 0 {
            parts.push(lang.count("count.errors", self.errors));
        }
        if self.warnings > 0 {
            parts.push(lang.count("count.warnings", self.warnings));
        }
        format!("{} · {}", self.set.label(lang), parts.join(", "))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Groups {
    /// Includes only sets with actionable issues, in filter order.
    pub sets: Vec<ValidationSet>,
    /// Stable severity, then set order, before grouping (e.g. for gutter marks).
    pub actionable: Vec<usize>,
    groups: Vec<Group>,
}

impl Groups {
    pub fn new(report: &ValidationReport) -> Self {
        let issues = report.issues();
        let mut actionable: Vec<_> = issues
            .iter()
            .enumerate()
            .filter(|(_, issue)| issue.blocking() || issue.warning())
            .map(|(i, _)| i)
            .collect();
        actionable.sort_by_key(|&i| (issues[i].warning(), ValidationSet::from(issues[i].layer)));
        let mut by_set = BTreeMap::new();
        for &i in &actionable {
            let issue = &issues[i];
            let set = ValidationSet::from(issue.layer);
            let group = by_set.entry(set).or_insert_with(|| Group {
                set,
                indices: Vec::new(),
                errors: 0,
                warnings: 0,
            });
            group.indices.push(i);
            if issue.warning() {
                group.warnings += 1;
            } else {
                group.errors += 1;
            }
        }
        let sets = by_set.keys().copied().collect();
        let mut groups: Vec<_> = by_set.into_values().collect();
        groups.sort_by_key(|group| group.errors == 0);
        Self {
            sets,
            actionable,
            groups,
        }
    }
    /// Show headers and the filter even when filtering leaves just one group.
    pub fn grouped(&self) -> bool {
        self.sets.len() > 1
    }

    pub fn visible(&self, filter: Option<ValidationSet>) -> impl Iterator<Item = &Group> {
        self.groups
            .iter()
            .filter(move |g| filter.is_none_or(|set| set == g.set))
    }

    pub fn filters(
        &self,
        lang: Language,
    ) -> impl Iterator<Item = (Option<ValidationSet>, &'static str)> + '_ {
        std::iter::once((None, core_messages::text(lang, "all.sets"))).chain(
            self.sets
                .iter()
                .map(move |&set| (Some(set), set.label(lang))),
        )
    }
}

/// Copy the full run, including informational entries, independent of sorting and filtering.
pub fn copy_report(
    lang: Language,
    report: &ValidationReport,
    outdated_reason: Option<&str>,
) -> String {
    let body = validation::format_validation_details(lang, report);
    match outdated_reason {
        None => body,
        Some(reason) => out_of_date(lang, reason, &body),
    }
}

/// What a finding or a report says once the text or the rules have changed, with the reason before it.
pub fn out_of_date(lang: Language, reason: &str, body: &str) -> String {
    let new_line = if cfg!(windows) { "\r\n" } else { "\n" };
    core_messages::format(lang, "out.of.date.format", &[reason, new_line, body])
}

#[cfg(test)]
mod tests {
    use super::*;
    use fakt_core::{Severity::*, ValidationLayer::*};

    fn report() -> ValidationReport {
        let mut report = ValidationReport::new();
        for (i, (severity, layer)) in [
            (Warning, Xml),
            (Info, Ddd),
            (Warning, FrCtc),
            (Error, Phive),
            (Fatal, FrRfeWarning),
            (Error, Phive),
            (Ok, Save),
        ]
        .into_iter()
        .enumerate()
        {
            report.add(
                severity,
                layer,
                &format!("CODE-{i}"),
                "message {0}",
                "a.xml",
            );
        }
        report
    }
    #[test]
    fn error_sets_first_and_filter_keeps_declaration_order() {
        let groups = Groups::new(&report());
        assert!(groups.grouped());
        assert_eq!(groups.actionable, [3, 5, 4, 0, 2]);
        let filters: Vec<_> = groups.filters(Language::En).collect();
        assert_eq!(filters[0], (None, "All sets"));
        assert_eq!(filters[1].0, Some(ValidationSet::InputXml));
        assert_eq!(filters.len(), 4);
        let all: Vec<_> = groups
            .visible(None)
            .flat_map(|g| g.indices.iter().copied())
            .collect();
        assert_eq!(all, [3, 5, 4, 2, 0]);
        let group = groups
            .visible(Some(ValidationSet::FranceCtc))
            .next()
            .unwrap();
        assert_eq!(group.header(Language::En), "FR CTC · 1 error, 1 warning");
        assert_eq!(group.indices, [4, 2]);
        assert!(!Groups::new(&ValidationReport::new()).grouped());
    }
    #[test]
    fn clipboard_keeps_info_order_and_raw_message() {
        let report = report();
        let plain = copy_report(Language::En, &report, None);
        assert!(plain.starts_with("Summary: 1 fatal errors, 2 errors, 2 warnings"));
        for lang in Language::ALL {
            let stale = copy_report(lang, &report, Some("edit {2}"));
            assert!(stale.contains("edit {2}"));
            assert!(stale.ends_with(&copy_report(lang, &report, None)));
            assert!(stale.find("CODE-1").unwrap() < stale.find("CODE-3").unwrap());
            assert_eq!(stale.matches("message {0}").count(), 6);
            assert!(!stale.contains("CODE-6"));
        }
    }
}
