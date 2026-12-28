//! Peppol: the participants an invoice names, its transport document type and process, and whether
//! a participant's SMP registration can take it. A port of the Java app's `PeppolService`, its
//! records and `PeppolDocumentTypeFormatter`. The network lookup itself is [`NetworkClient`].

use std::collections::BTreeMap;
use std::time::SystemTime;

use helger_peppol::id::{self, Identifier};
use helger_peppol::{State, wildcard};

use crate::document::{FacturxDocument, InvoiceSourceType};
use crate::xml::XmlDocument;
use crate::{FaktError, Result};

const CII_NS: &str = "urn:un:unece:uncefact:data:standard:CrossIndustryInvoice:100";
const RAM_NS: &str = "urn:un:unece:uncefact:data:standard:ReusableAggregateBusinessInformationEntity:100";
const UBL_INVOICE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2";
const UBL_CREDIT_NOTE_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2";
const UBL_CAC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonAggregateComponents-2";
const UBL_CBC_NS: &str = "urn:oasis:names:specification:ubl:schema:xsd:CommonBasicComponents-2";
const PARTICIPANT_META_SCHEME: &str = "iso6523-actorid-upis";
const NON_REGISTRABLE_CODDEST: &str = "0205";
/// `EPredefinedDocumentTypeIdentifier._CEN_EU_EN16931_2017_CONFORMANT_PEPPOL_FRANCE_BILLING_FACTUR_X_1_0`.
pub const FACTUR_X_PDF_XML_DOCUMENT_TYPE: &str =
    "busdox-docid-qns::urn:peppol:doctype:pdf+xml##urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:Factur-X:1.0::D22B";
