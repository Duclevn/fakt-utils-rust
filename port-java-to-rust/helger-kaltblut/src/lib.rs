//! Port of Helger's Kaltblut: reads hybrid Factur-X / ZUGFeRD PDFs (XMP metadata, the /AF
//! invoice file, attachments) and applies the BR-HYBRID rules, plus a subset of veraPDF's
//! PDF/A-3 checks.
//!
//! Upstream version: see `port-java-to-rust/UPSTREAM.toml`.

pub mod context;
pub mod document;
pub mod format;
pub mod java_map;
pub mod model;
pub mod pdf;
pub mod pdfa;
pub mod pdfa_content;
pub mod pdfa_model;
pub mod pdfa_rules;
pub mod text;
pub mod validator;

pub use document::HybridDocument;
pub use model::*;
pub use validator::{validate, HybridFinding, LayerKind, RuleSet, Settings, Severity, ValidationLayer};

/// `HybridExtractor.extractInvoiceXml`: the bytes of the attachment the metadata names as the
/// invoice, if any. The error is an `IOException`'s message.
pub fn extract_invoice_xml(pdf: &[u8], limits: HybridLimits) -> Result<Option<Vec<u8>>, String> {
    let mut doc = HybridDocument::open(pdf, limits)?;
    Ok(doc.list_attachments()?.into_iter().find(|a| a.is_invoice_xml).map(|a| a.bytes))
}
