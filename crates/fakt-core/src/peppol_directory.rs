//! Searches the public Peppol Directory (directory.peppol.eu for Production,
//! test-directory.peppol.eu for Test) by name, VAT number or any other text: `PeppolDirectoryService`,
//! `PeppolDirectoryQuery`, `PeppolDirectoryResultParser` and `HelgerPeppolDirectoryClient` of the
//! Java core.
//!
//! The Directory holds what participants' SMPs published when they were last indexed, so its
//! answers can lag behind the SMP: a match is a lead, and the live lookup stays the source of
//! truth. A search sends only the query text and its filters; nothing is cached. A failure is
//! [`DirectoryStatus::Failed`], never an empty result.

use std::time::{Duration, SystemTime};

use crate::peppol::{BusinessEntity, BusinessName, Environment};
use crate::{FaktError, Result};

/// Results per page; the Directory's own default.
pub const PAGE_SIZE: usize = 20;
/// The Directory serves at most this many results for one query.
pub const MAX_RESULTS: usize = 1_000;
/// The last page the Directory serves for [`PAGE_SIZE`] results per page.
pub const MAX_PAGE_INDEX: usize = MAX_RESULTS / PAGE_SIZE - 1;
/// Longest search text, in characters.
pub const MAX_TEXT_LENGTH: usize = 200;
pub const MAX_DOCUMENT_TYPES: usize = 256;
pub const MAX_ENTITIES: usize = 16;
pub const MAX_NAMES_PER_ENTITY: usize = 8;
/// The longest text the parser keeps.
pub const MAX_PARSED_TEXT_LENGTH: usize = 512;
pub const MAX_DOCUMENT_TYPE_LENGTH: usize = 1024;
/// A page of 20 matches is a few tens of kilobytes.
pub const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RETRY_AFTER_SECONDS: i64 = 24 * 60 * 60;
const PARTICIPANT_SCHEME: &str = "iso6523-actorid-upis";
const BILLING_INVOICE: &str = "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1";

/// One page of a Peppol Directory search: the text the user typed, an optional country filter, an
/// optional "receives Peppol BIS Billing invoices" filter and the zero-based result page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryQuery {
    text: String,
    country_code: String,
    billing_invoices_only: bool,
    page_index: usize,
}

fn usage(m: &str) -> FaktError {
    FaktError::Usage(m.to_string())
}

impl DirectoryQuery {
    pub fn new(text: &str, country_code: &str, billing_invoices_only: bool, page_index: i64) -> Result<Self> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Err(usage("Type a name, a VAT number or a participant ID to search."));
        }
        if text.encode_utf16().count() > MAX_TEXT_LENGTH {
            return Err(usage(&format!("The search text is longer than {MAX_TEXT_LENGTH} characters.")));
        }
        if text.chars().any(|c| c.is_control()) {
            return Err(usage("The search text contains a control character."));
        }
        let country_code = country_code.trim().to_uppercase();
        if !country_code.is_empty() && !(country_code.len() == 2 && country_code.bytes().all(|b| b.is_ascii_uppercase())) {
            return Err(usage("A country filter is a two-letter ISO 3166 code."));
        }
        if page_index < 0 || page_index > MAX_PAGE_INDEX as i64 {
            return Err(usage(&format!("The Directory serves result pages 0 to {MAX_PAGE_INDEX}.")));
        }
        Ok(DirectoryQuery { text, country_code, billing_invoices_only, page_index: page_index as usize })
    }

    /// A first-page query for the text alone.
    pub fn text_only(text: &str) -> Result<Self> {
        Self::new(text, "", false, 0)
    }

    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn country_code(&self) -> &str {
        &self.country_code
    }
    pub fn billing_invoices_only(&self) -> bool {
        self.billing_invoices_only
    }
    pub fn page_index(&self) -> usize {
        self.page_index
    }

    /// The same query one page further on.
    pub fn next_page(&self) -> Result<Self> {
        Self::new(&self.text, &self.country_code, self.billing_invoices_only, self.page_index as i64 + 1)
    }

    /// Zero-based index of the first result this page asks for.
    pub fn first_result_index(&self) -> usize {
        self.page_index * PAGE_SIZE
    }

    /// The query string of the Directory's search API 1.0, as `PDSearchQuery` writes it.
    pub fn query_string(&self) -> String {
        let mut q = format!("q={}", form_encode(&self.text));
        if !self.country_code.is_empty() {
            q += &format!("&country={}", form_encode(&self.country_code));
        }
        if self.billing_invoices_only {
            q += &format!("&doctype={}", form_encode(&format!("busdox-docid-qns::{BILLING_INVOICE}")));
        }
        if self.page_index > 0 {
            q += &format!("&resultPageIndex={}", self.page_index);
        }
        q
    }
}