/// `ESMPTransportProfile.TRANSPORT_PROFILE_PEPPOL_AS4_V2`.
pub const PEPPOL_AS4_V2_TRANSPORT: &str = "peppol-transport-as4-v2_0";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BillingCapability {
    Supported,
    NotPublished,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Status {
    Registered,
    NotRegistered,
    LookupFailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InvoiceSupport {
    Supported,
    NotSupported,
    Checking,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointState {
    Eligible,
    Missing,
    MissingScheme,
    Email,
    InvalidScheme,
    NonRegistrable,
    InvalidValue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndpointMetadataStatus {
    Fetched,
    Missing,
    Failed,
    Truncated,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DocumentTypeMatchKind {
    Exact,
    Wildcard,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ProcessEndpointSupport {
    Supported,
    AvailableRequiresSelection,
    NotSupported,
    Checking,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Environment {
    Production,
    Test,
}

impl Environment {
    pub const ALL: [Environment; 2] = [Environment::Production, Environment::Test];

    pub fn label(self) -> &'static str {
        match self {
            Environment::Production => "Production",
            Environment::Test => "Test",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Party {
    Seller,
    Buyer,
}

impl Party {
    pub fn label(self) -> &'static str {
        match self {
            Party::Seller => "Seller",
            Party::Buyer => "Buyer",
        }
    }
}

/// A name of a business card entity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessName {
    pub language: String,
    pub value: String,
}

impl BusinessName {
    pub fn new(language: &str, value: &str) -> BusinessName {
        BusinessName { language: language.trim().into(), value: value.trim().into() }
    }
}

/// An entity of a participant's Peppol business card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessEntity {
    pub names: Vec<BusinessName>,
    pub country_code: String,
    /// `yyyy-mm-dd`.
    pub registration_date: Option<String>,
}

/// A Peppol participant identifier, `scheme:value` (ISO 6523).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParticipantId {
    pub scheme: String,
    pub value: String,
}

impl ParticipantId {
    pub fn new(scheme: &str, value: &str) -> Result<ParticipantId> {
        let (scheme, value) = (scheme.trim(), value.trim());
        if scheme.is_empty() || value.is_empty() {
            return Err(FaktError::Facturx("Peppol participant scheme and value are required.".into()));
        }
        Ok(ParticipantId { scheme: scheme.into(), value: value.into() })
    }

    pub fn display_value(&self) -> String {
        format!("{}:{}", self.scheme, self.value)
    }

    pub fn normalized_value(&self) -> String {
        self.display_value().to_lowercase()
    }
}

/// The certificate an SMP signed its answer with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmpCertificate {
    pub subject: String,
    pub issuer: String,
    pub serial_number: String,
    pub valid_from: Option<SystemTime>,
    pub valid_until: Option<SystemTime>,
    pub public_key_algorithm: String,
    pub public_key_size_bits: u32,
    pub signature_algorithm: String,
}

/// One endpoint an SMP advertises for a document type and process.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EndpointDetails {
    pub document_type: String,
    pub process: String,
    pub transport_profile: String,
    pub endpoint_url: String,
    pub service_description: String,
    pub service_active_from: Option<SystemTime>,
    pub service_expires_at: Option<SystemTime>,
    pub technical_contact_url: String,
    pub technical_information_url: String,
    pub certificate_subject: String,
    pub certificate_issuer: String,
    pub certificate_valid_from: Option<SystemTime>,
    pub certificate_valid_until: Option<SystemTime>,
    pub active: bool,
}

/// What a lookup found besides the registration itself.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DiscoveryDetails {
    pub sml_dns_zone: String,
    pub smp_url: String,
    pub document_types: Vec<String>,
    pub billing_endpoints: Vec<EndpointDetails>,
    pub business_entities: Vec<BusinessEntity>,
    pub smp_signing_certificates: Vec<SmpCertificate>,
    pub endpoint_metadata_statuses: BTreeMap<String, EndpointMetadataStatus>,
}

impl DiscoveryDetails {
    /// The details with statuses given; blank document types are left out of the statuses.
    pub fn new(
        sml_dns_zone: &str,
        smp_url: &str,
        document_types: Vec<String>,
        billing_endpoints: Vec<EndpointDetails>,
        business_entities: Vec<BusinessEntity>,
        smp_signing_certificates: Vec<SmpCertificate>,
        statuses: BTreeMap<String, EndpointMetadataStatus>,
    ) -> DiscoveryDetails {
        DiscoveryDetails {
            sml_dns_zone: sml_dns_zone.into(),
            smp_url: smp_url.into(),
            document_types,
            billing_endpoints,
            business_entities,
            smp_signing_certificates,
            endpoint_metadata_statuses: statuses.into_iter().filter(|(k, _)| !k.trim().is_empty()).collect(),
        }
    }

    /// The details with statuses inferred: a document type with an endpoint, or every one when
    /// `complete`, counts as fetched.
    pub fn inferred(
        sml_dns_zone: &str,
        smp_url: &str,
        document_types: Vec<String>,
        billing_endpoints: Vec<EndpointDetails>,
        business_entities: Vec<BusinessEntity>,
        smp_signing_certificates: Vec<SmpCertificate>,
        complete: Option<bool>,
    ) -> DiscoveryDetails {
        let complete = complete.unwrap_or(!billing_endpoints.is_empty());
        let mut statuses = BTreeMap::new();
        for d in &document_types {
            if d.trim().is_empty() {
                continue;
            }
            let has = billing_endpoints.iter().any(|e| &e.document_type == d);
            statuses.insert(d.clone(), if has || complete { EndpointMetadataStatus::Fetched } else { EndpointMetadataStatus::Unknown });
        }
        DiscoveryDetails::new(sml_dns_zone, smp_url, document_types, billing_endpoints, business_entities, smp_signing_certificates, statuses)
    }

    pub fn available(&self) -> bool {
        !self.sml_dns_zone.trim().is_empty()
            || !self.smp_url.trim().is_empty()
            || !self.document_types.is_empty()
            || !self.billing_endpoints.is_empty()
            || !self.business_entities.is_empty()
            || !self.smp_signing_certificates.is_empty()
    }

    pub fn endpoint_metadata_complete(&self) -> bool {
        !self.document_types.is_empty() && self.document_types.iter().all(|d| self.endpoint_metadata_statuses.get(d) == Some(&EndpointMetadataStatus::Fetched))
    }

    pub fn endpoint_metadata_status(&self, document_type: &str) -> EndpointMetadataStatus {
        if let Some(s) = self.endpoint_metadata_statuses.get(document_type) {
            return *s;
        }
        if self.billing_endpoints.iter().any(|e| e.document_type == document_type) || self.endpoint_metadata_complete() {
            EndpointMetadataStatus::Fetched
        } else {
            EndpointMetadataStatus::Unknown
        }
    }
}

/// The result of one lookup in one environment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LookupResult {
    pub environment: Environment,
    pub status: Status,
    pub billing_capability: BillingCapability,
    pub checked_at: SystemTime,
    pub message: String,
    pub discovery_details: DiscoveryDetails,
}

/// A participant an invoice names, and whether it can be looked up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndpointCandidate {
    pub party: Party,
    pub address: String,
    pub scheme: String,
    pub scheme_name: String,
    pub state: EndpointState,
    pub participant_id: Option<ParticipantId>,
    pub message: String,
}

impl EndpointCandidate {
    pub fn eligible(&self) -> bool {
        self.state == EndpointState::Eligible
    }
}

/// Whether a participant can take the invoice's document type and process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compatibility {
    pub document_type_status: InvoiceSupport,
    pub matched_smp_registration: String,
    pub document_type_match_kind: DocumentTypeMatchKind,
    pub requested_process: String,
    pub process_endpoint_status: ProcessEndpointSupport,
    pub process_endpoint_reason: String,
    pub matching_endpoints: Vec<EndpointDetails>,
}

/// What a network lookup returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkResult {
    pub registered: bool,
    pub billing_capability: BillingCapability,
    pub message: String,
    pub discovery_details: DiscoveryDetails,
}

/// Looks a participant up in the Peppol network.
pub trait NetworkClient: Send + Sync {
    fn lookup(&self, participant: &ParticipantId, environment: Environment) -> std::result::Result<NetworkResult, String>;
}

/// Java `String.trim ()`.
fn trim(s: &str) -> &str {
    s.trim_matches(|c: char| c <= ' ')
}

