//! The SMP signing certificate check of `TrustStoreBasedX509KeySelector`:
//! `CertificateHelper.checkCertificate` with a `RevocationCheckBuilder` at the library defaults
//! (end entity only, CRL before OCSP, no soft fail); and the revocation check of the SMP's TLS certificates, which
//! `HttpClientFactory.createRevocationSSLContext` turns on with the same defaults for the whole chain.
//!
//! Both rest on the JDK's `RevocationChecker`, `DistributionPointFetcher` and `OCSPResponse`. Not ported is a CRL
//! signed by another key than the certificate's issuer (an indirect CRL): it counts as no CRL, so such a certificate
//! is refused unless OCSP vouches for it.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

use super::der;
use super::x509::{self, Certificate, Crl, DistributionPoint, GeneralName, PublicKey, Reasons};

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
/// `URICertStore.CHECK_INTERVAL`.
const TLS_CRL_CACHE_DURATION: Duration = Duration::from_secs(30);

static CRL_CACHE: Mutex<Option<HashMap<String, (Instant, Vec<u8>)>>> = Mutex::new(None);

/// Forgets every downloaded CRL.
pub fn clear_crl_cache() {
    if let Ok(mut cache) = CRL_CACHE.lock() {
        *cache = None;
    }
}

/// A CRL from the cache or its server. Where the server does not answer, the one read before is used, whose own
/// dates decide whether it is still good.
fn cached_crl(url: &str, keep: Duration, fetcher: &dyn RevocationFetcher) -> Option<Vec<u8>> {
    let before = CRL_CACHE.lock().ok().and_then(|cache| cache.as_ref()?.get(url).cloned());
    if let Some((at, bytes)) = &before {
        if at.elapsed() < keep {
            return Some(bytes.clone());
        }
    }
    let Some(der_bytes) = fetcher.get(url).ok().and_then(crl_der) else { return before.map(|(_, bytes)| bytes) };
    if let Ok(mut cache) = CRL_CACHE.lock() {
        cache.get_or_insert_with(HashMap::new).insert(url.to_string(), (Instant::now(), der_bytes.clone()));
    }
    Some(der_bytes)
}

fn crl_der(bytes: Vec<u8>) -> Option<Vec<u8>> {
    if !bytes.starts_with(b"-----BEGIN") {
        return Some(bytes);
    }
    let text = String::from_utf8_lossy(&bytes);
    let body: String = text.lines().filter(|l| !l.starts_with("-----")).collect();
    x509::base64_decode(&body)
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
    let Some(issuer) = anchors.iter().find(|a| x509::same_name(a.subject, cert.issuer) && cert.is_signed_by(&a.public_key())) else {
        return Revocation::Unknown;
    };
    if cert.has_unhandled_critical_extension() || weak_key(cert) {
        return Revocation::Unknown;
    }
    // RevocationCheckBuilder gives the PKIX validator every CRL the certificate names.
    let crls: Vec<Vec<u8>> = crl_urls(&cert.distribution_points().unwrap_or_default())
        .iter()
        .filter_map(|url| cached_crl(url, CRL_CACHE_DURATION, fetcher))
        .collect();
    let issuer = Issuer { name: issuer.subject, key: issuer.public_key(), signs_crls: true };
    status(cert, &issuer, now, fetcher, &|_| crls.clone(), None)
}

/// `RevocationChecker.check` in the mode `PREFER_CRLS`.
fn status(cert: &Certificate, issuer: &Issuer, now: SystemTime, fetcher: &dyn RevocationFetcher, crls: &CrlSource, stapled: Option<&[u8]>) -> Revocation {
    match crl_status(cert, issuer, now, crls) {
        Some(true) => return Revocation::Revoked,
        Some(false) => return Revocation::NotRevoked,
        None => {}
    }
    let answer = match stapled {
        Some(bytes) => parse_ocsp_response(bytes, cert, issuer, now),
        None => ocsp_status(cert, issuer, now, fetcher),
    };
    match answer {
        Some(OcspStatus::Good) => Revocation::NotRevoked,
        Some(OcspStatus::Revoked) => Revocation::Revoked,
        _ => Revocation::Unknown,
    }
}

/// The CRLs there are for a distribution point.
type CrlSource<'a> = dyn Fn(&DistributionPoint) -> Vec<Vec<u8>> + 'a;