/// `java.net.URLEncoder.encode(s, UTF_8)`.
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// True when the input has the shape of a Peppol participant identifier (an ISO 6523 code, a colon
/// and a value, optionally after `iso6523-actorid-upis::`): such input is looked up live, not searched.
pub fn looks_like_participant_id(input: &str) -> bool {
    let mut s = input.trim();
    let prefix = "iso6523-actorid-upis::";
    if s.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(prefix)) {
        s = s[prefix.len()..].trim_start();
    }
    let digits: usize = s.chars().take_while(char::is_ascii_digit).count();
    if digits != 4 {
        return false;
    }
    let rest = s[4..].trim_start();
    let Some(rest) = rest.strip_prefix(':') else { return false };
    let rest = rest.trim_start();
    !rest.is_empty() && !rest.chars().any(char::is_whitespace)
}

/// One participant as the Peppol Directory lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryMatch {
    /// As the Directory lists it, such as `0208:0123456789` (without `iso6523-actorid-upis::`).
    pub participant_id: String,
    /// `scheme::value`, in the Directory's order, at most [`MAX_DOCUMENT_TYPES`].
    pub document_types: Vec<String>,
    /// How many document types the Directory listed, which can be more than `document_types` holds.
    pub document_type_count: usize,
    /// A listed document type is a Peppol Billing invoice or credit note.
    pub lists_billing_invoice: bool,
    pub entities: Vec<BusinessEntity>,
}

impl DirectoryMatch {
    /// The first listed name, or an empty string.
    pub fn display_name(&self) -> &str {
        self.entities.iter().flat_map(|e| e.names.iter()).map(|n| n.value.as_str()).find(|v| !v.trim().is_empty()).unwrap_or("")
    }
    /// The first listed country code, or an empty string.
    pub fn country_code(&self) -> &str {
        self.entities.iter().map(|e| e.country_code.as_str()).find(|c| !c.trim().is_empty()).unwrap_or("")
    }
}

/// How a Peppol Directory search ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DirectoryStatus {
    /// The Directory answered; the result may hold no match.
    Found,
    /// The Directory asked to wait (HTTP 429).
    RateLimited,
    /// The Directory could not be reached or gave no usable answer.
    Failed,
}

/// One page of Peppol Directory results in one environment.
#[derive(Debug, Clone)]
pub struct DirectorySearchResult {
    pub environment: Environment,
    pub status: DirectoryStatus,
    pub checked_at: SystemTime,
    pub total_count: usize,
    pub first_index: usize,
    pub matches: Vec<DirectoryMatch>,
    /// The wait the Directory asked for, or -1 when it named none.
    pub retry_after_seconds: i64,
    pub message: String,
}

impl DirectorySearchResult {
    pub fn failed(environment: Environment, checked_at: SystemTime, message: &str) -> Self {
        DirectorySearchResult {
            environment,
            status: DirectoryStatus::Failed,
            checked_at,
            total_count: 0,
            first_index: 0,
            matches: Vec::new(),
            retry_after_seconds: -1,
            message: message.to_string(),
        }
    }