/// Java `String.strip ()`.
fn strip(s: &str) -> &str {
    s.trim_matches(|c: char| {
        matches!(c, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | '\u{001C}'..='\u{001F}')
            || (c.is_whitespace() && !matches!(c, '\u{00A0}' | '\u{2007}' | '\u{202F}' | '\u{0085}'))
    })
}

fn is_blank(s: &str) -> bool {
    strip(s).is_empty()
}

/// Today's date (UTC) as `yyyy-mm-dd`, for the removal dates of the code list.
fn today() -> String {
    crate::date::Date::today_utc().to_string()
}

fn is_removed(scheme: &id::ParticipantScheme) -> bool {
    !scheme.removal_date.is_empty() && scheme.removal_date <= today().as_str()
}

/// `PeppolService.parseParticipantId`.
pub fn parse_participant_id(input: &str) -> Result<ParticipantId> {
    let mut identifier = trim(input).to_string();
    let prefix = format!("{PARTICIPANT_META_SCHEME}::");
    if identifier.len() >= prefix.len() && identifier.is_char_boundary(prefix.len()) && identifier[..prefix.len()].eq_ignore_ascii_case(&prefix) {
        identifier = trim(&identifier[prefix.len()..]).to_string();
    } else if identifier.contains("::") {
        return Err(facturx!(PARTICIPANT_ID, "Use an ISO 6523 participant identifier such as 0225:123456789."));
    }
    let separator = identifier.find(':');
    let Some(separator) = separator.filter(|&s| s > 0 && s != identifier.len() - 1) else {
        return Err(facturx!(PARTICIPANT_SCHEME, "Enter the participant scheme and value, for example 0225:123456789."));
    };
    let scheme = trim(&identifier[..separator]).to_string();
    let value = trim(&identifier[separator + 1..]).to_string();
    match id::scheme_of_iso6523(&scheme) {
        Some(d) if !is_removed(&d) => {}
        _ => return Err(facturx!(INACTIVE_SCHEME, "Participant scheme {} is not an active Peppol scheme.", scheme)),
    }
    if scheme == NON_REGISTRABLE_CODDEST {
        return Err(facturx!(INVALID_SCHEME, "Participant scheme {} cannot be registered in Peppol SML/SMP.", scheme));
    }
    let participant = ParticipantId::new(&scheme, &value)?;
    if !id::is_participant_value_valid(PARTICIPANT_META_SCHEME, &participant.display_value()) {
        return Err(facturx!(PARTICIPANT_FORMAT, "The participant value does not match the format required by scheme {}.", scheme));
    }
    Ok(participant)
}

/// The first endpoint element of a party, as the Java app's XPath finds it.
fn first_endpoint<'a, 'i>(doc: &'a roxmltree::Document<'i>, party: Party) -> Option<roxmltree::Node<'a, 'i>> {
    let child = |n: roxmltree::Node<'a, 'i>, ns: &str, local: &str| -> Vec<roxmltree::Node<'a, 'i>> {
        n.children().filter(|c| c.is_element() && c.tag_name().name() == local && c.tag_name().namespace().unwrap_or("") == ns).collect()
    };
    let root = doc.root_element();
    let name = root.tag_name().name();
    let ns = root.tag_name().namespace().unwrap_or("");
    let mut found: Vec<roxmltree::Node> = Vec::new();
    if name == "CrossIndustryInvoice" && ns == CII_NS {
        let cii_party = if party == Party::Seller { "SellerTradeParty" } else { "BuyerTradeParty" };
        for t in child(root, CII_NS, "SupplyChainTradeTransaction") {
            for a in child(t, RAM_NS, "ApplicableHeaderTradeAgreement") {
                for p in child(a, RAM_NS, cii_party) {
                    for u in child(p, RAM_NS, "URIUniversalCommunication") {
                        found.extend(child(u, RAM_NS, "URIID"));
                    }
                }
            }
        }
    }
    if (name == "Invoice" && ns == UBL_INVOICE_NS) || (name == "CreditNote" && ns == UBL_CREDIT_NOTE_NS) {
        let ubl_party = if party == Party::Seller { "AccountingSupplierParty" } else { "AccountingCustomerParty" };
        for a in child(root, UBL_CAC_NS, ubl_party) {
            for p in child(a, UBL_CAC_NS, "Party") {
                found.extend(child(p, UBL_CBC_NS, "EndpointID"));
            }
        }
    }
    found.into_iter().min_by_key(|n| n.id().get())
}

fn is_email_scheme(scheme: &str) -> bool {
    ["EM", "EMAIL", "SMTP"].iter().any(|s| scheme.eq_ignore_ascii_case(s))
}

fn candidate(
    party: Party,
    address: &str,
    scheme: &str,
    scheme_name: &str,
    state: EndpointState,
    participant_id: Option<ParticipantId>,
    message: &str,
) -> EndpointCandidate {
    EndpointCandidate { party, address: address.into(), scheme: scheme.into(), scheme_name: scheme_name.into(), state, participant_id, message: message.into() }
}

