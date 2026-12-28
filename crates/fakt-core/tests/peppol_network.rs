//! Ported from `HelgerPeppolNetworkClientTest`, `PeppolBusinessCardReaderTest` and
//! `PeppolOptionalCardTest` of the Java core, plus a whole lookup against fake DNS and SMP answers.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use fakt_core::peppol::{BillingCapability, BusinessEntity, BusinessName, EndpointMetadataStatus, Environment, NetworkClient, ParticipantId, Service, Status};
use fakt_core::peppol_network::*;
use helger_peppol::id::{self, Identifier};
use helger_peppol::smp::client::{
    Endpoint, HttpFailure, HttpResponse, LocalDateTime, Process, ServiceInformation, SignedServiceMetadata, SmpHttp, XmlDateTime,
};
use helger_peppol::smp::naptr::{LookupResult, LookupStatus, NaptrQuery, NaptrRecord, NetworkMode};
use helger_peppol::smp::pkix::RevocationFetcher;
use helger_peppol::smp::x509;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../port-java-to-rust/helger-peppol/tests/fixtures/smp");
const BILLING: &str =
    "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1";
const FACTURX: &str = "urn:peppol:doctype:pdf+xml##urn:cen.eu:en16931:2017#conformant#urn:peppol:france:billing:Factur-X:1.0::D22B";
const MLR: &str = "urn:oasis:names:specification:ubl:schema:xsd:ApplicationResponse-2::ApplicationResponse##urn:fdc:peppol.eu:2017:poacc:mlr:3.0::3.0";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn document_type(value: &str) -> Identifier {
    id::create_document_type("busdox-docid-qns", value).unwrap()
}

fn text(identifier: &Identifier) -> String {
    format!("{}::{}", identifier.scheme, identifier.value)
}

/// 2026-08-08T12:00 on the wall clock.
fn checked_at() -> LocalDateTime {
    LocalDateTime(XmlDateTime::parse("2026-08-08T12:00:00").unwrap().local_seconds as i128 * 1_000_000_000)
}

fn collect(document_types: &[Identifier], fetch: impl Fn(&Identifier) -> MetadataResult + Sync) -> MetadataCollection {
    collect_document_metadata_parallel(document_types, &fetch, checked_at(), 3)
}

fn metadata_with_endpoint(document_type: &Identifier, process_scheme: &str, process_value: &str, transport: &str) -> SignedServiceMetadata {
    SignedServiceMetadata {
        service_information: Some(ServiceInformation {
            participant: None,
            document_type: Some(document_type.clone()),
            processes: Some(vec![Process {
                identifier: Some(Identifier { scheme: process_scheme.into(), value: process_value.into() }),
                endpoints: vec![Endpoint {
                    transport_profile: transport.into(),
                    service_activation: XmlDateTime::parse("2026-08-07T12:00:00"),
                    service_expiration: XmlDateTime::parse("2026-08-09T12:00:00"),
                    ..Default::default()
                }],
            }]),
        }),
        ..Default::default()
    }
}

#[test]
fn facturx_metadata_failure_makes_billing_capability_unknown() {
    let (france, billing) = (document_type(FACTURX), document_type(BILLING));
    let fetched = Mutex::new(Vec::new());
    let result = collect(&[france.clone(), billing.clone()], |d| {
        fetched.lock().unwrap().push(d.clone());
        if *d == france { Err("Factur-X metadata unavailable".into()) } else { Ok(None) }
    });
    assert_eq!(2, fetched.lock().unwrap().len());
    assert!(result.metadata_failed);
    assert!(!result.active_billing_endpoint);
}

#[test]
fn billing_metadata_failure_is_retained_for_unknown_capability() {
    let (france, billing) = (document_type(FACTURX), document_type(BILLING));
    let result = collect(&[france, billing.clone()], |d| if *d == billing { Err("billing metadata unavailable".into()) } else { Ok(None) });
    assert!(result.metadata_failed);
}

