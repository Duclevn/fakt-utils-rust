//! Replaces the personal and commercial identity data of a CII or UBL invoice, for a copy that can
//! be shared (with a support desk, in a bug report or as a test file). A port of the Java app's
//! `XmlAnonymizationSupport`.
//!
//! The replacement rules are those of the two XSLT 1.0 stylesheets of ph-redact 2.0.0
//! (`xslt/cii-anonymize.xslt`, `xslt/ubl-anonymize.xslt`, Apache-2.0) with the app's override for
//! VAT identifiers: an identity transform on the source with whitespace-only text stripped, where
//! each listed element gets a fixed text. Party names, addresses, contacts, party and tax
//! identifiers, bank accounts, document numbers, references, notes and attached files are
//! replaced; amounts, tax rates and categories, currencies, countries, dates, quantities, item names
//! and the profile identifiers stay. The result is written as Saxon writes it with `indent="yes"`.
//!
//! Afterwards a check reads the main identity values of the original and refuses the result if one
//! is still there, as the Java app does.

use std::collections::{BTreeMap, HashSet};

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
            || (a.ns.is_empty() && matches!(a.local.as_str(),
                "schemeID" | "schemeVersionID" | "listID" | "listVersionID" | "unitCode" |
                "currencyID" | "format" | "languageID" | "mimeCode" | "encodingCode" | "characterSetCode"))
    });
}

/// The copy of `e`: `xsl:strip-space elements="*"`, then the templates.
fn transform(syntax: Syntax, e: &Element, parent: Option<&Element>, grandparent: Option<&Element>, root_child: bool, preserve: bool) -> Element {
    let preserve = match e.attributes.iter().find(|a| a.ns == XML_NS && a.local == "space") {
        Some(a) if a.value == "preserve" => true,
        Some(a) if a.value == "default" => false,
        _ => preserve,
    };
    let mut copy = e.alone();
    // Unsupported extensions are rejected after the bounded serialization
    // check. Leave their attributes intact for that size check.
    if matches!(&*e.ns, CBC | CAC | RAM | CII_NS) {
        retain_qualifiers(&mut copy);
    }
    if replaces_filename(syntax, e, parent) && e.attribute("filename").is_some() {
        copy.attributes.push(crate::dom::Attr::plain("filename", &format!("{LOWER}.bin")));
    }
    let rule = match syntax {
        Syntax::Cii => cii_rule(e, parent),
        Syntax::Ubl => ubl_rule(e, parent, grandparent, root_child),
    };
    match rule {
        Some(Content::Text(s)) => {
            if !s.is_empty() {
                copy.children.push(Node::Text(s));
            }
        }
        // Each text stays one of its own for [`kept_texts`]; written out they are one.
        Some(Content::Same) => own_texts(&e.children, &mut copy.children),
        Some(Content::Nothing) => {}
        None => {
            for n in &e.children {
                match n {
                    Node::Element(c) => copy.children.push(Node::Element(transform(syntax, c, Some(e), parent, false, preserve))),
                    Node::Text(s) if !preserve && is_xml_whitespace(s) => {}
                    other => copy.children.push(other.clone()),
                }
            }
        }
    }
    copy
}

fn own_texts(nodes: &[Node], out: &mut Vec<Node>) {
    for n in nodes {
        match n {
            Node::Text(_) => out.push(n.clone()),
            Node::Element(e) => own_texts(&e.children, out),
            _ => {}
        }
    }
}

fn anonymized_document(syntax: Syntax, doc: &Document) -> Document {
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
                        Node::Element(child) => copy.children.push(Node::Element(transform(syntax, child, Some(root), None, true, preserve))),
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
    Document { children }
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
            found.extend(children_named(&|p| matches!(p, "PostalAddress" | "Address"), &|c| matches!(c, "StreetName" | "AdditionalStreetName" | "CityName" | "PostalZone")));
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

/// A value the rules write: it carries the prefix, or it is a zero placeholder (postcode, phone number).
fn is_replacement(value: &str) -> bool {
    value.to_uppercase().contains(PREFIX) || value.chars().all(|c| matches!(c, '0' | '+' | '-' | '(' | ')' | '.') || java_whitespace(c))
}

/// The original's identity values, each mapped to true when it is an identifier (checked only in
/// the identity elements) and false when it is a name, address or contact (checked everywhere).
fn identity_values(doc: &roxmltree::Document, syntax: Syntax) -> Vec<(String, bool)> {
    let mut values: Vec<(String, bool)> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    for node in identity_nodes(doc, syntax) {
        let content = text_content(node);
        let value = strip(&content).to_string();
        if value.encode_utf16().count() < MIN_CHECKED_LENGTH || is_replacement(&value) {
            continue;
        }
        let identifier = node.tag_name().name().ends_with("ID") && !value.contains('@');
        // A value that is both an identifier and a name somewhere is checked everywhere.
        match index.get(&value) {
            Some(&i) => values[i].1 &= identifier,
            None => {
                index.insert(value.clone(), values.len());
                values.push((value, identifier));
            }
        }
    }
    values
}

/// Whether `name` stands in `text` as words of their own.
fn has_words(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        !text[..at].ends_with(char::is_alphanumeric) && !text[at + name.len()..].starts_with(char::is_alphanumeric)
    })
}