fn endpoint(doc: &roxmltree::Document, party: Party) -> EndpointCandidate {
    let Some(element) = first_endpoint(doc, party) else {
        return candidate(party, "", "", "", EndpointState::Missing, None, "No Endpoint ID (electronic address) is declared in the invoice.");
    };
    let content: String = element.descendants().filter(|d| d.is_text()).map(|d| d.text().unwrap_or("")).collect();
    let address = trim(&content).to_string();
    let scheme = trim(element.attribute("schemeID").unwrap_or("")).to_string();
    if is_blank(&address) {
        return candidate(party, "", &scheme, "", EndpointState::Missing, None, "The Endpoint ID (electronic address) in the invoice is empty.");
    }
    if is_blank(&scheme) {
        return candidate(party, &address, "", "", EndpointState::MissingScheme, None, "Endpoint ID has no schemeID, so its type cannot be determined.");
    }
    if is_email_scheme(&scheme) {
        return candidate(party, &address, &scheme, "Email", EndpointState::Email, None, "Endpoint ID is an email address, not a Peppol participant ID.");
    }
    let definition = match id::scheme_of_iso6523(&scheme) {
        Some(d) if !is_removed(&d) => d,
        _ => {
            return candidate(
                party,
                &address,
                &scheme,
                "",
                EndpointState::InvalidScheme,
                None,
                &format!("Endpoint ID uses scheme {scheme}, which Peppol does not list, so it cannot be looked up."),
            );
        }
    };
    if scheme == NON_REGISTRABLE_CODDEST {
        return candidate(
            party,
            &address,
            &scheme,
            definition.name,
            EndpointState::NonRegistrable,
            None,
            "This electronic-address scheme cannot be registered in Peppol SML/SMP.",
        );
    }
    let participant = ParticipantId { scheme: scheme.clone(), value: address.clone() };
    if !id::is_participant_value_valid(PARTICIPANT_META_SCHEME, &participant.display_value()) {
        return candidate(
            party,
            &address,
            &scheme,
            definition.name,
            EndpointState::InvalidValue,
            None,
            "Endpoint ID does not match the Peppol participant identifier format.",
        );
    }
    candidate(party, &address, &scheme, definition.name, EndpointState::Eligible, Some(participant), "Ready for Peppol lookup.")
}

/// `PeppolService.findEndpoints`: the seller's and the buyer's electronic address.
pub fn find_endpoints_in(doc: &roxmltree::Document) -> Vec<EndpointCandidate> {
    vec![endpoint(doc, Party::Seller), endpoint(doc, Party::Buyer)]
}

/// `PeppolService.findEndpoints (byte[])`.
pub fn find_endpoints(xml: &[u8]) -> Result<Vec<EndpointCandidate>> {
    crate::document::require_xml_within_limit(xml)?;
    let parsed = XmlDocument::parse(xml)?;
    Ok(find_endpoints_in(parsed.doc()))
}

/// The DDD document type of a document, or of the one its envelope holds:
/// `scheme::<namespace>::<root>##<customization>::<version>`, or empty.
pub fn document_type_identifier_of(doc: &roxmltree::Document) -> String {
    let Some(details) = crate::identity::determine_document_details(doc) else { return String::new() };
    let (Some(customization), Some(version)) = (details.customization_id.as_deref(), details.syntax_version.as_deref()) else {
        return String::new();
    };
    if customization.is_empty() || version.is_empty() {
        return String::new();
    }
    let root = helger_ddd::unwrap(doc.root_element());
    let value = format!("{}::{}##{customization}::{version}", root.tag_name().namespace().unwrap_or(""), root.tag_name().name());
    let scheme =
        if value.contains(id::PEPPOL_PINT_INDICATOR) { id::DOCUMENT_TYPE_SCHEME_PEPPOL_DOCTYPE_WILDCARD } else { id::DOCUMENT_TYPE_SCHEME_BUSDOX_DOCID_QNS };
    format!("{scheme}::{value}")
}

/// The DDD process of a document: `cenbii-procid-ubl::<BT-23>`, or empty.
pub fn process_identifier_of(doc: &roxmltree::Document) -> String {
    match crate::identity::determine_document_details(doc).and_then(|d| d.process_id) {
        Some(p) if !p.is_empty() => format!("{}::{p}", id::DEFAULT_PROCESS_SCHEME),
        _ => String::new(),
    }
}

/// `PeppolService.determineDocumentTypeIdentifier (byte[])`.
pub fn determine_document_type_identifier(xml: &[u8]) -> Result<String> {
    crate::document::require_xml_within_limit(xml)?;
    let parsed = XmlDocument::parse(xml)?;
    Ok(document_type_identifier_of(parsed.doc()))
}

/// `PeppolService.determineProcessIdentifier (byte[])`.
pub fn determine_process_identifier(xml: &[u8]) -> Result<String> {
    crate::document::require_xml_within_limit(xml)?;
    let parsed = XmlDocument::parse(xml)?;
    Ok(process_identifier_of(parsed.doc()))
}

