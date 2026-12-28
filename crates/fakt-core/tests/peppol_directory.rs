//! Ported from `PeppolDirectoryServiceTest` and `HelgerPeppolDirectoryClientTest` of the Java
//! core: the Directory's answers come from fakes and from a loopback HTTP server.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use fakt_core::peppol::{BillingCapability, BusinessName, Environment, NetworkClient, ParticipantId};
use fakt_core::peppol_directory::*;

const BILLING_INVOICE: &str =
    "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1";
const MLR: &str = "urn:oasis:names:specification:ubl:schema:xsd:ApplicationResponse-2::ApplicationResponse##urn:fdc:peppol.eu:poacc:trns:mlr:3::2.1";

fn now() -> SystemTime {
    // 2026-12-03T10:15:30Z
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_796_292_930)
}

fn sample() -> String {
    let (mlr, billing) = (MLR, BILLING_INVOICE);
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<resultlist version="1.0" total-result-count="23" used-result-count="2" result-page-index="0"
    result-page-count="20" first-result-index="0" last-result-index="1" query-terms="q=acme"
    creation-dt="2026-12-03T02:00:41.6Z">
  <match>
    <participantID scheme="iso6523-actorid-upis">0208:0123456789</participantID>
    <docTypeID scheme="busdox-docid-qns">{mlr}</docTypeID>
    <docTypeID scheme="busdox-docid-qns">{billing}</docTypeID>
    <entity>
      <name language="fr">ACME NV</name>
      <name language="nl">ACME Belgie</name>
      <countryCode>BE</countryCode>
      <identifier scheme="0208">0123456789</identifier>
      <contact type="sales" email="hidden@example.invalid"/>
      <regDate>2026-04-27</regDate>
      <futureElement>ignored</futureElement>
    </entity>
  </match>
  <match>
    <participantID scheme="iso6523-actorid-upis">9957:fr43425093069</participantID>
    <docTypeID scheme="busdox-docid-qns">{mlr}</docTypeID>
    <entity><name>Acme   Facility
      Services</name><countryCode>FR</countryCode><regDate>not a date</regDate></entity>
    <entity deleted="true"><name>Old name</name><countryCode>FR</countryCode></entity>
  </match>
</resultlist>
"#
    )
}

struct Fake<F: Fn() -> Result<Option<DirectoryResponse>, String> + Send + Sync>(F);

impl<F: Fn() -> Result<Option<DirectoryResponse>, String> + Send + Sync> DirectoryClient for Fake<F> {
    fn fetch(&self, _: &DirectoryQuery, _: Environment) -> Result<Option<DirectoryResponse>, String> {
        (self.0)()
    }
}

fn service(f: impl Fn() -> Result<Option<DirectoryResponse>, String> + Send + Sync + 'static) -> DirectoryService {
    DirectoryService::new(Box::new(Fake(f)), Box::new(now))
}

fn ok(body: &str) -> DirectoryService {
    let bytes = body.as_bytes().to_vec();
    service(move || Ok(Some(DirectoryResponse { status_code: 200, body: Some(bytes.clone()), retry_after_seconds: -1 })))
}

fn q(text: &str) -> DirectoryQuery {
    DirectoryQuery::text_only(text).unwrap()
}

fn page(matches: &str, total: usize) -> String {
    format!(
        "<resultlist version=\"1.0\" total-result-count=\"{total}\" used-result-count=\"1\" result-page-index=\"0\" result-page-count=\"20\" first-result-index=\"0\" last-result-index=\"0\" query-terms=\"q=x\" creation-dt=\"2026-12-03T02:00:41Z\">{matches}</resultlist>"
    )
}