#[test]
fn identifies_only_invoice_profiles_as_billing_documents() {
    assert!(is_billing_invoice(&document_type(BILLING)));
    assert!(is_billing_invoice(&document_type(FACTURX)));
    assert!(!is_billing_invoice(&document_type(
        "urn:oasis:names:specification:ubl:schema:xsd:ApplicationResponse-2::ApplicationResponse##urn:fdc:peppol.eu:2017:poacc:mlr:3.0::3.0"
    )));
}

#[test]
fn a_pint_receiver_has_an_active_billing_endpoint() {
    let pint = id::create_document_type(
        "peppol-doctype-wildcard",
        "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:peppol:pint:billing-1@jp-1::2.1",
    )
    .unwrap();
    let metadata = metadata_with_endpoint(&pint, "cenbii-procid-ubl", "urn:peppol:bis:billing", "peppol-transport-as4-v2_0");
    let result = collect(std::slice::from_ref(&pint), |_| Ok(Some(metadata.clone())));
    assert!(is_billing_invoice(&pint));
    assert!(result.active_billing_endpoint);
}

#[test]
fn a_process_the_document_type_does_not_allow_is_no_billing_endpoint() {
    let bis = document_type(BILLING);
    let unrelated = metadata_with_endpoint(&bis, "cenbii-procid-ubl", "urn:peppol:bis:billing:unrelated", "peppol-transport-as4-v2_0");
    assert!(!collect(std::slice::from_ref(&bis), |_| Ok(Some(unrelated.clone()))).active_billing_endpoint);
    let billing = metadata_with_endpoint(&bis, "cenbii-procid-ubl", "urn:fdc:peppol.eu:2017:poacc:billing:01:1.0", "peppol-transport-as4-v2_0");
    assert!(collect(std::slice::from_ref(&bis), |_| Ok(Some(billing.clone()))).active_billing_endpoint);
}

#[test]
fn unrelated_active_facturx_process_does_not_count_as_billing_capability() {
    let facturx = document_type(FACTURX);
    let metadata = metadata_with_endpoint(&facturx, "cenbii-procid-ubl", "urn:peppol:bis:billing:unrelated", "peppol-transport-as4-v2_0");
    assert!(!has_any_active_endpoint(&facturx, &metadata, checked_at()));
}

#[test]
fn fetches_metadata_with_at_most_three_concurrent_requests() {
    let types = vec![document_type(BILLING); 6];
    let (active, maximum) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let result = collect(&types, |_| {
        let now = active.fetch_add(1, Ordering::SeqCst) + 1;
        maximum.fetch_max(now, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(40));
        active.fetch_sub(1, Ordering::SeqCst);
        Ok(None)
    });
    assert!(result.endpoints.is_empty());
    assert!(!result.metadata_failed);
    assert!(maximum.load(Ordering::SeqCst) <= 3, "metadata request concurrency exceeded the bound");
}

#[test]
fn caps_metadata_requests_and_prioritizes_billing_document_types() {
    let billing = document_type(BILLING);
    let mut types: Vec<Identifier> = (0..MAX_METADATA_DOCUMENT_TYPES)
        .map(|i| {
            document_type(&format!(
                "urn:oasis:names:specification:ubl:schema:xsd:ApplicationResponse-2::ApplicationResponse##urn:fdc:peppol.eu:2017:poacc:mlr:3.0::{i}"
            ))
        })
        .collect();
    types.push(billing.clone());
    let fetched = Mutex::new(Vec::new());
    let result = collect_document_metadata_parallel(
        &types,
        &|d: &Identifier| {
            fetched.lock().unwrap().push(d.clone());
            Ok(None)
        },
        checked_at(),
        1,
    );
    let fetched = fetched.into_inner().unwrap();
    assert_eq!(MAX_METADATA_DOCUMENT_TYPES, fetched.len());
    assert_eq!(billing, fetched[0]);
    assert_eq!(Some(&EndpointMetadataStatus::Missing), result.endpoint_metadata_statuses.get(&text(&billing)));
    assert_eq!(1, result.endpoint_metadata_statuses.values().filter(|s| **s == EndpointMetadataStatus::Truncated).count());
    assert_eq!(types.len(), result.endpoint_metadata_statuses.len());
}

