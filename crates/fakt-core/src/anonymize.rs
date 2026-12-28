//! Replaces the personal and commercial identity data of a CII or UBL invoice, for a copy that can
//! be shared (with a support desk, in a bug report or as a test file). A port of the Java app's
//! `XmlAnonymizationSupport`.
//!
//! The replacement rules are those of the two XSLT 1.0 stylesheets of ph-redact 2.0.0
//! (`xslt/cii-anonymize.xslt`, `xslt/ubl-anonymize.xslt`, Apache-2.0) with the app's overrides for
//! VAT identifiers and for invoices of the United Arab Emirates (`anonymize-ubl.xslt`): an identity transform on the source with whitespace-only text stripped, where
//! each listed element gets a fixed text. Party names, addresses, contacts, party and tax
//! identifiers, bank accounts, document numbers, references, notes and attached files are
//! replaced; amounts, tax rates and categories, currencies, countries, dates, quantities, item names
//! and the profile identifiers stay. The result is written as Saxon writes it with `indent="yes"`.
//!
//! Names in free text, such as an item name, and extensions the rules do not know cannot be replaced safely.
//! The copy is made all the same, and [`Review`] says where the user has to look before sharing it. The Java
//! app refuses the copy when a value stands alone somewhere, and is silent about one in a longer text.

use aho_corasick::AhoCorasick;
use std::collections::{HashMap, HashSet};

use crate::dom::{Document, Element, Node};
use crate::xml::{MAX_XML_BYTES, XmlDocument};
use crate::{FaktError, Result};

/// The prefix the replacement values are built from (`ANONYMIZED-DOC-ID`, `Anonymized Party`).
pub const PREFIX: &str = "ANONYMIZED";
const LOWER: &str = "anonymized";
const TEXT: &str = "Anonymized";

const CII_NS: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const RAM: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const UBL_INVOICE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const UBL_CREDIT_NOTE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";
const CAC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const CBC: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";
const XML_NS: &str = "http://www.w3.org/XML/1998/namespace";

/// Shorter values (a line number, a one-letter code) can match by chance and say nothing about a party.
const MIN_CHECKED_LENGTH: usize = 3;

/// An anonymized invoice, and what is left to do by hand.
#[derive(Debug, Clone)]
pub struct Anonymized {
    /// The copy: UTF-8 XML, or the PDF that carries it.
    pub bytes: Vec<u8>,
    pub review: Review,
}

/// What the rules could not make anonymous. It never names a value: the message can end up in a bug report.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Review {
    /// Where a value of the original that was replaced elsewhere still stands.
    pub kept: Vec<Place>,
    /// Extensions without rules, copied as they are.
    pub extensions: Vec<Place>,
}

impl Review {
    pub fn is_empty(&self) -> bool {
        self.kept.is_empty() && self.extensions.is_empty()
    }
}

/// An element of the copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// From 1.
    pub line: usize,
    /// "cac:Item \u{203a} cbc:Name"
    pub element: String,
}

/// The syntax of an invoice the rules cover.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syntax {
    Cii,
    Ubl,
}

impl Syntax {
    fn name(self) -> &'static str {
        match self {
            Syntax::Cii => "CII",
            Syntax::Ubl => "UBL",
        }
    }
}

/// The syntax of a parsed invoice, or `None` when it is neither a CII invoice nor a UBL invoice or credit note.
pub fn syntax_of(root: roxmltree::Node) -> Option<Syntax> {
    let ns = root.tag_name().namespace().unwrap_or("");
    let name = root.tag_name().name();
    if ns == CII_NS && name == "CrossIndustryInvoice" {
        Some(Syntax::Cii)
    } else if (ns == UBL_INVOICE_NS && name == "Invoice") || (ns == UBL_CREDIT_NOTE_NS && name == "CreditNote") {
        Some(Syntax::Ubl)
    } else {
        None
    }
}

/// The rules for one invoice.
#[derive(Clone, Copy)]
struct Rules {
    syntax: Syntax,
    /// Whether it is an invoice of the United Arab Emirates (Peppol PINT AE).
    uae: bool,
}

impl Rules {
    fn of(syntax: Syntax, root: roxmltree::Node) -> Rules {
        let specification = root.children().find(|c| c.has_tag_name((CBC, "CustomizationID"))).map(|c| normalize_space(&text_content(c)));
        let uae = specification.is_some_and(|s| crate::pint::is_pint(&s) && s.split_once('@').is_some_and(|(_, country)| country == "ae-1"));
        Rules { syntax, uae: uae && syntax == Syntax::Ubl }
    }

    fn content(self, e: &Element, parent: Option<&Element>, grandparent: Option<&Element>, root_child: bool) -> Option<Content> {
        match self.syntax {
            Syntax::Cii => cii_rule(e, parent),
            Syntax::Ubl if self.uae => uae_rule(e, parent, grandparent).or_else(|| ubl_rule(e, parent, grandparent, root_child)),
            Syntax::Ubl => ubl_rule(e, parent, grandparent, root_child),
        }
    }
}

/// What a matched element holds in the copy.
enum Content {
    Text(String),
    /// `<xsl:value-of select="."/>`: its own text.
    Same,
    /// Only its attributes.
    Nothing,
}

fn t(s: &str) -> Option<Content> {
    Some(Content::Text(s.to_string()))
}

fn upper(suffix: &str) -> Option<Content> {
    Some(Content::Text(format!("{PREFIX}{suffix}")))
}

fn text(suffix: &str) -> Option<Content> {
    Some(Content::Text(format!("{TEXT}{suffix}")))
}

fn lower(suffix: &str) -> Option<Content> {
    Some(Content::Text(format!("{LOWER}{suffix}")))
}

