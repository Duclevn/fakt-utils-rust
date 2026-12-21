//! The SMP signing certificate check of `TrustStoreBasedX509KeySelector`:
//! `CertificateHelper.checkCertificate` with a `RevocationCheckBuilder` at the library defaults
//! (end entity only, CRL before OCSP, no soft fail).

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use super::der;
use super::x509::{self, Certificate, Crl};

/// The `ECertificateCheckResult` of a certificate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckResult {
    Valid,
    NotYetValid,
    Expired,
    UnsupportedIssuer,
    Revoked,
    RevocationStatusUnknown,
}

impl CheckResult {
    pub fn name(self) -> &'static str {
        match self {
            CheckResult::Valid => "VALID",
            CheckResult::NotYetValid => "NOT_YET_VALID",
            CheckResult::Expired => "EXPIRED",
            CheckResult::UnsupportedIssuer => "UNSUPPORTED_ISSUER",
            CheckResult::Revoked => "REVOKED",
            CheckResult::RevocationStatusUnknown => "REVOCATION_STATUS_UNKNOWN",
        }
    }
}

/// The HTTP requests a revocation check makes. CRL and OCSP hosts are plain HTTP as a rule.
pub trait RevocationFetcher: Send + Sync {
    fn get(&self, url: &str) -> Result<Vec<u8>, String>;
    fn post(&self, url: &str, content_type: &str, body: &[u8]) -> Result<Vec<u8>, String>;
}

/// The clock skew the JDK revocation checker allows.
const MAX_CLOCK_SKEW: Duration = Duration::from_secs(15 * 60);
/// `CRLCache.DEFAULT_CACHING_DURATION`.
const CRL_CACHE_DURATION: Duration = Duration::from_secs(24 * 60 * 60);

static CRL_CACHE: Mutex<Option<HashMap<String, (Instant, Vec<u8>)>>> = Mutex::new(None);

/// Forgets every downloaded CRL.
pub fn clear_crl_cache() {
    if let Ok(mut cache) = CRL_CACHE.lock() {
        *cache = None;
    }
}

fn cached_crl(url: &str, fetcher: &dyn RevocationFetcher) -> Option<Vec<u8>> {
    if let Ok(cache) = CRL_CACHE.lock() {
        if let Some((at, bytes)) = cache.as_ref().and_then(|c| c.get(url)) {
            if at.elapsed() < CRL_CACHE_DURATION {
                return Some(bytes.clone());
            }
        }
    }
    let bytes = fetcher.get(url).ok()?;
    let der_bytes = if bytes.starts_with(b"-----BEGIN") {
        let text = String::from_utf8_lossy(&bytes);
        let body: String = text.lines().filter(|l| !l.starts_with("-----")).collect();
        x509::base64_decode(&body)?
    } else {
        bytes
    };
    if let Ok(mut cache) = CRL_CACHE.lock() {
        cache.get_or_insert_with(HashMap::new).insert(url.to_string(), (Instant::now(), der_bytes.clone()));
    }
    Some(der_bytes)
}

/// Checks an SMP signing certificate against the trust store at `now`.
pub fn check_certificate(cert: &Certificate, trust_store: &[Vec<u8>], now: SystemTime, fetcher: &dyn RevocationFetcher) -> CheckResult {
    if now < cert.not_before {
        return CheckResult::NotYetValid;
    }
    if now > cert.not_after {
        return CheckResult::Expired;
    }
    let anchors: Vec<Certificate> = trust_store.iter().filter_map(|d| Certificate::parse(d)).collect();
    if !anchors.iter().any(|a| x509::same_name(a.subject, cert.issuer)) {
        return CheckResult::UnsupportedIssuer;
    }
    match revocation(cert, &anchors, now, fetcher) {
        Revocation::NotRevoked => CheckResult::Valid,
        Revocation::Revoked => CheckResult::Revoked,
        Revocation::Unknown => CheckResult::RevocationStatusUnknown,
    }
}

enum Revocation {
    NotRevoked,
    Revoked,
    Unknown,
}

