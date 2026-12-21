//! Opening an invoice and summarizing it: `FacturxXmlSupport.open`/`summarize`,
//! `FacturxDocument` and `InvoiceSummary` of the Java core (XML so far).

use std::path::{Path, PathBuf};

use crate::identity::{self, HybridIdentity};
use crate::report::ValidationReport;
use crate::validate::{self, ValidationProfile};
use crate::xml::{self, XmlDocument, MAX_XML_BYTES};
use crate::{FaktError, Result};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InvoiceSummary {
    pub invoice_id: String,
    pub type_code: String,
    pub issue_date: String,
    pub seller_name: String,
    pub buyer_name: String,
    pub currency: String,
    pub line_count: usize,
    pub tax_total: String,
    pub grand_total: String,
    pub due_payable: String,
    pub guideline_id: String,
    pub syntax_id: String,
    pub profile_name: String,
    pub ves_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InvoiceSourceType {
    Xml,
    Pdf,
}

impl InvoiceSourceType {
    pub fn name(self) -> &'static str {
        match self {
            InvoiceSourceType::Xml => "XML",
            InvoiceSourceType::Pdf => "PDF",
        }
    }
}

/// An opened invoice.
#[derive(Debug, Clone)]
pub struct FacturxDocument {
    pub source_path: PathBuf,
    pub source_type: InvoiceSourceType,
    pub pdf_page_count: usize,
    pub original_xml: Vec<u8>,
    /// The XML as the editor shows it: parsed and written again, as the Java `XmlSupport.decode`.
    pub xml_text: String,
    pub summary: InvoiceSummary,
    pub validation_report: ValidationReport,
}

impl FacturxDocument {
    pub fn format_name(&self) -> &'static str {
        if self.source_type == InvoiceSourceType::Xml {
            return "Standalone XML";
        }
        let p = &self.summary.profile_name;
        if p.starts_with("Factur-X") {
            "Factur-X / ZUGFeRD hybrid PDF"
        } else if p.starts_with("ZUGFeRD") {
            "ZUGFeRD hybrid PDF"
        } else if p.starts_with("XRechnung") {
            "XRechnung hybrid PDF"
        } else {
            "Hybrid PDF invoice"
        }
    }
}

pub(crate) const OPEN_HINT: &str = "Open a Factur-X .pdf file or a standalone .xml invoice using CII or UBL syntax.";

pub(crate) fn has_extension(p: &Path, ext: &str) -> bool {
    p.file_name().map(|n| n.to_string_lossy().to_lowercase().ends_with(ext)).unwrap_or(false)
}

/// Opens an invoice and, when `validate`, validates it with the default profile.
pub fn open(invoice: &Path, validate: bool) -> Result<FacturxDocument> {
    let source = std::path::absolute(invoice).unwrap_or_else(|_| invoice.to_path_buf());
    match std::fs::metadata(&source) {
        Ok(m) if m.is_file() => {
            if m.len() > xml::MAX_SOURCE_FILE_BYTES {
                return Err(FaktError::Facturx(format!(
                    "Invoice file exceeds the {} MiB limit.",
                    xml::MAX_SOURCE_FILE_BYTES / (1024 * 1024)
                )));
            }
        }
        _ => {
            return Err(FaktError::Facturx(format!("Invoice file does not exist or is not a regular file: {}", source.display())));
        }
    }
    if has_extension(&source, ".pdf") {
        let inspection = crate::pdf::inspect_pdf(&source)?;
        let bytes = crate::pdf::extract_primary_xml(&source)?;
        let summary = summarize(&bytes, &inspection.hybrid)?;
        let report = if validate {
            crate::pdf::validate_pdf(&source, ValidationProfile::Default, "", Some(&inspection), Some(&bytes))
        } else {
            ValidationReport::new()
        };
        return Ok(FacturxDocument {
            source_path: source,
            source_type: InvoiceSourceType::Pdf,
            pdf_page_count: inspection.page_count,
            xml_text: crate::dom::reserialize(&bytes, false)?,
        original_xml: bytes,
            summary,
            validation_report: report,
        });
    }
    if !has_extension(&source, ".xml") {
        return Err(FaktError::Facturx(OPEN_HINT.into()));
    }
    let bytes = xml::read_xml_file(&source)?;
    let summary = summarize(&bytes, &HybridIdentity::default())?;
    let name = source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let report = if validate {
        validate::validate_xml(&bytes, &name, ValidationProfile::Default, "")
    } else {
        ValidationReport::new()
    };
    Ok(FacturxDocument {
        source_path: source,
        source_type: InvoiceSourceType::Xml,
        pdf_page_count: 0,
        xml_text: crate::dom::reserialize(&bytes, false)?,
        original_xml: bytes,
        summary,
        validation_report: report,
    })
}