/// `normalize-space`.
fn normalize_space(s: &str) -> String {
    s.split(|c| matches!(c, ' ' | '\t' | '\r' | '\n')).filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" ")
}

/// The app's override for a VAT identifier (BR-CO-09): its country code stays.
fn vat_identifier(e: &Element) -> Option<Content> {
    let original = normalize_space(&e.text_content());
    let country: String = original.chars().take(2).collect();
    let keep = original.chars().count() > 2 && country.chars().all(|c| c.is_ascii_uppercase());
    Some(Content::Text(format!("{}{PREFIX}-TAX-ID", if keep { country.as_str() } else { "" })))
}

const CII_TRADE_PARTIES_ID: &[&str] = &[
    "SellerTradeParty",
    "BuyerTradeParty",
    "ShipToTradeParty",
    "ShipFromTradeParty",
    "UltimateShipToTradeParty",
    "InvoicerTradeParty",
    "InvoiceeTradeParty",
    "PayeeTradeParty",
    "PayerTradeParty",
    "SalesAgentTradeParty",
    "BuyerTaxRepresentativeTradeParty",
    "SellerTaxRepresentativeTradeParty",
    "BuyerAssignedAccountantTradeParty",
    "SellerAssignedAccountantTradeParty",
    "UltimatePayeeTradeParty",
    "ItemSellerTradeParty",
    "ItemBuyerTradeParty",
    "IssuerTradeParty",
];

/// The CII rules for an element in `ram:` whose parent is `parent` (local name, namespace).
fn cii_rule(e: &Element, parent: Option<&Element>) -> Option<Content> {
    if e.ns != RAM {
        return None;
    }
    let local = e.local.as_str();
    if let Some(p) = parent {
        if p.ns == CII_NS && p.local == "ExchangedDocument" && local == "ID" {
            return upper("-DOC-ID");
        }
        if p.ns == RAM {
            if let Some(c) = cii_path_rule(e, p.local.as_str(), local) {
                return Some(c);
            }
        }
    }
    match local {
        "SpecifiedTransactionID" => upper("-TX-ID"),
        "CreditorReferenceID" => upper("-CREDITOR-ID"),
        "PaymentReference" => upper("-PAYMENT-REF"),
        "BuyerReference" | "BuyerReferenceID" => upper("-BUYER-REF"),
        "AttachmentBinaryObject" => t("QU5PTllNSVpFRA=="),
        _ => None,
    }
}