/// `AbstractRevocationCheckBuilder.build`: a PKIX path to a trust anchor, with the end entity's
/// revocation checked. Any failure but a revocation is an undetermined status.
fn revocation(cert: &Certificate, anchors: &[Certificate], now: SystemTime, fetcher: &dyn RevocationFetcher) -> Revocation {
    // The path: the trust store holds the issuing CAs themselves, so the path is the certificate
    // and the anchor that signed it.
    let Some(issuer) = anchors.iter().find(|a| x509::same_name(a.subject, cert.issuer) && cert.is_signed_by(a)) else {
        return Revocation::Unknown;
    };
    if cert.has_unhandled_critical_extension() || weak_key(cert) {
        return Revocation::Unknown;
    }
    match crl_status(cert, issuer, now, fetcher) {
        Some(true) => return Revocation::Revoked,
        Some(false) => return Revocation::NotRevoked,
        None => {}
    }
    match ocsp_status(cert, issuer, now, fetcher) {
        Some(OcspStatus::Good) => Revocation::NotRevoked,
        Some(OcspStatus::Revoked) => Revocation::Revoked,
        _ => Revocation::Unknown,
    }
}

/// `jdk.certpath.disabledAlgorithms`: RSA and DSA keys under 1024 bits, EC keys under 224.
fn weak_key(cert: &Certificate) -> bool {
    let bits = cert.key_size_bits();
    match cert.key_algorithm().as_str() {
        "RSA" | "RSASSA-PSS" | "DSA" => bits < 1024,
        "EC" => bits < 224,
        _ => false,
    }
}

/// `Some(revoked)` from the first usable CRL of the distribution points; `None` without one.
fn crl_status(cert: &Certificate, issuer: &Certificate, now: SystemTime, fetcher: &dyn RevocationFetcher) -> Option<bool> {
    let mut usable_found = false;
    let mut revoked = false;
    for url in cert.crl_distribution_points() {
        let lower = url.to_ascii_lowercase();
        if !lower.starts_with("http://") && !lower.starts_with("https://") {
            continue;
        }
        let Some(bytes) = cached_crl(&url, fetcher) else { continue };
        let Some(crl) = Crl::parse(&bytes) else { continue };
        if !x509::same_name(crl.issuer, cert.issuer)
            || crl.has_unhandled_critical_extension
            || !x509::verify_signature(&crl.signature_oid, crl.signature_params, issuer, crl.tbs, crl.signature)
            || crl.this_update > now + MAX_CLOCK_SKEW
            || crl.next_update.is_some_and(|n| n + MAX_CLOCK_SKEW < now)
        {
            continue;
        }
        usable_found = true;
        if crl.revoked.iter().any(|e| same_serial(e.serial, cert.serial) && e.revoked_at <= now) {
            revoked = true;
        }
    }
    usable_found.then_some(revoked)
}

fn same_serial(a: &[u8], b: &[u8]) -> bool {
    let trim = |s: &[u8]| -> Vec<u8> {
        let start = s.iter().position(|&x| x != 0).unwrap_or(s.len());
        s[start..].to_vec()
    };
    trim(a) == trim(b)
}

#[derive(Debug, PartialEq, Eq)]
enum OcspStatus {
    Good,
    Revoked,
    Unknown,
}

const OID_SHA1: &str = "1.3.14.3.2.26";
const OID_OCSP_BASIC: &str = "1.3.6.1.5.5.7.48.1.1";

/// The DER of a CertID with SHA-1, as the JDK sends it.
fn cert_id(cert: &Certificate, issuer: &Certificate) -> Vec<u8> {
    let sha1 = |b: &[u8]| ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, b).as_ref().to_vec();
    let alg = der::write(der::SEQUENCE, &[der::write(der::OID, &der::oid_bytes(OID_SHA1)), der::write(der::NULL, &[])].concat());
    der::write(
        der::SEQUENCE,
        &[
            alg,
            der::write(der::OCTET_STRING, &sha1(issuer.subject)),
            der::write(der::OCTET_STRING, &sha1(issuer.key)),
            der::write(der::INTEGER, cert.serial),
        ]
        .concat(),
    )
}

/// An OCSP request for one certificate, without a nonce (the JDK default).
pub fn ocsp_request(cert: &Certificate, issuer: &Certificate) -> Vec<u8> {
    let request = der::write(der::SEQUENCE, &cert_id(cert, issuer));
    let list = der::write(der::SEQUENCE, &request);
    let tbs = der::write(der::SEQUENCE, &list);
    der::write(der::SEQUENCE, &tbs)
}