#[test]
fn reads_the_matches_of_an_answer() {
    let result = ok(&sample()).search(&q("acme"), Environment::Production);
    assert_eq!(DirectoryStatus::Found, result.status);
    assert_eq!(Environment::Production, result.environment);
    assert_eq!(now(), result.checked_at);
    assert_eq!(23, result.total_count);
    assert_eq!(0, result.first_index);
    assert_eq!(2, result.matches.len());
    assert!(result.has_more());
    let acme = &result.matches[0];
    assert_eq!("0208:0123456789", acme.participant_id);
    assert_eq!("ACME NV", acme.display_name());
    assert_eq!("BE", acme.country_code());
    assert_eq!(2, acme.document_type_count);
    assert_eq!(vec![format!("busdox-docid-qns::{MLR}"), format!("busdox-docid-qns::{BILLING_INVOICE}")], acme.document_types);
    assert!(acme.lists_billing_invoice);
    assert_eq!(Some("2026-04-27".to_string()), acme.entities[0].registration_date);
    assert_eq!(vec![BusinessName::new("fr", "ACME NV"), BusinessName::new("nl", "ACME Belgie")], acme.entities[0].names);
    let facility = &result.matches[1];
    assert_eq!("9957:fr43425093069", facility.participant_id);
    assert_eq!("Acme Facility Services", facility.display_name());
    assert!(!facility.lists_billing_invoice);
    assert_eq!(1, facility.entities.len(), "a deleted entity is not listed");
    assert_eq!(None, facility.entities[0].registration_date);
}

#[test]
fn an_empty_answer_is_found_without_matches() {
    let result = ok("<resultlist version=\"1.0\" total-result-count=\"0\" used-result-count=\"0\" result-page-index=\"0\"\n  result-page-count=\"20\" first-result-index=\"0\" last-result-index=\"0\" query-terms=\"q=x\"\n  creation-dt=\"2026-12-03T02:00:41Z\"/>")
        .search(&q("x"), Environment::Test);
    assert_eq!(DirectoryStatus::Found, result.status);
    assert!(result.matches.is_empty());
    assert!(!result.has_more());
}

#[test]
fn another_participant_scheme_keeps_its_prefix() {
    let result =
        ok(&page("<match><participantID scheme=\"other-scheme\">abc</participantID><entity><name>X</name><countryCode>AT</countryCode></entity></match>", 1))
            .search(&q("x"), Environment::Test);
    assert_eq!("other-scheme::abc", result.matches[0].participant_id);
}

#[test]
fn bounds_every_list() {
    let mut matches = String::new();
    for index in 0..25 {
        matches += &format!("<match><participantID scheme=\"iso6523-actorid-upis\">0088:{index}</participantID>");
        if index == 0 {
            for t in 0..300 {
                matches += &format!("<docTypeID scheme=\"busdox-docid-qns\">urn:x:{t}</docTypeID>");
            }
            for _ in 0..20 {
                matches += &format!("<entity><name>{}</name><countryCode>DE</countryCode></entity>", "N".repeat(2_000));
            }
        }
        matches += "</match>";
    }
    let result = ok(&page(&matches, 25)).search(&q("x"), Environment::Production);
    assert_eq!(PAGE_SIZE, result.matches.len());
    let first = &result.matches[0];
    assert_eq!(300, first.document_type_count);
    assert_eq!(MAX_DOCUMENT_TYPES, first.document_types.len());
    assert_eq!(MAX_ENTITIES, first.entities.len());
    assert_eq!(MAX_PARSED_TEXT_LENGTH, first.display_name().len());
}

#[test]
fn refuses_answers_that_are_not_a_result_list() {
    for body in [
        "<html><body>maintenance</body></html>",
        "<r:resultlist xmlns:r=\"urn:x\" total-result-count=\"1\" first-result-index=\"0\"/>",
        "<resultlist total-result-count=\"many\" first-result-index=\"0\"/>",
        "<resultlist total-result-count=\"-1\" first-result-index=\"0\"/>",
        "not xml at all",
        "<resultlist total-result-count=\"1\" first-result-index=\"0\"><match><entity><name>X</name></entity></match></resultlist>",
        "<resultlist total-result-count=\"1\" first-result-index=\"0\"><match><participantID scheme=\"iso6523-actorid-upis\"> </participantID></match></resultlist>",
        "<resultlist total-result-count=\"3\" first-result-index=\"0\"/>",
        "<?xml version=\"1.0\"?><!DOCTYPE r [<!ENTITY x SYSTEM \"file:///c:/windows/win.ini\">]><resultlist total-result-count=\"1\" first-result-index=\"0\"><match><participantID>&x;</participantID></match></resultlist>",
    ] {
        let result = ok(body).search(&q("x"), Environment::Production);
        assert_eq!(DirectoryStatus::Failed, result.status, "{body}");
        assert!(result.matches.is_empty());
        assert!(result.message.starts_with("Peppol Directory search failed: "), "{}", result.message);
    }
}

