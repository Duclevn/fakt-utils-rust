//! `SMPClientReadOnly` of peppol-smp-client for the Peppol SMP 1.x API: the service group, the
//! signed service metadata with one SMP redirect, and the endpoint helpers.

use std::time::{Duration, SystemTime};

use roxmltree::{Document, Node};

use super::dsig::{self, KeySelector};
use super::pkix::{self, CheckResult, RevocationFetcher};
use super::x509::{self, Certificate};
use crate::id::{self, Identifier};

pub const NS_SMP: &str = "http://busdox.org/serviceMetadata/publishing/1.0/";
pub const NS_IDS: &str = "http://busdox.org/transport/identifiers/1.0/";
pub const NS_WSA: &str = "http://www.w3.org/2005/08/addressing";

/// An HTTP answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub reason: String,
    pub body: Vec<u8>,
}

/// Why a request got no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpFailure {
    /// The host could not be reached: unknown host, refused connection, timeout.
    Unavailable(String),
    Other(String),
}

/// The GET requests of the SMP client; HTTP redirects are followed by the transport.
pub trait SmpHttp: Send + Sync {
    fn get(&self, url: &str) -> Result<HttpResponse, HttpFailure>;
}

/// An `SMPClientException` and its subclasses, by what the caller tells apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SmpError {
    NotFound,
    Message(String),
}

impl SmpError {
    pub fn message(&self) -> String {
        match self {
            SmpError::NotFound => "com.helger.httpclient.response.ExtendedHttpResponseException: Not Found [404]".into(),
            SmpError::Message(m) => m.clone(),
        }
    }
}

/// `CIdentifier.getURIPercentEncoded`: `scheme::value`, with everything but `A-Za-z0-9-._~`
/// percent-encoded as UTF-8 and spaces as `+`.
pub fn uri_percent_encoded(identifier: &Identifier) -> String {
    let mut out = String::new();
    for b in identifier.uri_encoded().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `CIdentifier.createPercentDecoded`: `+` as a space, `%XX` as UTF-8; `None` where malformed.
pub fn percent_decoded(s: &str) -> Option<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = std::str::from_utf8(bytes.get(i + 1..i + 3)?).ok()?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// An `xs:dateTime`: its wall-clock time and its offset, as `XMLOffsetDateTime` keeps them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XmlDateTime {
    /// Seconds since 1970-01-01T00:00 of the local date and time, ignoring the offset.
    pub local_seconds: i64,
    pub nanos: u32,
    pub offset_seconds: Option<i32>,
}

impl XmlDateTime {
    pub fn parse(s: &str) -> Option<XmlDateTime> {
        let s = s.trim();
        let (date, time) = s.split_once('T')?;
        let negative = date.starts_with('-');
        let date = date.trim_start_matches('-');
        let mut d = date.splitn(3, '-');
        let year: i64 = d.next()?.parse().ok()?;
        let year = if negative { -year } else { year };
        let month: i64 = d.next()?.parse().ok()?;
        let day: i64 = d.next()?.parse().ok()?;
        let (clock, offset) = if let Some(c) = time.strip_suffix('Z') {
            (c, Some(0))
        } else if let Some(pos) = time.rfind(['+', '-']).filter(|&p| p >= 8) {
            let (c, o) = time.split_at(pos);
            let sign = if o.starts_with('-') { -1 } else { 1 };
            let (h, m) = o[1..].split_once(':')?;
            (c, Some(sign * (h.parse::<i32>().ok()? * 3600 + m.parse::<i32>().ok()? * 60)))
        } else {
            (time, None)
        };
        let mut c = clock.splitn(3, ':');
        let hour: i64 = c.next()?.parse().ok()?;
        let minute: i64 = c.next()?.parse().ok()?;
        let sec_text = c.next()?;
        let (secs, frac) = sec_text.split_once('.').unwrap_or((sec_text, ""));
        let second: i64 = secs.parse().ok()?;
        if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 60 {
            return None;
        }
        let nanos = if frac.is_empty() { 0 } else { format!("{:0<9}", &frac[..frac.len().min(9)]).parse().ok()? };
        let local_seconds = super::der::days_from_civil(year, month, day) * 86_400 + hour * 3600 + minute * 60 + second;
        Some(XmlDateTime { local_seconds, nanos, offset_seconds: offset })
    }