    pub fn rate_limited(environment: Environment, checked_at: SystemTime, retry_after_seconds: i64) -> Self {
        DirectorySearchResult {
            environment,
            status: DirectoryStatus::RateLimited,
            checked_at,
            total_count: 0,
            first_index: 0,
            matches: Vec::new(),
            retry_after_seconds: retry_after_seconds.max(-1),
            message: "The Peppol Directory asked to wait before the next search.".into(),
        }
    }

    /// How many of the matches the Directory will serve: the total, capped at its maximum.
    pub fn servable_count(&self) -> usize {
        self.total_count.min(MAX_RESULTS)
    }

    /// True when another page can be asked for after this one.
    pub fn has_more(&self) -> bool {
        self.status == DirectoryStatus::Found
            && !self.matches.is_empty()
            && self.first_index + self.matches.len() < self.servable_count()
            && self.first_index / PAGE_SIZE < MAX_PAGE_INDEX
    }
}

/// What the Directory answered: the HTTP status, the body of a 200 answer (else `None`) and, for
/// HTTP 429, the Retry-After seconds (else -1).
#[derive(Debug, Clone)]
pub struct DirectoryResponse {
    pub status_code: u16,
    pub body: Option<Vec<u8>>,
    pub retry_after_seconds: i64,
}

/// Fetches one page of Peppol Directory results; replaceable in tests. `Ok(None)` is no answer.
pub trait DirectoryClient: Send + Sync {
    fn fetch(&self, query: &DirectoryQuery, environment: Environment) -> std::result::Result<Option<DirectoryResponse>, String>;
}

pub struct DirectoryService {
    client: Box<dyn DirectoryClient>,
    clock: Box<dyn Fn() -> SystemTime + Send + Sync>,
}

impl Default for DirectoryService {
    fn default() -> Self {
        Self::new(Box::new(HttpDirectoryClient), Box::new(SystemTime::now))
    }
}

impl DirectoryService {
    pub fn new(client: Box<dyn DirectoryClient>, clock: Box<dyn Fn() -> SystemTime + Send + Sync>) -> Self {
        DirectoryService { client, clock }
    }

    /// One page of results from one environment's Directory, asked for now.
    pub fn search(&self, query: &DirectoryQuery, environment: Environment) -> DirectorySearchResult {
        let now = (self.clock)();
        let response = match self.client.fetch(query, environment) {
            Ok(Some(r)) => r,
            Ok(None) => return DirectorySearchResult::failed(environment, now, "The Peppol Directory gave no answer."),
            Err(m) => return DirectorySearchResult::failed(environment, now, &readable(&m)),
        };
        if response.status_code == 429 {
            return DirectorySearchResult::rate_limited(environment, now, response.retry_after_seconds);
        }
        let body = match (&response.body, response.status_code) {
            (Some(b), 200) => b,
            _ => {
                return DirectorySearchResult::failed(
                    environment,
                    now,
                    &format!("The Peppol Directory answered with HTTP status {}.", response.status_code),
                );
            }
        };
        let page = match parse(body) {
            Ok(p) => p,
            Err(m) => return DirectorySearchResult::failed(environment, now, &readable(&m)),
        };
        // An answer to another page, or a first page that counts results but lists none, is unusable.
        if !page.matches.is_empty() && page.first_index != query.first_result_index() {
            return DirectorySearchResult::failed(
                environment,
                now,
                &format!(
                    "The Peppol Directory answered with results from {} instead of {}.",
                    page.first_index + 1,
                    query.first_result_index() + 1
                ),
            );
        }
        if query.page_index == 0 && page.total_count > 0 && page.matches.is_empty() {
            return DirectorySearchResult::failed(
                environment,
                now,
                &format!("The Peppol Directory counted {} results but listed none.", page.total_count),
            );
        }
        DirectorySearchResult {
            environment,
            status: DirectoryStatus::Found,
            checked_at: now,
            total_count: page.total_count,
            first_index: page.first_index,
            matches: page.matches,
            retry_after_seconds: -1,
            message: String::new(),
        }
    }
}