/// Who issued a certificate: a trust anchor or the certificate above it.
#[derive(Clone, Copy)]
struct Issuer<'a> {
    name: &'a [u8],
    key: PublicKey<'a>,
    /// Whether its key usage lets it sign CRLs, as an anchor always may.
    signs_crls: bool,
}

/// A trusted root of the TLS check: its name and SubjectPublicKeyInfo in DER.
#[derive(Debug, Clone)]
pub struct TlsAnchor {
    pub name: Vec<u8>,
    pub spki: Vec<u8>,
}

/// The revocation check of a server's certificate chain, whose signatures, dates and host name the caller has
/// checked: a path to an anchor of which every certificate has a good status. `stapled` is the OCSP answer the
/// server sent for its own certificate; where there is one, no other is asked for.
pub fn check_tls_chain(end_entity: &[u8], intermediates: &[&[u8]], anchors: &[TlsAnchor], stapled: &[u8], now: SystemTime, fetcher: &dyn RevocationFetcher) -> bool {
    let Some(cert) = Certificate::parse(end_entity) else { return false };
    let others: Vec<Certificate> = intermediates.iter().filter_map(|der| Certificate::parse(der)).collect();
    TlsCheck { others: &others, anchors, stapled, now, fetcher }.path(&cert, &mut Vec::new())
}

struct TlsCheck<'c, 'a> {
    others: &'c [Certificate<'a>],
    anchors: &'c [TlsAnchor],
    stapled: &'c [u8],
    now: SystemTime,
    fetcher: &'c dyn RevocationFetcher,
}

impl<'a> TlsCheck<'_, 'a> {
    /// `below` are the certificates on the way here.
    fn path(&self, cert: &Certificate<'a>, below: &mut Vec<&'a [u8]>) -> bool {
        // Each point names its own CRLs here: DistributionPointFetcher reads them, not the caller.
        let crls = |point: &DistributionPoint| -> Vec<Vec<u8>> {
            crl_urls(std::slice::from_ref(point)).iter().filter_map(|url| cached_crl(url, TLS_CRL_CACHE_DURATION, self.fetcher)).collect()
        };
        let stapled = Some(self.stapled).filter(|answer| below.is_empty() && !answer.is_empty());
        let good = |issuer: &Issuer| {
            x509::same_name(issuer.name, cert.issuer)
                && cert.is_signed_by(&issuer.key)
                && matches!(status(cert, issuer, self.now, self.fetcher, &crls, stapled), Revocation::NotRevoked)
        };
        if self.anchors.iter().any(|a| PublicKey::parse(&a.spki).is_some_and(|key| good(&Issuer { name: &a.name, key, signs_crls: true }))) {
            return true;
        }
        // A path is short; the limit keeps a chain made to branch from being searched for ever.
        if below.len() >= 6 {
            return false;
        }
        self.others.iter().any(|above| {
            if below.contains(&above.der) || !x509::same_name(above.subject, cert.issuer) {
                return false;
            }
            below.push(cert.der);
            let anchored = self.path(above, below);
            below.pop();
            anchored && good(&Issuer { name: above.subject, key: above.public_key(), signs_crls: above.key_usage(6) != Some(false) })
        })
    }
}

