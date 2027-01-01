//! Validation reports: `ValidationReport`, `ValidationIssue`, `ValidationLayer` and
//! `ValidationIssueDetails` of the Java core.

use crate::Severity;

/// The layer (validation library) a finding comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ValidationLayer {
    Input,
    Ddd,
    Phive,
    FrCtc,
    FrRfeXsd,
    FrRfeProfile,
    FrRfe,
    FrRfeExtended,
    FrRfeWarning,
    /// The content rules of e-Rechnung.gv.at, the Austrian public sector's portal, for ebInterface.
    AtGov,
    /// The checks of the Sistema di Interscambio, for FatturaPA.
    ItSdi,
    /// The checks of KSeF, for the Polish structured invoice.
    PlKsef,
    Kaltblut,
    Mustang,
    Xml,
    Save,
}

impl ValidationLayer {
    pub fn name(self) -> &'static str {
        match self {
            ValidationLayer::Input => "INPUT",
            ValidationLayer::Ddd => "DDD",
            ValidationLayer::Phive => "PHIVE",
            ValidationLayer::FrCtc => "FR_CTC",
            ValidationLayer::FrRfeXsd => "FR_RFE_XSD",
            ValidationLayer::FrRfeProfile => "FR_RFE_PROFILE",
            ValidationLayer::FrRfe => "FR_RFE",
            ValidationLayer::FrRfeExtended => "FR_RFE_EXTENDED",
            ValidationLayer::FrRfeWarning => "FR_RFE_WARNING",
            ValidationLayer::AtGov => "AT_GOV",
            ValidationLayer::ItSdi => "IT_SDI",
            ValidationLayer::PlKsef => "PL_KSEF",
            ValidationLayer::Kaltblut => "KALTBLUT",
            ValidationLayer::Mustang => "MUSTANG",
            ValidationLayer::Xml => "XML",
            ValidationLayer::Save => "SAVE",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            ValidationLayer::FrCtc => "France CTC (phive)",
            ValidationLayer::FrRfeXsd => "FNFE XSD",
            ValidationLayer::FrRfeProfile => "FNFE profile",
            ValidationLayer::FrRfe => "FNFE French reform",
            ValidationLayer::FrRfeExtended => "FNFE EXTENDED profile",
            ValidationLayer::FrRfeWarning => "FNFE French reform warning",
            ValidationLayer::AtGov => "e-Rechnung.gv.at (Fakt-utils)",
            ValidationLayer::ItSdi => "SdI (Fakt-utils)",
            ValidationLayer::PlKsef => "KSeF (Fakt-utils)",
            ValidationLayer::Kaltblut => "Kaltblut",
            other => other.name(),
        }
    }
}

/// Technical details a validation engine gives for a finding.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssueDetails {
    /// The source document or system id used during validation.
    pub source_location: String,
    /// The failed Schematron test.
    pub test: String,
    /// The error level the engine gave, or the Schematron role.
    pub role: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidationIssue {
    pub severity: Severity,
    pub layer: ValidationLayer,
    pub code: String,
    pub message: String,
    pub location: String,
    pub artefact: String,
    pub details: IssueDetails,
    pub guidance: String,
}

impl ValidationIssue {
    pub fn fatal(&self) -> bool {
        self.severity == Severity::Fatal
    }
    pub fn error(&self) -> bool {
        self.severity == Severity::Error
    }
    pub fn blocking(&self) -> bool {
        self.severity.is_blocking()
    }
    pub fn warning(&self) -> bool {
        self.severity == Severity::Warning
    }

    /// A finding with no artefact, details or guidance (the Java five-argument constructor).
    pub fn new(severity: Severity, layer: ValidationLayer, code: &str, message: &str, location: &str) -> ValidationIssue {
        ValidationIssue {
            severity,
            layer,
            code: code.into(),
            message: message.into(),
            location: location.into(),
            artefact: String::new(),
            details: IssueDetails::default(),
            guidance: String::new(),
        }
    }