fn ocsp_status(cert: &Certificate, issuer: &Certificate, now: SystemTime, fetcher: &dyn RevocationFetcher) -> Option<OcspStatus> {
    let url = cert.ocsp_urls().into_iter().next()?;
    let request = ocsp_request(cert, issuer);
    // OCSP.check: a GET when the whole URL stays within 255 characters, else a POST.
    let get_url = format!("{}/{}", url.trim_end_matches('/'), form_encode(&x509::base64_encode(&request)));
    let response = if get_url.len() <= 255 {
        fetcher.get(&get_url).ok()?
    } else {
        fetcher.post(&url, "application/ocsp-request", &request).ok()?
    };
    parse_ocsp_response(&response, cert, issuer, now)
}

fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn parse_ocsp_response(bytes: &[u8], cert: &Certificate, issuer: &Certificate, now: SystemTime) -> Option<OcspStatus> {
    let (resp, _) = der::read(bytes)?;
    let mut r = resp.children();
    let status = r.expect(der::ENUMERATED)?;
    if status.value != [0] {
        return None;
    }
    let mut rb = r.expect(0xA0)?.children().expect(der::SEQUENCE)?.children();
    if der::oid_string(rb.expect(der::OID)?.value) != OID_OCSP_BASIC {
        return None;
    }
    let basic_bytes = rb.expect(der::OCTET_STRING)?.value;
    let (basic, _) = der::read(basic_bytes)?;
    let mut b = basic.children();
    let tbs = b.expect(der::SEQUENCE)?;
    let alg = b.expect(der::SEQUENCE)?;
    let signature = der::bit_string(b.expect(der::BIT_STRING)?.value)?;
    let mut alg_r = alg.children();
    let sig_oid = der::oid_string(alg_r.expect(der::OID)?.value);
    let sig_params = alg_r.next().filter(|p| p.tag != der::NULL).map(|p| p.raw);
    let mut certs: Vec<Certificate> = Vec::new();
    if let Some(list) = b.optional(0xA0) {
        if let Some(seq) = list.children().expect(der::SEQUENCE) {
            let mut c = seq.children();
            while let Some(item) = c.next() {
                if let Some(parsed) = Certificate::parse(item.raw) {
                    certs.push(parsed);
                }
            }
        }
    }

    let mut t = tbs.children();
    if t.peek_tag() == Some(0xA0) {
        t.next()?;
    }
    let responder = t.next()?;
    let sha1 = |b: &[u8]| ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, b).as_ref().to_vec();
    let matches_responder = |c: &Certificate| -> bool {
        match responder.tag {
            0xA1 => responder.children().next().is_some_and(|n| x509::same_name(n.raw, c.subject)),
            0xA2 => responder.children().expect(der::OCTET_STRING).is_some_and(|h| h.value == sha1(c.key).as_slice()),
            _ => false,
        }
    };
    // The signer: the issuing CA itself, or a responder it delegated with id-kp-OCSPSigning.
    let signer: &Certificate = if matches_responder(issuer) {
        issuer
    } else {
        certs.iter().find(|c| {
            matches_responder(c)
                && x509::same_name(c.issuer, issuer.subject)
                && c.is_signed_by(issuer)
                && c.has_extended_key_usage(x509::OID_KP_OCSP_SIGNING)
                && c.not_before <= now + MAX_CLOCK_SKEW
                && c.not_after + MAX_CLOCK_SKEW >= now
        })?
    };
    if !x509::verify_signature(&sig_oid, sig_params, signer, tbs.raw, signature) {
        return None;
    }
    let _produced_at = t.next()?;
    let responses = t.expect(der::SEQUENCE)?;
    let wanted = cert_id(cert, issuer);
    let mut list = responses.children();
    while let Some(single) = list.next() {
        let mut s = single.children();
        let id = s.expect(der::SEQUENCE)?;
        if id.raw != wanted.as_slice() {
            continue;
        }
        let status = s.next()?;
        let this_update = der::time(&s.next()?)?;
        let next_update = s.optional(0xA0).and_then(|n| n.children().next()).and_then(|n| der::time(&n));
        if this_update > now + MAX_CLOCK_SKEW || next_update.unwrap_or(this_update) + MAX_CLOCK_SKEW < now {
            return None;
        }
        return Some(match status.tag {
            0x80 => OcspStatus::Good,
            0xA1 => {
                let revoked_at = status.children().next().and_then(|t| der::time(&t));
                if revoked_at.is_none_or(|r| r <= now) { OcspStatus::Revoked } else { OcspStatus::Good }
            }
            _ => OcspStatus::Unknown,
        });
    }
    None
}
