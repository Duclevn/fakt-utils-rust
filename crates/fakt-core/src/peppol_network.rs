//! The live Peppol lookup: `HelgerPeppolNetworkClient`, `TcpFirstNaptrUrlProvider` and
//! `PeppolBusinessCardReader` of the Java core, over the SMP client of `helger-peppol`.

use std::collections::BTreeMap;
use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, SystemTime};

use helger_peppol::id::{self, Identifier};
use helger_peppol::smp::client::{self as smp, HttpFailure, HttpResponse, LocalDateTime, SignedServiceMetadata, SmpClient, SmpHttp};
use helger_peppol::smp::naptr::{self, NaptrQuery, SystemNaptrQuery};
use helger_peppol::smp::pkix::RevocationFetcher;
use helger_peppol::smp::x509::{self, Certificate};

use crate::peppol::{
    BillingCapability, BusinessEntity, BusinessName, DiscoveryDetails, EndpointDetails, EndpointMetadataStatus, Environment, NetworkClient, NetworkResult,
    ParticipantId, SmpCertificate,
};
use crate::peppol_tls::RevocationTls;
use helger_peppol::State;
use ureq::unversioned::resolver::DefaultResolver;
use ureq::unversioned::transport::{ConnectProxyConnector, Connector, TcpConnector};

const METADATA_FETCH_CONCURRENCY: usize = 3;
/// At most this many document types get their metadata fetched, Billing first.
pub const MAX_METADATA_DOCUMENT_TYPES: usize = 64;
const PEPPOL_AS4_V2_TRANSPORT: &str = "peppol-transport-as4-v2_0";
const BIS_BILLING_PROCESS: (&str, &str) = ("cenbii-procid-ubl", "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0");
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);

/// `identifierText`: `scheme::value`, or the value where there is no scheme.
fn identifier_text(scheme: &str, value: &str) -> String {
    if scheme.trim().is_empty() { value.to_string() } else { format!("{scheme}::{value}") }
}

fn text_of(identifier: &Identifier) -> String {
    identifier_text(&identifier.scheme, &identifier.value)
}

fn is_facturx_document_type(identifier: &Identifier) -> bool {
    let value = identifier.value.to_lowercase();
    value.contains("urn:peppol:doctype:pdf+xml##") && value.contains("urn:peppol:france:billing:factur-x:")
}

/// `isBillingInvoice`.
pub fn is_billing_invoice(identifier: &Identifier) -> bool {
    if is_facturx_document_type(identifier) {
        return true;
    }
    let value = identifier.value.to_lowercase();
    let invoice_syntax = value.contains("::invoice##") || value.contains("::creditnote##") || value.contains("::crossindustryinvoice##");
    let billing_profile = value.contains("poacc:billing:3.0") || value.contains("pint:billing-1");
    invoice_syntax && billing_profile
}