fn is_recognized_facturx_profile(profile: &str) -> bool {
    matches!(profile, "Factur-X Minimum" | "Factur-X Basic WL" | "Factur-X Basic" | "Factur-X Extended" | "Factur-X EN 16931")
}

fn has_france_ctc_buyer_routing(document: &FacturxDocument) -> Result<bool> {
    if document.original_xml.is_empty() {
        return Ok(false);
    }
    let endpoints = find_endpoints(&document.original_xml)?;
    Ok(endpoints.iter().find(|e| e.party == Party::Buyer).is_some_and(|e| e.eligible() && e.scheme == "0225"))
}

/// `PeppolService.determineDocumentTypeIdentifier (FacturxDocument, String)`: a Factur-X PDF routed
/// to a French buyer (scheme 0225) goes as the French `pdf+xml` document; any other PDF has no
/// transport document type; XML keeps `xml_document_type`.
pub fn document_type_for(document: &FacturxDocument, xml_document_type: &str) -> Result<String> {
    if document.source_type == InvoiceSourceType::Pdf {
        if is_recognized_facturx_profile(&document.summary.profile_name) && has_france_ctc_buyer_routing(document)? {
            return Ok(FACTUR_X_PDF_XML_DOCUMENT_TYPE.into());
        }
        return Ok(String::new());
    }
    Ok(xml_document_type.into())
}

/// `PeppolService.determineDocumentTypeIdentifier (FacturxDocument)`.
pub fn determine_document_type_for(document: &FacturxDocument) -> Result<String> {
    let xml = determine_document_type_identifier(&document.original_xml)?;
    document_type_for(document, &xml)
}

/// `PeppolService.determineProcessIdentifier (FacturxDocument)`: none for a PDF.
pub fn determine_process_for(document: &FacturxDocument) -> Result<String> {
    if document.source_type == InvoiceSourceType::Pdf || document.original_xml.is_empty() {
        return Ok(String::new());
    }
    determine_process_identifier(&document.original_xml)
}

fn parse_document_type(identifier: &str) -> Option<Identifier> {
    let separator = identifier.find("::")?;
    if separator == 0 || separator + 2 >= identifier.len() {
        return None;
    }
    id::create_document_type(&identifier[..separator], &identifier[separator + 2..])
}

fn same_identifier(left: &Identifier, right: &Identifier) -> bool {
    left.scheme == right.scheme && left.value == right.value
}

fn same_identifier_text(left: &str, right: &str) -> bool {
    match (parse_document_type(left), parse_document_type(right)) {
        (Some(l), Some(r)) => same_identifier(&l, &r),
        _ => false,
    }
}

fn predefined(identifier: &Identifier) -> Option<id::PredefinedDocumentType> {
    id::predefined_document_type(&identifier.uri_encoded())
}

struct DocumentTypeMatch {
    registration: String,
    kind: DocumentTypeMatchKind,
    invoice_definition: Option<id::PredefinedDocumentType>,
    registration_definition: Option<id::PredefinedDocumentType>,
}

fn select_document_type(invoice: &Identifier, published: &[String]) -> Option<DocumentTypeMatch> {
    let identifiers: Vec<Identifier> = published.iter().filter_map(|p| parse_document_type(p)).collect();
    for p in &identifiers {
        if same_identifier(invoice, p) {
            return Some(DocumentTypeMatch {
                registration: p.uri_encoded(),
                kind: DocumentTypeMatchKind::Exact,
                invoice_definition: predefined(invoice),
                registration_definition: predefined(p),
            });
        }
    }
    if invoice.scheme != id::DOCUMENT_TYPE_SCHEME_PEPPOL_DOCTYPE_WILDCARD {
        return None;
    }
    let sources: Vec<Identifier> = identifiers.into_iter().filter(|i| i.scheme == invoice.scheme).collect();
    if sources.is_empty() {
        return None;
    }
    let selected = wildcard::find_match(&sources, invoice)?;
    sources.iter().find(|p| same_identifier(&selected, p)).map(|p| DocumentTypeMatch {
        registration: p.uri_encoded(),
        kind: DocumentTypeMatchKind::Wildcard,
        invoice_definition: predefined(invoice),
        registration_definition: predefined(p),
    })
}

/// A Peppol process identifier names a URN, such as urn:fdc:peppol.eu:2017:poacc:billing:01:1.0.
pub fn is_peppol_process_urn(process: &str) -> bool {
    process_value(process).get(..4).is_some_and(|p| p.eq_ignore_ascii_case("urn:"))
}

fn process_value(process: &str) -> &str {
    strip(match process.find("::") {
        Some(i) => &process[i + 2..],
        None => process,
    })
}

fn allowed_processes(definition: Option<&id::PredefinedDocumentType>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in definition.map(|d| d.processes).unwrap_or(&[]) {
        match id::predefined_process_state(p) {
            Some(State::Removed) | None => {}
            Some(_) => {
                if !out.iter().any(|o| o == p) {
                    out.push(p.to_string());
                }
            }
        }
    }
    out
}

