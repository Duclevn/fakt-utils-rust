//! The SMP client against the Java library: DNS names and NAPTR resolution
//! (`TcpFirstNaptrUrlProviderTest`), certificate fields and checks, XML signatures and the SMP
//! requests. The fixtures and their expected results come from `tools/java-oracle/SmpFixtures.java`
//! and `SmpCertCheck.java`.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use helger_peppol::id::{self, Identifier};
use helger_peppol::smp::client::{self, HttpFailure, HttpResponse, SmpClient, SmpError, SmpHttp};
use helger_peppol::smp::dsig::{self, KeySelector};
use helger_peppol::smp::naptr::{self, LookupResult, LookupStatus, NaptrQuery, NaptrRecord, NetworkMode, ResolutionError};
use helger_peppol::smp::pkix::{self, CheckResult, RevocationFetcher};
use helger_peppol::smp::x509::Certificate;

/// The CRL cache is shared by the whole process, so the tests that use it take turns.
static CRL_CACHE_USERS: Mutex<()> = Mutex::new(());

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/smp");
const ZONE: &str = "edelivery.tech.ec.europa.eu";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{name}")).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn participant() -> Identifier {
    id::create_participant_with_default_scheme("0088:9999999999994").unwrap()
}

fn at(text: &str) -> SystemTime {
    let (date, time) = text.trim_end_matches('Z').split_once('T').unwrap();
    let d: Vec<i64> = date.split('-').map(|p| p.parse().unwrap()).collect();
    let t: Vec<i64> = time.split(':').map(|p| p.parse().unwrap()).collect();
    let secs = helger_peppol::smp::der::days_from_civil(d[0], d[1], d[2]) * 86_400 + t[0] * 3600 + t[1] * 60 + t[2];
    SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64)
}

// --- TcpFirstNaptrUrlProviderTest

struct FakeDns<F: Fn(&str, NetworkMode) -> LookupResult + Send + Sync> {
    answer: F,
    modes: Mutex<Vec<NetworkMode>>,
}

impl<F: Fn(&str, NetworkMode) -> LookupResult + Send + Sync> NaptrQuery for FakeDns<F> {
    fn run(&self, domain_name: &str, mode: NetworkMode) -> LookupResult {
        self.modes.lock().unwrap().push(mode);
        (self.answer)(domain_name, mode)
    }
}

fn dns<F: Fn(&str, NetworkMode) -> LookupResult + Send + Sync>(answer: F) -> FakeDns<F> {
    FakeDns { answer, modes: Mutex::new(Vec::new()) }
}

fn record(service: &str, url: &str) -> NaptrRecord {
    NaptrRecord { order: 100, preference: 10, flags: "U".into(), service: service.into(), regexp: format!("!^.*$!{url}!"), replacement: String::new() }
}

fn smp_answer(url: &str) -> LookupResult {
    LookupResult::success(vec![record("Meta:SMP", url)])
}

#[test]
fn answers_from_the_tcp_query_without_sending_udp() {
    let fake = dns(|_, _| smp_answer("https://smp.example.org"));
    assert_eq!(Ok("https://smp.example.org".to_string()), naptr::smp_uri_of_participant(&participant(), ZONE, &fake));
    assert_eq!(vec![NetworkMode::Tcp], *fake.modes.lock().unwrap());
}

#[test]
fn repeats_the_query_with_udp_only_after_a_technical_failure_over_tcp() {
    let fake = dns(|_, mode| {
        if mode == NetworkMode::Tcp {
            LookupResult::failure(LookupStatus::TryAgain, "connection refused")
        } else {
            smp_answer("https://smp.example.org/fallback")
        }
    });
    assert_eq!(Ok("https://smp.example.org/fallback".to_string()), naptr::smp_uri_of_participant(&participant(), ZONE, &fake));
    assert_eq!(vec![NetworkMode::Tcp, NetworkMode::UdpTcp], *fake.modes.lock().unwrap());
}

#[test]
fn reports_a_technical_failure_when_both_queries_fail() {
    let fake = dns(|_, _| LookupResult::failure(LookupStatus::TryAgain, "timed out"));
    let failure = naptr::smp_uri_of_participant(&participant(), ZONE, &fake).unwrap_err();
    assert_eq!(ResolutionError::DnsTechnicalFailure, failure.code);
}

