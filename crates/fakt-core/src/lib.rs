//! Core logic of fakt-utils, ported from the Java module `facturx-core`.

use std::fmt;

#[macro_use]
mod message;
pub use message::{CoreMessage, MessageCode};

pub mod analyze;
pub mod anonymize;
pub mod atomic;
pub mod convert;
pub mod date;
pub mod decimal;
pub mod document;
pub mod dom;
pub mod facturx_pdf;
pub mod identity;
pub mod pdf;
pub mod pdf_repair;
pub mod pdf_save;
pub mod peppol;
pub mod peppol_directory;
pub mod peppol_network;
pub mod peppol_tls;
pub mod pint;
pub mod registry;
pub mod sysfonts;
#[rustfmt::skip]
pub mod encodings;
pub mod report;
pub mod target;
pub mod test_invoice;
pub mod update_check;
pub mod validate;
pub mod visualize;
pub mod xml;

pub use report::{IssueDetails, ValidationIssue, ValidationLayer, ValidationReport};
pub use validate::{ValidationProfile, validate_xml};

/// Severity of a validation finding, as in the Java `Severity` enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    Ok,
    Info,
    Warning,
    Error,
    Fatal,
}

impl Severity {
    /// `ERROR` and `FATAL` block a strict save.
    pub fn is_blocking(self) -> bool {
        matches!(self, Severity::Error | Severity::Fatal)
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Ok => "OK",
            Severity::Info => "INFO",
            Severity::Warning => "WARNING",
            Severity::Error => "ERROR",
            Severity::Fatal => "FATAL",
        })
    }
}

/// Errors the core reports to its callers.
#[derive(Debug, thiserror::Error)]
pub enum FaktError {
    /// A failure the app reports to the user as is (the Java `FacturxException`).
    #[error("{0}")]
    Facturx(CoreMessage),
    #[error("{0}")]
    Usage(String),
    /// A save that failed only because the source PDF's digital signature cannot survive the
    /// re-embedding (the Java `SignedPdfSaveException`): the app may then offer an unsigned copy.
    #[error("{message}")]
    SignedPdfSave { source_pdf: std::path::PathBuf, report: Box<report::ValidationReport>, message: String },
    #[error("not implemented yet: {0}")]
    NotImplemented(&'static str),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, FaktError>;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// The version as the Rust app shows it: the Java app's number with an R in front, such as R2.4.9.
pub const DISPLAY_VERSION: &str = concat!("R", env!("CARGO_PKG_VERSION"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocking_severities() {
        assert!(Severity::Fatal.is_blocking());
        assert!(Severity::Error.is_blocking());
        assert!(!Severity::Warning.is_blocking());
        assert!(!Severity::Info.is_blocking());
    }
}