#[test]
fn reports_http_statuses_and_rate_limits() {
    let limited = service(|| Ok(Some(DirectoryResponse { status_code: 429, body: None, retry_after_seconds: 30 }))).search(&q("x"), Environment::Production);
    assert_eq!(DirectoryStatus::RateLimited, limited.status);
    assert_eq!(30, limited.retry_after_seconds);
    let failed = service(|| Ok(Some(DirectoryResponse { status_code: 503, body: None, retry_after_seconds: -1 }))).search(&q("x"), Environment::Test);
    assert_eq!(DirectoryStatus::Failed, failed.status);
    assert_eq!("The Peppol Directory answered with HTTP status 503.", failed.message);
    assert_eq!(DirectoryStatus::Failed, service(|| Ok(None)).search(&q("x"), Environment::Test).status);
    // 2026-10-21T07:27:00Z
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_792_567_620);
    assert_eq!(30, retry_after_seconds(Some(" 30 "), at));
    assert_eq!(60, retry_after_seconds(Some("Wed, 21 Oct 2026 07:28:00 GMT"), at));
    assert_eq!(0, retry_after_seconds(Some("Wed, 21 Oct 2026 07:00:00 GMT"), at));
    assert_eq!(-1, retry_after_seconds(Some("-4"), at));
    assert_eq!(-1, retry_after_seconds(Some("soon"), at));
    assert_eq!(24 * 60 * 60, retry_after_seconds(Some("99999999999"), at));
    assert_eq!(24 * 60 * 60, retry_after_seconds(Some("999999999999999999999999"), at));
    assert_eq!(-1, retry_after_seconds(None, at));
    // The obsolete forms HTTP recipients must read too: RFC 850 and asctime.
    assert_eq!(60, retry_after_seconds(Some("Wednesday, 21-Oct-26 07:28:00 GMT"), at));
    assert_eq!(60, retry_after_seconds(Some("Wed Oct 21 07:28:00 2026"), at));
    assert_eq!(Some(784_111_777), http_date("Sun Nov  6 08:49:37 1994", at));
    assert_eq!(Some(784_111_777), http_date("Sunday, 06-Nov-94 08:49:37 GMT", at));
}

#[test]
fn an_answer_to_another_page_or_an_empty_counted_first_page_is_a_failed_search() {
    let m = "<match><participantID scheme=\"iso6523-actorid-upis\">0088:1</participantID></match>";
    let shifted = ok(&format!("<resultlist total-result-count=\"45\" first-result-index=\"0\">{m}</resultlist>"))
        .search(&DirectoryQuery::new("x", "", false, 1).unwrap(), Environment::Production);
    assert_eq!(DirectoryStatus::Failed, shifted.status);
    assert_eq!("The Peppol Directory answered with results from 1 instead of 21.", shifted.message);
    let counted_but_empty = ok("<resultlist total-result-count=\"3\" first-result-index=\"20\"/>").search(&q("x"), Environment::Production);
    assert_eq!(DirectoryStatus::Failed, counted_but_empty.status);
    // A later page that comes back empty ends the list; it is not a failure.
    let empty_later = ok("<resultlist total-result-count=\"45\" first-result-index=\"40\"/>")
        .search(&DirectoryQuery::new("x", "", false, 2).unwrap(), Environment::Production);
    assert_eq!(DirectoryStatus::Found, empty_later.status);
    assert!(empty_later.matches.is_empty());
}

#[test]
fn a_network_failure_is_a_failed_result() {
    // Java also checks that the thread keeps its interrupt; Rust threads have none.
    let failed = service(|| Err("Connect to directory.peppol.eu:443 failed: Connection timed out".into())).search(&q("x"), Environment::Production);
    assert_eq!(DirectoryStatus::Failed, failed.status);
    assert_eq!("Peppol Directory search failed: Connect to directory.peppol.eu:443 failed: Connection timed out", failed.message);
}

#[test]
fn an_oversized_body_is_refused() {
    let body = vec![b' '; MAX_RESPONSE_BYTES + 1];
    let result = service(move || Ok(Some(DirectoryResponse { status_code: 200, body: Some(body.clone()), retry_after_seconds: -1 })))
        .search(&q("x"), Environment::Production);
    assert_eq!(DirectoryStatus::Failed, result.status);
}