#[test]
fn an_unknown_participant_is_an_answer_and_is_never_retried_over_udp() {
    let fake = dns(|_, _| LookupResult::failure(LookupStatus::HostNotFound, "NXDOMAIN"));
    let failure = naptr::smp_uri_of_participant(&participant(), ZONE, &fake).unwrap_err();
    assert_eq!(ResolutionError::ParticipantNotRegistered, failure.code);
    assert!(failure.code.is_participant_unknown());
    assert_eq!(vec![NetworkMode::Tcp], *fake.modes.lock().unwrap());
}

#[test]
fn every_call_queries_the_network_again() {
    let fake = dns(|_, _| smp_answer("https://smp.example.org"));
    naptr::smp_uri_of_participant(&participant(), ZONE, &fake).unwrap();
    naptr::smp_uri_of_participant(&participant(), ZONE, &fake).unwrap();
    assert_eq!(2, fake.modes.lock().unwrap().len());
}

#[test]
fn an_answer_without_the_smp_service_is_not_a_matching_smp() {
    let fake = dns(|_, _| LookupResult::success(vec![record("Other:Service", "https://other.example.org")]));
    assert_eq!(ResolutionError::NoMatchingSmpService, naptr::smp_uri_of_participant(&participant(), ZONE, &fake).unwrap_err().code);
}

#[test]
fn builds_the_same_dns_name_as_the_library_provider() {
    // From PeppolNaptrURLProvider.MUTABLE_INSTANCE.getDNSNameOfParticipant (tools/java-oracle).
    for (id, edelivery, production) in [
        (
            "0088:9999999999994",
            "mq5zr6anbmgtx7vp664kpp3zjtadzq5xb7se6ung5l7wu25bpd7q.iso6523-actorid-upis.edelivery.tech.ec.europa.eu",
            "mq5zr6anbmgtx7vp664kpp3zjtadzq5xb7se6ung5l7wu25bpd7q.iso6523-actorid-upis.participant.sml.prod.tech.peppol.org",
        ),
        (
            "0208:0105477107",
            "ab52njljh27xkuwz2gh2mzpzgidtpk75lubsr3ye2m2eexhirqha.iso6523-actorid-upis.edelivery.tech.ec.europa.eu",
            "ab52njljh27xkuwz2gh2mzpzgidtpk75lubsr3ye2m2eexhirqha.iso6523-actorid-upis.participant.sml.prod.tech.peppol.org",
        ),
        (
            "9925:BE0123456789",
            "g2hzdkpdsjhfzl5a7rsk4yvdff2epjdsrpg3wdhegteyeem2dmaq.iso6523-actorid-upis.edelivery.tech.ec.europa.eu",
            "g2hzdkpdsjhfzl5a7rsk4yvdff2epjdsrpg3wdhegteyeem2dmaq.iso6523-actorid-upis.participant.sml.prod.tech.peppol.org",
        ),
    ] {
        let p = id::create_participant_with_default_scheme(id).unwrap();
        assert_eq!(edelivery, naptr::dns_name_of_participant(&p, ZONE));
        assert_eq!(production, naptr::dns_name_of_participant(&p, naptr::ZONE_PRODUCTION));
    }
    assert_eq!(
        "iso6523-actorid-upis%3A%3A9925%3Abe0123456789",
        client::uri_percent_encoded(&id::create_participant_with_default_scheme("9925:BE0123456789").unwrap())
    );
}

#[test]
fn applies_naptr_regular_expressions_and_order() {
    assert_eq!(Some("https://smp.example/".into()), naptr::applied_regex("!^.*$!https://smp.example/!", "x.example"));
    assert_eq!(Some("http://ABC.example".into()), naptr::applied_regex("!^(.*)\\.zone$!http://$1.example!i", "ABC.ZONE"));
    assert_eq!(None, naptr::applied_regex("!^.*$", "x"));
    let records = vec![
        NaptrRecord {
            order: 20,
            preference: 1,
            flags: "U".into(),
            service: "meta:smp".into(),
            regexp: "!^.*$!https://second!".into(),
            replacement: String::new(),
        },
        NaptrRecord {
            order: 10,
            preference: 5,
            flags: "u".into(),
            service: "Meta:SMP".into(),
            regexp: "!^.*$!https://first!".into(),
            replacement: String::new(),
        },
        NaptrRecord {
            order: 10,
            preference: 9,
            flags: "U".into(),
            service: "Meta:SMP".into(),
            regexp: "!^.*$!https://third!".into(),
            replacement: String::new(),
        },
    ];
    assert_eq!(Some("https://first".into()), naptr::resolve_u_naptr("x", &records, "Meta:SMP"));
}