/// `allowedProcessIdentifiers`: the processes the code list allows for a document type.
fn allowed_process_identifiers(document_type: &Identifier) -> Vec<String> {
    let Some(definition) = id::predefined_document_type(&text_of(document_type)) else { return Vec::new() };
    if definition.state == State::Removed || definition.is_abstract {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for p in definition.processes {
        if matches!(id::predefined_process_state(p), Some(s) if s != State::Removed) && !out.iter().any(|o| o == p) {
            out.push(p.to_string());
        }
    }
    out
}

/// `hasAnyActiveEndpoint`.
pub fn has_any_active_endpoint(document_type: &Identifier, metadata: &SignedServiceMetadata, checked_at: LocalDateTime) -> bool {
    let allowed = allowed_process_identifiers(document_type);
    if allowed.is_empty() {
        return false;
    }
    let Some(processes) = metadata.service_information.as_ref().and_then(|si| si.processes.as_ref()) else { return false };
    processes.iter().any(|process| {
        let id = process.identifier.as_ref().map(text_of).unwrap_or_default();
        allowed.contains(&id) && process.endpoints.iter().any(|e| e.transport_profile == PEPPOL_AS4_V2_TRANSPORT && e.is_valid_at(checked_at))
    })
}

/// `SMPClientReadOnly.getEndpointAt` for the BIS Billing process over AS4 v2; `Err` where the
/// metadata has no process list, as the library's null check throws.
fn has_bis_billing_endpoint(metadata: &SignedServiceMetadata, checked_at: LocalDateTime) -> Result<bool, String> {
    let Some(si) = metadata.service_information.as_ref() else { return Ok(false) };
    let processes = si.processes.as_ref().ok_or("ServiceMetadata.ServiceInformation.ProcessList")?;
    for process in processes {
        let same = process.identifier.as_ref().is_some_and(|p| p.scheme == BIS_BILLING_PROCESS.0 && p.value == BIS_BILLING_PROCESS.1);
        if same {
            return Ok(process.endpoints.iter().any(|e| e.transport_profile == PEPPOL_AS4_V2_TRANSPORT && e.is_valid_at(checked_at)));
        }
    }
    Ok(false)
}

fn system_time(t: Option<smp::XmlDateTime>) -> Option<SystemTime> {
    t.map(|t| t.to_instant())
}

/// `collectEndpoints`.
fn collect_endpoints(metadata: &SignedServiceMetadata, target: &mut Vec<EndpointDetails>, checked_at: LocalDateTime) {
    let Some(si) = metadata.service_information.as_ref() else { return };
    let document_type = si.document_type.as_ref().map(text_of).unwrap_or_default();
    let Some(processes) = si.processes.as_ref() else { return };
    for process in processes {
        let process_id = process.identifier.as_ref().map(text_of).unwrap_or_default();
        for endpoint in &process.endpoints {
            let der = endpoint.certificate_der();
            let cert = der.as_deref().and_then(Certificate::parse);
            target.push(EndpointDetails {
                document_type: document_type.clone(),
                process: process_id.clone(),
                transport_profile: endpoint.transport_profile.clone(),
                endpoint_url: endpoint.address.clone().unwrap_or_default(),
                service_description: endpoint.service_description.clone(),
                service_active_from: system_time(endpoint.service_activation),
                service_expires_at: system_time(endpoint.service_expiration),
                technical_contact_url: endpoint.technical_contact_url.clone(),
                technical_information_url: endpoint.technical_information_url.clone().unwrap_or_default(),
                certificate_subject: cert.as_ref().map(|c| c.subject_name()).unwrap_or_default(),
                certificate_issuer: cert.as_ref().map(|c| c.issuer_name()).unwrap_or_default(),
                certificate_valid_from: cert.as_ref().map(|c| c.not_before),
                certificate_valid_until: cert.as_ref().map(|c| c.not_after),
                active: endpoint.is_valid_at(checked_at),
            });
        }
    }
}

/// `smpCertificate` of a certificate.
pub fn smp_certificate(cert: &Certificate) -> SmpCertificate {
    let name = cert.signature_algorithm_name();
    let oid = &cert.signature_oid;
    let signature_algorithm = if name.is_empty() { oid.clone() } else if oid.is_empty() { name } else { format!("{name} ({oid})") };
    SmpCertificate {
        subject: cert.subject_name(),
        issuer: cert.issuer_name(),
        serial_number: cert.serial_decimal(),
        valid_from: Some(cert.not_before),
        valid_until: Some(cert.not_after),
        public_key_algorithm: cert.key_algorithm(),
        public_key_size_bits: cert.key_size_bits(),
        signature_algorithm,
    }
}

/// `extractSmpSigningCertificatesWithKeys`: fingerprint and details of each embedded certificate.
fn extract_with_keys(metadata: Option<&SignedServiceMetadata>) -> Vec<(String, SmpCertificate)> {
    let Some(metadata) = metadata else { return Vec::new() };
    metadata
        .signing_certificates
        .iter()
        .filter(|d| !d.is_empty())
        .filter_map(|d| Certificate::parse(d).map(|c| (x509::sha256_hex(d), smp_certificate(&c))))
        .collect()
}

/// `extractSmpSigningCertificates`.
pub fn extract_smp_signing_certificates(metadata: Option<&SignedServiceMetadata>) -> Vec<SmpCertificate> {
    extract_with_keys(metadata).into_iter().map(|(_, c)| c).collect()
}

/// `MetadataCollection`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetadataCollection {
    pub endpoints: Vec<EndpointDetails>,
    pub metadata_failed: bool,
    pub active_billing_endpoint: bool,
    pub endpoint_metadata_statuses: BTreeMap<String, EndpointMetadataStatus>,
    pub smp_signing_certificates: Vec<SmpCertificate>,
}