/// The `http` and `https` CRLs of the distribution points.
fn crl_urls(points: &[DistributionPoint]) -> Vec<String> {
    let names = points.iter().flat_map(|p| p.full_name.iter().flatten());
    let urls = names.filter_map(|name| match name {
        GeneralName::Uri(url) => Some(url.clone()),
        _ => None,
    });
    urls.filter(|url| {
        let lower = url.to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://")
    })
    .collect()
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

/// `RevocationChecker.checkCRLs`: `Some(revoked)` where the approved CRLs cover every reason, `None` otherwise.
fn crl_status(cert: &Certificate, issuer: &Issuer, now: SystemTime, crls: &CrlSource) -> Option<bool> {
    let mut covered: Reasons = [false; 9];
    let mut revoked = false;
    for point in cert.distribution_points()? {
        for bytes in crls(&point) {
            let Some(crl) = Crl::parse(&bytes) else { continue };
            // X509CRLSelector: a CRL that does not say when the next one comes is not matched.
            let in_time = crl.this_update <= now + MAX_CLOCK_SKEW && crl.next_update.is_some_and(|next| now <= next + MAX_CLOCK_SKEW);
            if !in_time || !verify_crl(cert, issuer, &point, &crl, &mut covered) {
                continue;
            }
            if let Some(entry) = crl.revoked.iter().find(|e| same_serial(e.serial, cert.serial)) {
                if entry.unhandled_critical {
                    return None;
                }
                revoked |= entry.revoked_at < now;
            }
        }
        if covered == [true; 9] {
            return Some(revoked);
        }
    }
    None
}

/// `DistributionPointFetcher.verifyCRL`: whether the CRL speaks for this certificate; adds the reasons it covers.
fn verify_crl(cert: &Certificate, issuer: &Issuer, point: &DistributionPoint, crl: &Crl, covered: &mut Reasons) -> bool {
    // A point with a CRL issuer of its own needs an indirect CRL, as does one signed with another key.
    let other_key = matches!((cert.authority_key_id(), crl.authority_key_id), (Some(a), Some(b)) if a != b);
    if point.crl_issuer.is_some() || !x509::same_name(crl.issuer, cert.issuer) || other_key || !issuer.signs_crls {
        return false;
    }
    let mut reasons = point.reasons;
    if let Some(idp) = &crl.issuing_point {
        let names = |full: &Option<Vec<GeneralName>>, relative: &Option<String>| {
            full.clone().or_else(|| relative.as_deref().map(|rdn| x509::relative_to(crl.issuer, rdn)))
        };
        if let Some(of_crl) = names(&idp.full_name, &idp.relative_name) {
            let Some(of_point) = names(&point.full_name, &point.relative_name) else { return false };
            if !of_crl.iter().any(|a| of_point.iter().any(|b| a.same(b))) {
                return false;
            }
        }
        if (idp.only_user_certs && cert.is_ca()) || (idp.only_ca_certs && !cert.is_ca()) || idp.only_attribute_certs {
            return false;
        }
        reasons = match (idp.reasons, reasons) {
            (Some(a), Some(b)) => Some(std::array::from_fn(|i| a[i] && b[i])),
            (a, b) => a.or(b),
        };
    }
    // Java leaves out a CRL without a new reason, but which of two it sees first is up to a hash. Here both count.
    let reasons = reasons.unwrap_or([true; 9]);
    if reasons == [false; 9]
        || !x509::verify_signature(&crl.signature_oid, crl.signature_params, &issuer.key, crl.tbs, crl.signature)
        || crl.has_unhandled_critical_extension
    {
        return false;
    }
    for i in 0..9 {
        covered[i] |= reasons[i];
    }
    true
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

fn sha1(b: &[u8]) -> Vec<u8> {
    ring::digest::digest(&ring::digest::SHA1_FOR_LEGACY_USE_ONLY, b).as_ref().to_vec()
}

/// The DER of a CertID with SHA-1, as the JDK sends it.
fn cert_id(cert: &Certificate, issuer: &Issuer) -> Vec<u8> {
    let alg = der::write(der::SEQUENCE, &[der::write(der::OID, &der::oid_bytes(OID_SHA1)), der::write(der::NULL, &[])].concat());
    der::write(
        der::SEQUENCE,
        &[
            alg,
            der::write(der::OCTET_STRING, &sha1(issuer.name)),
            der::write(der::OCTET_STRING, &sha1(issuer.key.key)),
            der::write(der::INTEGER, cert.serial),
        ]
        .concat(),
    )
}

/// An OCSP request for one certificate, without a nonce (the JDK default).
fn ocsp_request(cert: &Certificate, issuer: &Issuer) -> Vec<u8> {
    let request = der::write(der::SEQUENCE, &cert_id(cert, issuer));
    let list = der::write(der::SEQUENCE, &request);
    let tbs = der::write(der::SEQUENCE, &list);
    der::write(der::SEQUENCE, &tbs)
}

fn ocsp_status(cert: &Certificate, issuer: &Issuer, now: SystemTime, fetcher: &dyn RevocationFetcher) -> Option<OcspStatus> {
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

/// `CertId.equals`: SHA-1, the hashes and the serial number. The hash's parameters may be NULL or missing.
fn same_cert_id(id: &der::Tlv, wanted: &[u8]) -> bool {
    let parts = |id: &der::Tlv| -> Option<(String, Vec<u8>, Vec<u8>, Vec<u8>)> {
        let mut r = id.children();
        let mut hash = r.expect(der::SEQUENCE)?.children();
        let oid = der::oid_string(hash.expect(der::OID)?.value);
        if hash.next().is_some_and(|p| p.tag != der::NULL) {
            return None;
        }
        let serial = |v: &[u8]| v[v.iter().position(|&b| b != 0).unwrap_or(v.len())..].to_vec();
        Some((oid, r.expect(der::OCTET_STRING)?.value.to_vec(), r.expect(der::OCTET_STRING)?.value.to_vec(), serial(r.expect(der::INTEGER)?.value)))
    };
    parts(id).is_some_and(|a| der::read(wanted).and_then(|(w, _)| parts(&w)) == Some(a))
}

/// `OCSPResponse` and its `verify`.
fn parse_ocsp_response(bytes: &[u8], cert: &Certificate, issuer: &Issuer, now: SystemTime) -> Option<OcspStatus> {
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
        let mut c = list.children().expect(der::SEQUENCE)?.children();
        while let Some(item) = c.next() {
            certs.push(Certificate::parse(item.raw)?);
        }
    }

    let mut t = tbs.children();
    if t.peek_tag() == Some(0xA0) {
        t.next()?;
    }
    let responder = t.next()?;
    let responder_key = match responder.tag {
        0xA1 => None,
        0xA2 => Some(responder.children().expect(der::OCTET_STRING)?.value),
        _ => return None,
    };
    let is_responder = |name: &[u8], key_id: Option<&[u8]>, key: &PublicKey| match responder_key {
        Some(wanted) => key_id == Some(wanted) || wanted == sha1(key.key),
        None => responder.children().next().is_some_and(|n| x509::same_name(n.raw, name)),
    };
    // The first certificate the responder's name or key fits is the signer: the issuing CA itself, or a responder it
    // delegated with id-kp-OCSPSigning, whose own dates allow no clock skew.
    let signer = match certs.iter().find(|c| is_responder(c.subject, c.subject_key_id(), &c.public_key())) {
        Some(c) if x509::same_name(c.subject, issuer.name) && c.key == issuer.key.key => issuer.key,
        Some(c) => {
            let delegated = x509::same_name(c.issuer, issuer.name)
                && c.has_extended_key_usage(x509::OID_KP_OCSP_SIGNING)
                && !weak_key(c)
                && c.not_before <= now
                && c.not_after >= now
                && c.is_signed_by(&issuer.key);
            delegated.then(|| c.public_key())?
        }
        None if is_responder(issuer.name, None, &issuer.key) => issuer.key,
        None => return None,
    };
    if !x509::verify_signature(&sig_oid, sig_params, &signer, tbs.raw, signature) {
        return None;
    }
    let _produced_at = der::time(&t.next()?)?;
    let responses = t.expect(der::SEQUENCE)?;
    let wanted = cert_id(cert, issuer);
    let mut found = None;
    let mut list = responses.children();
    while let Some(single) = list.next() {
        let mut s = single.children();
        let id = s.expect(der::SEQUENCE)?;
        let status = s.next()?;
        let this_update = der::time(&s.next()?)?;
        let next_update = s.optional(0xA0).and_then(|n| n.children().next()).and_then(|n| der::time(&n));
        // Every answer has to be in time, also those for other certificates.
        if this_update > now + MAX_CLOCK_SKEW || next_update.unwrap_or(this_update) + MAX_CLOCK_SKEW < now || no_ocsp_extension(&mut s).is_none() {
            return None;
        }
        if !same_cert_id(&id, &wanted) {
            continue;
        }
        found = Some(match status.tag {
            0x80 => OcspStatus::Good,
            0xA1 => {
                let revoked_at = der::time(&status.children().next()?)?;
                if revoked_at < now { OcspStatus::Revoked } else { OcspStatus::Good }
            }
            _ => OcspStatus::Unknown,
        });
    }
    no_ocsp_extension(&mut t)?;
    found
}

/// `parseExtensions`: `None` where the `[1]` extensions that may come last hold a critical one, all of which are
/// unsupported.
fn no_ocsp_extension(rest: &mut der::Reader) -> Option<()> {
    let Some(extensions) = rest.optional(0xA1) else { return Some(()) };
    let mut list = extensions.children().expect(der::SEQUENCE)?.children();
    while let Some(extension) = list.next() {
        let mut e = extension.children();
        e.expect(der::OID)?;
        if e.optional(der::BOOLEAN).is_some_and(|b| b.value.first().is_some_and(|&v| v != 0)) {
            return None;
        }
    }
    Some(())
}