fn lifecycle_note(definition: Option<&id::PredefinedDocumentType>) -> &'static str {
    match definition {
        None => "The matched document type has no bundled eDEC definition; allowed processes cannot be inferred. ",
        Some(d) if d.state == State::Deprecated => "The matched document type is deprecated but remains usable for existing documents. ",
        Some(d) if d.is_abstract => "The SMP registration is a Peppol Wildcard Scheme entry. ",
        Some(_) => "",
    }
}

fn compat(
    status: InvoiceSupport,
    registration: &str,
    kind: DocumentTypeMatchKind,
    process: &str,
    endpoint_status: ProcessEndpointSupport,
    reason: &str,
    endpoints: Vec<EndpointDetails>,
) -> Compatibility {
    Compatibility {
        document_type_status: status,
        matched_smp_registration: registration.into(),
        document_type_match_kind: kind,
        requested_process: process.into(),
        process_endpoint_status: endpoint_status,
        process_endpoint_reason: reason.into(),
        matching_endpoints: endpoints,
    }
}

fn unknown(process: &str, reason: &str) -> Compatibility {
    compat(InvoiceSupport::Unknown, "", DocumentTypeMatchKind::None, process, ProcessEndpointSupport::Unknown, reason, Vec::new())
}

fn is_current_transport(e: &EndpointDetails) -> bool {
    e.transport_profile == PEPPOL_AS4_V2_TRANSPORT
}

fn process_list(endpoints: &[EndpointDetails]) -> String {
    let mut processes: Vec<&str> = endpoints.iter().map(|e| e.process.as_str()).filter(|p| !is_blank(p)).collect();
    processes.sort();
    processes.dedup();
    if processes.is_empty() { "none".into() } else { processes.join(", ") }
}

fn endpoint_compatibility(result: &LookupResult, supplied: &str, m: DocumentTypeMatch) -> Compatibility {
    // BT-23 is the Peppol process only where the invoice says so with a process URN; a CII invoice
    // can hold a business process code there instead (France's S1, B1, M1 and the like).
    let requested = if is_blank(supplied) || is_peppol_process_urn(supplied) { supplied } else { "" };
    let business_note = if requested == supplied {
        String::new()
    } else {
        format!("The invoice's business process (BT-23) {} is not a Peppol transport process. ", process_value(supplied))
    };
    let details = &result.discovery_details;
    let invoice_definition = m.invoice_definition.as_ref();
    let reg = m.registration.as_str();
    if invoice_definition.is_some_and(|d| d.state == State::Removed) {
        return compat(
            InvoiceSupport::NotSupported,
            reg,
            m.kind,
            requested,
            ProcessEndpointSupport::NotSupported,
            "The matched Peppol document type is removed from the current eDEC code list; it cannot establish current compatibility.",
            Vec::new(),
        );
    }
    if invoice_definition.is_some_and(|d| d.is_abstract) {
        return compat(
            InvoiceSupport::NotSupported,
            reg,
            m.kind,
            requested,
            ProcessEndpointSupport::NotSupported,
            "The matched Peppol document type is abstract and cannot be used as a concrete invoice type.",
            Vec::new(),
        );
    }
    if m.registration_definition.as_ref().is_some_and(|d| d.state == State::Removed) {
        return compat(
            InvoiceSupport::NotSupported,
            reg,
            m.kind,
            requested,
            ProcessEndpointSupport::NotSupported,
            "The matched SMP document-type registration is removed from the current eDEC code list; it cannot establish current compatibility.",
            Vec::new(),
        );
    }
    let definition = invoice_definition;
    let allowed = allowed_processes(definition);
    let document_endpoints: Vec<&EndpointDetails> = details.billing_endpoints.iter().filter(|e| same_identifier_text(&e.document_type, reg)).collect();
    let metadata_status = details.endpoint_metadata_status(reg);
    let allowed_endpoints: Vec<&EndpointDetails> = document_endpoints.iter().copied().filter(|e| allowed.contains(&e.process)).collect();
    let active: Vec<EndpointDetails> = allowed_endpoints.iter().filter(|e| e.active && is_current_transport(e)).map(|e| (*e).clone()).collect();
    let lifecycle = format!("{business_note}{}", lifecycle_note(definition));

    let selected = !is_blank(requested) && allowed.iter().any(|p| p == requested);
    if !is_blank(requested) && !selected {
        let processes = process_list(&active);
        let (status, reason) = if definition.is_none() {
            (
                ProcessEndpointSupport::Unknown,
                format!("{lifecycle}The concrete document type definition is unavailable, so the supplied process cannot be verified."),
            )
        } else {
            (
                ProcessEndpointSupport::NotSupported,
                format!(
                    "{lifecycle}The supplied process is not an allowed process for the matched document type; choose one of the allowed processes. Active allowed AS4 v2 processes: {processes}."
                ),
            )
        };
        return compat(InvoiceSupport::Supported, reg, m.kind, requested, status, &reason, active);
    }
    if document_endpoints.is_empty() && metadata_status != EndpointMetadataStatus::Fetched {
        return compat(
            InvoiceSupport::Supported,
            reg,
            m.kind,
            requested,
            ProcessEndpointSupport::Unknown,
            &format!("{lifecycle}The document type is published, but SMP process/endpoint metadata is unavailable."),
            active,
        );
    }
    if is_blank(requested) {
        let processes = process_list(&active);
        let allowed_text = if allowed.is_empty() {
            "No authoritative allowed process set is available from the bundled eDEC definition".to_string()
        } else {
            format!("Active allowed AS4 v2 processes: {processes}")
        };
        let status = match definition {
            None => ProcessEndpointSupport::Unknown,
            Some(_) if !active.is_empty() => ProcessEndpointSupport::AvailableRequiresSelection,
            Some(_) if metadata_status == EndpointMetadataStatus::Fetched => ProcessEndpointSupport::NotSupported,
            Some(_) => ProcessEndpointSupport::Unknown,
        };
        return compat(
            InvoiceSupport::Supported,
            reg,
            m.kind,
            requested,
            status,
            &format!("{lifecycle}The transport process is unresolved; select an allowed process. {allowed_text}."),
            active,
        );
    }
    let process_endpoints: Vec<&EndpointDetails> = allowed_endpoints.iter().copied().filter(|e| e.process == requested).collect();
    if process_endpoints.is_empty() {
        return compat(
            InvoiceSupport::Supported,
            reg,
            m.kind,
            requested,
            ProcessEndpointSupport::NotSupported,
            &format!("{lifecycle}The document type is published, but no endpoint advertises the requested allowed process."),
            active,
        );
    }
    let active_process: Vec<EndpointDetails> = process_endpoints.iter().filter(|e| e.active && is_current_transport(e)).map(|e| (*e).clone()).collect();
    if active_process.is_empty() {
        return compat(
            InvoiceSupport::Supported,
            reg,
            m.kind,
            requested,
            ProcessEndpointSupport::NotSupported,
            &format!("{lifecycle}The document type and process are published, but no active advertised Peppol AS4 v2 endpoint metadata is available."),
            Vec::new(),
        );
    }
    compat(
        InvoiceSupport::Supported,
        reg,
        m.kind,
        requested,
        ProcessEndpointSupport::Supported,
        &format!("{lifecycle}The document type and requested process have active advertised Peppol AS4 v2 endpoint metadata."),
        active_process,
    )
}