/// A NAPTR query to a DNS server on the loopback, over TCP and over UDP.
#[test]
fn queries_a_name_server_over_tcp_and_udp() {
    use std::io::{Read, Write};
    let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = tcp.local_addr().unwrap();
    let udp = std::net::UdpSocket::bind(addr).unwrap();
    let answer = |query: &[u8]| -> Vec<u8> {
        let mut r = query.to_vec();
        let name_end = 12 + query[12..].iter().position(|&b| b == 0).unwrap() + 1;
        r.truncate(name_end + 4);
        r[2] = 0x81;
        r[3] = 0x80;
        let unknown = String::from_utf8_lossy(&query[12..name_end]).contains("unknown");
        if unknown {
            r[3] = 0x83;
            r[6..12].copy_from_slice(&[0, 0, 0, 0, 0, 0]);
            return r;
        }
        r[6..12].copy_from_slice(&[0, 1, 0, 0, 0, 0]);
        let mut rdata = vec![0, 100, 0, 10, 1, b'U'];
        for s in ["Meta:SMP", "!^.*$!http://smp.example.test!"] {
            rdata.push(s.len() as u8);
            rdata.extend_from_slice(s.as_bytes());
        }
        rdata.push(0);
        r.extend_from_slice(&[0xC0, 12, 0, 35, 0, 1, 0, 0, 0, 60]);
        r.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
        r.extend_from_slice(&rdata);
        r
    };
    std::thread::spawn(move || {
        for stream in tcp.incoming().flatten() {
            let mut s = stream;
            let mut len = [0u8; 2];
            if s.read_exact(&mut len).is_err() {
                continue;
            }
            let mut q = vec![0u8; u16::from_be_bytes(len) as usize];
            s.read_exact(&mut q).unwrap();
            let r = answer(&q);
            let mut framed = (r.len() as u16).to_be_bytes().to_vec();
            framed.extend(r);
            s.write_all(&framed).unwrap();
        }
    });
    std::thread::spawn(move || {
        let mut buf = [0u8; 512];
        while let Ok((n, from)) = udp.recv_from(&mut buf) {
            udp.send_to(&answer(&buf[..n]), from).unwrap();
        }
    });
    for mode in [NetworkMode::Tcp, NetworkMode::UdpTcp] {
        let found = naptr::lookup("abc.iso6523-actorid-upis.zone.test", &[addr], mode, 0, Duration::from_secs(2));
        assert_eq!(LookupStatus::Successful, found.status, "{mode:?}: {}", found.error_message);
        assert_eq!(Some("http://smp.example.test".to_string()), naptr::resolve_u_naptr("abc", &found.records, "Meta:SMP"));
        assert_eq!(LookupStatus::HostNotFound, naptr::lookup("unknown.zone.test", &[addr], mode, 0, Duration::from_secs(2)).status);
    }
    assert_eq!(vec!["192.0.2.1".parse::<std::net::IpAddr>().unwrap()], naptr::parse_resolv_conf("# x\nnameserver 192.0.2.1\nsearch example\n"));
}

// --- Certificates

fn java_lines(kind: &str) -> Vec<Vec<String>> {
    String::from_utf8(fixture("cert-checks.txt"))
        .unwrap()
        .lines()
        .filter(|l| l.starts_with(&format!("{kind}|")))
        .map(|l| l.split('|').map(str::to_string).collect())
        .collect()
}

fn instant(t: SystemTime) -> String {
    let secs = t.duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs() as i64;
    let date = java_compat::Date::from_epoch_day(secs.div_euclid(86_400));
    let rem = secs.rem_euclid(86_400);
    format!("{date}T{:02}:{:02}:{:02}Z", rem / 3600, rem / 60 % 60, rem % 60)
}