    /// `toInstant ()`: the offset, or UTC where there is none.
    pub fn to_instant(&self) -> SystemTime {
        let secs = self.local_seconds - self.offset_seconds.unwrap_or(0) as i64;
        let base = if secs >= 0 {
            SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64)
        } else {
            SystemTime::UNIX_EPOCH - Duration::from_secs((-secs) as u64)
        };
        base + Duration::from_nanos(self.nanos as u64)
    }

    fn local_nanos(&self) -> i128 {
        self.local_seconds as i128 * 1_000_000_000 + self.nanos as i128
    }
}

/// A `LocalDateTime` in nanoseconds since 1970-01-01T00:00 of the wall clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LocalDateTime(pub i128);

impl LocalDateTime {
    /// `LocalDateTime.now ()` in the system's time zone.
    pub fn now() -> LocalDateTime {
        LocalDateTime::of(SystemTime::now())
    }

    pub fn of(at: SystemTime) -> LocalDateTime {
        let utc = match at.duration_since(SystemTime::UNIX_EPOCH) {
            Ok(d) => d.as_nanos() as i128,
            Err(e) => -(e.duration().as_nanos() as i128),
        };
        LocalDateTime(utc + java_compat::date::local_offset_seconds(at) as i128 * 1_000_000_000)
    }
}

/// One endpoint of a process.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Endpoint {
    pub transport_profile: String,
    pub address: Option<String>,
    pub service_activation: Option<XmlDateTime>,
    pub service_expiration: Option<XmlDateTime>,
    /// The Base64 text of the `Certificate` element.
    pub certificate: Option<String>,
    pub service_description: String,
    pub technical_contact_url: String,
    pub technical_information_url: Option<String>,
}

impl Endpoint {
    /// `SMPClientReadOnly.isEndpointValidAt`.
    pub fn is_valid_at(&self, at: LocalDateTime) -> bool {
        if self.service_activation.is_some_and(|a| at.0 < a.local_nanos()) {
            return false;
        }
        if self.service_expiration.is_some_and(|e| at.0 > e.local_nanos()) {
            return false;
        }
        true
    }

    /// `getEndpointCertificate`: the DER of the certificate, `None` where it does not decode.
    pub fn certificate_der(&self) -> Option<Vec<u8>> {
        let text = self.certificate.as_deref()?;
        let body: String = text.lines().filter(|l| !l.trim_start().starts_with("-----")).collect();
        let der = x509::base64_decode(&body)?;
        Certificate::parse(&der)?;
        Some(der)
    }
}

/// One process and its endpoints.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Process {
    pub identifier: Option<Identifier>,
    pub endpoints: Vec<Endpoint>,
}

/// `ServiceInformationType`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceInformation {
    pub participant: Option<Identifier>,
    pub document_type: Option<Identifier>,
    pub processes: Option<Vec<Process>>,
}

/// `SignedServiceMetadataType`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignedServiceMetadata {
    pub service_information: Option<ServiceInformation>,
    pub redirect: Option<(String, String)>,
    /// The DER certificates in the signature's KeyInfo, in order.
    pub signing_certificates: Vec<Vec<u8>>,
    /// The `X509SubjectName` texts in the signature's KeyInfo.
    pub signing_subject_names: Vec<String>,
}

/// `ServiceGroupType`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServiceGroup {
    pub participant: Option<Identifier>,
    pub references: Option<Vec<String>>,
}