/// `PeppolService.compatibility`: document publication and the advertised process and endpoint
/// metadata, evaluated separately.
pub fn compatibility(invoice_document_type: &str, requested_process: &str, results: &[Option<LookupResult>], checking: bool) -> Compatibility {
    let process = requested_process;
    if checking {
        return compat(
            InvoiceSupport::Checking,
            "",
            DocumentTypeMatchKind::None,
            process,
            ProcessEndpointSupport::Checking,
            "Participant lookup in progress.",
            Vec::new(),
        );
    }
    let Some(invoice) = parse_document_type(invoice_document_type) else {
        return unknown(process, "Invoice document type or SMP lookup result is unavailable.");
    };
    if results.is_empty() {
        return unknown(process, "Invoice document type or SMP lookup result is unavailable.");
    }
    let mut conclusive = false;
    let mut inconclusive = false;
    for result in results {
        let Some(result) = result else {
            inconclusive = true;
            continue;
        };
        match result.status {
            Status::NotRegistered => {
                conclusive = true;
                continue;
            }
            Status::Registered => {}
            Status::LookupFailed => {
                inconclusive = true;
                continue;
            }
        }
        conclusive = true;
        if let Some(m) = select_document_type(&invoice, &result.discovery_details.document_types) {
            return endpoint_compatibility(result, process, m);
        }
    }
    if conclusive && !inconclusive {
        return compat(
            InvoiceSupport::NotSupported,
            "",
            DocumentTypeMatchKind::None,
            process,
            ProcessEndpointSupport::Unknown,
            "The SMP does not publish the invoice document type.",
            Vec::new(),
        );
    }
    unknown(process, "The SMP document-type result is inconclusive because one or more lookups failed.")
}

/// `PeppolService.invoiceSupport`.
pub fn invoice_support(invoice_document_type: &str, results: &[Option<LookupResult>], checking: bool) -> InvoiceSupport {
    compatibility(invoice_document_type, "", results, checking).document_type_status
}

/// Live lookups through a [`NetworkClient`]; nothing is cached.
pub struct Service<C: NetworkClient> {
    pub client: C,
    pub clock: Box<dyn Fn() -> SystemTime + Send + Sync>,
}

impl<C: NetworkClient> Service<C> {
    pub fn new(client: C) -> Service<C> {
        Service { client, clock: Box::new(SystemTime::now) }
    }

    pub fn with_clock(client: C, clock: impl Fn() -> SystemTime + Send + Sync + 'static) -> Service<C> {
        Service { client, clock: Box::new(clock) }
    }

    /// `PeppolService.refresh`: the same live lookup.
    pub fn refresh(&self, participant: &ParticipantId, environment: Environment) -> LookupResult {
        self.lookup(participant, environment)
    }