    /// `ValidationIssue.displayLocation`: the location, or what the finding is about when the
    /// location is empty or only names the source document.
    pub fn display_location(&self) -> String {
        let value = crate::anonymize::strip(&self.location);
        if value.is_empty() {
            return self.default_context().into();
        }
        if is_source_document_location(value) {
            return self.source_document_context(value);
        }
        value.to_string()
    }

    fn default_context(&self) -> &'static str {
        match self.layer {
            ValidationLayer::Input => "Input document",
            ValidationLayer::Xml => "XML document",
            ValidationLayer::Ddd => "Document profile",
            ValidationLayer::Phive => "Validation rule",
            ValidationLayer::FrCtc => "France CTC rule",
            ValidationLayer::FrRfeXsd => "Official FNFE structural schema",
            ValidationLayer::FrRfeProfile | ValidationLayer::FrRfeExtended => "Official FNFE profile artefact",
            ValidationLayer::FrRfe | ValidationLayer::FrRfeWarning => "Official FNFE French reform artefact",
            ValidationLayer::AtGov => "Austrian public sector rule",
            ValidationLayer::ItSdi => "SdI check",
            ValidationLayer::PlKsef => "KSeF check",
            ValidationLayer::Kaltblut => "Hybrid PDF check",
            ValidationLayer::Mustang => "Mustang report",
            ValidationLayer::Save => "Save operation",
        }
    }

    fn source_document_context(&self, value: &str) -> String {
        match self.layer {
            ValidationLayer::Kaltblut | ValidationLayer::Mustang => {
                if value.to_lowercase().ends_with(".pdf") { "PDF / embedded XML check" } else { "XML format check" }.into()
            }
            ValidationLayer::Phive => self.phive_rule_context(),
            ValidationLayer::FrCtc => {
                let bt = first_match(&BUSINESS_TERM, &[&self.code, &self.message]);
                if !bt.is_empty() {
                    format!("Business term {bt}")
                } else if !self.artefact.trim().is_empty() {
                    self.artefact.clone()
                } else {
                    "France CTC rule".into()
                }
            }
            ValidationLayer::FrRfeXsd
            | ValidationLayer::FrRfeProfile
            | ValidationLayer::FrRfe
            | ValidationLayer::FrRfeExtended
            | ValidationLayer::FrRfeWarning => {
                let bt = first_match(&BUSINESS_TERM, &[&self.code, &self.message]);
                if !bt.is_empty() {
                    format!("Business term {bt}")
                } else if self.code.to_uppercase().starts_with("BR-FR-") {
                    "France RFE rule".into()
                } else if !self.artefact.trim().is_empty() {
                    self.artefact.clone()
                } else {
                    "Official FNFE validation artefact".into()
                }
            }
            ValidationLayer::Xml => "XML document".into(),
            ValidationLayer::Ddd => "Document profile".into(),
            _ => value.into(),
        }
    }

    fn phive_rule_context(&self) -> String {
        let bt = first_match(&BUSINESS_TERM, &[&self.code, &self.message]);
        if !bt.is_empty() {
            return format!("Business term {bt}");
        }
        let iso = first_match(&ISO_CODE_LIST, &[&self.message, &self.code]);
        if !iso.is_empty() {
            return format!("Code list {}", iso.replace("ISO code list ", "ISO "));
        }
        let code = self.code.to_uppercase();
        if code == XSD_CODE {
            "XML schema"
        } else if code.starts_with("BR-CL-") {
            "Code list rule"
        } else if code.starts_with("BR-FR-") {
            "France CTC rule"
        } else if code.starts_with("BR-") {
            "Business rule"
        } else {
            "Validation rule"
        }
        .into()
    }
}

static BUSINESS_TERM: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)(?-u:\b)BT-[0-9]+(?-u:\b)").unwrap());
static ISO_CODE_LIST: std::sync::LazyLock<regex::Regex> =
    std::sync::LazyLock::new(|| regex::Regex::new(r"(?i)(?-u:\b)ISO(?: code list)? [0-9]{3,5}(?:-[0-9]+)?(?-u:\b)").unwrap());