/// The key facts of invoice XML (CII or UBL).
pub fn summarize(bytes: &[u8], hybrid: &HybridIdentity) -> Result<InvoiceSummary> {
    if bytes.len() > MAX_XML_BYTES {
        return Err(FaktError::Facturx(format!("XML content exceeds the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024))));
    }
    let parsed = XmlDocument::parse(bytes)?;
    Ok(summarize_doc(parsed.doc(), hybrid))
}

/// [`summarize`] of a parsed document.
pub fn summarize_doc<'d>(doc: &'d roxmltree::Document<'d>, hybrid: &HybridIdentity) -> InvoiceSummary {
    let id = identity::document_identity(doc, hybrid);
    let first = |exprs: &[&str]| -> String {
        exprs.iter().map(|e| xml::text(doc, e)).find(|v| !v.is_empty()).unwrap_or_default()
    };
    InvoiceSummary {
        invoice_id: first(&[
            "//*[local-name()='ExchangedDocument']/*[local-name()='ID']",
            "/*[local-name()='Invoice']/*[local-name()='ID']",
            "/*[local-name()='CreditNote']/*[local-name()='ID']",
        ]),
        type_code: first(&[
            "//*[local-name()='ExchangedDocument']/*[local-name()='TypeCode']",
            "/*[local-name()='Invoice']/*[local-name()='InvoiceTypeCode']",
            "/*[local-name()='CreditNote']/*[local-name()='CreditNoteTypeCode']",
        ]),
        issue_date: first(&[
            "//*[local-name()='IssueDateTime']//*[local-name()='DateTimeString']",
            "/*[local-name()='Invoice']/*[local-name()='IssueDate']",
            "/*[local-name()='CreditNote']/*[local-name()='IssueDate']",
        ]),
        seller_name: first(&[
            "//*[local-name()='SellerTradeParty']/*[local-name()='Name']",
            "//*[local-name()='AccountingSupplierParty']//*[local-name()='PartyName']/*[local-name()='Name']",
            "//*[local-name()='AccountingSupplierParty']//*[local-name()='PartyLegalEntity']/*[local-name()='RegistrationName']",
        ]),
        buyer_name: first(&[
            "//*[local-name()='BuyerTradeParty']/*[local-name()='Name']",
            "//*[local-name()='AccountingCustomerParty']//*[local-name()='PartyName']/*[local-name()='Name']",
            "//*[local-name()='AccountingCustomerParty']//*[local-name()='PartyLegalEntity']/*[local-name()='RegistrationName']",
        ]),
        currency: first(&["//*[local-name()='InvoiceCurrencyCode']", "//*[local-name()='DocumentCurrencyCode']"]),
        line_count: xml::count(doc, "count(//*[local-name()='IncludedSupplyChainTradeLineItem'])")
            .max(xml::count(doc, "count(//*[local-name()='InvoiceLine' or local-name()='CreditNoteLine'])")),
        tax_total: first(&["//*[local-name()='TaxTotalAmount']", "//*[local-name()='TaxTotal']/*[local-name()='TaxAmount']"]),
        // UBL BT-112 is the tax-inclusive total; PayableAmount (BT-115) is the due amount below.
        grand_total: first(&["//*[local-name()='GrandTotalAmount']", "//*[local-name()='LegalMonetaryTotal']/*[local-name()='TaxInclusiveAmount']"]),
        due_payable: first(&["//*[local-name()='DuePayableAmount']", "//*[local-name()='LegalMonetaryTotal']/*[local-name()='PayableAmount']"]),
        guideline_id: identity::summarize_guideline(doc),
        syntax_id: id.syntax_id,
        profile_name: id.profile_name,
        ves_id: id.ves_id,
    }
}

/// `saveXmlWithoutValidation`: writes `xml` to `output` through a temporary sibling file and a
/// rename, and returns the absolute path written.
pub fn save_xml_without_validation(output: &Path, xml: &[u8]) -> Result<std::path::PathBuf> {
    let target = std::path::absolute(output).unwrap_or_else(|_| output.to_path_buf());
    let wrap = |e: std::io::Error| FaktError::Facturx(format!("Could not save XML file: {e}"));
    if xml.len() > MAX_XML_BYTES {
        return Err(FaktError::Facturx(format!(
            "Could not save XML file: XML content exceeds the {} MiB limit.",
            MAX_XML_BYTES / (1024 * 1024)
        )));
    }
    let parent = target.parent().map(Path::to_path_buf).unwrap_or_else(|| std::path::PathBuf::from("."));
    std::fs::create_dir_all(&parent).map_err(wrap)?;
    let temp = parent.join(format!(".facturx-save-{}-{}.xml", std::process::id(), unique_suffix()));
    let staged = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        f.write_all(xml)?;
        f.sync_all()?;
        if f.metadata()?.len() != xml.len() as u64 {
            return Err(std::io::Error::other("Staged XML file size does not match the input."));
        }
        Ok(())
    })();
    if let Err(e) = staged.and_then(|_| crate::atomic::replace(&temp, &target)) {
        let _ = std::fs::remove_file(&temp);
        return Err(wrap(e));
    }
    Ok(target)
}