fn readable(message: &str) -> String {
    if message.trim().is_empty() {
        "Peppol Directory search failed: IOException".into()
    } else {
        format!("Peppol Directory search failed: {message}")
    }
}

// ---------------------------------------------------------------------------------------------
// The answer

/// One parsed page of an answer.
#[derive(Debug, Clone)]
pub struct Page {
    pub total_count: usize,
    pub first_index: usize,
    pub matches: Vec<DirectoryMatch>,
}

/// Reads a Directory search answer (`resultlist`, search API 1.0). Unknown elements are ignored;
/// every list and text is bounded. A DOCTYPE is refused.
pub fn parse(xml: &[u8]) -> std::result::Result<Page, String> {
    if xml.is_empty() || xml.len() > MAX_RESPONSE_BYTES {
        return Err("The Peppol Directory answer is empty or too large.".into());
    }
    let not_xml = || "The Peppol Directory answer is not well-formed XML.".to_string();
    let text = crate::xml::decode(xml).map_err(|_| not_xml())?;
    let options = roxmltree::ParsingOptions { allow_dtd: false, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&text, options).map_err(|_| not_xml())?;
    let root = doc.root_element();
    if root.tag_name().name() != "resultlist" || root.tag_name().namespace().is_some() {
        return Err("The Peppol Directory answer is not a search result list.".into());
    }
    let total = non_negative(root, "total-result-count")?;
    let first = non_negative(root, "first-result-index")?;
    let mut matches = Vec::new();
    for m in children(root, "match") {
        if matches.len() == PAGE_SIZE {
            break;
        }
        let Some(parsed) = parse_match(m) else {
            return Err("The Peppol Directory answer holds a result without a participant ID.".into());
        };
        matches.push(parsed);
    }
    if first == 0 && total > 0 && matches.is_empty() {
        return Err(format!("The Peppol Directory answer counts {total} results but lists none."));
    }
    Ok(Page { total_count: total.max(first + matches.len()), first_index: first, matches })
}