thread_local! {
    /// The SMP 1 schemas, compiled once per thread (the schema model is not shared between threads).
    static SCHEMAS: Option<fakt_xsd::SchemaSet> = {
        let sources = [
            ("xmldsig-core-schema.xsd", include_str!("../../schemas/xmldsig-core-schema.xsd")),
            ("peppol-identifiers-v1.xsd", include_str!("../../schemas/peppol-identifiers-v1.xsd")),
            ("ws-addr.xsd", include_str!("../../schemas/ws-addr.xsd")),
            ("peppol-smp-types-v1-ext.xsd", include_str!("../../schemas/peppol-smp-types-v1-ext.xsd")),
        ];
        let owned: Vec<(String, String)> = sources.iter().map(|(n, s)| (n.to_string(), s.to_string())).collect();
        fakt_xsd::SchemaSet::from_sources(&owned).ok()
    };
}

/// Parses an SMP answer the way the JAXB marshaller with schema does: `None` where it is not
/// well-formed, has a DTD, does not match the schema, or has another root.
fn read_document<'a>(text: &'a str, root: &str) -> Option<Document<'a>> {
    let doc = Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() }).ok()?;
    let element = doc.root_element();
    if element.tag_name().namespace() != Some(NS_SMP) || element.tag_name().name() != root {
        return None;
    }
    let valid = SCHEMAS.with(|set| set.as_ref().is_some_and(|set| set.validate(&doc).is_empty()));
    valid.then_some(doc)
}

fn child<'a, 'input>(node: Node<'a, 'input>, ns: &str, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|c| c.is_element() && c.tag_name().namespace() == Some(ns) && c.tag_name().name() == name)
}

fn children<'a, 'input>(node: Node<'a, 'input>, ns: &'a str, name: &'a str) -> impl Iterator<Item = Node<'a, 'input>> + 'a {
    node.children().filter(move |c| c.is_element() && c.tag_name().namespace() == Some(ns) && c.tag_name().name() == name)
}

fn text(node: Node) -> String {
    node.children().filter_map(|c| c.text()).collect()
}

fn identifier(node: Option<Node>) -> Option<Identifier> {
    let n = node?;
    Some(Identifier { scheme: n.attribute("scheme").unwrap_or("").to_string(), value: text(n) })
}

/// `xs:token` the way JAXB reads it: whitespace collapsed.
fn token(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse_service_group(bytes: &[u8]) -> Option<ServiceGroup> {
    let source = decode(bytes)?;
    let doc = read_document(&source, "ServiceGroup")?;
    let root = doc.root_element();
    let participant = identifier(child(root, NS_IDS, "ParticipantIdentifier"));
    let references = child(root, NS_SMP, "ServiceMetadataReferenceCollection")
        .map(|c| children(c, NS_SMP, "ServiceMetadataReference").map(|r| r.attribute("href").unwrap_or("").to_string()).collect());
    Some(ServiceGroup { participant, references })
}

pub fn parse_signed_service_metadata(bytes: &[u8]) -> Option<SignedServiceMetadata> {
    let source = decode(bytes)?;
    let doc = read_document(&source, "SignedServiceMetadata")?;
    let root = doc.root_element();
    let metadata = child(root, NS_SMP, "ServiceMetadata")?;
    let service_information = child(metadata, NS_SMP, "ServiceInformation").map(|si| ServiceInformation {
        participant: identifier(child(si, NS_IDS, "ParticipantIdentifier")),
        document_type: identifier(child(si, NS_IDS, "DocumentIdentifier")),
        processes: child(si, NS_SMP, "ProcessList").map(|list| {
            children(list, NS_SMP, "Process")
                .map(|p| Process {
                    identifier: identifier(child(p, NS_IDS, "ProcessIdentifier")),
                    endpoints: child(p, NS_SMP, "ServiceEndpointList")
                        .map(|l| children(l, NS_SMP, "Endpoint").map(endpoint).collect())
                        .unwrap_or_default(),
                })
                .collect()
        }),
    });
    let redirect = child(metadata, NS_SMP, "Redirect")
        .map(|r| (r.attribute("href").unwrap_or("").to_string(), child(r, NS_SMP, "CertificateUID").map(text).unwrap_or_default()));
    let signature = child(root, dsig::NS_DSIG, "Signature");
    let mut subject_names = Vec::new();
    if let Some(key_info) = signature.and_then(|s| child(s, dsig::NS_DSIG, "KeyInfo")) {
        for data in children(key_info, dsig::NS_DSIG, "X509Data") {
            for name in children(data, dsig::NS_DSIG, "X509SubjectName") {
                subject_names.push(text(name));
            }
        }
    }
    Some(SignedServiceMetadata {
        service_information,
        redirect,
        signing_certificates: signature.map(dsig::key_info_certificates).unwrap_or_default(),
        signing_subject_names: subject_names,
    })
}

fn endpoint(e: Node) -> Endpoint {
    let date = |name: &str| child(e, NS_SMP, name).and_then(|n| XmlDateTime::parse(&text(n)));
    Endpoint {
        transport_profile: e.attribute("transportProfile").unwrap_or("").to_string(),
        address: child(e, NS_WSA, "EndpointReference").and_then(|r| child(r, NS_WSA, "Address")).map(|a| text(a).trim().to_string()),
        service_activation: date("ServiceActivationDate"),
        service_expiration: date("ServiceExpirationDate"),
        certificate: child(e, NS_SMP, "Certificate").map(text),
        service_description: child(e, NS_SMP, "ServiceDescription").map(text).unwrap_or_default(),
        technical_contact_url: child(e, NS_SMP, "TechnicalContactUrl").map(|n| token(&text(n))).unwrap_or_default(),
        technical_information_url: child(e, NS_SMP, "TechnicalInformationUrl").map(|n| token(&text(n))),
    }
}

/// The text of an XML answer: its BOM or declared encoding, UTF-8 otherwise.
fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8(rest.to_vec()).ok();
    }
    if bytes.starts_with(&[0xFE, 0xFF]) || bytes.starts_with(&[0xFF, 0xFE]) {
        let be = bytes[0] == 0xFE;
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
        return String::from_utf16(&units).ok();
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(200)]).to_ascii_lowercase();
    if head.starts_with("<?xml") && (head.contains("encoding=\"iso-8859-1\"") || head.contains("encoding='iso-8859-1'")) {
        return Some(bytes.iter().map(|&b| b as char).collect());
    }
    String::from_utf8(bytes.to_vec()).ok()
}