/// One metadata request; `Err` is any failure of the request.
pub type MetadataResult = Result<Option<SignedServiceMetadata>, String>;

/// `selectMetadataDocumentTypes`: Billing first, then by identifier text, at most 64.
fn select_metadata_document_types(document_types: &[Identifier]) -> Vec<Identifier> {
    let mut sorted: Vec<Identifier> = document_types.to_vec();
    sorted.sort_by(|a, b| (!is_billing_invoice(a), text_of(a)).cmp(&(!is_billing_invoice(b), text_of(b))));
    sorted.truncate(MAX_METADATA_DOCUMENT_TYPES);
    sorted
}

/// `collectDocumentMetadataParallel`: at most `concurrency` requests at once, the results reduced
/// in the order of the selected document types.
pub fn collect_document_metadata_parallel(
    document_types: &[Identifier],
    fetcher: &(dyn Fn(&Identifier) -> MetadataResult + Sync),
    checked_at: LocalDateTime,
    concurrency: usize,
) -> MetadataCollection {
    let selected = select_metadata_document_types(document_types);
    let next = AtomicUsize::new(0);
    let results: Mutex<Vec<Option<MetadataResult>>> = Mutex::new(vec![None; selected.len()]);
    std::thread::scope(|scope| {
        for _ in 0..concurrency.max(1).min(selected.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::SeqCst);
                    let Some(document_type) = selected.get(index) else { break };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| fetcher(document_type)))
                        .unwrap_or_else(|_| Err("metadata request failed".into()));
                    if let Ok(mut r) = results.lock() {
                        r[index] = Some(result);
                    }
                }
            });
        }
    });
    let results = results.into_inner().unwrap_or_default();

    let mut collection = MetadataCollection::default();
    let mut certificates: BTreeMap<String, SmpCertificate> = BTreeMap::new();
    for (document_type, result) in selected.iter().zip(results) {
        let text = text_of(document_type);
        let failed = |collection: &mut MetadataCollection| {
            if is_billing_invoice(document_type) {
                collection.metadata_failed = true;
            }
            collection.endpoint_metadata_statuses.insert(text.clone(), EndpointMetadataStatus::Failed);
        };
        let metadata = match result.unwrap_or_else(|| Err("not fetched".into())) {
            Ok(Some(m)) => m,
            Ok(None) => {
                collection.endpoint_metadata_statuses.insert(text.clone(), EndpointMetadataStatus::Missing);
                continue;
            }
            Err(_) => {
                failed(&mut collection);
                continue;
            }
        };
        collection.endpoint_metadata_statuses.insert(text.clone(), EndpointMetadataStatus::Fetched);
        for (fingerprint, details) in extract_with_keys(Some(&metadata)) {
            certificates.entry(fingerprint).or_insert(details);
        }
        if is_facturx_document_type(document_type) || (is_billing_invoice(document_type) && !allowed_process_identifiers(document_type).is_empty()) {
            collection.active_billing_endpoint |= has_any_active_endpoint(document_type, &metadata, checked_at);
        } else if is_billing_invoice(document_type) {
            match has_bis_billing_endpoint(&metadata, checked_at) {
                Ok(active) => collection.active_billing_endpoint |= active,
                Err(_) => {
                    failed(&mut collection);
                    continue;
                }
            }
        }
        collect_endpoints(&metadata, &mut collection.endpoints, checked_at);
    }
    for document_type in document_types {
        let text = text_of(document_type);
        let status = *collection.endpoint_metadata_statuses.entry(text).or_insert(EndpointMetadataStatus::Truncated);
        if is_billing_invoice(document_type) && status == EndpointMetadataStatus::Truncated {
            collection.metadata_failed = true;
        }
    }
    collection.smp_signing_certificates = certificates.into_values().collect();
    collection
}