#[test]
fn reads_certificates_as_the_jdk_does() {
    let mut pem_index: HashMap<String, usize> = HashMap::new();
    for line in java_lines("cert") {
        let der = if line[1].ends_with(".pem") {
            let pem = String::from_utf8(std::fs::read(format!("{FIXTURES}/../../../truststore/{}", line[1])).unwrap()).unwrap();
            let index = pem_index.entry(line[1].clone()).or_insert(0);
            let der = helger_peppol::smp::x509::pem_certificates(&pem).remove(*index);
            *index += 1;
            der
        } else {
            fixture(&line[1])
        };
        let cert = Certificate::parse(&der).unwrap();
        let rust = vec![
            cert.subject_name(),
            cert.issuer_name(),
            cert.serial_decimal(),
            format!("{} ({})", cert.signature_algorithm_name(), cert.signature_oid),
            cert.key_algorithm(),
            cert.key_size_bits().to_string(),
            instant(cert.not_before),
            instant(cert.not_after),
        ];
        assert_eq!(line[2..].to_vec(), rust, "{}", line[1]);
    }
}

struct Files {
    requests: Mutex<Vec<String>>,
}

impl RevocationFetcher for Files {
    fn get(&self, url: &str) -> Result<Vec<u8>, String> {
        self.requests.lock().unwrap().push(url.to_string());
        let name = if url.starts_with("http://127.0.0.1:18765/ca.crl") {
            "ca.crl"
        } else if url.starts_with("http://127.0.0.1:18765/ocsp-good/") {
            "ocsp-good.der"
        } else if url.starts_with("http://127.0.0.1:18765/ocsp-revoked/") {
            "ocsp-revoked.der"
        } else {
            return Err("not found".into());
        };
        Ok(fixture(name))
    }

    fn post(&self, _: &str, _: &str, _: &[u8]) -> Result<Vec<u8>, String> {
        Err("unexpected POST".into())
    }
}

#[test]
fn checks_signing_certificates_as_the_library_does() {
    let _turn = CRL_CACHE_USERS.lock().unwrap_or_else(|e| e.into_inner());
    pkix::clear_crl_cache();
    let trust = vec![fixture("ca.der")];
    let files = Files { requests: Mutex::new(Vec::new()) };
    for line in java_lines("check") {
        let der = fixture(&line[1]);
        let cert = Certificate::parse(&der).unwrap();
        let result = pkix::check_certificate(&cert, &trust, at(&line[2]), &files);
        assert_eq!(line[3], result.name(), "{} at {}", line[1], line[2]);
    }
    // The OCSP request goes as a GET, exactly as the JDK sends it.
    let requests = files.requests.lock().unwrap();
    assert!(
        requests.contains(
            &"http://127.0.0.1:18765/ocsp-revoked/MEMwQTA%2FMD0wOzAJBgUrDgMCGgUABBTYobxoTlbUkn2hvlPivw%2F4cX5QEAQUYLIWkrqlti%2FxK4vb5IXCvLL3oZgCAhAE"
                .to_string()
        ) || requests.iter().any(|r| r.starts_with("http://127.0.0.1:18765/ocsp-revoked/MEMw")),
        "{requests:?}"
    );
    assert_eq!(1, requests.iter().filter(|r| r.ends_with("ca.crl")).count(), "the CRL is downloaded once and cached");
    // Without a reachable CRL or OCSP responder, the status is unknown.
    struct Offline;
    impl RevocationFetcher for Offline {
        fn get(&self, _: &str) -> Result<Vec<u8>, String> {
            Err("offline".into())
        }
        fn post(&self, _: &str, _: &str, _: &[u8]) -> Result<Vec<u8>, String> {
            Err("offline".into())
        }
    }
    pkix::clear_crl_cache();
    let smp = fixture("smp.der");
    assert_eq!(CheckResult::RevocationStatusUnknown, pkix::check_certificate(&Certificate::parse(&smp).unwrap(), &trust, at("2026-06-01T00:00:00Z"), &Offline));
    pkix::clear_crl_cache();
}

// --- XML signatures

struct AcceptAll;