#[test]
fn queries_are_validated_and_normalized() {
    let query = DirectoryQuery::new("  ACME \t  Nordic\n ", "dk", true, 0).unwrap();
    assert_eq!("ACME Nordic", query.text());
    assert_eq!("DK", query.country_code());
    assert_eq!(1, query.next_page().unwrap().page_index());
    assert_eq!(20, query.next_page().unwrap().first_result_index());
    assert!(DirectoryQuery::text_only("   ").is_err());
    assert!(DirectoryQuery::text_only(&"x".repeat(201)).is_err());
    assert!(DirectoryQuery::text_only("a\u{7}b").is_err());
    assert!(DirectoryQuery::new("x", "BEL", false, 0).is_err());
    assert!(DirectoryQuery::new("x", "1A", false, 0).is_err());
    assert!(DirectoryQuery::new("x", "", false, -1).is_err());
    assert!(DirectoryQuery::new("x", "", false, MAX_PAGE_INDEX as i64 + 1).is_err());
    assert!(DirectoryQuery::new("x", "", false, MAX_PAGE_INDEX as i64).unwrap().next_page().is_err());
}

#[test]
fn the_library_query_carries_the_text_and_filters() {
    let plain = q("acme & co").query_string();
    assert!(plain.starts_with("q=acme+%26+co"), "{plain}");
    assert!(!plain.contains("country="), "{plain}");
    assert!(!plain.contains("doctype="), "{plain}");
    let filtered = DirectoryQuery::new("acme", "BE", true, 2).unwrap().query_string();
    assert!(filtered.contains("country=BE"), "{filtered}");
    assert!(filtered.contains("doctype=busdox-docid-qns%3A%3Aurn%3Aoasis%3Anames%3Aspecification%3Aubl%3Aschema%3Axsd%3AInvoice-2%3A%3AInvoice"), "{filtered}");
    assert!(filtered.contains("resultPageIndex=2"), "{filtered}");
    // Checked against the Java library's PDSearchQuery.getAsQueryString.
    assert_eq!(
        "q=acme+%26+co+%C5%82&country=BE&doctype=busdox-docid-qns%3A%3Aurn%3Aoasis%3Anames%3Aspecification%3Aubl%3Aschema%3Axsd%3AInvoice-2%3A%3AInvoice%23%23urn%3Acen.eu%3Aen16931%3A2017%23compliant%23urn%3Afdc%3Apeppol.eu%3A2017%3Apoacc%3Abilling%3A3.0%3A%3A2.1&resultPageIndex=2",
        DirectoryQuery::new("acme & co ł", "BE", true, 2).unwrap().query_string()
    );
    assert_eq!("https://directory.peppol.eu/search/1.0/xml?q=x", search_url(Environment::Production, &q("x")));
    assert_eq!("https://directory.peppol.eu/", host(Environment::Production));
    assert_eq!("https://test-directory.peppol.eu/", host(Environment::Test));
}

#[test]
fn recognizes_participant_identifier_input() {
    for id in [
        "0225:123456789",
        " 0208:0123456789 ",
        "iso6523-actorid-upis::0088:5790000000001",
        "ISO6523-ACTORID-UPIS::9925:BE0123456789",
        "0225 : 123456789",
        "9999:anything",
    ] {
        assert!(looks_like_participant_id(id), "{id}");
    }
    for text in ["acme", "BE0123456789", "0225", "225:123", "0225:", ":123", "acme 0225:123", "0225:123 456", "busdox::x", ""] {
        assert!(!looks_like_participant_id(text), "{text}");
    }
}

#[test]
fn results_guard_their_invariants() {
    let m = DirectoryMatch { participant_id: "0088:1".into(), document_types: vec![], document_type_count: 0, lists_billing_invoice: false, entities: vec![] };
    let capped = DirectorySearchResult {
        environment: Environment::Test,
        status: DirectoryStatus::Found,
        checked_at: now(),
        total_count: 20_900,
        first_index: 980,
        matches: vec![m.clone(); 20],
        retry_after_seconds: -1,
        message: String::new(),
    };
    assert_eq!(1_000, capped.servable_count());
    assert!(!capped.has_more(), "the Directory serves no result after the 1000th");
    assert_eq!("", m.display_name());
    assert_eq!("", m.country_code());
}