#[test]
fn marks_an_omitted_billing_document_as_truncated_and_unverified() {
    let types: Vec<Identifier> = (0..=MAX_METADATA_DOCUMENT_TYPES)
        .map(|i| document_type(&format!("urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::{i}")))
        .collect();
    let result = collect_document_metadata_parallel(&types, &|_: &Identifier| Ok(None), checked_at(), 1);
    let truncated: Vec<&String> = result.endpoint_metadata_statuses.iter().filter(|(_, s)| **s == EndpointMetadataStatus::Truncated).map(|(k, _)| k).collect();
    assert_eq!(1, truncated.len());
    assert!(types.iter().any(|t| &text(t) == truncated[0]));
    assert!(result.metadata_failed, "an omitted Billing type must not be classified as verified");
}

#[test]
fn isolates_socket_timeout_to_its_document_and_continues_the_batch() {
    let (timed_out, later) = (document_type(FACTURX), document_type(MLR));
    let fetched = AtomicUsize::new(0);
    let result = collect(&[timed_out.clone(), later], |d| {
        fetched.fetch_add(1, Ordering::SeqCst);
        if *d == timed_out { Err("SMP response timed out".into()) } else { Ok(None) }
    });
    assert_eq!(2, fetched.load(Ordering::SeqCst));
    assert!(result.metadata_failed);
    assert!(!result.active_billing_endpoint);
}

/// The SMP CA certificates of the 2025 trust stores, as the Java test takes them, and what the
/// JDK reads of them (tools/java-oracle/SmpCertCheck.java).
fn smp_ca(production: bool) -> (Vec<u8>, Vec<String>) {
    let pem = if production { "smp-prod.pem" } else { "smp-test.pem" };
    let text = String::from_utf8(std::fs::read(format!("{FIXTURES}/../../../truststore/{pem}")).unwrap()).unwrap();
    let der =
        x509::pem_certificates(&text).into_iter().find(|d| x509::Certificate::parse(d).unwrap().subject_name().contains("SERVICE METADATA PUBLISHER")).unwrap();
    let java = String::from_utf8(fixture("cert-checks.txt")).unwrap();
    let line = java.lines().find(|l| l.starts_with(&format!("cert|{pem}|")) && l.contains("|CN=PEPPOL SERVICE METADATA")).unwrap();
    (der, line.split('|').skip(2).map(str::to_string).collect())
}

fn signed_metadata(certificates: &[Vec<u8>]) -> SignedServiceMetadata {
    SignedServiceMetadata { signing_certificates: certificates.to_vec(), ..Default::default() }
}

#[test]
fn extracts_every_embedded_smp_signing_certificate_from_validated_metadata() {
    let (der, java) = smp_ca(true);
    let extracted = extract_smp_signing_certificates(Some(&signed_metadata(&[der])));
    assert_eq!(1, extracted.len());
    assert_eq!(java[0], extracted[0].subject);
    assert_eq!(java[1], extracted[0].issuer);
    assert_eq!(java[2], extracted[0].serial_number);
    assert_eq!(java[3], extracted[0].signature_algorithm);
    assert_eq!(java[4], extracted[0].public_key_algorithm);
    assert_eq!(java[5], extracted[0].public_key_size_bits.to_string());
    assert!(extracted[0].public_key_size_bits > 0);
}

#[test]
fn ignores_unsigned_or_missing_smp_signing_certificates() {
    assert!(extract_smp_signing_certificates(None).is_empty());
    assert!(extract_smp_signing_certificates(Some(&SignedServiceMetadata::default())).is_empty());
}