/// `SMPClientReadOnly.getAllDocumentTypes`.
pub fn all_document_types(group: &ServiceGroup) -> Vec<Identifier> {
    let mut out = Vec::new();
    let (Some(participant), Some(references)) = (&group.participant, &group.references) else { return out };
    let start1 = format!("/{}/services/", participant.uri_encoded());
    let start2 = format!("/{}/services/", uri_percent_encoded(participant));
    for href in references {
        let Some(decoded) = percent_decoded(href) else { continue };
        let lower = decoded.to_lowercase();
        let found = [&start1, &start2].into_iter().find_map(|s| lower.find(&s.to_lowercase()).map(|p| p + s.len()));
        if let Some(start) = found {
            if let Some(doc_type) = parse_document_type(&decoded[start..]) {
                out.push(doc_type);
            }
        }
    }
    out
}

/// `PeppolIdentifierFactory.parseDocumentTypeIdentifier`: `scheme::value`, both valid.
fn parse_document_type(s: &str) -> Option<Identifier> {
    let (scheme, value) = s.split_once("::")?;
    id::create_document_type(scheme, value)
}

/// The key selector of the signed response handler: the trust store and the revocation check.
struct TrustStoreKeySelector<'a> {
    trust_store: &'a [Vec<u8>],
    fetcher: &'a dyn RevocationFetcher,
    now: SystemTime,
}

impl KeySelector for TrustStoreKeySelector<'_> {
    fn check(&self, cert: &Certificate) -> Result<(), String> {
        let result = pkix::check_certificate(cert, self.trust_store, self.now, self.fetcher);
        if result == CheckResult::Valid {
            Ok(())
        } else {
            Err(format!(
                "Failed to verify the contained SMP certificate (issuer '{}'; subject '{}') with result {}",
                cert.issuer_name(),
                cert.subject_name(),
                result.name()
            ))
        }
    }
}

