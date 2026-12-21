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
}

/// Code of an XML Schema error, which names no rule of its own.
pub const XSD_CODE: &str = "XSD";
/// Code of the finding that says a layer's business rules were skipped after an XSD error.
pub const RULES_NOT_RUN_CODE: &str = "RULES-NOT-RUN";

#[derive(Debug, Clone, Default)]
pub struct ValidationReport {
    issues: Vec<ValidationIssue>,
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
    pub fn add_full(
        &mut self,
        severity: Severity,
        layer: ValidationLayer,
        code: &str,
        message: &str,
        location: &str,
        artefact: &str,
        details: IssueDetails,
    ) {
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
    }

    pub fn issues(&self) -> &[ValidationIssue] {
        &self.issues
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