/// Set FAKT_PEPPOL_DIRECTORY_LIVE=true to search the live Directory (see docs/NETWORK-CHECKS.md).
#[test]
fn searches_the_live_directory() {
    if std::env::var("FAKT_PEPPOL_DIRECTORY_LIVE").as_deref() != Ok("true") {
        return;
    }
    let service = DirectoryService::default();
    for environment in Environment::ALL {
        let result = service.search(&DirectoryQuery::new("acme", "", true, 0).unwrap(), environment);
        assert_eq!(DirectoryStatus::Found, result.status, "{}", result.message);
        assert!(!result.matches.is_empty(), "{environment:?}");
        assert!(result.matches.iter().all(|m| m.lists_billing_invoice), "{environment:?}");
        // Whoever is listed is registered too, but for some that left lately.
        let client = fakt_core::peppol_network::HelgerNetworkClient::default();
        let found = result.matches.iter().take(3).map(|m| {
            let (scheme, value) = m.participant_id.split_once(':').unwrap();
            client.lookup(&ParticipantId::new(scheme, value).unwrap(), environment)
        });
        let found: Vec<_> = found.collect();
        println!(
            "{environment:?}: {:?}",
            found
                .iter()
                .map(|r| r.as_ref().map(|r| (&r.message, r.discovery_details.smp_signing_certificates.len(), r.discovery_details.business_entities.len())))
                .collect::<Vec<_>>()
        );
        assert!(found.iter().flatten().any(|r| r.billing_capability == BillingCapability::Supported), "{environment:?}");
    }
}

// --- The HTTP exchange against a loopback server: its deadline and its refusals.

const PAGE: &str = "<resultlist total-result-count=\"0\" first-result-index=\"0\"/>";

struct Server {
    host: String,
    flushed: Arc<AtomicUsize>,
    released: Arc<std::sync::atomic::AtomicBool>,
}

fn server() -> Server {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let host = format!("http://127.0.0.1:{}/", listener.local_addr().unwrap().port());
    let flushed = Arc::new(AtomicUsize::new(0));
    let released = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (f, r) = (flushed.clone(), released.clone());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            let (f, r) = (f.clone(), r.clone());
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                if request.contains("q=fast") {
                    let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}", PAGE.len());
                } else if request.contains("q=trickle") {
                    // A steady answer: a byte every 100 ms never stalls a read, but never ends either.
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n<resultlist total-result-count=\"1\" first-result-index=\"0\"><!--");
                    for _ in 0..600 {
                        if s.write_all(b"x").and_then(|_| s.flush()).is_err() {
                            break;
                        }
                        f.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(100));
                    }
                } else if request.contains("q=limited") {
                    // A refusal whose body is held open until the test ends.
                    let _ = s.write_all(b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 30\r\nConnection: close\r\n\r\n<");
                    let _ = s.flush();
                    for _ in 0..600 {
                        if r.load(Ordering::SeqCst) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                } else {
                    let _ = s.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                }
            });
        }
    });
    Server { host, flushed, released }
}

#[test]
fn reads_an_answer_that_ends_in_time() {
    let s = server();
    let response = fetch_from(&s.host, &q("fast"), Duration::from_secs(5)).unwrap();
    assert_eq!(200, response.status_code);
    assert_eq!(PAGE.as_bytes(), response.body.unwrap());
}

#[test]
fn a_steady_answer_stops_at_the_deadline() {
    let s = server();
    let started = std::time::Instant::now();
    let failure = fetch_from(&s.host, &q("trickle"), Duration::from_secs(2)).unwrap_err();
    let millis = started.elapsed().as_millis();
    assert!(millis < 6_000, "took {millis} ms");
    assert!(failure.contains("did not answer within 2 seconds"), "{failure}");
    assert!(s.flushed.load(Ordering::SeqCst) >= 5, "flushed {} bytes", s.flushed.load(Ordering::SeqCst));
}

#[test]
fn a_refusal_is_reported_without_reading_its_body() {
    let s = server();
    let started = std::time::Instant::now();
    let response = fetch_from(&s.host, &q("limited"), Duration::from_secs(30)).unwrap();
    let millis = started.elapsed().as_millis();
    assert_eq!(429, response.status_code);
    assert_eq!(30, response.retry_after_seconds);
    assert!(!s.released.load(Ordering::SeqCst));
    assert!(millis < 15_000, "took {millis} ms");
    assert_eq!(404, fetch_from(&s.host, &q("other"), Duration::from_secs(5)).unwrap().status_code);
    s.released.store(true, Ordering::SeqCst);
}