#[test]
fn retains_multiple_distinct_smp_signing_certificates() {
    let (production, _) = smp_ca(true);
    let (test, _) = smp_ca(false);
    let extracted = extract_smp_signing_certificates(Some(&signed_metadata(&[production, test])));
    assert_eq!(2, extracted.len());
    assert_ne!(extracted[0].serial_number, extracted[1].serial_number);
}

#[test]
fn deduplicates_smp_signing_certificates_across_metadata_responses() {
    let (der, java) = smp_ca(true);
    let metadata = signed_metadata(&[der.clone(), der]);
    let documents = [document_type(BILLING), document_type(&BILLING.replace("::2.1", "::2.2"))];
    let result = collect(&documents, |_| Ok(Some(metadata.clone())));
    assert_eq!(1, result.smp_signing_certificates.len());
    assert_eq!(java[2], result.smp_signing_certificates[0].serial_number);
}

// --- PeppolOptionalCardTest

#[test]
fn stalled_optional_card_is_cancelled_and_omitted() {
    let (_tx, rx) = std::sync::mpsc::channel::<Vec<BusinessEntity>>();
    let started = std::time::Instant::now();
    assert!(await_business_card(&rx).is_empty());
    assert!(started.elapsed() < Duration::from_secs(3));
}

#[test]
fn completed_optional_card_is_preserved() {
    let entity = BusinessEntity { names: vec![BusinessName::new("en", "Example")], country_code: "FR".into(), registration_date: None };
    let (tx, rx) = std::sync::mpsc::channel();
    tx.send(vec![entity.clone()]).unwrap();
    assert_eq!(vec![entity], await_business_card(&rx));
}

// --- PeppolBusinessCardReaderTest

#[test]
fn accepts_only_same_host_https_redirects() {
    let origin = "https://smp.example.test/businesscard/id";
    assert!(same_host_https(origin, "https://SMP.example.test/businesscard/id-2"));
    assert!(same_host_https(origin, "https://smp.example.test/other"));
    assert!(!same_host_https(origin, "http://smp.example.test/businesscard/id"));
    assert!(!same_host_https(origin, "https://other.example.test/businesscard/id"));
    assert!(!same_host_https(origin, "https://smp.example.test:8443/businesscard/id"));
}

#[test]
fn parses_business_card_entities_and_localized_names() {
    let entities = parse_business_card(
        br#"<BusinessCard xmlns="http://www.peppol.eu/schema/pd/businesscard/20180621/">
  <BusinessEntity registrationDate="2026-01-07">
    <Name language="en">Self-billing 02</Name>
    <Name language="nl">Zelf-facturatie 02</Name>
    <CountryCode>be</CountryCode>
  </BusinessEntity>
</BusinessCard>"#,
    );
    assert_eq!(1, entities.len());
    assert_eq!(Some("2026-01-07".to_string()), entities[0].registration_date);
    assert_eq!("be", entities[0].country_code);
    assert_eq!(BusinessName::new("en", "Self-billing 02"), entities[0].names[0]);
}

#[test]
fn tolerates_missing_and_malformed_optional_values() {
    let entities = parse_business_card(
        br#"<BusinessCard xmlns="urn:test">
  <BusinessEntity registrationDate="not-a-date">
    <Name>Example</Name>
  </BusinessEntity>
</BusinessCard>"#,
    );
    assert_eq!(1, entities.len());
    assert_eq!(None, entities[0].registration_date);
    assert_eq!("", entities[0].country_code);
}

#[test]
fn reads_bounded_bodies_and_reports_redirect_targets_without_following_them() {
    assert_eq!(Some(b"<BusinessCard/>".to_vec()), exchange(200, None, Some(b"<BusinessCard/>".to_vec())).body);
    let moved = exchange(302, Some("/businesscard/moved".into()), None);
    assert_eq!(Some("/businesscard/moved".to_string()), moved.location);
    assert_eq!(None, moved.body);
    assert_eq!(None, exchange(301, None, None).location, "a redirect without a target ends the fetch");
    assert_eq!(None, exchange(200, None, Some(vec![0; 1024 * 1024 + 1])).body);
    let not_found = exchange(404, None, Some(b"<BusinessCard/>".to_vec()));
    assert_eq!(Exchange::default(), not_found);
}

