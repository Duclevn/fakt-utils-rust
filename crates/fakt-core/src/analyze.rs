//! `FacturxService.analyzeXml` and `openXmlWithAnalysis`: what the editor shows of an XML invoice,
//! from one parse.

use std::path::Path;

use crate::document::{FacturxDocument, InvoiceSourceType, InvoiceSummary};
use crate::identity::{self, HybridIdentity};
use crate::national::NationalFormat;
use crate::peppol::{self, EndpointCandidate, Party};
use crate::xml::{self, XmlDocument};
use crate::{Result, ValidationReport};

/// What an invoice says about one party besides its name and electronic address: the VAT
/// identifier, another tax registration identifier and the country code of the postal address.
/// A value the invoice does not give is empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyDetails {
    pub party: Party,
    pub vat_id: String,
    pub tax_registration_id: String,
    pub country_code: String,
}

impl PartyDetails {
    pub fn new(party: Party, vat_id: &str, tax_registration_id: &str, country_code: &str) -> PartyDetails {
        let clean = |v: &str| crate::anonymize::strip(v).to_string();
        PartyDetails { party, vat_id: clean(vat_id), tax_registration_id: clean(tax_registration_id), country_code: clean(country_code) }
    }

    /// A party the invoice gives none of these values for.
    pub fn empty(party: Party) -> PartyDetails {
        PartyDetails::new(party, "", "", "")
    }
}

/// `XmlInvoiceAnalysis`: a single-parse snapshot for interactive XML editors.
#[derive(Debug, Clone)]
pub struct XmlInvoiceAnalysis {
    pub summary: InvoiceSummary,
    pub peppol_endpoints: Vec<EndpointCandidate>,
    pub peppol_document_type: String,
    pub cdar: bool,
    pub cii: bool,
    pub ubl: bool,
    /// The raw DDD process identifier candidate, as `determine_process_identifier` reads it.
    pub peppol_process: String,
    /// The seller's details, then the buyer's.
    pub parties: Vec<PartyDetails>,
}

impl XmlInvoiceAnalysis {
    /// The national format of the invoice, which the app validates and draws but never converts.
    pub fn national_format(&self) -> Option<NationalFormat> {
        NationalFormat::of_syntax(&self.summary.syntax_id)
    }

    /// The name of a version of a national format that the app neither validates nor draws.
    pub fn unknown_version(&self) -> Option<&str> {
        (self.national_format().is_some() && self.summary.ves_id.is_empty()).then_some(&self.summary.profile_name)
    }

    /// The details of one party; every value is empty when the invoice gives none.
    pub fn party(&self, party: Party) -> PartyDetails {
        self.parties.iter().find(|d| d.party == party).cloned().unwrap_or_else(|| PartyDetails::empty(party))
    }
}

fn first_text<'d>(doc: &'d roxmltree::Document<'d>, exprs: &[&str]) -> String {
    exprs.iter().map(|e| xml::text(doc, e)).find(|v| !crate::anonymize::strip(v).is_empty()).unwrap_or_default()
}

/// `FacturxXmlSupport.partyDetails`: the VAT identifier (schemeID VA in CII, the VAT tax scheme in
/// UBL), another tax registration (CII FC, any other UBL tax scheme) and the country of one party.
pub fn party_details<'d>(doc: &'d roxmltree::Document<'d>, party: Party) -> PartyDetails {
    if let Some(format) = NationalFormat::of(doc) {
        return format.party_details(doc, party);
    }
    let seller = party == Party::Seller;
    let cii = format!("//*[local-name()='{}']", if seller { "SellerTradeParty" } else { "BuyerTradeParty" });
    let ubl = format!(
        "/*[local-name()='Invoice' or local-name()='CreditNote']/*[local-name()='{}']/*[local-name()='Party']",
        if seller { "AccountingSupplierParty" } else { "AccountingCustomerParty" }
    );
    let cii_tax = format!("{cii}/*[local-name()='SpecifiedTaxRegistration']/*[local-name()='ID']");
    let vat = "*[local-name()='TaxScheme']/*[local-name()='ID']='VAT'";
    let ubl_tax = format!("{ubl}/*[local-name()='PartyTaxScheme']");
    PartyDetails::new(
        party,
        &first_text(doc, &[&format!("string(({cii_tax}[@schemeID='VA'])[1])"), &format!("string(({ubl_tax}[{vat}]/*[local-name()='CompanyID'])[1])")]),
        &first_text(doc, &[&format!("string(({cii_tax}[@schemeID='FC'])[1])"), &format!("string(({ubl_tax}[not({vat})]/*[local-name()='CompanyID'])[1])")]),
        &first_text(
            doc,
            &[
                &format!("string(({cii}/*[local-name()='PostalTradeAddress']/*[local-name()='CountryID'])[1])"),
                &format!("string(({ubl}/*[local-name()='PostalAddress']/*[local-name()='Country']/*[local-name()='IdentificationCode'])[1])"),
            ],
        ),
    )
}