fn cii_path_rule(e: &Element, parent: &str, local: &str) -> Option<Content> {
    let party = CII_TRADE_PARTIES_ID.contains(&parent);
    match (parent, local) {
        (_, "ID") if party => upper("-PARTY-ID"),
        (_, "GlobalID") if party && parent != "BuyerAssignedAccountantTradeParty" && parent != "SellerAssignedAccountantTradeParty" => upper("-GLOBAL-ID"),
        (_, "Name") if party => text(" Party"),
        ("SpecifiedLegalOrganization", "ID") => upper("-LEGAL-ID"),
        ("SpecifiedLegalOrganization", "Name") => text(" Legal Entity"),
        ("SpecifiedLegalOrganization", "TradingBusinessName") => text(" Trading Name"),
        ("SpecifiedTaxRegistration", "ID") => vat_identifier(e),
        ("DefinedTradeContact", "PersonName") => text(" Contact"),
        ("DefinedTradeContact", "DepartmentName") => text(" Department"),
        ("DefinedTradeContact", "ID") => upper("-CONTACT-ID"),
        ("DefinedTradeContact", "JobTitle") => t("Employee"),
        ("DefinedTradeContact", "Responsibility") => text(" Responsibility"),
        ("DefinedTradeContact", "PersonID") => upper("-PERSON-ID"),
        ("SpecifiedContactPerson", "GivenName") => t(TEXT),
        ("SpecifiedContactPerson", "MiddleName") => t("A."),
        ("SpecifiedContactPerson", "FamilyName") => t("Person"),
        (
            "TelephoneUniversalCommunication"
            | "DirectTelephoneUniversalCommunication"
            | "MobileTelephoneUniversalCommunication"
            | "FaxUniversalCommunication"
            | "TelexUniversalCommunication"
            | "VOIPUniversalCommunication",
            "CompleteNumber",
        ) => t("+00 000 0000000"),
        ("EmailURIUniversalCommunication" | "InstantMessagingUniversalCommunication", "URIID") => lower("@example.com"),
        ("URIUniversalCommunication", "URIID") => upper("-URI"),
        ("EndPointURIUniversalCommunication", "URIID") => upper("-ENDPOINT"),
        ("PostalTradeAddress", "PostcodeCode") => t("00000"),
        ("PostalTradeAddress", "LineOne") => text(" Street 1"),
        ("PostalTradeAddress", "LineTwo") => text(" Address Line 2"),
        ("PostalTradeAddress", "LineThree") => text(" Address Line 3"),
        ("PostalTradeAddress", "LineFour") => text(" Address Line 4"),
        ("PostalTradeAddress", "LineFive") => text(" Address Line 5"),
        ("PostalTradeAddress", "LineSix") => text(" Address Line 6"),
        (_, "LocalNumber" | "AreaNumber" | "ExtensionNumber") if parent.ends_with("UniversalCommunication") => t("000"),
        (_, "Description") if party => text(" Party"),
        ("SpecifiedTradeProduct", "SellerAssignedID" | "BuyerAssignedID") => upper("-ITEM-ID"),
        ("PostalTradeAddress", "StreetName") => text(" Street"),
        ("PostalTradeAddress", "CityName") => text(" City"),
        ("PostalTradeAddress", "CitySubDivisionName") => text(" District"),
        ("PostalTradeAddress", "CountrySubDivisionName") => text(" Region"),
        ("PostalTradeAddress", "BuildingName") => t("Building A"),
        ("PostalTradeAddress", "BuildingNumber") => t("1"),
        ("PostalTradeAddress", "PostOfficeBox") => t("0000"),
        ("PostalTradeAddress", "DepartmentName") => text(" Department"),
        ("PostalTradeAddress", "AdditionalStreetName") => text(" Additional Street"),
        ("PostalTradeAddress", "AttentionOf" | "CareOf") => text(" Person"),
        ("PostalTradeAddress", "ID") => upper("-ADDR-ID"),
        ("PostalTradeAddress", "CountryName") => text(" Country"),
        ("PostalTradeAddress", "CountrySubDivisionID") => t("XX"),
        ("PayeePartyCreditorFinancialAccount" | "PayerPartyDebtorFinancialAccount", "IBANID") => upper("-IBAN"),
        ("PayeePartyCreditorFinancialAccount" | "PayerPartyDebtorFinancialAccount", "AccountName") => text(" Account"),
        ("PayeePartyCreditorFinancialAccount" | "PayerPartyDebtorFinancialAccount", "ProprietaryID") => upper("-ACCOUNT-ID"),
        ("PayeeSpecifiedCreditorFinancialInstitution" | "PayerSpecifiedDebtorFinancialInstitution", "BICID") => upper("-BIC"),
        ("PayeeSpecifiedCreditorFinancialInstitution" | "PayerSpecifiedDebtorFinancialInstitution", "Name") => text(" Bank"),
        ("ApplicableTradeSettlementFinancialCard", "ID") => t("0000000000000000"),
        ("ApplicableTradeSettlementFinancialCard", "CardholderName") => upper(" CARDHOLDER"),
        ("ApplicableTradeSettlementFinancialCard", "VerificationNumeric") => t("000"),
        ("ApplicableTradeSettlementFinancialCard", "IssuingCompanyName") => text(" Card Issuer"),
        ("SpecifiedTradeSettlementPaymentMeans", "ID") => upper("-PAYMENT-ID"),
        ("SpecifiedTradeSettlementPaymentMeans", "Information") => text(" payment information"),
        ("SpecifiedTradePaymentTerms", "DirectDebitMandateID") => upper("-MANDATE-ID"),
        (
            "SellerOrderReferencedDocument"
            | "BuyerOrderReferencedDocument"
            | "ContractReferencedDocument"
            | "DespatchAdviceReferencedDocument"
            | "DeliveryNoteReferencedDocument"
            | "ReceivingAdviceReferencedDocument"
            | "AdditionalReferencedDocument"
            | "InvoiceReferencedDocument",
            "IssuerAssignedID",
        ) => upper("-REF"),
        ("AdditionalReferencedDocument", "Name") => text(" document description"),
        ("AdditionalReferencedDocument", "URIID") => Some(Content::Text(format!("https://www.example.com/{LOWER}"))),
        ("SpecifiedProcuringProject", "ID" | "Name") => upper("-REF"),
        ("ReceivableSpecifiedTradeAccountingAccount" | "PayableSpecifiedTradeAccountingAccount", "ID") => upper("-ACCOUNTING-REF"),
        ("IncludedNote", "Content") => text(" note"),
        ("SpecifiedTradePaymentTerms", "Description") => text(" note"),
        _ => None,
    }
}

fn is_cac(e: Option<&Element>, local: &str) -> bool {
    e.is_some_and(|e| e.ns == CAC && e.local == local)
}

const UAE_TAX_NUMBER: &str = "100000000000003";
/// Of a principal or beneficiary, whose number must differ from the seller's (ibr-176-ae).
const UAE_OTHER_TAX_NUMBER: &str = "100000000000103";
/// The tax identification number without VAT registration (ibr-148-ae), and the electronic address.
const UAE_TAX_ID: &str = "1000000000";
/// Electronic addresses that are the same for everyone and select rules.
const UAE_SHARED_ADDRESSES: [&str; 3] = ["9900000097", "9900000098", "9900000099"];

/// The rules of the United Arab Emirates fix the form of tax numbers, electronic addresses and emirates, so a copy
/// gets placeholders of that form and does not fail a rule the original passed. A value in any other form is
/// replaced as in every other invoice.
fn uae_rule(e: &Element, parent: Option<&Element>, grandparent: Option<&Element>) -> Option<Content> {
    if e.ns != CBC {
        return None;
    }
    let digits = || Some(normalize_space(&e.text_content())).filter(|v| v.bytes().all(|b| b.is_ascii_digit()));
    let p = parent.filter(|p| p.ns == CAC)?;
    match (p.local.as_str(), e.local.as_str()) {
        ("PartyTaxScheme", "CompanyID") => match digits()?.len() {
            15 => t(UAE_TAX_NUMBER),
            10 => t(UAE_TAX_ID),
            _ => None,
        },
        ("PartyIdentification", "ID") if digits()?.len() == 15 => t(UAE_OTHER_TAX_NUMBER),
        (_, "EndpointID") if e.attribute("schemeID") == Some("0235") => {
            let address = digits().filter(|v| v.len() == 10)?;
            t(if UAE_SHARED_ADDRESSES.contains(&address.as_str()) { &address } else { UAE_TAX_ID })
        }
        // The code of an emirate, always the same one (ibr-128-ae).
        (_, "CountrySubentity") => {
            let country = p.child_elements().find(|c| c.ns == CAC && c.local == "Country")?;
            let code = country.child_elements().find(|c| c.ns == CBC && c.local == "IdentificationCode")?;
            if normalize_space(&code.text_content()) == "AE" { t("AUH") } else { None }
        }
        // The payee is somebody else than the seller (ibr-017), by name and by registration.
        ("PartyName", "Name") if is_cac(grandparent, "PayeeParty") => text(" Payee"),
        ("PartyLegalEntity", "CompanyID") if is_cac(grandparent, "PayeeParty") => upper("-PAYEE-COMPANY-ID"),
        _ => None,
    }
}