fn children<'a, 'input>(parent: roxmltree::Node<'a, 'input>, name: &'a str) -> impl Iterator<Item = roxmltree::Node<'a, 'input>> + 'a {
    parent.children().filter(move |c| c.is_element() && c.tag_name().name() == name && c.tag_name().namespace().is_none())
}

fn text_content(n: roxmltree::Node) -> String {
    n.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect()
}

fn non_negative(e: roxmltree::Node, attribute: &str) -> std::result::Result<usize, String> {
    let text = e.attribute(attribute).unwrap_or("").trim();
    match text.parse::<i32>() {
        Ok(v) if v < 0 => Err(format!("The Peppol Directory answer has a negative {attribute}.")),
        Ok(v) => Ok(v as usize),
        Err(_) => Err(format!("The Peppol Directory answer has no valid {attribute}.")),
    }
}

fn parse_match(m: roxmltree::Node) -> Option<DirectoryMatch> {
    let participant = children(m, "participantID").next()?;
    let scheme = clip(participant.attribute("scheme").unwrap_or(""), MAX_PARSED_TEXT_LENGTH);
    let value = clip(&text_content(participant), MAX_PARSED_TEXT_LENGTH);
    if value.is_empty() {
        return None;
    }
    let participant_id = if scheme.is_empty() || scheme.eq_ignore_ascii_case(PARTICIPANT_SCHEME) { value } else { format!("{scheme}::{value}") };
    let mut document_types = Vec::new();
    let mut document_type_count = 0;
    let mut billing = false;
    for d in children(m, "docTypeID") {
        let type_scheme = clip(d.attribute("scheme").unwrap_or(""), MAX_PARSED_TEXT_LENGTH);
        let type_value = clip(&text_content(d), MAX_DOCUMENT_TYPE_LENGTH);
        if type_value.is_empty() {
            continue;
        }
        document_type_count += 1;
        if document_types.len() < MAX_DOCUMENT_TYPES {
            document_types.push(if type_scheme.is_empty() { type_value.clone() } else { format!("{type_scheme}::{type_value}") });
        }
        billing |= is_billing_invoice(&type_scheme, &type_value);
    }
    let mut entities = Vec::new();
    for e in children(m, "entity") {
        if entities.len() == MAX_ENTITIES {
            break;
        }
        if e.attribute("deleted").is_some_and(|d| d.trim().eq_ignore_ascii_case("true")) {
            continue;
        }
        let mut names = Vec::new();
        for n in children(e, "name") {
            if names.len() == MAX_NAMES_PER_ENTITY {
                break;
            }
            let text = clip(&text_content(n), MAX_PARSED_TEXT_LENGTH);
            if !text.is_empty() {
                names.push(BusinessName::new(&clip(n.attribute("language").unwrap_or(""), 16), &text));
            }
        }
        let country = children(e, "countryCode").next().map(|c| clip(&text_content(c), 8)).unwrap_or_default();
        let registered = children(e, "regDate").next().and_then(|r| date(&text_content(r)));
        entities.push(BusinessEntity { names, country_code: country, registration_date: registered });
    }
    Some(DirectoryMatch { participant_id, document_types, document_type_count: document_type_count.max(0), lists_billing_invoice: billing, entities })
}

/// The live lookup's rule (`HelgerPeppolNetworkClient.isBillingInvoice`) on a valid identifier.
pub fn is_billing_invoice(scheme: &str, value: &str) -> bool {
    if helger_peppol::id::create_document_type(scheme, value).is_none() {
        return false;
    }
    is_billing_invoice_value(value)
}

/// `HelgerPeppolNetworkClient.isBillingInvoice` on a document type's value.
pub fn is_billing_invoice_value(value: &str) -> bool {
    let v = value.to_lowercase();
    if v.contains("urn:peppol:doctype:pdf+xml##") && v.contains("urn:peppol:france:billing:factur-x:") {
        return true;
    }
    let invoice_syntax = v.contains("::invoice##") || v.contains("::creditnote##") || v.contains("::crossindustryinvoice##");
    let billing_profile = v.contains("poacc:billing:3.0") || v.contains("pint:billing-1");
    invoice_syntax && billing_profile
}

/// The day of an `xs:date` (a time zone may follow), as `yyyy-mm-dd`.
fn date(text: &str) -> Option<String> {
    let v = text.trim();
    let day = v.get(..10)?;
    let b = day.as_bytes();
    let ok = b[4] == b'-' && b[7] == b'-' && [0, 1, 2, 3, 5, 6, 8, 9].iter().all(|&i| b[i].is_ascii_digit());
    if !ok {
        return None;
    }
    let (y, m, d): (i32, u32, u32) = (day[..4].parse().ok()?, day[5..7].parse().ok()?, day[8..].parse().ok()?);
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    ((1..=12).contains(&m) && d >= 1 && d <= days[m as usize - 1]).then(|| day.to_string())
}

/// Trimmed, with runs of white space collapsed and control characters dropped, at most `limit`
/// UTF-16 code units.
pub fn clip(text: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut len = 0;
    let mut space = false;
    for c in text.chars() {
        if len >= limit {
            break;
        }
        if c.is_whitespace() || c.is_control() || is_java_whitespace(c) {
            space = len > 0;
            continue;
        }
        if space {
            out.push(' ');
            len += 1;
            space = false;
            if len == limit {
                break;
            }
        }
        out.push(c);
        len += c.len_utf16();
    }
    out
}

/// `Character.isWhitespace` beyond Rust's: the separators except no-break spaces.
fn is_java_whitespace(c: char) -> bool {
    matches!(c, '\u{1C}'..='\u{1F}')
}

// ---------------------------------------------------------------------------------------------
// HTTP

/// `HelgerPeppolDirectoryClient.host`.
pub fn host(environment: Environment) -> &'static str {
    match environment {
        Environment::Production => "https://directory.peppol.eu/",
        Environment::Test => "https://test-directory.peppol.eu/",
    }
}

/// The search URL of one page.
pub fn search_url(environment: Environment, query: &DirectoryQuery) -> String {
    format!("{}search/1.0/xml?{}", host(environment), query.query_string())
}

