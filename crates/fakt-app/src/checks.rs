//! What is worked out about a text in the background: its findings, and its picture as a PDF.

use crate::background::guarded;
use crate::files;
use crate::findings::Findings;
use crate::session::Ticket;
use fakt_core::analyze::is_cdar_syntax;
use fakt_core::document::{InvoiceSummary, summarize};
use fakt_core::identity::HybridIdentity;
use fakt_core::pdf::LoadedPdf;
use fakt_core::validate::{ValidationProfile, validate_xml_of_until};
use fakt_core::xml::ByteOrderMark;
use std::sync::Arc;

/// Which rules an invoice is checked with.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Rules {
    pub profile: ValidationProfile,
    /// Empty for the newest.
    pub version: String,
}

impl Default for Rules {
    fn default() -> Self {
        Rules { profile: ValidationProfile::Default, version: String::new() }
    }
}

/// What the invoice says about itself.
#[derive(Default)]
pub struct Facts {
    /// Nothing when the XML is not well-formed.
    pub summary: Option<InvoiceSummary>,
    /// A life-cycle message. It has rules only in the France CTC set, and no picture.
    pub is_cdar: bool,
}

impl Facts {
    pub fn of(xml: &[u8], pdf: Option<&LoadedPdf>) -> Facts {
        let hybrid = pdf.map(|p| p.inspection.hybrid.clone()).unwrap_or_default();
        Facts { summary: summarize(xml, &hybrid).ok(), is_cdar: is_cdar_syntax(xml) }
    }
}

/// A document's text at one moment, for work in the background.
pub struct Snapshot {
    pub ticket: Ticket,
    pub text: String,
    pub mark: ByteOrderMark,
    /// The file's name, as findings state it.
    pub name: String,
    /// The PDF the text came from.
    pub pdf: Option<Arc<LoadedPdf>>,
    /// The text is not what the file has.
    pub changed: bool,
}

impl Snapshot {
    pub fn bytes(&self) -> Result<Vec<u8>, String> {
        files::to_bytes(&self.text, self.mark)
    }

    /// Checks what Save would write. A PDF nobody edited is checked as a whole; an edited one is only its
    /// text until it is saved. `None` when it was stopped.
    pub fn validate(&self, rules: &Rules, stop: &dyn Fn() -> bool) -> Option<Result<Findings, String>> {
        guarded(|| {
            let report = match &self.pdf {
                Some(pdf) if !self.changed => pdf.validate_until(rules.profile, &rules.version, stop)?,
                _ => match self.xml_report(rules, stop)? {
                    Ok(report) => report,
                    Err(why) => return Some(Err(why)),
                },
            };
            Findings::new(&report, &self.text, stop).map(Ok)
        })
        .unwrap_or_else(|why| Some(Err(why)))
    }

    fn xml_report(&self, rules: &Rules, stop: &dyn Fn() -> bool) -> Option<Result<fakt_core::report::ValidationReport, String>> {
        let bytes = match self.bytes() {
            Ok(bytes) => bytes,
            Err(why) => return Some(Err(why)),
        };
        let none = HybridIdentity::default();
        let hybrid = self.pdf.as_ref().map_or(&none, |pdf| &pdf.inspection.hybrid);
        validate_xml_of_until(&bytes, &self.name, hybrid, rules.profile, &rules.version, stop).map(Ok)
    }

    /// The check before a save: the XML alone, with the newest standard rules.
    /// `None` when it was stopped.
    pub fn validate_for_save(&self, stop: &dyn Fn() -> bool) -> Option<Result<Findings, String>> {
        guarded(|| match self.xml_report(&Rules::default(), stop)? {
            Ok(report) => Findings::new(&report, &self.text, stop).map(Ok),
            Err(why) => Some(Err(why)),
        })
        .unwrap_or_else(|why| Some(Err(why)))
    }

    pub fn facts(&self) -> Facts {
        guarded(|| self.bytes().map(|xml| Facts::of(&xml, self.pdf.as_deref()))).flatten().unwrap_or_default()
    }

    /// Draws the invoice as a PDF.
    pub fn visualize(&self) -> Result<Vec<u8>, String> {
        guarded(|| fakt_core::visualize::visualize_xml_into_pdf(&self.bytes()?).map_err(|e| e.to_string()))?
    }
}