/// The kind of a legal registration (ibr-172-ae and others) stays, with the country of a passport, which OpenPeppol's
/// samples call PASS too. The Java app also keeps the name of the authority.
fn uae_registration(e: &Element, copy: &mut Element) {
    let Some(kind) = e.attribute("schemeAgencyID").filter(|k| matches!(*k, "TL" | "EID" | "PAS" | "PASS" | "CD")) else { return };
    copy.attributes.push(crate::dom::Attr::plain("schemeAgencyID", kind));
    if let Some(authority) = e.attribute("schemeAgencyName") {
        let is_country = kind.starts_with("PAS") && authority.len() == 2 && authority.bytes().all(|b| b.is_ascii_uppercase());
        copy.attributes.push(crate::dom::Attr::plain("schemeAgencyName", if is_country { authority } else { "Anonymized Authority" }));
    }
}

/// The UBL rules for an element; `root_child` tells whether its parent is the document element.
fn ubl_rule(e: &Element, parent: Option<&Element>, grandparent: Option<&Element>, root_child: bool) -> Option<Content> {
    if e.ns != CBC {
        return None;
    }
    let local = e.local.as_str();
    let p = parent.filter(|p| p.ns == CAC).map(|p| p.local.as_str()).unwrap_or("");
    // Patterns with a step before the element (priority 0.5) come before the plain names (priority 0).
    if root_child && local == "ID" && parent.is_some_and(|p| p.ns != CAC) {
        return upper("-DOC-ID");
    }
    let path = match (p, local) {
        ("", _) => None,
        (
            "OrderReference"
            | "ContractDocumentReference"
            | "DespatchDocumentReference"
            | "DeliveryNoteDocumentReference"
            | "ReceiptDocumentReference"
            | "OriginatorDocumentReference"
            | "AdditionalDocumentReference"
            | "ProjectReference"
            | "InvoiceDocumentReference"
            | "CreditNoteDocumentReference"
            | "SelfBilledInvoiceDocumentReference"
            | "SelfBilledCreditNoteDocumentReference"
            | "DebitNoteDocumentReference"
            | "StatementDocumentReference"
            | "DocumentReference",
            "ID",
        ) => upper("-REF"),
        ("OrderReference", "SalesOrderID") => upper("-REF"),
        ("InvoiceLine" | "CreditNoteLine" | "DebitNoteLine" | "DespatchLine" | "ReceiptLine", "ID") => Some(Content::Same),
        ("LineItem", "ID") if is_cac(grandparent, "OrderLine") => Some(Content::Same),
        ("PartyIdentification", "ID") => upper("-PARTY-ID"),
        ("PartyLegalEntity", "CompanyID") => upper("-COMPANY-ID"),
        ("PartyLegalEntity", "RegistrationName") => text(" Company"),
        ("PartyTaxScheme", "CompanyID") => vat_identifier(e),
        ("PartyTaxScheme", "RegistrationName") => text(" Tax Entity"),
        ("PartyName", "Name") => text(" Party"),
        ("Contact", "ID") => upper("-CONTACT-ID"),
        ("Contact", "OtherCommunication") => text(" Contact"),
        ("BuyersItemIdentification" | "SellersItemIdentification", "ID") => upper("-ITEM-ID"),
        ("PartyLegalEntity", "CompanyLegalForm") => text(" Company"),
        ("Contact", "Name") => text(" Contact"),
        ("Person", "FirstName") => t(TEXT),
        ("Person", "FamilyName") => t("Person"),
        ("Person", "MiddleName") => t("A."),
        ("Person", "OtherName") => t(TEXT),
        ("Person", "Title") => t("Mx"),
        ("Person", "NameSuffix") => Some(Content::Nothing),
        ("Person", "JobTitle") => t("Employee"),
        ("Person", "ID") => upper("-PERSON-ID"),
        ("Person", "NationalityID") => t("XX"),
        ("Person", "BirthDate") => t("1900-01-01"),
        ("Person", "BirthplaceName") => text(" City"),
        ("Person", "GenderCode") => t("0"),
        ("AddressLine", "Line") => text(" Address Line"),
        ("FinancialAccount" | "PayeeFinancialAccount" | "PayerFinancialAccount" | "CreditAccount", "ID") => upper("-IBAN"),
        ("FinancialAccount" | "PayeeFinancialAccount" | "PayerFinancialAccount", "Name") => text(" Account"),
        ("FinancialAccount" | "PayeeFinancialAccount" | "PayerFinancialAccount", "AliasName") => text(" Account Alias"),
        ("FinancialInstitutionBranch" | "FinancialInstitution", "ID") => upper("-BIC"),
        ("FinancialInstitutionBranch" | "FinancialInstitution", "Name") => text(" Bank"),
        ("CardAccount", "PrimaryAccountNumberID") => t("0000000000000000"),
        ("CardAccount", "HolderName") => upper(" CARDHOLDER"),
        ("CardAccount", "CV2ID") => t("000"),
        ("CardAccount", "IssuerID") => t(PREFIX),
        ("CardAccount", "IssueNumberID") => t("000"),
        ("PaymentMeans", "PaymentID") => upper("-PAYMENT-ID"),
        ("PaymentMeans", "InstructionID") => upper("-INSTRUCTION-ID"),
        ("PaymentMeans", "InstructionNote") => text(" payment instruction"),
        ("PaymentMandate", "ID") => upper("-MANDATE-ID"),
        ("ExternalReference", "URI") => Some(Content::Text(format!("https://www.example.com/{LOWER}"))),
        ("Annotation", "AnnotationContent") => text(" note"),
        ("DeliveryLocation", "ID") => upper("-LOCATION-ID"),
        ("DeliveryLocation", "Description") => text(" location"),
        ("Attachment", "EmbeddedDocumentBinaryObject") => t("QU5PTllNSVpFRA=="),
        _ => None,
    };
    if path.is_some() {
        return path;
    }
    match local {
        "UUID" => t("00000000-0000-0000-0000-000000000000"),
        "EndpointID" => upper("-ENDPOINT"),
        "Telephone" | "Telefax" => t("+00 000 0000000"),
        "ElectronicMail" => lower("@example.com"),
        "StreetName" => text(" Street"),
        "AdditionalStreetName" => text(" Additional Street"),
        "BuildingName" => t("Building A"),
        "BuildingNumber" => t("1"),
        "CityName" => text(" City"),
        "PostalZone" => t("00000"),
        "CitySubdivisionName" | "District" => text(" District"),
        "CountrySubentity" | "Region" => text(" Region"),
        "CountrySubentityCode" => t("XX"),
        "BlockName" => t("Block A"),
        "Postbox" => t("0000"),
        "Floor" | "Room" | "PlotIdentification" => t("0"),
        "Department" => text(" Department"),
        "MarkAttention" | "MarkCare" => text(" Person"),
        "InhouseMail" => t(LOWER),
        "LocationExtension" => text(" Location"),
        "FileName" => lower(".bin"),
        "WebsiteURI" => t("https://www.example.com"),
        "Note" => text(" note"),
        "BuyerReference" => upper("-BUYER-REF"),
        "CustomerAssignedAccountID" | "SupplierAssignedAccountID" | "AdditionalAccountID" => upper("-ACCOUNT-ID"),
        "AccountingCost" | "AccountingCostCode" => upper("-ACCOUNTING-REF"),
        "DocumentDescription" => text(" document description"),
        _ => None,
    }
}