/// `awaitBusinessCard`: the card if it arrives within a second of the metadata, else none.
pub fn await_business_card(card: &mpsc::Receiver<Vec<BusinessEntity>>) -> Vec<BusinessEntity> {
    card.recv_timeout(Duration::from_secs(1)).unwrap_or_default()
}

// --- PeppolBusinessCardReader

const MAX_CARD_BYTES: usize = 1024 * 1024;
const MAX_CARD_REDIRECTS: usize = 3;

/// What one HTTP exchange of the card produced: a redirect target, a body, or nothing usable.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exchange {
    pub location: Option<String>,
    pub body: Option<Vec<u8>>,
}

/// One GET without following redirects: status, `Location` header and up to `limit` body bytes.
pub trait CardHttp: Send + Sync {
    fn get(&self, url: &str, limit: usize) -> Result<(u16, Option<String>, Vec<u8>), String>;
}

/// `PeppolBusinessCardReader.exchange`.
pub fn exchange(status: u16, location: Option<String>, body: Option<Vec<u8>>) -> Exchange {
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        return Exchange { location, body: None };
    }
    match body {
        Some(b) if status == 200 && b.len() <= MAX_CARD_BYTES => Exchange { location: None, body: Some(b) },
        _ => Exchange::default(),
    }
}

/// A parsed `https` URI: host (lower case) and effective port.
fn https_authority(uri: &str) -> Option<(String, u16)> {
    let rest = uri.get(..8).filter(|s| s.eq_ignore_ascii_case("https://")).map(|_| &uri[8..])?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let (h, rest) = stripped.split_once(']')?;
        (h.to_string(), rest.strip_prefix(':').map(|p| p.parse().ok()).unwrap_or(Some(443))?)
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h.to_string(), p.parse().ok()?),
            None => (authority.to_string(), 443),
        }
    };
    (!host.is_empty()).then(|| (host.to_lowercase(), port))
}

/// `sameHostHttps`.
pub fn same_host_https(origin: &str, target: &str) -> bool {
    matches!((https_authority(origin), https_authority(target)), (Some(a), Some(b)) if a == b)
}

/// Resolves a `Location` against the current URI, as `URI.resolve` does for the usual forms.
fn resolve(base: &str, location: &str) -> String {
    if location.contains("://") {
        return location.to_string();
    }
    let scheme_end = base.find("://").map_or(0, |i| i + 3);
    let authority_end = base[scheme_end..].find('/').map_or(base.len(), |i| scheme_end + i);
    if let Some(rest) = location.strip_prefix("//") {
        return format!("{}{rest}", &base[..scheme_end]);
    }
    if location.starts_with('/') {
        return format!("{}{location}", &base[..authority_end]);
    }
    let path = &base[authority_end..];
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    format!("{}{dir}{location}", &base[..authority_end])
}

/// `PeppolBusinessCardReader.fetch`: the card of a participant at its SMP, over HTTPS only, with
/// at most three redirects on the same host. Any failure is an empty card.
pub fn fetch_business_card(smp_url: &str, participant: &Identifier, http: &dyn CardHttp) -> Vec<BusinessEntity> {
    let base = if smp_url.ends_with('/') { smp_url.to_string() } else { format!("{smp_url}/") };
    let origin = format!("{base}businesscard/{}", participant.uri_encoded());
    if https_authority(&origin).is_none() {
        return Vec::new();
    }
    let mut current = origin.clone();
    for redirects in 0..=MAX_CARD_REDIRECTS {
        let Ok((status, location, body)) = http.get(&current, MAX_CARD_BYTES + 1) else { return Vec::new() };
        let ex = exchange(status, location, Some(body));
        if let Some(body) = ex.body {
            return parse_business_card(&body);
        }
        let Some(location) = ex.location else { return Vec::new() };
        if redirects == MAX_CARD_REDIRECTS {
            return Vec::new();
        }
        let next = resolve(&current, &location);
        if !same_host_https(&origin, &next) {
            return Vec::new();
        }
        current = next;
    }
    Vec::new()
}