// --- A whole lookup against fakes

struct Dns(LookupResult);

impl NaptrQuery for Dns {
    fn run(&self, _: &str, _: NetworkMode) -> LookupResult {
        self.0.clone()
    }
}

struct Smp(HashMap<String, Vec<u8>>);

impl SmpHttp for Smp {
    fn get(&self, url: &str) -> Result<HttpResponse, HttpFailure> {
        match self.0.get(url) {
            Some(body) => Ok(HttpResponse { status: 200, reason: "OK".into(), body: body.clone() }),
            None => Ok(HttpResponse { status: 404, reason: "Not Found".into(), body: Vec::new() }),
        }
    }
}

struct Revocation;

impl RevocationFetcher for Revocation {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        if url.ends_with("/ca.crl") {
            Ok(fixture("ca.crl"))
        } else if url.contains("/ocsp-good/") {
            Ok(fixture("ocsp-good.der"))
        } else {
            Err("offline".into())
        }
    }
    fn post(&self, _: &str, _: &str, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("offline".into())
    }
}

struct Card(Vec<(String, u16, Option<String>, Vec<u8>)>);

impl CardHttp for Card {
    fn get(&self, url: &str, _: usize) -> Result<(u16, Option<String>, Vec<u8>), String> {
        self.0.iter().find(|c| c.0 == url).map(|c| (c.1, c.2.clone(), c.3.clone())).ok_or_else(|| "refused".into())
    }
}

fn client(dns: LookupResult, smp: HashMap<String, Vec<u8>>, card: Vec<(String, u16, Option<String>, Vec<u8>)>, trust_test_ca: bool) -> HelgerNetworkClient {
    HelgerNetworkClient {
        dns: Arc::new(Dns(dns)),
        smp_http: Arc::new(Smp(smp)),
        revocation: Arc::new(Revocation),
        card_http: Arc::new(Card(card)),
        clock: Arc::new(|| SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_272_000)),
        trust_store_override: trust_test_ca.then(|| vec![fixture("ca.der")]),
    }
}

fn smp_record(url: &str) -> LookupResult {
    LookupResult::success(vec![NaptrRecord {
        order: 100,
        preference: 10,
        flags: "U".into(),
        service: "Meta:SMP".into(),
        regexp: format!("!^.*$!{url}!"),
        replacement: String::new(),
    }])
}