/// Whether the `filename` attribute of `e` is replaced.
fn replaces_filename(syntax: Syntax, e: &Element, parent: Option<&Element>) -> bool {
    match syntax {
        Syntax::Cii => e.ns == RAM && e.local == "AttachmentBinaryObject",
        Syntax::Ubl => e.ns == CBC && e.local == "EmbeddedDocumentBinaryObject" && is_cac(parent, "Attachment"),
    }
}

fn is_xml_whitespace(s: &str) -> bool {
    s.chars().all(|c| matches!(c, ' ' | '\t' | '\r' | '\n'))
}

// Retain structural qualifiers. Descriptive attributes, URIs and arbitrary
// extension attributes can identify the sender even on a replaced element.
fn retain_qualifiers(e: &mut Element) {
    e.attributes.retain(|a| {
        (a.ns == XML_NS && matches!(a.local.as_str(), "space" | "lang"))
            || (a.ns.is_empty()
                && matches!(
                    a.local.as_str(),
                    "schemeID"
                        | "schemeVersionID"
                        | "listID"
                        | "listVersionID"
                        | "unitCode"
                        | "currencyID"
                        | "format"
                        | "languageID"
                        | "mimeCode"
                        | "encodingCode"
                        | "characterSetCode"
                ))
    });
}

/// The copy of `e`: `xsl:strip-space elements="*"`, then the templates.
fn transform(
    rules: Rules,
    e: &Element,
    parent: Option<&Element>,
    grandparent: Option<&Element>,
    root_child: bool,
    preserve: bool,
    replaced: &mut Vec<String>,
) -> Element {
    let preserve = match e.attributes.iter().find(|a| a.ns == XML_NS && a.local == "space") {
        Some(a) if a.value == "preserve" => true,
        Some(a) if a.value == "default" => false,
        _ => preserve,
    };
    let mut copy = e.alone();
    // Nobody knows what the attributes of an extension mean: the user is told to look at it.
    if matches!(&*e.ns, CBC | CAC | RAM | CII_NS) {
        retain_qualifiers(&mut copy);
    }
    if rules.uae && e.ns == CBC && e.local == "CompanyID" && is_cac(parent, "PartyLegalEntity") {
        uae_registration(e, &mut copy);
    }
    if replaces_filename(rules.syntax, e, parent) && e.attribute("filename").is_some() {
        copy.attributes.push(crate::dom::Attr::plain("filename", &format!("{LOWER}.bin")));
    }
    let rule = rules.content(e, parent, grandparent, root_child);
    if matches!(rule, Some(Content::Text(_) | Content::Nothing)) {
        replaced.push(e.text_content());
    }
    match rule {
        Some(Content::Text(s)) => {
            if !s.is_empty() {
                copy.children.push(Node::Text(s));
            }
        }
        Some(Content::Same) => copy.children.push(Node::Text(e.text_content())),
        Some(Content::Nothing) => {}
        None => {
            for n in &e.children {
                match n {
                    Node::Element(c) => copy.children.push(Node::Element(transform(rules, c, Some(e), parent, false, preserve, replaced))),
                    Node::Text(s) if !preserve && is_xml_whitespace(s) => {}
                    other => copy.children.push(other.clone()),
                }
            }
        }
    }
    copy
}