fn unique_suffix() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
}

/// `FacturxService.saveInvoice` with the strict options: the edited XML into the document's own
/// file, a PDF or an XML file.
pub fn save_invoice(document: &FacturxDocument, edited_xml: &[u8]) -> Result<crate::pdf_save::SaveResult> {
    save_invoice_with(document, edited_xml, crate::pdf_save::SaveOptions::STRICT)
}

/// `FacturxService.saveInvoice` with `options`.
pub fn save_invoice_with(document: &FacturxDocument, edited_xml: &[u8], options: crate::pdf_save::SaveOptions) -> Result<crate::pdf_save::SaveResult> {
    match document.source_type {
        InvoiceSourceType::Pdf => crate::pdf_save::overwrite_pdf(&document.source_path, edited_xml, options),
        InvoiceSourceType::Xml => overwrite_xml(&document.source_path, edited_xml, options),
    }
}

/// `FacturxXmlSupport.overwriteXml`: validates the edited XML and writes it over `target`.
pub fn overwrite_xml(target: &Path, edited_xml: &[u8], options: crate::pdf_save::SaveOptions) -> Result<crate::pdf_save::SaveResult> {
    overwrite_xml_with(target, edited_xml, options, Some(|xml: &[u8], system_id: &str| Some(validate::validate_xml(xml, system_id, ValidationProfile::Default, ""))))
}

/// `FacturxXmlSupport.overwriteXml` with an `XmlSaveValidator`: the validator sees the bytes that
/// are written, and its report decides whether they are.
pub fn overwrite_xml_with(
    target: &Path,
    edited_xml: &[u8],
    options: crate::pdf_save::SaveOptions,
    validator: Option<impl FnOnce(&[u8], &str) -> Option<ValidationReport>>,
) -> Result<crate::pdf_save::SaveResult> {
    let Some(validator) = validator else {
        return Err(FaktError::Facturx("An XML save validator is required.".into()));
    };
    require_xml_within_limit(edited_xml)?;
    let name = target.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let Some(report) = validator(edited_xml, &name) else {
        return Err(FaktError::Facturx("Cannot save: XML validation produced no report.".into()));
    };
    if !crate::pdf_save::can_proceed(&report, options) {
        return Err(FaktError::Facturx(format!("Cannot save: XML validation failed. {}", report.summary())));
    }
    let wrote = save_xml_without_validation(target, edited_xml).map_err(|e| match e {
        FaktError::Facturx(m) => FaktError::Facturx(m.replacen("Could not save XML file", "Could not overwrite XML file", 1)),
        other => other,
    })?;
    Ok(crate::pdf_save::SaveResult { output_path: wrote, report })
}

/// `FacturxService.saveXml`: validates `xml` with `profile` and writes it to `output`.
pub fn save_xml(output: &Path, xml: &[u8], options: crate::pdf_save::SaveOptions, profile: ValidationProfile) -> Result<crate::pdf_save::SaveResult> {
    require_xml_within_limit(xml)?;
    let name = output.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let report = validate::validate_xml(xml, &name, profile, "");
    if !crate::pdf_save::can_proceed(&report, options) {
        return Err(FaktError::Facturx(format!("Cannot save: XML validation failed. {}", report.summary())));
    }
    let wrote = save_xml_without_validation(output, xml)?;
    Ok(crate::pdf_save::SaveResult { output_path: wrote, report })
}

/// `FacturxService.requireXmlWithinLimit`: the bytes back, or the limit's error.
pub fn require_xml_within_limit(bytes: &[u8]) -> Result<&[u8]> {
    if bytes.len() > MAX_XML_BYTES {
        return Err(FaktError::Facturx(format!("XML content exceeds the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024))));
    }
    Ok(bytes)
}

/// `FacturxService.publishStagedFile`: moves an already validated staged file onto `target`; the
/// previous contents of `target` are put back when that fails.
pub fn publish_staged_file(staged: &Path, target: &Path) -> Result<()> {
    crate::atomic::replace(staged, target).map_err(|e| {
        let target = std::path::absolute(target).unwrap_or_else(|_| target.to_path_buf());
        FaktError::Facturx(format!("Could not replace {}: {e}", target.display()))
    })
}