fn named_children<'a, 'input>(n: roxmltree::Node<'a, 'input>, name: &str) -> Vec<roxmltree::Node<'a, 'input>> {
    n.children().filter(|c| c.is_element() && c.tag_name().name() == name).collect()
}

/// `PeppolBusinessCardReader.parse`.
pub fn parse_business_card(xml: &[u8]) -> Vec<BusinessEntity> {
    if xml.is_empty() || xml.len() > MAX_CARD_BYTES {
        return Vec::new();
    }
    let Ok(text) = crate::xml::decode(xml) else { return Vec::new() };
    let Ok(doc) = roxmltree::Document::parse_with_options(&text, roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() }) else {
        return Vec::new();
    };
    let content = |n: roxmltree::Node| -> String { n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect() };
    doc.descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "BusinessEntity")
        .map(|entity| {
            let names = named_children(entity, "Name")
                .into_iter()
                .map(|n| BusinessName::new(n.attribute("language").unwrap_or(""), &content(n)))
                .filter(|n| !n.value.trim().is_empty())
                .collect();
            let country_code = named_children(entity, "CountryCode").first().map(|c| content(*c).trim().to_string()).unwrap_or_default();
            let registration_date = entity
                .attribute("registrationDate")
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .and_then(java_compat::Date::parse)
                .map(|d| d.to_string());
            BusinessEntity { names, country_code, registration_date }
        })
        .collect()
}

// --- The HTTP transport: ureq with rustls on ring.

/// The HTTP requests of a lookup: SMP queries, the business card, CRLs and OCSP.
pub struct HttpTransport {
    /// To the SMP: no redirects, and its certificates' revocation status is checked.
    smp: ureq::Agent,
    revocation: Arc<RevocationTransport>,
    no_follow: ureq::Agent,
}

/// The requests for CRLs and OCSP answers, which the JDK makes with redirects and without a revocation check.
struct RevocationTransport {
    follow: ureq::Agent,
}

impl Default for HttpTransport {
    fn default() -> Self {
        let config = |redirects: u32| {
            ureq::Agent::config_builder()
                .tls_config(crate::peppol_directory::tls_config())
                .max_redirects(redirects)
                .http_status_as_error(false)
                .timeout_connect(Some(CONNECT_TIMEOUT))
                .timeout_recv_response(Some(RESPONSE_TIMEOUT))
                .timeout_recv_body(Some(RESPONSE_TIMEOUT))
                .build()
        };
        let revocation = Arc::new(RevocationTransport { follow: config(50).new_agent() });
        // Without a working TLS setup there is no agent for the SMP, rather than one that skips the check.
        let tls = RevocationTls::with_web_roots(revocation.clone()).expect("the built-in TLS setup");
        let connector = ().chain(ConnectProxyConnector::default()).chain(TcpConnector::default()).chain(tls);
        let smp = ureq::Agent::with_parts(config(0), connector, DefaultResolver::default());
        HttpTransport { smp, revocation, no_follow: config(0).new_agent() }
    }
}

/// `SMPHttpClientSettings.DEFAULT_SMP_RETRY_COUNT` is one: how long to wait before the one retry of a 429 or 503,
/// `None` where the SMP wants a longer wait than an answer may take. The 30 seconds of `DEFAULT_MAX_RETRY_AFTER`
/// never count, for the retry strategy of Apache HttpClient has checked the response timeout first.
pub fn retry_after(status: u16, header: Option<&str>, now: SystemTime) -> Option<Duration> {
    if !matches!(status, 429 | 503) {
        return None;
    }
    let millis = header.and_then(|value| {
        let digits = value.strip_prefix(['+', '-']).unwrap_or(value);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            return value.parse::<i64>().ok().map(|s| s.saturating_mul(1000));
        }
        let since_epoch = now.duration_since(SystemTime::UNIX_EPOCH).ok()?.as_millis() as i64;
        crate::peppol_directory::http_date(value, now).map(|at| at.saturating_mul(1000).saturating_sub(since_epoch))
    });
    let wait = Duration::from_millis(millis.filter(|m| *m > 0).unwrap_or(1000) as u64);
    (wait <= RESPONSE_TIMEOUT).then_some(wait)
}

