//! What is worked out about a text in the background: what it says, its findings, and its picture as a PDF.

use crate::background::guarded;
use crate::files;
use crate::findings::Findings;
use crate::session::Ticket;
use crate::why::Why;
use fakt_core::analyze::{XmlInvoiceAnalysis, analyze_xml};
use fakt_core::document::{FacturxDocument, InvoiceSourceType, summarize};
use fakt_core::identity::HybridIdentity;
use fakt_core::pdf::LoadedPdf;
use fakt_core::validate::{ValidationProfile, validate_xml_of_until};
use fakt_core::xml::ByteOrderMark;
use fakt_core::{dom, report::ValidationReport};
use fakt_views::Language;
use fakt_views::actions::Syntax;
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
#[derive(Clone, Default)]
pub struct Facts {
    /// Nothing when the XML was never well-formed.
    pub analysis: Option<XmlInvoiceAnalysis>,
    /// The XML is not well-formed now; the rest is about the text as it last was.
    pub is_broken: bool,
    /// What the file is, such as "Factur-X / ZUGFeRD hybrid PDF", as the overview takes it.
    pub format: &'static str,
    /// The Peppol identifiers it goes under. Empty when it has none.
    pub document_type: String,
    pub process: String,
}

impl Facts {
    /// `made` is what the app converted it to, for an invoice that was not opened.
    pub fn of(xml: &[u8], pdf: Option<&LoadedPdf>, made: Option<Syntax>) -> Facts {
        let Ok(mut analysis) = analyze_xml(xml) else { return Facts { is_broken: true, ..Facts::default() } };
        let source = pdf.map(|pdf| {
            if let Ok(summary) = summarize(xml, &pdf.inspection.hybrid) {
                analysis.summary = summary;
            }
            FacturxDocument {
                source_path: pdf.path.clone(),
                source_type: InvoiceSourceType::Pdf,
                pdf_page_count: pdf.inspection.page_count,
                original_xml: xml.to_vec(),
                xml_text: String::new(),
                summary: analysis.summary.clone(),
                validation_report: Default::default(),
            }
        });
        let format = match (&source, made) {
            (Some(pdf), _) => pdf.format_name(),
            (None, Some(Syntax::Cii)) => "CII XML",
            (None, Some(Syntax::Ubl)) => "UBL XML",
            (None, None) => "Standalone XML",
        };
        // The language is only for a name that is not kept.
        let route = fakt_views::peppol_view::invoice(Default::default(), &analysis, source.as_ref());
        let (document_type, process) = route.map(|r| (r.document_type, r.process)).unwrap_or_default();
        Facts { analysis: Some(analysis), is_broken: false, format, document_type, process }
    }

    /// A life-cycle message. It has rules only in the France CTC set, and no picture.
    pub fn is_cdar(&self) -> bool {
        self.analysis.as_ref().is_some_and(|a| a.cdar)
    }

    /// Visualize from XML draws invoices, so not a CDAR message, and of a national format the versions it knows.
    pub fn is_drawable(&self) -> bool {
        !self.is_cdar() && self.analysis.as_ref().is_none_or(|a| a.unknown_version().is_none())
    }

    /// Those it is checked by when the user chose none.
    pub fn rules(&self) -> Rules {
        let profile = if self.is_cdar() { ValidationProfile::FranceCtc } else { ValidationProfile::Default };
        Rules { profile, ..Rules::default() }
    }

    /// Nothing unless the text is a readable invoice now.
    pub fn syntax(&self) -> Option<Syntax> {
        let a = self.analysis.as_ref().filter(|a| !self.is_broken && !a.cdar)?;
        if a.cii { Some(Syntax::Cii) } else { a.ubl.then_some(Syntax::Ubl) }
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
    /// What the app converted it to; nothing for the opened invoice.
    pub made: Option<Syntax>,
    /// The text is not what the file has.
    pub changed: bool,
    /// Of the texts made about it.
    pub language: Language,
}

impl Snapshot {
    pub fn bytes(&self) -> Result<Vec<u8>, Why> {
        files::to_bytes(&self.text, self.mark)
    }

    /// Checks what Save would write. A PDF nobody edited is checked as a whole; an edited one is only its
    /// text until it is saved. `None` when it was stopped.
    pub fn validate(&self, rules: &Rules, stop: &dyn Fn() -> bool) -> Option<Result<Findings, Why>> {
        guarded(|| {
            let report = match &self.pdf {
                Some(pdf) if !self.changed => pdf.validate_until(rules.profile, &rules.version, stop)?,
                _ => match self.xml_report(rules, stop)? {
                    Ok(report) => report,
                    Err(why) => return Some(Err(why)),
                },
            };
            Findings::new(report, &self.text, self.language, stop).map(Ok)
        })
        .unwrap_or_else(|why| Some(Err(why)))
    }

    fn xml_report(&self, rules: &Rules, stop: &dyn Fn() -> bool) -> Option<Result<ValidationReport, Why>> {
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
    pub fn validate_for_save(&self, stop: &dyn Fn() -> bool) -> Option<Result<Findings, Why>> {
        guarded(|| match self.xml_report(&Rules::default(), stop)? {
            Ok(report) => Findings::new(report, &self.text, self.language, stop).map(Ok),
            Err(why) => Some(Err(why)),
        })
        .unwrap_or_else(|why| Some(Err(why)))
    }

    pub fn facts(&self) -> Facts {
        let facts = guarded(|| self.bytes().map(|xml| Facts::of(&xml, self.pdf.as_deref(), self.made))).and_then(|facts| facts);
        facts.unwrap_or_else(|_| Facts { is_broken: true, ..Facts::default() })
    }

    /// Draws the invoice as a PDF.
    pub fn visualize(&self) -> Result<Vec<u8>, Why> {
        guarded(|| Ok(fakt_core::visualize::visualize_in(&self.bytes()?, self.language.of_pages())?))?
    }

    /// The text with each element on a line of its own, indented.
    pub fn format(&self) -> Result<String, Why> {
        guarded(|| {
            let text = dom::pretty_print_xml(&self.bytes()?)?;
            Ok(match self.mark {
                // It says that it is UTF-8, which the file is not.
                mark if mark.is_utf16() => text.replacen("encoding=\"UTF-8\"", "encoding=\"UTF-16\"", 1),
                _ => text,
            })
        })?
    }
}