#[test]
fn a_whole_lookup_reports_what_the_smp_publishes() {
    let participant = ParticipantId::new("0088", "5790000000001").unwrap();
    // In a URI only the first "#" may stand as it is.
    let (billing, mlr) = (BILLING.replace('#', "%23"), MLR.replace('#', "%23"));
    let group = format!(
        r#"<ServiceGroup xmlns="http://busdox.org/serviceMetadata/publishing/1.0/" xmlns:ids="http://busdox.org/transport/identifiers/1.0/"><ids:ParticipantIdentifier scheme="iso6523-actorid-upis">0088:5790000000001</ids:ParticipantIdentifier><ServiceMetadataReferenceCollection><ServiceMetadataReference href="https://smp.example.test/iso6523-actorid-upis::0088:5790000000001/services/busdox-docid-qns::{billing}"/><ServiceMetadataReference href="https://smp.example.test/iso6523-actorid-upis::0088:5790000000001/services/busdox-docid-qns::{mlr}"/></ServiceMetadataReferenceCollection></ServiceGroup>"#
    );
    let base = "https://smp.example.test/iso6523-actorid-upis%3A%3A0088%3A5790000000001";
    let invoice_url = format!("{base}/services/{}", helger_peppol::smp::client::uri_percent_encoded(&document_type(BILLING)));
    let card_url = "https://smp.example.test/businesscard/iso6523-actorid-upis::0088:5790000000001".to_string();
    let card = br#"<BusinessCard><BusinessEntity registrationDate="2025-03-04"><Name language="da">ACME</Name><CountryCode>DK</CountryCode></BusinessEntity></BusinessCard>"#.to_vec();
    let answers = HashMap::from([(base.to_string(), group.into_bytes()), (invoice_url, fixture("metadata-inclusive.xml"))]);
    let trusted = client(smp_record("https://smp.example.test"), answers.clone(), vec![(card_url.clone(), 200, None, card.clone())], true);
    let result = trusted.lookup(&participant, Environment::Test).unwrap();
    assert!(result.registered);
    assert_eq!(BillingCapability::Supported, result.billing_capability);
    assert_eq!("Participant publishes an active Peppol Billing endpoint.", result.message);
    let endpoint = &result.discovery_details.billing_endpoints[0];
    assert_eq!(format!("busdox-docid-qns::{BILLING}"), endpoint.document_type);
    assert_eq!("cenbii-procid-ubl::urn:fdc:peppol.eu:2017:poacc:billing:01:1.0", endpoint.process);
    assert_eq!("https://ap.example.test/as4", endpoint.endpoint_url);
    assert_eq!("C=VN,O=Fakt Test\\, Ltd,OU=Peppol,CN=SMP Fakt Test", endpoint.certificate_subject);
    assert!(endpoint.active);
    assert_eq!(1, result.discovery_details.smp_signing_certificates.len());
    assert_eq!("4097", result.discovery_details.smp_signing_certificates[0].serial_number);

    // The Peppol trust store does not hold the fixture CA: the signature check refuses the
    // answer, as the Java client would.
    let lookup = client(smp_record("https://smp.example.test"), answers, vec![(card_url, 200, None, card)], false);
    let result = lookup.lookup(&participant, Environment::Test).unwrap();
    assert!(result.registered);
    assert_eq!(BillingCapability::Unknown, result.billing_capability);
    assert_eq!("Registered, but some Billing metadata could not be verified.", result.message);
    let details = &result.discovery_details;
    assert_eq!("participant.sml.test.tech.peppol.org.", details.sml_dns_zone);
    assert_eq!("https://smp.example.test/", details.smp_url);
    // Published document types in identifier order.
    assert_eq!(vec![format!("busdox-docid-qns::{MLR}"), format!("busdox-docid-qns::{BILLING}")], details.document_types);
    assert_eq!(Some(&EndpointMetadataStatus::Failed), details.endpoint_metadata_statuses.get(&format!("busdox-docid-qns::{BILLING}")));
    assert_eq!(Some(&EndpointMetadataStatus::Missing), details.endpoint_metadata_statuses.get(&format!("busdox-docid-qns::{MLR}")));
    assert_eq!(1, details.business_entities.len());
    assert_eq!("DK", details.business_entities[0].country_code);
}

#[test]
fn unregistered_unknown_and_invalid_participants() {
    let participant = ParticipantId::new("0088", "5790000000001").unwrap();
    let none = client(LookupResult::failure(LookupStatus::HostNotFound, "NXDOMAIN"), HashMap::new(), vec![], false);
    let result = none.lookup(&participant, Environment::Production).unwrap();
    assert!(!result.registered);
    assert_eq!("Participant is not registered in this environment.", result.message);
    assert_eq!("participant.sml.prod.tech.peppol.org.", result.discovery_details.sml_dns_zone);

    let failing = client(LookupResult::failure(LookupStatus::TryAgain, "timed out"), HashMap::new(), vec![], false);
    let message = failing.lookup(&participant, Environment::Production).unwrap_err();
    assert!(message.starts_with("DNS technical failure for '") && message.ends_with("(TRY_AGAIN): timed out"), "{message}");

    let no_group = client(smp_record("https://smp.example.test"), HashMap::new(), vec![], false);
    assert!(!no_group.lookup(&participant, Environment::Production).unwrap().registered);

    let service = Service::new(failing);
    let looked_up = service.lookup(&participant, Environment::Production);
    assert_eq!(Status::LookupFailed, looked_up.status);
    assert!(looked_up.message.starts_with("Peppol lookup failed: DNS technical failure"));

    let invalid = ParticipantId::new("0208", "bad:value").unwrap();
    assert_eq!(Err("Invalid Peppol participant identifier.".to_string()), none.lookup(&invalid, Environment::Production));
}