fn first_match(re: &regex::Regex, values: &[&str]) -> String {
    values.iter().find_map(|v| re.find(v).map(|m| m.as_str().to_string())).unwrap_or_default()
}

fn is_source_document_location(value: &str) -> bool {
    let name = value.replace('\\', "/");
    let name = name.rsplit('/').next().unwrap_or("").to_lowercase();
    name.ends_with(".pdf") || name.ends_with(".xml")
}

/// Code of an XML Schema error, which names no rule of its own.
pub const XSD_CODE: &str = "XSD";
/// Code of the finding that says a layer's business rules were skipped after an XSD error.
pub const RULES_NOT_RUN_CODE: &str = "RULES-NOT-RUN";
/// Code of the warning that only the EN 16931 rules ran, because the app has no rule set for the invoice's own
/// specification. The message ends with that specification (BT-24).
pub const BASE_RULES_ONLY_CODE: &str = "EN16931-RULES-ONLY";

#[derive(Debug, Clone, Default)]
pub struct ValidationReport {
    issues: Vec<ValidationIssue>,
    /// The rules that were run: see [`crate::registry::RuleSetVersions::add_to`].
    pub(crate) rule_set: Option<crate::registry::RuleSetVersions>,
}

impl ValidationReport {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, severity: Severity, layer: ValidationLayer, code: &str, message: &str, location: &str) {
        self.add_full(severity, layer, code, message, location, "", IssueDetails::default());
    }

    pub fn add_with_artefact(&mut self, severity: Severity, layer: ValidationLayer, code: &str, message: &str, location: &str, artefact: &str) {
        self.add_full(severity, layer, code, message, location, artefact, IssueDetails::default());
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_full(&mut self, severity: Severity, layer: ValidationLayer, code: &str, message: &str, location: &str, artefact: &str, details: IssueDetails) {
        self.issues.push(ValidationIssue {
            severity,
            layer,
            code: code.to_string(),
            message: message.to_string(),
            location: location.to_string(),
            artefact: artefact.to_string(),
            details,
            guidance: String::new(),
        });
    }

    pub fn add_all(&mut self, other: ValidationReport) {
        self.issues.extend(other.issues);
        self.rule_set = self.rule_set.take().or(other.rule_set);
    }

    pub fn issues(&self) -> &[ValidationIssue] {
        &self.issues
    }

    /// The document has another name by now: the findings about the file that `is_it` tells by its name, in
    /// whatever folder, are about `to` from here on.
    pub fn rename_source(&mut self, is_it: impl Fn(&str) -> bool, to: &str) {
        let is_it = |place: &str| std::path::Path::new(place).file_name().and_then(|name| name.to_str()).is_some_and(&is_it);
        for issue in &mut self.issues {
            for place in [&mut issue.location, &mut issue.details.source_location] {
                if !place.starts_with("/*") && is_it(place) {
                    *place = to.to_string();
                }
            }
        }
    }

    pub fn is_empty(&self) -> bool {
        self.issues.is_empty()
    }

    pub fn fatal_count(&self) -> usize {
        self.issues.iter().filter(|i| i.fatal()).count()
    }
    pub fn error_count(&self) -> usize {
        self.issues.iter().filter(|i| i.error()).count()
    }
    pub fn blocking_count(&self) -> usize {
        self.issues.iter().filter(|i| i.blocking()).count()
    }
    pub fn warning_count(&self) -> usize {
        self.issues.iter().filter(|i| i.warning()).count()
    }
    pub fn has_blocking_errors(&self) -> bool {
        self.issues.iter().any(ValidationIssue::blocking)
    }

    pub fn summary(&self) -> String {
        format!("{} fatal errors, {} errors, {} warnings", self.fatal_count(), self.error_count(), self.warning_count())
    }

    /// Adds the OK finding to a report that has none.
    pub fn add_ok_if_empty(&mut self) {
        if self.issues.is_empty() {
            self.add(Severity::Ok, ValidationLayer::Phive, "OK", "No validation issues found.", "");
        }
    }
}