/// The copy, and the texts the rules replaced in it.
fn anonymized_document(rules: Rules, doc: &Document) -> (Document, Vec<String>) {
    let mut replaced = vec![];
    let children = doc
        .children
        .iter()
        .filter_map(|n| match n {
            Node::Element(root) => {
                let mut copy = root.alone();
                retain_qualifiers(&mut copy);
                // The children of the document element are the ones `/*/cbc:ID` names.
                let preserve = root.attributes.iter().any(|a| a.ns == XML_NS && a.local == "space" && a.value == "preserve");
                for c in &root.children {
                    match c {
                        Node::Element(child) => copy.children.push(Node::Element(transform(rules, child, Some(root), None, true, preserve, &mut replaced))),
                        Node::Text(s) if !preserve && is_xml_whitespace(s) => {}
                        other => copy.children.push(other.clone()),
                    }
                }
                Some(Node::Element(copy))
            }
            Node::Text(_) => None,
            other => Some(other.clone()),
        })
        .collect();
    (Document { children }, replaced)
}

/// `String.strip ()`.
pub(crate) fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| {
        matches!(c, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}')
            || (c.is_whitespace() && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{0085}'))
    })
}

fn java_whitespace(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}')
        || (c.is_whitespace() && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{0085}'))
}

/// The nodes of the identity values, in the order of the Java app's XPath expressions.
fn identity_nodes<'a, 'i>(doc: &'a roxmltree::Document<'i>, syntax: Syntax) -> Vec<roxmltree::Node<'a, 'i>> {
    let name = |n: &roxmltree::Node| n.tag_name().name().to_string();
    let all: Vec<roxmltree::Node> = doc.descendants().filter(|n| n.is_element()).collect();
    let children_named = |parent_ok: &dyn Fn(&str) -> bool, child_ok: &dyn Fn(&str) -> bool| -> Vec<roxmltree::Node<'a, 'i>> {
        // `//*[parent]/*[child]`: in document order, without repeats.
        let mut out = Vec::new();
        for p in all.iter().filter(|n| parent_ok(&name(n))) {
            for c in p.children().filter(|c| c.is_element() && child_ok(c.tag_name().name())) {
                out.push(c);
            }
        }
        out.sort_by_key(|n| n.id().get());
        out.dedup_by_key(|n| n.id().get());
        out
    };
    let root = doc.root_element();
    let mut found = Vec::new();
    match syntax {
        Syntax::Cii => {
            for e in root.children().filter(|c| c.is_element() && c.tag_name().name() == "ExchangedDocument") {
                found.extend(e.children().filter(|c| c.is_element() && c.tag_name().name() == "ID"));
            }
            found.extend(children_named(&|p| p.ends_with("TradeParty"), &|c| matches!(c, "Name" | "ID" | "GlobalID")));
            found.extend(children_named(&|p| p == "SpecifiedTaxRegistration", &|c| c == "ID"));
            found.extend(children_named(&|p| p == "SpecifiedLegalOrganization", &|c| matches!(c, "ID" | "TradingBusinessName")));
            found.extend(children_named(&|p| p == "URIUniversalCommunication", &|c| c == "URIID"));
            found.extend(children_named(&|p| p == "PostalTradeAddress", &|c| matches!(c, "LineOne" | "LineTwo" | "LineThree" | "CityName" | "PostcodeCode")));
            found.extend(children_named(&|p| p == "DefinedTradeContact", &|c| matches!(c, "PersonName" | "DepartmentName")));
            found.extend(children_named(&|p| p == "EmailURIUniversalCommunication", &|c| c == "URIID"));
            found.extend(children_named(&|p| p == "TelephoneUniversalCommunication", &|c| c == "CompleteNumber"));
            found.extend(children_named(&|p| p == "PayeePartyCreditorFinancialAccount", &|c| matches!(c, "IBANID" | "ProprietaryID" | "AccountName")));
        }
        Syntax::Ubl => {
            found.extend(root.children().filter(|c| c.is_element() && c.tag_name().name() == "ID"));
            found.extend(children_named(&|p| p == "PartyName", &|c| c == "Name"));
            found.extend(children_named(&|p| p == "PartyLegalEntity", &|c| matches!(c, "RegistrationName" | "CompanyID")));
            found.extend(children_named(&|p| p == "PartyTaxScheme", &|c| c == "CompanyID"));
            found.extend(children_named(&|p| p == "Party", &|c| c == "EndpointID"));
            found.extend(children_named(&|p| p == "PartyIdentification", &|c| c == "ID"));
            found.extend(children_named(&|p| matches!(p, "PostalAddress" | "Address"), &|c| {
                matches!(c, "StreetName" | "AdditionalStreetName" | "CityName" | "PostalZone")
            }));
            found.extend(children_named(&|p| p == "AddressLine", &|c| c == "Line"));
            found.extend(children_named(&|p| p == "Contact", &|c| matches!(c, "Name" | "Telephone" | "ElectronicMail")));
            found.extend(children_named(&|p| p == "PayeeFinancialAccount", &|c| matches!(c, "ID" | "Name")));
        }
    }
    found
}

/// `getTextContent ()` of an element: the text of its descendants.
fn text_content(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect()
}

/// A value the rules write: it carries the prefix, or it is a placeholder (postcode, phone number, UAE number).
fn is_replacement(value: &str) -> bool {
    value.to_uppercase().contains(PREFIX)
        || matches!(value, UAE_TAX_NUMBER | UAE_OTHER_TAX_NUMBER | UAE_TAX_ID)
        || UAE_SHARED_ADDRESSES.contains(&value)
        || value.chars().all(|c| matches!(c, '0' | '+' | '-' | '(' | ')' | '.') || java_whitespace(c))
}