/// `_isEqualRdn`: the same set of RDNs, in any order.
pub fn is_equal_rdn(a: &str, b: &str) -> bool {
    let (Some(x), Some(y)) = (rdn_set(a), rdn_set(b)) else { return false };
    x == y
}

fn rdn_set(name: &str) -> Option<std::collections::BTreeSet<(String, String)>> {
    let mut out = std::collections::BTreeSet::new();
    let mut current = String::new();
    let mut parts = Vec::new();
    let mut escaped = false;
    for c in name.chars() {
        if escaped {
            current.push(c);
            escaped = false;
        } else if c == '\\' {
            current.push(c);
            escaped = true;
        } else if c == ',' || c == ';' {
            parts.push(std::mem::take(&mut current));
        } else {
            current.push(c);
        }
    }
    if !name.trim().is_empty() {
        parts.push(current);
    }
    for part in parts {
        let (t, v) = part.split_once('=')?;
        out.insert((t.trim().to_ascii_uppercase(), v.trim().to_lowercase()));
    }
    Some(out)
}

/// The SMP client.
pub struct SmpClient<'a> {
    host: String,
    http: &'a dyn SmpHttp,
    trust_store: &'a [Vec<u8>],
    fetcher: &'a dyn RevocationFetcher,
}

impl<'a> SmpClient<'a> {
    pub fn new(smp_uri: &str, http: &'a dyn SmpHttp, trust_store: &'a [Vec<u8>], fetcher: &'a dyn RevocationFetcher) -> SmpClient<'a> {
        let host = if smp_uri.ends_with('/') { smp_uri.to_string() } else { format!("{smp_uri}/") };
        SmpClient { host, http, trust_store, fetcher }
    }

    /// `getSMPHostURI ()`.
    pub fn host(&self) -> &str {
        &self.host
    }

    fn execute(&self, url: &str) -> Result<Vec<u8>, SmpError> {
        let response = self.http.get(url).map_err(|f| match f {
            HttpFailure::Unavailable(m) => SmpError::Message(format!("Failed to contact the SMP server: {m}")),
            HttpFailure::Other(m) => SmpError::Message(format!("Unknown error thrown by SMP server ({m})")),
        })?;
        match response.status {
            200..=299 => Ok(response.body),
            404 => Err(SmpError::NotFound),
            400 | 403 => Err(SmpError::Message(format!(
                "com.helger.httpclient.response.ExtendedHttpResponseException: {} [{}]",
                response.reason, response.status
            ))),
            status => Err(SmpError::Message(format!("Error thrown with HTTP status code {status}"))),
        }
    }

    /// `getServiceGroupOrNull`.
    pub fn service_group_or_null(&self, participant: &Identifier) -> Result<Option<ServiceGroup>, SmpError> {
        let url = format!("{}{}", self.host, uri_percent_encoded(participant));
        match self.execute(&url) {
            Ok(body) => parse_service_group(&body).map(Some).ok_or_else(|| SmpError::Message("Malformed XML document returned from SMP server".into())),
            Err(SmpError::NotFound) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn signed(&self, url: &str, now: SystemTime) -> Result<SignedServiceMetadata, SmpError> {
        let body = self.execute(url)?;
        if body.is_empty() {
            return Err(SmpError::Message("SMP server response content is empty/could not be read".into()));
        }
        let text = decode(&body).ok_or_else(|| SmpError::Message("Error in validating signature returned from SMP server".into()))?;
        let doc = Document::parse_with_options(&text, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() })
            .map_err(|_| SmpError::Message("Error in validating signature returned from SMP server".into()))?;
        let selector = TrustStoreKeySelector { trust_store: self.trust_store, fetcher: self.fetcher, now };
        if let Err(e) = dsig::check_signatures(&doc, &selector) {
            return Err(SmpError::Message(if e.starts_with("Signature failed") || e.starts_with("Reference digest") {
                "Signature returned from SMP server was not valid with secure validation".into()
            } else {
                format!("Error in validating signature returned from SMP server: {e}")
            }));
        }
        parse_signed_service_metadata(&body).ok_or_else(|| SmpError::Message("Malformed XML document returned from SMP server".into()))
    }

    /// `getServiceMetadataOrNull`: verifies the signature, follows one SMP redirect and checks the
    /// returned identifiers.
    pub fn service_metadata_or_null(&self, participant: &Identifier, document_type: &Identifier, now: SystemTime) -> Result<Option<SignedServiceMetadata>, SmpError> {
        let url = format!("{}{}/services/{}", self.host, uri_percent_encoded(participant), uri_percent_encoded(document_type));
        let mut metadata = match self.signed(&url, now) {
            Ok(m) => m,
            Err(SmpError::NotFound) => return Ok(None),
            Err(e) => return Err(e),
        };
        if let Some((href, certificate_uid)) = metadata.redirect.clone() {
            metadata = match self.signed(&href, now) {
                Ok(m) => m,
                Err(SmpError::NotFound) => return Ok(None),
                Err(e) => return Err(e),
            };
            if !contains_redirect_subject(&metadata, &certificate_uid)? {
                return Err(SmpError::Message("The X509 certificate of the SMP Redirect did not contain the expected certificate subject.".into()));
            }
        }
        if let Some(si) = &metadata.service_information {
            check_identifiers(participant, si.participant.as_ref(), document_type, si.document_type.as_ref())?;
        }
        Ok(Some(metadata))
    }
}

/// `containsRedirectSubject` over the X509Data of the redirect target's signature.
fn contains_redirect_subject(metadata: &SignedServiceMetadata, certificate_uid: &str) -> Result<bool, SmpError> {
    if let Some(subject) = metadata.signing_subject_names.first() {
        if !is_equal_rdn(certificate_uid, subject) {
            return Err(SmpError::Message(format!(
                "The certificate UID of the redirect did not match the certificate subject which is '{subject}'. Required certificate UID is '{certificate_uid}'"
            )));
        }
        return Ok(true);
    }
    if let Some(der) = metadata.signing_certificates.first() {
        let Some(cert) = Certificate::parse(der) else { return Ok(false) };
        let subject = cert.subject_name();
        if !is_equal_rdn(certificate_uid, &subject) {
            return Err(SmpError::Message(format!(
                "The certificate UID of the redirect did not match the certificate/subject which '{subject}'. Required certificate UID is '{certificate_uid}'"
            )));
        }
        return Ok(true);
    }
    Ok(false)
}

/// `checkServiceMetadataIdentifiers` with the Peppol identifier factory: participant values of
/// `iso6523-actorid-upis` compare case-insensitively, document types exactly.
fn check_identifiers(participant: &Identifier, returned_participant: Option<&Identifier>, document_type: &Identifier, returned_document_type: Option<&Identifier>) -> Result<(), SmpError> {
    if let Some(r) = returned_participant {
        let case_insensitive = participant.scheme == id::PARTICIPANT_SCHEME_ISO6523_ACTORID_UPIS;
        let same = participant.scheme == r.scheme && if case_insensitive { participant.value.to_lowercase() == r.value.to_lowercase() } else { participant.value == r.value };
        if !same {
            return Err(SmpError::Message(format!(
                "The SMP response contained the participant identifier '{}' instead of the requested '{}'. This may indicate a case sensitivity issue on the SMP side.",
                r.uri_encoded(),
                participant.uri_encoded()
            )));
        }
    }
    if let Some(r) = returned_document_type {
        if document_type.scheme != r.scheme || document_type.value != r.value {
            return Err(SmpError::Message(format!(
                "The SMP response contained the document type identifier '{}' instead of the requested '{}'. This may indicate a case sensitivity issue on the SMP side.",
                r.uri_encoded(),
                document_type.uri_encoded()
            )));
        }
    }
    Ok(())
}

/// The Peppol SMP trust stores of 2025 (`PeppolTrustStores.Config2025`), production and test.
pub fn trust_store(production: bool) -> Vec<Vec<u8>> {
    let pem = if production { include_str!("../../truststore/smp-prod.pem") } else { include_str!("../../truststore/smp-test.pem") };
    x509::pem_certificates(pem)
}