/// The identity values that are a text of their own in `nodes`, or part of the ID of a line, which stays as it
/// is. Written out, texts between which a comment was are one, and a name at the end of the first would no
/// longer be found.
fn kept_texts(nodes: &[Node], identity: &[(String, bool)], kept: &mut HashSet<String>) {
    for n in nodes {
        match n {
            Node::Text(text) => {
                let text = strip(text);
                if identity.iter().any(|(value, is_identifier)| !is_identifier && value == text) {
                    kept.insert(text.to_string());
                }
            }
            Node::Element(e) => {
                if e.local == "ID" && e.ns == CBC {
                    let id: String = e.children.iter().filter_map(|n| if let Node::Text(t) = n { Some(&**t) } else { None }).collect();
                    let names = identity.iter().filter(|(value, is_identifier)| !is_identifier && has_words(&id, value));
                    kept.extend(names.map(|(value, _)| value.clone()));
                }
                kept_texts(&e.children, identity, kept);
            }
            _ => {}
        }
    }
}

/// The identity values still in the result.
fn kept_values(result: &roxmltree::Document, syntax: Syntax, identity: &[(String, bool)]) -> HashSet<String> {
    if identity.is_empty() {
        return HashSet::new();
    }
    let anywhere: HashSet<&str> = identity.iter().filter(|(_, id)| !id).map(|(v, _)| v.as_str()).collect();
    let identifiers: HashSet<&str> = identity.iter().filter(|(_, id)| *id).map(|(v, _)| v.as_str()).collect();
    let mut kept: HashSet<String> = HashSet::new();
    if !anywhere.is_empty() {
        for n in result.root_element().descendants() {
            if n.is_text() {
                let v = strip(n.text().unwrap_or(""));
                if anywhere.contains(v) {
                    kept.insert(v.to_string());
                }
            } else if n.is_element() {
                // The DOM counts the namespace declarations among the attributes.
                let declared: Vec<String> = match n.parent_element() {
                    Some(p) => n.namespaces().filter(|ns| !p.namespaces().any(|q| q == *ns)).map(|ns| ns.uri().to_string()).collect(),
                    None => n.namespaces().filter(|ns| ns.name() != Some("xml")).map(|ns| ns.uri().to_string()).collect(),
                };
                for v in n.attributes().map(|a| a.value().to_string()).chain(declared) {
                    let v = strip(&v);
                    if anywhere.contains(v) {
                        kept.insert(v.to_string());
                    }
                }
            }
        }
    }
    for node in identity_nodes(result, syntax) {
        let content = text_content(node);
        let v = strip(&content);
        if identifiers.contains(v) {
            kept.insert(v.to_string());
        }
    }
    kept
}

fn describe_root(root: roxmltree::Node) -> String {
    let name = root.tag_name().name();
    match root.tag_name().namespace() {
        Some(ns) if !ns.trim().is_empty() => format!("a {name} document ({ns})"),
        _ => format!("a {name} document"),
    }
}

/// The anonymized invoice as UTF-8 XML (`XmlAnonymizationSupport.anonymize`).
pub fn anonymize(xml: &[u8]) -> Result<Vec<u8>> {
    let parsed = XmlDocument::parse(xml)?;
    let doc = parsed.doc();
    let Some(syntax) = syntax_of(doc.root_element()) else {
        return Err(facturx!(ANONYMIZE_FORMAT,
            "Anonymize needs a CII invoice or a UBL invoice or credit note; this XML is {}.",
            describe_root(doc.root_element())
        ));
    };
    let identity = identity_values(doc, syntax);
    let mut tree = Document::from_roxmltree(doc);
    drop_remarks(&mut tree.children);
    let mut copy = anonymized_document(syntax, &tree);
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
    // An extension has no known redaction policy. Never copy it on trust.
    if result.doc().descendants().filter(|n| n.is_element()).any(|n| {
        !matches!(n.tag_name().namespace().unwrap_or(""),
            UBL_INVOICE_NS | UBL_CREDIT_NOTE_NS | CAC | CBC | CII_NS | RAM |
            "urn:un:unece:uncefact:data:standard:UnqualifiedDataType:100" |
            "urn:un:unece:uncefact:data:standard:QualifiedDataType:100")
    }) {
        return Err(facturx!(ANONYMIZE_RESULT, "Could not anonymize an unsupported XML extension, so no copy was made."));
    }
    let mut kept = kept_values(result.doc(), syntax, &identity);
    kept_texts(&copy.children, &identity, &mut kept);
    // Check the parsed result too: removing a comment can join two text nodes.
    let sensitive: Vec<_> = identity.iter().filter(|(v, id)| !*id || v.len() >= 6)
        .map(|(v, _)| normalize_space(v).to_lowercase()).collect();
    for node in result.doc().descendants().filter(|n| n.is_element()) {
        let content = node.children().filter(|c| c.is_text()).filter_map(|n| n.text()).collect::<String>();
        for value in node.attributes().map(|a| a.value()).chain([content.as_str()]) {
            let folded = normalize_space(value).to_lowercase();
            for original in &sensitive {
                if folded.contains(original) {
                    kept.insert(original.clone());
                }
            }
        }
    }
    let kept = kept.len();
    if kept > 0 {
        // Never name the values: the message can end up in a bug report.
        return Err(if kept == 1 {
            facturx!(IDENTITY_RETAINED, "Could not anonymize the invoice: {} name, identifier or address was not replaced, so no copy was made.", kept)
        } else {
            facturx!(IDENTITY_RETAINED, "Could not anonymize the invoice: {} names, identifiers or addresses were not replaced, so no copy was made.", kept)
        });
    }
    Ok(anonymized)
}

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
                    c.set_text_content(&format!("{PREFIX}-LINE-{line}"));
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
pub fn anonymize_xml(xml: &[u8]) -> Result<Vec<u8>> {
    crate::document::require_xml_within_limit(xml)?;
    anonymize(xml)
}