/// A value of the original that must not be in the copy, or be told of.
struct Secret {
    value: String,
    /// [`folded`]
    folded: String,
    /// A short identifier is looked for only where identifiers of parties stand: elsewhere it means nothing.
    in_identity: bool,
}

/// What the original says of its parties, and all else the rules replaced in it.
fn secrets(doc: &roxmltree::Document, syntax: Syntax, replaced: &[String]) -> Vec<Secret> {
    let is_telling = |value: &str| value.encode_utf16().count() >= MIN_CHECKED_LENGTH && !is_replacement(value);
    let mut found: Vec<Secret> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut add = |value: &str, in_identity: bool| match index.get(value) {
        // A value that is an identifier here and a name there is looked for everywhere.
        Some(&i) => found[i].in_identity &= in_identity,
        None => {
            index.insert(value.to_string(), found.len());
            found.push(Secret { value: value.to_string(), folded: folded(value), in_identity });
        }
    };
    for node in identity_nodes(doc, syntax) {
        let content = text_content(node);
        let value = strip(&content);
        if is_telling(value) {
            add(value, node.tag_name().name().ends_with("ID") && !value.contains('@') && value.len() < LONG);
        }
    }
    for value in replaced.iter().map(|v| strip(v)).filter(|v| is_telling(v)) {
        // "Mr", a floor or a building's number would be found in every invoice.
        if value.len() >= LONG || value.chars().count() > MIN_CHECKED_LENGTH && value.contains(char::is_alphabetic) {
            add(value, false);
        }
    }
    found
}

/// From this length on a value means the same wherever it stands.
const LONG: usize = 6;

/// Upper and lower case, and blanks, make no difference to a reader.
fn folded(text: &str) -> String {
    normalize_space(text).to_lowercase()
}

/// Finds [`Secret`]s in texts. An invoice can have a hundred thousand elements and as many values.
struct Finder<'a> {
    /// Those looked for everywhere, in the order `search` knows them by.
    everywhere: Vec<&'a Secret>,
    search: AhoCorasick,
    identifiers: HashSet<&'a str>,
    names: HashSet<&'a str>,
}

impl<'a> Finder<'a> {
    fn new(secrets: &'a [Secret]) -> Result<Finder<'a>> {
        let everywhere: Vec<_> = secrets.iter().filter(|s| !s.in_identity).collect();
        let search = AhoCorasick::new(everywhere.iter().map(|s| &s.folded)).map_err(|e| FaktError::Facturx(e.to_string().into()))?;
        let names = everywhere.iter().map(|s| &*s.value).collect();
        Ok(Finder { search, names, identifiers: secrets.iter().filter(|s| s.in_identity).map(|s| &*s.value).collect(), everywhere })
    }

    /// Whether `text` tells one of them. A short one must not be part of a longer word or number: "Lyon" is
    /// not in "Lyonnaise".
    fn finds(&self, text: &str, is_figure: bool) -> bool {
        let text = folded(text);
        let goes_on =
            |a: Option<char>, b: Option<char>| a.zip(b).is_some_and(|(a, b)| a.is_alphabetic() && b.is_alphabetic() || a.is_numeric() && b.is_numeric());
        self.search.find_overlapping_iter(&text).any(|found| {
            let secret = &self.everywhere[found.pattern()].folded;
            let (before, after) = (&text[..found.start()], &text[found.end()..]);
            secret.len() >= LONG
                || !(is_figure && secret.bytes().all(|b| b.is_ascii_digit()))
                    && !goes_on(before.chars().next_back(), secret.chars().next())
                    && !goes_on(secret.chars().next_back(), after.chars().next())
        })
    }
}

/// Amounts, quantities and dates stay, and one can be the same number as a postcode.
fn is_figure(local: &str) -> bool {
    ["Amount", "Quantity", "Percent", "Numeric", "Rate", "Date", "Time", "DateTimeString", "DateString"].iter().any(|end| local.ends_with(end))
}

/// Goes through an element of the copy and all in it, in the order of the document.
struct Search<'a, 'i> {
    rules: Rules,
    finder: Finder<'a>,
    /// The same elements where they are in the text, and those that say who somebody is.
    nodes: Vec<roxmltree::Node<'a, 'i>>,
    identity: HashSet<roxmltree::NodeId>,
    at: usize,
    found: Vec<(usize, String, bool)>,
}

impl Search<'_, '_> {
    fn go(&mut self, e: &Element, parent: Option<&Element>, grandparent: Option<&Element>, root_child: bool, in_extension: bool) {
        let node = self.nodes[self.at];
        self.at += 1;
        let place = || (node.range().start, parent.map(|p| shortened(&p.qname()) + " \u{203a} ").unwrap_or_default() + &shortened(&e.qname()));
        let is_extension = !is_known(&e.ns);
        if is_extension && !in_extension {
            let (at, element) = place();
            self.found.push((at, element, true));
        }
        if self.tells_something(e, node, parent, grandparent, root_child) {
            let (at, element) = place();
            self.found.push((at, element, false));
        }
        for child in e.child_elements() {
            self.go(child, Some(e), parent, parent.is_none(), in_extension || is_extension);
        }
    }