/// `FacturxService.analyzeXml`.
pub fn analyze_xml(xml: &[u8]) -> Result<XmlInvoiceAnalysis> {
    crate::document::require_xml_within_limit(xml)?;
    let parsed = XmlDocument::parse(xml)?;
    let doc = parsed.doc();
    let syntax_id = identity::determine_document_details(doc).map(|d| d.syntax_id.clone()).unwrap_or_default();
    let cdar = identity::is_cdar(doc, &syntax_id);
    Ok(XmlInvoiceAnalysis {
        summary: crate::document::summarize_doc(doc, &HybridIdentity::default()),
        peppol_endpoints: peppol::find_endpoints_in(doc),
        peppol_document_type: peppol::document_type_identifier_of(doc),
        cdar,
        cii: !cdar && identity::is_cii(doc, &syntax_id),
        ubl: !cdar && crate::convert::is_ubl_root(doc),
        peppol_process: peppol::process_identifier_of(doc),
        parties: vec![party_details(doc, Party::Seller), party_details(doc, Party::Buyer)],
    })
}

/// `FacturxService.openXmlWithAnalysis`: a standalone XML invoice opened without validation, with
/// the analysis of the same parse.
pub fn open_xml_with_analysis(invoice: &Path) -> Result<(FacturxDocument, XmlInvoiceAnalysis)> {
    let source = std::path::absolute(invoice).unwrap_or_else(|_| invoice.to_path_buf());
    match std::fs::metadata(&source) {
        Ok(m) if m.is_file() => {
            if m.len() > xml::MAX_SOURCE_FILE_BYTES {
                return Err(facturx!(SOURCE_LIMIT, "Invoice file exceeds the {} MiB limit.", xml::MAX_SOURCE_FILE_BYTES / (1024 * 1024)));
            }
        }
        _ => return Err(facturx!(FILE_MISSING, "Invoice file does not exist or is not a regular file: {}", source.display())),
    }
    if !crate::document::has_extension(&source, ".xml") {
        return Err(facturx!(INPUT_FORMAT, crate::document::OPEN_HINT));
    }
    let bytes = xml::read_xml_file(&source)?;
    let analysis = analyze_xml(&bytes)?;
    let document = FacturxDocument {
        source_path: source,
        source_type: InvoiceSourceType::Xml,
        pdf_page_count: 0,
        xml_text: crate::dom::reserialize(&bytes, false)?,
        original_xml: bytes,
        summary: analysis.summary.clone(),
        validation_report: ValidationReport::new(),
    };
    Ok((document, analysis))
}

fn parses_as(xml: &[u8], check: impl FnOnce(&roxmltree::Document) -> bool) -> bool {
    crate::document::require_xml_within_limit(xml).is_ok() && XmlDocument::parse(xml).map(|p| check(p.doc())).unwrap_or(false)
}

/// `FacturxService.isCiiSyntax`.
pub fn is_cii_syntax(xml: &[u8]) -> bool {
    parses_as(xml, crate::convert::is_cii_syntax_document)
}

/// `FacturxService.isUblSyntax`.
pub fn is_ubl_syntax(xml: &[u8]) -> bool {
    parses_as(xml, crate::convert::is_ubl_root)
}

/// `FacturxService.isCdarSyntax`.
pub fn is_cdar_syntax(xml: &[u8]) -> bool {
    parses_as(xml, |doc| {
        let syntax = identity::determine_document_details(doc).map(|d| d.syntax_id.clone()).unwrap_or_default();
        identity::is_cdar(doc, &syntax)
    })
}

/// `FacturxConversionSupport.isFranceCtcSource` of bytes: false for XML that does not parse.
pub fn is_france_ctc_source(xml: &[u8]) -> bool {
    XmlDocument::parse(xml).map(|p| crate::convert::is_france_ctc_source(p.doc())).unwrap_or(false)
}