/// The Directory over HTTPS: no redirects, no retries, no keep-alive; the whole exchange, the
/// body included, ends after [`REQUEST_TIMEOUT`].
pub struct HttpDirectoryClient;

#[allow(dead_code)]
pub(crate) fn https_agent(timeout: Duration) -> ureq::Agent {
    agent(timeout, true)
}

/// The TLS setup every HTTPS client of the core uses: rustls on ring.
pub fn tls_config() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        // ring keeps the binary small; its provider lacks only the post-quantum key exchange.
        .unversioned_rustls_crypto_provider(crypto_provider())
        .build()
}

pub(crate) fn crypto_provider() -> std::sync::Arc<rustls::crypto::CryptoProvider> {
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    std::sync::Arc::new(ring)
}

fn agent(timeout: Duration, https_only: bool) -> ureq::Agent {
    ureq::Agent::config_builder()
        .tls_config(tls_config())
        .max_redirects(0)
        .http_status_as_error(false)
        .https_only(https_only)
        .timeout_global(Some(timeout))
        .timeout_connect(Some(Duration::from_secs(5)))
        .max_idle_connections(0)
        .build()
        .new_agent()
}

impl DirectoryClient for HttpDirectoryClient {
    fn fetch(&self, query: &DirectoryQuery, environment: Environment) -> std::result::Result<Option<DirectoryResponse>, String> {
        fetch_from(host(environment), query, REQUEST_TIMEOUT).map(Some)
    }
}

/// `HelgerPeppolDirectoryClient.fetch(host, query, deadline)`: one search page from `host`, the
/// whole exchange within `deadline`. A refusal is reported without reading its body. Only an
/// `https` host is used in the app; a plain `http` one serves the tests.
pub fn fetch_from(host: &str, query: &DirectoryQuery, deadline: Duration) -> std::result::Result<DirectoryResponse, String> {
    let late = || format!("The Peppol Directory did not answer within {} seconds.", deadline.as_secs());
    let url = format!("{host}search/1.0/xml?{}", query.query_string());
    let map = |e: ureq::Error| match e {
        ureq::Error::Timeout(_) => late(),
        ureq::Error::Io(io) if io.kind() == std::io::ErrorKind::TimedOut => late(),
        other => other.to_string(),
    };
    let mut response = agent(deadline, host.starts_with("https:")).get(&url).header("Accept", "application/xml").call().map_err(map)?;
    let status = response.status().as_u16();
    if status == 429 {
        let header = response.headers().get("Retry-After").and_then(|v| v.to_str().ok()).map(str::to_string);
        return Ok(DirectoryResponse { status_code: status, body: None, retry_after_seconds: retry_after_seconds(header.as_deref(), SystemTime::now()) });
    }
    if status != 200 {
        return Ok(DirectoryResponse { status_code: status, body: None, retry_after_seconds: -1 });
    }
    let too_large = "The Peppol Directory answer exceeds its size limit.".to_string();
    if response.body().content_length().is_some_and(|l| l > MAX_RESPONSE_BYTES as u64) {
        return Err(too_large);
    }
    let bytes = response.body_mut().with_config().limit(MAX_RESPONSE_BYTES as u64 + 1).read_to_vec().map_err(map)?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(too_large);
    }
    Ok(DirectoryResponse { status_code: status, body: Some(bytes), retry_after_seconds: -1 })
}

/// Retry-After in seconds, from either form HTTP allows: a number of seconds or an HTTP date
/// (counted from `now`). Anything unreadable counts as not named (-1).
pub fn retry_after_seconds(header: Option<&str>, now: SystemTime) -> i64 {
    let Some(value) = header.map(str::trim) else { return -1 };
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return value.parse::<i64>().map(|v| v.min(MAX_RETRY_AFTER_SECONDS)).unwrap_or(MAX_RETRY_AFTER_SECONDS);
    }
    let Some(until) = http_date(value, now) else { return -1 };
    let now_s = unix(now);
    (until - now_s).clamp(0, MAX_RETRY_AFTER_SECONDS)
}