#[test]
fn follows_business_card_redirects_on_the_same_host_only() {
    let participant = id::create_participant_with_default_scheme("0088:1234567890123").unwrap();
    let card = br#"<BusinessCard><BusinessEntity><Name>Moved</Name></BusinessEntity></BusinessCard>"#.to_vec();
    let same = Card(vec![
        ("https://smp.example.test/businesscard/iso6523-actorid-upis::0088:1234567890123".into(), 302, Some("/businesscard/moved".into()), vec![]),
        ("https://smp.example.test/businesscard/moved".into(), 200, None, card.clone()),
    ]);
    assert_eq!(1, fetch_business_card("https://smp.example.test", &participant, &same).len());
    let other = Card(vec![
        ("https://smp.example.test/businesscard/iso6523-actorid-upis::0088:1234567890123".into(), 302, Some("https://other.example.test/card".into()), vec![]),
        ("https://other.example.test/card".into(), 200, None, card),
    ]);
    assert!(fetch_business_card("https://smp.example.test", &participant, &other).is_empty());
    assert!(fetch_business_card("http://smp.example.test", &participant, &same).is_empty(), "only HTTPS");
}

#[test]
fn asks_a_busy_smp_once_more_as_apache_httpclient_does() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1_780_272_000); // 2026-06-01T00:00:00Z
    let wait = |status, header| retry_after(status, header, now).map(|d| d.as_secs());
    assert_eq!(None, wait(200, Some("1")));
    assert_eq!(None, wait(500, Some("1")));
    assert_eq!(Some(1), wait(503, None));
    assert_eq!(Some(3), wait(429, Some("3")));
    assert_eq!(Some(1), wait(429, Some("0")));
    assert_eq!(Some(1), wait(429, Some("-5")));
    assert_eq!(Some(1), wait(429, Some("soon")));
    assert_eq!(None, wait(503, Some("3600")), "longer than an answer may take");
    assert_eq!(Some(5), wait(503, Some("Mon, 01 Jun 2026 00:00:05 GMT")));
    assert_eq!(Some(1), wait(503, Some("Sun, 31 May 2026 00:00:00 GMT")));
}

/// Set FAKT_PEPPOL_LIVE=true to look participants up in the live network (docs/NETWORK-CHECKS.md).
#[test]
fn looks_up_live_participants() {
    if std::env::var("FAKT_PEPPOL_LIVE").as_deref() != Ok("true") {
        return;
    }
    let client = HelgerNetworkClient::default();
    for id in ["0208:0105477107", "0088:7300010000001", "0225:152857363", "0208:0000000000"] {
        let (scheme, value) = id.split_once(':').unwrap();
        let participant = ParticipantId::new(scheme, value).unwrap();
        for environment in [Environment::Production, Environment::Test] {
            match client.lookup(&participant, environment) {
                Ok(r) => println!(
                    "{id} {environment:?}: registered={} {:?} {} smp={} types={}",
                    r.registered,
                    r.billing_capability,
                    r.message,
                    r.discovery_details.smp_url,
                    r.discovery_details.document_types.len()
                ),
                Err(e) => println!("{id} {environment:?}: failed: {e}"),
            }
        }
    }
}