/// The failures `DefaultHttpRequestRetryStrategy` retries at once: a connection that broke, but not one that was
/// refused, timed out or failed in TLS.
fn is_broken_connection(e: &ureq::Error) -> bool {
    use std::io::ErrorKind::{BrokenPipe, ConnectionAborted, ConnectionReset, UnexpectedEof};
    matches!(e, ureq::Error::Io(io) if matches!(io.kind(), ConnectionReset | ConnectionAborted | BrokenPipe | UnexpectedEof))
}

fn failure(e: ureq::Error) -> HttpFailure {
    match e {
        ureq::Error::Timeout(t) => HttpFailure::Unavailable(format!("java.net.SocketTimeoutException - {t}")),
        ureq::Error::HostNotFound => HttpFailure::Unavailable("java.net.UnknownHostException - host not found".into()),
        ureq::Error::ConnectionFailed => HttpFailure::Unavailable("java.net.ConnectException - Connection refused".into()),
        ureq::Error::Io(io) if matches!(io.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::TimedOut) => {
            HttpFailure::Unavailable(format!("java.net.ConnectException - {io}"))
        }
        other => HttpFailure::Other(other.to_string()),
    }
}

fn read_body(response: &mut ureq::http::Response<ureq::Body>, limit: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    response.body_mut().as_reader().take(limit as u64).read_to_end(&mut body).map_err(|e| e.to_string())?;
    Ok(body)
}

impl SmpHttp for HttpTransport {
    fn get(&self, url: &str) -> Result<HttpResponse, HttpFailure> {
        let mut answer = self.smp.get(url).call();
        let wait = match &answer {
            Ok(r) => retry_after(r.status().as_u16(), r.headers().get("Retry-After").and_then(|v| v.to_str().ok()), SystemTime::now()),
            Err(e) => is_broken_connection(e).then_some(Duration::ZERO),
        };
        if let Some(wait) = wait {
            drop(answer);
            std::thread::sleep(wait);
            answer = self.smp.get(url).call();
        }
        let mut response = answer.map_err(failure)?;
        let status = response.status();
        let body = read_body(&mut response, 64 * 1024 * 1024).map_err(HttpFailure::Other)?;
        Ok(HttpResponse { status: status.as_u16(), reason: status.canonical_reason().unwrap_or("").to_string(), body })
    }
}

impl RevocationFetcher for HttpTransport {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        self.revocation.get(url)
    }

    fn post(&self, url: &str, content_type: &str, body: &[u8]) -> Result<Vec<u8>, String> {
        self.revocation.post(url, content_type, body)
    }
}

impl RevocationFetcher for RevocationTransport {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        let mut response = self.follow.get(url).call().map_err(|e| e.to_string())?;
        if response.status() != 200 {
            return Err(format!("HTTP status {}", response.status().as_u16()));
        }
        read_body(&mut response, 64 * 1024 * 1024)
    }

    fn post(&self, url: &str, content_type: &str, body: &[u8]) -> Result<Vec<u8>, String> {
        let mut response = self.follow.post(url).header("Content-Type", content_type).send(body).map_err(|e| e.to_string())?;
        if response.status() != 200 {
            return Err(format!("HTTP status {}", response.status().as_u16()));
        }
        read_body(&mut response, 1024 * 1024)
    }
}

impl CardHttp for HttpTransport {
    fn get(&self, url: &str, limit: usize) -> Result<(u16, Option<String>, Vec<u8>), String> {
        let mut response = self.no_follow.get(url).header("Accept", "application/xml, text/xml").call().map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let location = response.headers().get("Location").and_then(|v| v.to_str().ok()).map(str::to_string);
        let body = if status == 200 { read_body(&mut response, limit)? } else { Vec::new() };
        Ok((status, location, body))
    }
}

// --- HelgerPeppolNetworkClient

/// The live lookup with its DNS, HTTP and clock, so that tests can give fakes.
pub struct HelgerNetworkClient {
    pub dns: Arc<dyn NaptrQuery>,
    pub smp_http: Arc<dyn SmpHttp>,
    pub revocation: Arc<dyn RevocationFetcher>,
    pub card_http: Arc<dyn CardHttp>,
    pub clock: Arc<dyn Fn() -> SystemTime + Send + Sync>,
    /// Certificates trusted instead of the Peppol SMP trust stores; for tests.
    pub trust_store_override: Option<Vec<Vec<u8>>>,
}