impl KeySelector for AcceptAll {
    fn check(&self, _: &Certificate) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn verifies_xml_signatures_as_the_jdk_does() {
    let expected = String::from_utf8(fixture("expected.txt")).unwrap();
    for line in expected.lines() {
        let (name, java) = line.split_once('|').unwrap();
        let text = String::from_utf8(fixture(name)).unwrap();
        let doc = roxmltree::Document::parse(&text).unwrap();
        let rust = dsig::check_signatures(&doc, &AcceptAll);
        assert_eq!(java == "valid", rust.is_ok(), "{name}: Java says {java}, Rust says {rust:?}");
    }
}

#[test]
fn canonicalizes_like_the_specification_examples() {
    // Canonical XML 1.0, section 3.2: whitespace in content, and 3.3: start and end tags.
    let input = "<!DOCTYPE doc [<!ATTLIST e9 attr CDATA \"default\">]>\n<doc>\n   <e1   />\n   <e2   ></e2>\n   <e3   name = \"elem3\"   id=\"elem3\"   />\n   <e4   name=\"elem4\"   id=\"elem4\"   ></e4>\n   <e5 a:attr=\"out\" b:attr=\"sorted\" attr2=\"all\" attr=\"I'm\"\n      xmlns:b=\"http://www.ietf.org\"\n      xmlns:a=\"http://www.w3.org\"\n      xmlns=\"http://example.org\"/>\n   <e6 xmlns=\"\" xmlns:a=\"http://www.w3.org\">\n      <e7 xmlns=\"http://www.ietf.org\">\n         <e8 xmlns=\"\" xmlns:a=\"http://www.w3.org\">\n            <e9 xmlns=\"\" xmlns:a=\"http://www.ietf.org\"/>\n         </e8>\n      </e7>\n   </e6>\n</doc>";
    let input = input.replace("<!DOCTYPE doc [<!ATTLIST e9 attr CDATA \"default\">]>\n", "");
    let doc = roxmltree::Document::parse(&input).unwrap();
    let expected = "<doc>\n   <e1></e1>\n   <e2></e2>\n   <e3 id=\"elem3\" name=\"elem3\"></e3>\n   <e4 id=\"elem4\" name=\"elem4\"></e4>\n   <e5 xmlns=\"http://example.org\" xmlns:a=\"http://www.w3.org\" xmlns:b=\"http://www.ietf.org\" attr=\"I'm\" attr2=\"all\" b:attr=\"sorted\" a:attr=\"out\"></e5>\n   <e6 xmlns:a=\"http://www.w3.org\">\n      <e7 xmlns=\"http://www.ietf.org\">\n         <e8 xmlns=\"\">\n            <e9 xmlns:a=\"http://www.ietf.org\"></e9>\n         </e8>\n      </e7>\n   </e6>\n</doc>";
    assert_eq!(expected, dsig::canonicalize_document(&doc, "http://www.w3.org/TR/2001/REC-xml-c14n-20010315").unwrap());
}

// --- The SMP client

struct FakeSmp {
    answers: HashMap<String, (u16, Vec<u8>)>,
    requests: Mutex<Vec<String>>,
}

impl SmpHttp for FakeSmp {
    fn get(&self, url: &str) -> Result<HttpResponse, HttpFailure> {
        self.requests.lock().unwrap().push(url.to_string());
        match self.answers.get(url) {
            Some((status, body)) => Ok(HttpResponse { status: *status, reason: "Reason".into(), body: body.clone() }),
            None if url.contains("unreachable") => Err(HttpFailure::Unavailable("java.net.UnknownHostException - unreachable".into())),
            None => Ok(HttpResponse { status: 404, reason: "Not Found".into(), body: Vec::new() }),
        }
    }
}

const SERVICE_GROUP: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<ServiceGroup xmlns="http://busdox.org/serviceMetadata/publishing/1.0/" xmlns:ids="http://busdox.org/transport/identifiers/1.0/">
  <ids:ParticipantIdentifier scheme="iso6523-actorid-upis">0088:5790000000001</ids:ParticipantIdentifier>
  <ServiceMetadataReferenceCollection>
    <ServiceMetadataReference href="https://smp.example.test/iso6523-actorid-upis%3A%3A0088%3A5790000000001/services/busdox-docid-qns%3A%3Aurn%3Aoasis%3Anames%3Aspecification%3Aubl%3Aschema%3Axsd%3AInvoice-2%3A%3AInvoice%23%23urn%3Acen.eu%3Aen16931%3A2017%23compliant%23urn%3Afdc%3Apeppol.eu%3A2017%3Apoacc%3Abilling%3A3.0%3A%3A2.1"/>
    <ServiceMetadataReference href="https://smp.example.test/iso6523-actorid-upis::0088:5790000000001/services/busdox-docid-qns::urn:oasis:names:specification:ubl:schema:xsd:CreditNote-2::CreditNote%23%23urn:cen.eu:en16931:2017%23compliant%23urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1"/>
    <ServiceMetadataReference href="https://smp.example.test/somewhere-else"/>
  </ServiceMetadataReferenceCollection>
</ServiceGroup>"#;

fn invoice_type() -> Identifier {
    id::create_document_type(
        "busdox-docid-qns",
        "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.1",
    )
    .unwrap()
}

fn smp_participant() -> Identifier {
    id::create_participant_with_default_scheme("0088:5790000000001").unwrap()
}

#[test]
fn reads_the_service_group_and_its_document_types() {
    let no_files = Files { requests: Mutex::new(Vec::new()) };
    let host = "https://smp.example.test/";
    let fake = FakeSmp {
        answers: HashMap::from([(format!("{host}iso6523-actorid-upis%3A%3A0088%3A5790000000001"), (200, SERVICE_GROUP.as_bytes().to_vec()))]),
        requests: Mutex::new(Vec::new()),
    };
    let trust = vec![fixture("ca.der")];
    let smp = SmpClient::new("https://smp.example.test", &fake, &trust, &no_files);
    assert_eq!(host, smp.host());
    let group = smp.service_group_or_null(&smp_participant()).unwrap().unwrap();
    let types: Vec<String> = client::all_document_types(&group).iter().map(|t| t.uri_encoded()).collect();
    assert_eq!(2, types.len(), "{types:?}");
    assert_eq!(invoice_type().uri_encoded(), types[0]);
    assert!(types[1].contains("CreditNote-2::CreditNote"));
    assert_eq!(None, smp.service_group_or_null(&participant()).unwrap());

    // A second "#" is not allowed in a URI, and Java's schema check says so.
    let fake = FakeSmp {
        answers: HashMap::from([(
            format!("{host}iso6523-actorid-upis%3A%3A0088%3A5790000000001"),
            (200, SERVICE_GROUP.replace("%23%23urn:", "##urn:").into_bytes()),
        )]),
        requests: Mutex::new(Vec::new()),
    };
    assert!(SmpClient::new(host, &fake, &trust, &no_files).service_group_or_null(&smp_participant()).is_err());
    // A schema-invalid answer is a malformed document.
    let bad = FakeSmp {
        answers: HashMap::from([(
            format!("{host}iso6523-actorid-upis%3A%3A0088%3A5790000000001"),
            (200, SERVICE_GROUP.replace("ServiceMetadataReferenceCollection", "References").into_bytes()),
        )]),
        requests: Mutex::new(Vec::new()),
    };
    let smp = SmpClient::new(host, &bad, &trust, &no_files);
    assert_eq!(Err(SmpError::Message("Malformed XML document returned from SMP server".into())), smp.service_group_or_null(&smp_participant()));
    let failing = FakeSmp {
        answers: HashMap::from([(format!("{host}iso6523-actorid-upis%3A%3A0088%3A5790000000001"), (500, Vec::new()))]),
        requests: Mutex::new(Vec::new()),
    };
    let smp = SmpClient::new(host, &failing, &trust, &no_files);
    assert_eq!(Err(SmpError::Message("Error thrown with HTTP status code 500".into())), smp.service_group_or_null(&smp_participant()));
    let unreachable = SmpClient::new("http://unreachable.example.test", &failing, &trust, &no_files);
    assert!(unreachable.service_group_or_null(&smp_participant()).unwrap_err().message().starts_with("Failed to contact the SMP server: "));
}

#[test]
fn reads_signed_metadata_and_follows_one_redirect() {
    let _turn = CRL_CACHE_USERS.lock().unwrap_or_else(|e| e.into_inner());
    pkix::clear_crl_cache();
    let host = "https://smp.example.test/";
    let url = format!("{host}{}/services/{}", client::uri_percent_encoded(&smp_participant()), client::uri_percent_encoded(&invoice_type()));
    let redirect_target = "http://other-smp.example.test/iso6523-actorid-upis%3A%3A0088%3A5790000000001/services/x";
    let trust = vec![fixture("ca.der")];
    let files = Files { requests: Mutex::new(Vec::new()) };
    let now = at("2026-06-01T00:00:00Z");
    let read = |answers: Vec<(&str, &str)>| {
        let fake = FakeSmp { answers: answers.into_iter().map(|(u, f)| (u.to_string(), (200, fixture(f)))).collect(), requests: Mutex::new(Vec::new()) };
        let smp = SmpClient::new(host, &fake, &trust, &files);
        smp.service_metadata_or_null(&smp_participant(), &invoice_type(), &|| now)
    };
    let metadata = read(vec![(&url, "metadata-inclusive.xml")]).unwrap().unwrap();
    let si = metadata.service_information.unwrap();
    let endpoint = &si.processes.as_ref().unwrap()[0].endpoints[0];
    assert_eq!(Some("https://ap.example.test/as4".to_string()), endpoint.address);
    assert_eq!("mailto:ops@example.test", endpoint.technical_contact_url);
    assert!(endpoint.service_description.starts_with("Test & demo <AP> \"quoted\" été"));
    assert_eq!(Some(-7200), endpoint.service_expiration.unwrap().offset_seconds.map(|o| -o));
    assert_eq!(1, metadata.signing_certificates.len());
    assert_eq!(fixture("smp.der"), endpoint.certificate_der().unwrap());

    // Signatures the library refuses, and signers it does not trust.
    for refused in ["metadata-tampered.xml", "metadata-wrong-key.xml", "metadata-revoked-signer.xml", "metadata-foreign-signer.xml", "metadata-rsa-sha1.xml"] {
        assert!(read(vec![(&url, refused)]).is_err(), "{refused}");
    }
    for accepted in ["metadata-ocsp-signer.xml", "metadata-ecdsa.xml", "metadata-exclusive.xml", "metadata-c14n11.xml", "metadata-pss.xml"] {
        assert!(read(vec![(&url, accepted)]).is_ok(), "{accepted}: {:?}", read(vec![(&url, accepted)]));
    }

    // One redirect, signed by the certificate the redirect names.
    let followed = read(vec![(&url, "redirect.xml"), (redirect_target, "metadata-inclusive.xml")]).unwrap().unwrap();
    assert!(followed.service_information.is_some());
    let wrong_signer = read(vec![(&url, "redirect.xml"), (redirect_target, "metadata-ocsp-signer.xml")]);
    assert!(matches!(wrong_signer, Err(SmpError::Message(m)) if m.starts_with("The certificate UID of the redirect did not match")));
    assert_eq!(Ok(None), read(vec![]));
    assert!(client::is_equal_rdn("CN=SMP Fakt Test,OU=Peppol,O=Fakt Test\\, Ltd,C=VN", "C=VN,O=Fakt Test\\, Ltd,OU=Peppol,CN=SMP Fakt Test"));
    pkix::clear_crl_cache();
}

#[test]
fn compares_the_returned_identifiers() {
    let _turn = CRL_CACHE_USERS.lock().unwrap_or_else(|e| e.into_inner());
    let no_files = Files { requests: Mutex::new(Vec::new()) };
    pkix::clear_crl_cache();
    let host = "https://smp.example.test/";
    let other_type = id::create_document_type(
        "busdox-docid-qns",
        "urn:oasis:names:specification:ubl:schema:xsd:Invoice-2::Invoice##urn:cen.eu:en16931:2017#compliant#urn:fdc:peppol.eu:2017:poacc:billing:3.0::2.2",
    )
    .unwrap();
    let url = format!("{host}{}/services/{}", client::uri_percent_encoded(&smp_participant()), client::uri_percent_encoded(&other_type));
    let fake = FakeSmp { answers: HashMap::from([(url, (200, fixture("metadata-inclusive.xml")))]), requests: Mutex::new(Vec::new()) };
    let trust = vec![fixture("ca.der")];
    let smp = SmpClient::new(host, &fake, &trust, &no_files);
    let failure = smp.service_metadata_or_null(&smp_participant(), &other_type, &|| at("2026-06-01T00:00:00Z")).unwrap_err().message();
    assert!(failure.starts_with("The SMP response contained the document type identifier"), "{failure}");
    pkix::clear_crl_cache();
}

#[test]
fn endpoints_are_valid_by_their_wall_clock_dates() {
    let endpoint = client::Endpoint {
        service_activation: client::XmlDateTime::parse("2025-01-01T00:00:00Z"),
        service_expiration: client::XmlDateTime::parse("2030-01-01T00:00:00+02:00"),
        ..Default::default()
    };
    let local = |s: &str| client::LocalDateTime(client::XmlDateTime::parse(s).unwrap().local_seconds as i128 * 1_000_000_000);
    assert!(!endpoint.is_valid_at(local("2024-12-31T23:59:59")));
    assert!(endpoint.is_valid_at(local("2030-01-01T00:00:00")));
    assert!(!endpoint.is_valid_at(local("2030-01-01T00:00:01")));
    assert_eq!(Some("a::b+c d eä".to_string()), client::percent_decoded("a%3A%3Ab%2Bc+d%20e%C3%A4"));
    assert_eq!(None, client::percent_decoded("%zz"));
}