    /// `PeppolService.lookup`: a failure is a result too.
    pub fn lookup(&self, participant: &ParticipantId, environment: Environment) -> LookupResult {
        let now = (self.clock)();
        match self.client.lookup(participant, environment) {
            Ok(n) => LookupResult {
                environment,
                status: if n.registered { Status::Registered } else { Status::NotRegistered },
                billing_capability: n.billing_capability,
                checked_at: now,
                message: n.message,
                discovery_details: n.discovery_details,
            },
            Err(message) => LookupResult {
                environment,
                status: Status::LookupFailed,
                billing_capability: BillingCapability::Unknown,
                checked_at: now,
                message: format!("Peppol lookup failed: {message}"),
                discovery_details: DiscoveryDetails::default(),
            },
        }
    }

    /// `PeppolService.lookupBoth`.
    pub fn lookup_both(&self, participant: &ParticipantId) -> BTreeMap<Environment, LookupResult> {
        Environment::ALL.iter().map(|&e| (e, self.lookup(participant, e))).collect()
    }
}

/// `PeppolDocumentTypeFormatter.format`: the official name of a document type of the Peppol code
/// list, or a built name.
pub fn format_document_type(document_type: &str) -> String {
    if is_blank(document_type) {
        return "Other document".into();
    }
    let official = official_name(strip(document_type));
    if !is_blank(&official) {
        return official;
    }
    let lower = document_type.to_lowercase();
    let syntax = syntax_name(&lower);
    let profile = profile_name(&lower, &specification(document_type));
    let mut qualifiers: Vec<String> = Vec::new();
    if !is_blank(&profile) {
        qualifiers.push(profile);
    }
    if lower.contains("#conformant#") {
        qualifiers.push("EN 16931 conformant".into());
    } else if lower.contains("#compliant#") {
        qualifiers.push("EN 16931 compliant".into());
    }
    if qualifiers.is_empty() { syntax.into() } else { format!("{syntax} — {}", qualifiers.join(" · ")) }
}

fn specification(document_type: &str) -> String {
    let Some(start) = document_type.find("##") else { return String::new() };
    let mut customization = &document_type[start + 2..];
    if let Some(v) = customization.rfind("::") {
        customization = &customization[..v];
    }
    let spec = match customization.rfind('#') {
        Some(e) => &customization[e + 1..],
        None => customization,
    };
    if is_blank(spec) || spec.eq_ignore_ascii_case("urn:cen.eu:en16931:2017") { String::new() } else { spec.to_string() }
}

fn official_name(document_type: &str) -> String {
    let Some(separator) = document_type.find("::") else { return String::new() };
    if separator == 0 || separator + 2 >= document_type.len() {
        return String::new();
    }
    match id::create_document_type(&document_type[..separator], &document_type[separator + 2..]) {
        Some(identifier) => predefined(&identifier).map(|d| d.common_name.to_string()).unwrap_or_default(),
        None => String::new(),
    }
}

fn syntax_name(lower: &str) -> &'static str {
    if lower.contains("doctype:pdf+xml") {
        "Factur-X PDF + XML"
    } else if lower.contains("crossdomainacknowledgementandresponse") {
        "Cross-domain acknowledgement"
    } else if lower.contains("crossindustryinvoice") {
        "CII Invoice"
    } else if lower.contains("creditnote") {
        "UBL Credit Note"
    } else if lower.contains("invoice") {
        "UBL Invoice"
    } else {
        "Other document"
    }
}

fn profile_name(lower: &str, specification: &str) -> String {
    let spec = specification.to_lowercase();
    if is_blank(&spec) {
        let customization = lower.find("##").map(|i| &lower[i + 2..]).unwrap_or("");
        return if customization.starts_with("urn:cen.eu:en16931:2017::") { "EN 16931".into() } else { String::new() };
    }
    match spec.as_str() {
        "urn:fdc:peppol.eu:2017:poacc:selfbilling:3.0" => "Peppol BIS Self-Billing 3.0".into(),
        "urn:fdc:peppol.eu:2017:poacc:billing:3.0" => "Peppol BIS Billing 3.0".into(),
        "urn:peppol:france:billing:cius:1.0" => "France CIUS 1.0".into(),
        "urn:peppol:france:billing:extended:1.0" => "France Extended 1.0".into(),
        "urn:peppol:france:billing:factur-x:1.0" => format!("Factur-X 1.0{}", release_suffix(lower)),
        "urn:peppol:france:billing:cdv:1.0" => format!("France CDV 1.0{}", release_suffix(lower)),
        "urn:peppol:pint:billing-1" => "PINT Billing".into(),
        _ if spec.starts_with("urn:peppol:pint:billing-1@") => format!("PINT Billing {}", &specification["urn:peppol:pint:billing-1".len()..]),
        _ => specification.into(),
    }
}

fn release_suffix(lower: &str) -> String {
    match lower.rfind("::") {
        Some(s) if s + 2 < lower.len() => {
            let release = lower[s + 2..].to_uppercase();
            if release == "2.1" { String::new() } else { format!(" ({release})") }
        }
        _ => String::new(),
    }
}