impl Default for HelgerNetworkClient {
    fn default() -> Self {
        let transport = Arc::new(HttpTransport::default());
        HelgerNetworkClient {
            dns: Arc::new(SystemNaptrQuery),
            smp_http: transport.clone(),
            revocation: transport.clone(),
            card_http: transport,
            clock: Arc::new(SystemTime::now),
            trust_store_override: None,
        }
    }
}

impl NetworkClient for HelgerNetworkClient {
    fn lookup(&self, participant_id: &ParticipantId, environment: Environment) -> Result<NetworkResult, String> {
        let identifier = id::create_participant_with_default_scheme(&participant_id.display_value()).ok_or("Invalid Peppol participant identifier.")?;
        let production = environment == Environment::Production;
        let zone = if production { naptr::ZONE_PRODUCTION } else { naptr::ZONE_TEST };
        let not_registered = |smp_url: &str| NetworkResult {
            registered: false,
            billing_capability: BillingCapability::Unknown,
            message: "Participant is not registered in this environment.".into(),
            discovery_details: DiscoveryDetails::inferred(zone, smp_url, Vec::new(), Vec::new(), Vec::new(), Vec::new(), None),
        };
        let smp_uri = match naptr::smp_uri_of_participant(&identifier, zone, self.dns.as_ref()) {
            Ok(uri) => uri,
            Err(e) if e.code.is_participant_unknown() => return Ok(not_registered("")),
            Err(e) => return Err(e.message),
        };
        let trust_store = self.trust_store_override.clone().unwrap_or_else(|| smp::trust_store(production));
        let client = SmpClient::new(&smp_uri, self.smp_http.as_ref(), &trust_store, self.revocation.as_ref());
        let smp_url = client.host().to_string();
        let Some(group) = client.service_group_or_null(&identifier).map_err(|e| e.message())? else {
            return Ok(not_registered(&smp_url));
        };
        let mut document_types = smp::all_document_types(&group);
        document_types.sort_by_key(text_of);
        let published: Vec<String> = document_types.iter().map(text_of).collect();

        let (card_tx, card_rx) = mpsc::channel();
        {
            let (card_http, smp_url, identifier) = (self.card_http.clone(), smp_url.clone(), identifier.clone());
            std::thread::Builder::new()
                .name(format!("peppol-utils-{}-business-card-0", if production { "production" } else { "test" }))
                .spawn(move || {
                    let _ = card_tx.send(fetch_business_card(&smp_url, &identifier, card_http.as_ref()));
                })
                .ok();
        }
        let checked_at = LocalDateTime::of((self.clock)());
        let fetch = |document_type: &Identifier| -> MetadataResult { client.service_metadata_or_null(&identifier, document_type, self.clock.as_ref()).map_err(|e| e.message()) };
        let metadata = collect_document_metadata_parallel(&document_types, &fetch, checked_at, METADATA_FETCH_CONCURRENCY);
        let business_entities = await_business_card(&card_rx);

        let details = DiscoveryDetails::new(
            zone,
            &smp_url,
            published,
            metadata.endpoints,
            business_entities,
            metadata.smp_signing_certificates,
            metadata.endpoint_metadata_statuses,
        );
        if metadata.active_billing_endpoint {
            return Ok(NetworkResult {
                registered: true,
                billing_capability: BillingCapability::Supported,
                message: "Participant publishes an active Peppol Billing endpoint.".into(),
                discovery_details: details,
            });
        }
        Ok(NetworkResult {
            registered: true,
            billing_capability: if metadata.metadata_failed { BillingCapability::Unknown } else { BillingCapability::NotPublished },
            message: if metadata.metadata_failed {
                "Registered, but some Billing metadata could not be verified.".into()
            } else {
                "Registered, with no active Peppol Billing endpoint published.".into()
            },
            discovery_details: details,
        })
    }
}