fn unix(t: SystemTime) -> i64 {
    match t.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const LONG_DAYS: [&str; 7] = ["Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday", "Sunday"];

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn valid_day(y: i64, m: i64, d: i64) -> bool {
    let leap = (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let days = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    (1..=12).contains(&m) && d >= 1 && d <= days[m as usize - 1]
}

/// The weekday (0 = Monday) of a day.
fn weekday(days: i64) -> usize {
    (days + 3).rem_euclid(7) as usize
}

fn time(s: &str) -> Option<i64> {
    let p: Vec<&str> = s.split(':').collect();
    if p.len() != 3 || p.iter().any(|x| x.len() != 2 || !x.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let (h, m, sec): (i64, i64, i64) = (p[0].parse().ok()?, p[1].parse().ok()?, p[2].parse().ok()?);
    (h < 24 && m < 60 && sec < 60).then_some(h * 3600 + m * 60 + sec)
}

fn instant(y: i64, mon: i64, d: i64, t: i64, weekday_name: Option<&str>, long: bool) -> Option<i64> {
    if !valid_day(y, mon, d) {
        return None;
    }
    let days = days_from_civil(y, mon, d);
    if let Some(w) = weekday_name {
        let names = if long { LONG_DAYS } else { DAYS };
        if !names[weekday(days)].eq_ignore_ascii_case(w) {
            return None;
        }
    }
    Some(days * 86_400 + t)
}

fn month(s: &str) -> Option<i64> {
    MONTHS.iter().position(|m| m.eq_ignore_ascii_case(s)).map(|i| i as i64 + 1)
}

/// IMF-fixdate (RFC 1123), and the obsolete RFC 850 and asctime forms HTTP recipients must also
/// read; seconds since 1970.
pub fn http_date(value: &str, now: SystemTime) -> Option<i64> {
    // RFC 1123: "Wed, 21 Oct 2026 07:28:00 GMT" (Java's parser also takes a one-digit day).
    if let Some((w, rest)) = value.split_once(", ") {
        let p: Vec<&str> = rest.split(' ').collect();
        if p.len() == 5 && DAYS.iter().any(|d| d.eq_ignore_ascii_case(w)) && p[4] == "GMT" {
            let d: i64 = p[0].parse().ok().filter(|_| (1..=2).contains(&p[0].len()))?;
            let y: i64 = p[2].parse().ok().filter(|_| p[2].len() == 4)?;
            return instant(y, month(p[1])?, d, time(p[3])?, Some(w), false);
        }
        // RFC 850: "Wednesday, 21-Oct-26 07:28:00 GMT"; a two-digit year at most 50 years ahead.
        if p.len() == 3 && p[2] == "GMT" {
            let dm: Vec<&str> = p[0].split('-').collect();
            if dm.len() == 3 && dm[0].len() == 2 && dm[2].len() == 2 {
                let d: i64 = dm[0].parse().ok()?;
                let yy: i64 = dm[2].parse().ok()?;
                let base = crate::registry::civil_year_of(unix(now)) - 49;
                let mut y = base - base.rem_euclid(100) + yy;
                if y < base {
                    y += 100;
                }
                return instant(y, month(dm[1])?, d, time(p[1])?, Some(w), true);
            }
        }
        return None;
    }
    // asctime: "Wed Oct 21 07:28:00 2026", the day padded with a space.
    if value.len() == 24 && value.as_bytes()[3] == b' ' && value.as_bytes()[7] == b' ' {
        let (w, mon, day, t, y) = (&value[..3], &value[4..7], &value[8..10], &value[11..19], &value[20..]);
        if &value[10..11] != " " || &value[19..20] != " " {
            return None;
        }
        let d: i64 = day.trim_start().parse().ok()?;
        let y: i64 = y.parse().ok()?;
        return instant(y, month(mon)?, d, time(t)?, Some(w), false);
    }
    None
}