    fn tells_something(&self, e: &Element, node: roxmltree::Node, parent: Option<&Element>, grandparent: Option<&Element>, root_child: bool) -> bool {
        let own: String = e.children.iter().filter_map(|n| if let Node::Text(t) = n { Some(&**t) } else { None }).collect();
        // What the rules wrote is no secret, though a party may be called "Company".
        let rule = self.rules.content(e, parent, grandparent, root_child);
        let is_written = matches!(rule, Some(Content::Text(text)) if text == own) || own.starts_with(LINE_ID);
        let is_figure = is_figure(&e.local) && own.bytes().all(|b| b.is_ascii_digit() || b"+-.,:TZ \t\r\n".contains(&b));
        !is_written && self.finder.finds(&own, is_figure)
            || e.attributes.iter().any(|a| self.finder.finds(&a.value, false))
            || e.declarations.iter().any(|(_, uri)| self.finder.names.contains(strip(uri)))
            || self.identity.contains(&node.id()) && self.finder.identifiers.contains(strip(&text_content(node)))
    }
}

/// A name in an extension can be as long as a book.
fn shortened(name: &str) -> String {
    const MOST: usize = 60;
    if name.chars().count() > MOST { name.chars().take(MOST).chain(['\u{2026}']).collect() } else { name.to_string() }
}

/// The namespaces the rules were made for.
fn is_known(ns: &str) -> bool {
    matches!(
        ns,
        UBL_INVOICE_NS
            | UBL_CREDIT_NOTE_NS
            | CAC
            | CBC
            | CII_NS
            | RAM
            | "urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100"
            | "urn:un:unece:uncefact:data:standard:QualifiedDataType:100"
    )
}

/// What is left to look at in the copy.
fn review(copy: &roxmltree::Document, rules: Rules, secrets: &[Secret]) -> Result<Review> {
    let tree = Document::from_roxmltree(copy);
    let mut search = Search {
        rules,
        finder: Finder::new(secrets)?,
        nodes: copy.descendants().filter(|n| n.is_element()).collect(),
        identity: identity_nodes(copy, rules.syntax).iter().map(|n| n.id()).collect(),
        at: 0,
        found: vec![],
    };
    if let Some(root) = tree.root() {
        search.go(root, None, None, false, false);
    }
    let mut review = Review::default();
    let (mut line, mut from) = (1, 0);
    // The places come in the order of the text.
    for (at, element, is_extension) in search.found {
        line += copy.input_text()[from..at].bytes().filter(|b| *b == b'\n').count();
        from = at;
        if is_extension { &mut review.extensions } else { &mut review.kept }.push(Place { line, element });
    }
    Ok(review)
}

fn describe_root(root: roxmltree::Node) -> String {
    let name = root.tag_name().name();
    match root.tag_name().namespace() {
        Some(ns) if !ns.trim().is_empty() => format!("a {name} document ({ns})"),
        _ => format!("a {name} document"),
    }
}

/// The anonymized invoice as UTF-8 XML (`XmlAnonymizationSupport.anonymize`).
pub fn anonymize(xml: &[u8]) -> Result<Anonymized> {
    let parsed = XmlDocument::parse(xml)?;
    let doc = parsed.doc();
    let Some(syntax) = syntax_of(doc.root_element()) else {
        return Err(facturx!(
            ANONYMIZE_FORMAT,
            "Anonymize needs a CII invoice or a UBL invoice or credit note; this XML is {}.",
            describe_root(doc.root_element())
        ));
    };
    let mut tree = Document::from_roxmltree(doc);
    drop_remarks(&mut tree.children);
    let rules = Rules::of(syntax, doc.root_element());
    let (mut copy, replaced) = anonymized_document(rules, &tree);
    let mut line = 0;
    scrub_line_ids(&mut copy.children, &mut line);
    // It is written with line breaks and can be larger. A file the app cannot open is of no use.
    let Some(anonymized) = crate::dom::serialize_within(&copy, true, MAX_XML_BYTES) else {
        return Err(FaktError::Facturx(format!("The anonymized copy would exceed the {} MiB limit.", MAX_XML_BYTES / (1024 * 1024)).into()));
    };
    let anonymized = anonymized.into_bytes();
    let result = XmlDocument::parse(&anonymized)?;
    if syntax_of(result.doc().root_element()) != Some(syntax) {
        return Err(facturx!(ANONYMIZE_RESULT, "Could not anonymize the invoice: the result is not a {} invoice.", syntax.name()));
    }
    let review = review(result.doc(), rules, &secrets(doc, syntax, &replaced))?;
    Ok(Anonymized { bytes: anonymized, review })
}

/// What a line ID that says something is replaced by, before its number.
const LINE_ID: &str = "ANONYMIZED-LINE-";

// Line identifiers can repeat invoice or order identifiers. Keep short
// numeric sequence numbers and replace free-form identifiers consistently.
fn scrub_line_ids(nodes: &mut [Node], line: &mut usize) {
    for node in nodes {
        let Node::Element(e) = node else { continue };
        let ubl_line = e.ns == CAC && matches!(e.local.as_str(), "InvoiceLine" | "CreditNoteLine" | "OrderLineReference");
        for child in &mut e.children {
            let Node::Element(c) = child else { continue };
            if (ubl_line && c.local == "ID") || (c.ns == RAM && c.local == "LineID") || (c.ns == CBC && c.local == "LineID") {
                let value = c.text_content();
                if value.len() > 5 || !value.bytes().all(|b| b.is_ascii_digit()) {
                    *line += 1;
                    c.set_text_content(&format!("{LINE_ID}{line}"));
                }
            }
        }
        scrub_line_ids(&mut e.children, line);
    }
}

/// Comments and processing instructions are not part of the invoice, and nobody knows whom they name. The Java
/// app leaves them in.
fn drop_remarks(nodes: &mut Vec<Node>) {
    nodes.retain(|n| matches!(n, Node::Element(_) | Node::Text(_)));
    for n in nodes {
        if let Node::Element(e) = n {
            drop_remarks(&mut e.children);
        }
    }
}

/// `FacturxService.anonymizeXml`.
pub fn anonymize_xml(xml: &[u8]) -> Result<Anonymized> {
    crate::document::require_xml_within_limit(xml)?;
    anonymize(xml)
}
