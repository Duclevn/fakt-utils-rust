//! X.509 certificates and CRLs: what `java.security.cert.X509Certificate` and `X509CRL` give the
//! SMP client, with names in the RFC 2253 form of `X500Principal.getName ()`.

use std::time::SystemTime;

use super::der::{self, Tlv};

/// Signature algorithm OIDs and their Java names.
const SIGNATURE_ALGORITHMS: &[(&str, &str)] = &[
    ("1.2.840.113549.1.1.2", "MD2withRSA"),
    ("1.2.840.113549.1.1.4", "MD5withRSA"),
    ("1.2.840.113549.1.1.5", "SHA1withRSA"),
    ("1.2.840.113549.1.1.14", "SHA224withRSA"),
    ("1.2.840.113549.1.1.11", "SHA256withRSA"),
    ("1.2.840.113549.1.1.12", "SHA384withRSA"),
    ("1.2.840.113549.1.1.13", "SHA512withRSA"),
    ("1.2.840.113549.1.1.15", "SHA512/224withRSA"),
    ("1.2.840.113549.1.1.16", "SHA512/256withRSA"),
    ("1.2.840.113549.1.1.10", "RSASSA-PSS"),
    ("1.2.840.10045.4.1", "SHA1withECDSA"),
    ("1.2.840.10045.4.3.1", "SHA224withECDSA"),
    ("1.2.840.10045.4.3.2", "SHA256withECDSA"),
    ("1.2.840.10045.4.3.3", "SHA384withECDSA"),
    ("1.2.840.10045.4.3.4", "SHA512withECDSA"),
    ("1.2.840.10040.4.3", "SHA1withDSA"),
    ("2.16.840.1.101.3.4.3.1", "SHA224withDSA"),
    ("2.16.840.1.101.3.4.3.2", "SHA256withDSA"),
    ("1.3.101.112", "Ed25519"),
    ("1.3.101.113", "Ed448"),
];

/// Public key algorithm OIDs and `PublicKey.getAlgorithm ()`.
const KEY_ALGORITHMS: &[(&str, &str)] = &[
    ("1.2.840.113549.1.1.1", "RSA"),
    ("1.2.840.113549.1.1.10", "RSASSA-PSS"),
    ("1.2.840.10045.2.1", "EC"),
    ("1.2.840.10040.4.1", "DSA"),
    ("1.3.101.112", "EdDSA"),
    ("1.3.101.113", "EdDSA"),
    ("1.3.101.110", "XDH"),
    ("1.3.101.111", "XDH"),
];

/// Named curves and the bit length of their order.
const CURVES: &[(&str, u32)] = &[
    ("1.2.840.10045.3.1.7", 256),
    ("1.3.132.0.34", 384),
    ("1.3.132.0.35", 521),
    ("1.3.132.0.10", 256),
    ("1.3.36.3.3.2.8.1.1.7", 256),
    ("1.3.36.3.3.2.8.1.1.11", 384),
    ("1.3.36.3.3.2.8.1.1.13", 512),
];

/// RFC 2253 keywords that `X500Principal.getName ()` writes; every other type is written as its OID.
const RFC2253_KEYWORDS: &[(&str, &str)] = &[
    ("2.5.4.3", "CN"),
    ("2.5.4.6", "C"),
    ("2.5.4.7", "L"),
    ("2.5.4.8", "ST"),
    ("2.5.4.10", "O"),
    ("2.5.4.11", "OU"),
    ("2.5.4.9", "STREET"),
    ("0.9.2342.19200300.100.1.25", "DC"),
    ("0.9.2342.19200300.100.1.1", "UID"),
];

pub const OID_KEY_USAGE: &str = "2.5.29.15";
pub const OID_BASIC_CONSTRAINTS: &str = "2.5.29.19";
pub const OID_SUBJECT_KEY_ID: &str = "2.5.29.14";
pub const OID_AUTHORITY_KEY_ID: &str = "2.5.29.35";
pub const OID_ISSUING_DISTRIBUTION_POINT: &str = "2.5.29.28";
pub const OID_CRL_DISTRIBUTION_POINTS: &str = "2.5.29.31";
pub const OID_AUTHORITY_INFO_ACCESS: &str = "1.3.6.1.5.5.7.1.1";
pub const OID_OCSP: &str = "1.3.6.1.5.5.7.48.1";
pub const OID_EXT_KEY_USAGE: &str = "2.5.29.37";
pub const OID_KP_OCSP_SIGNING: &str = "1.3.6.1.5.5.7.3.9";

/// Extensions the PKIX validator of the JDK processes on an end-entity certificate.
const HANDLED_CRITICAL: &[&str] = &[
    "2.5.29.15", // key usage
    "2.5.29.37", // extended key usage
    "2.5.29.17", // subject alternative name
    "2.5.29.19", // basic constraints
    "2.5.29.32", // certificate policies
    "2.5.29.33", // policy mappings
    "2.5.29.30", // name constraints
    "2.5.29.36", // policy constraints
    "2.5.29.54", // inhibit any policy
];

/// The nine revocation reasons of `ReasonFlags`, bit 0 first.
pub type Reasons = [bool; 9];

/// A `GeneralName`, in the form its `equals` compares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeneralName {
    Directory(String),
    Uri(String),
    Other(u8, Vec<u8>),
}

/// A `DistributionPoint` of a certificate.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DistributionPoint {
    pub full_name: Option<Vec<GeneralName>>,
    /// The canonical RDN of a name relative to the CRL issuer.
    pub relative_name: Option<String>,
    pub reasons: Option<Reasons>,
    pub crl_issuer: Option<Vec<GeneralName>>,
}

/// The issuing distribution point of a CRL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IssuingDistributionPoint {
    pub full_name: Option<Vec<GeneralName>>,
    pub relative_name: Option<String>,
    pub reasons: Option<Reasons>,
    pub only_user_certs: bool,
    pub only_ca_certs: bool,
    pub only_attribute_certs: bool,
    pub indirect: bool,
}

/// A public key as a SubjectPublicKeyInfo gives it.
#[derive(Debug, Clone, Copy)]
pub struct PublicKey<'a> {
    pub params: Option<Tlv<'a>>,
    pub key: &'a [u8],
}

impl<'a> PublicKey<'a> {
    /// The key of a DER SubjectPublicKeyInfo.
    pub fn parse(spki: &'a [u8]) -> Option<PublicKey<'a>> {
        let mut s = der::read(spki)?.0.children();
        let mut algorithm = s.expect(der::SEQUENCE)?.children();
        algorithm.expect(der::OID)?;
        Some(PublicKey { params: algorithm.next(), key: der::bit_string(s.expect(der::BIT_STRING)?.value)? })
    }
}

/// One extension.
#[derive(Debug, Clone)]
pub struct Extension<'a> {
    pub oid: String,
    pub critical: bool,
    pub value: &'a [u8],
}

/// A parsed certificate that borrows its DER bytes.
#[derive(Debug, Clone)]
pub struct Certificate<'a> {
    pub der: &'a [u8],
    pub tbs: &'a [u8],
    pub serial: &'a [u8],
    pub signature_oid: String,
    pub signature_params: Option<&'a [u8]>,
    pub signature: &'a [u8],
    pub issuer: &'a [u8],
    pub subject: &'a [u8],
    pub not_before: SystemTime,
    pub not_after: SystemTime,
    /// The whole SubjectPublicKeyInfo.
    pub spki: &'a [u8],
    pub key_oid: String,
    pub key_params: Option<Tlv<'a>>,
    /// The subjectPublicKey bits.
    pub key: &'a [u8],
    pub extensions: Vec<Extension<'a>>,
}

impl<'a> Certificate<'a> {
    pub fn parse(der_bytes: &'a [u8]) -> Option<Certificate<'a>> {
        let (cert, rest) = der::read(der_bytes)?;
        if cert.tag != der::SEQUENCE || !rest.is_empty() {
            return None;
        }
        let mut outer = cert.children();
        let tbs = outer.expect(der::SEQUENCE)?;
        let sig_alg = outer.expect(der::SEQUENCE)?;
        let signature = der::bit_string(outer.expect(der::BIT_STRING)?.value)?;
        let (signature_oid, signature_params) = algorithm(&sig_alg)?;

        let mut t = tbs.children();
        if t.peek_tag() == Some(0xA0) {
            t.next()?;
        }
        let serial = t.expect(der::INTEGER)?.value;
        let inner_alg = t.expect(der::SEQUENCE)?;
        if algorithm(&inner_alg)?.0 != signature_oid {
            return None;
        }
        let issuer = t.expect(der::SEQUENCE)?.raw;
        let mut validity = t.expect(der::SEQUENCE)?.children();
        let not_before = der::time(&validity.next()?)?;
        let not_after = der::time(&validity.next()?)?;
        let subject = t.expect(der::SEQUENCE)?.raw;
        let spki = t.expect(der::SEQUENCE)?;
        let mut s = spki.children();
        let key_alg = s.expect(der::SEQUENCE)?;
        let mut ka = key_alg.children();
        let key_oid = der::oid_string(ka.expect(der::OID)?.value);
        let key_params = ka.next();
        let key = der::bit_string(s.expect(der::BIT_STRING)?.value)?;
        let mut extensions = Vec::new();
        while let Some(item) = t.next() {
            if item.tag == 0xA3 {
                let seq = item.children().expect(der::SEQUENCE)?;
                let mut list = seq.children();
                while let Some(ext) = list.next() {
                    let mut e = ext.children();
                    let oid = der::oid_string(e.expect(der::OID)?.value);
                    let critical = e.optional(der::BOOLEAN).is_some_and(|b| b.value.first().is_some_and(|&v| v != 0));
                    let value = e.expect(der::OCTET_STRING)?.value;
                    extensions.push(Extension { oid, critical, value });
                }
            }
        }
        Some(Certificate {
            der: cert.raw,
            tbs: tbs.raw,
            serial,
            signature_oid,
            signature_params,
            signature,
            issuer,
            subject,
            not_before,
            not_after,
            spki: spki.raw,
            key_oid,
            key_params,
            key,
            extensions,
        })
    }

    /// `getSubjectX500Principal ().getName ()`.
    pub fn subject_name(&self) -> String {
        rfc2253(self.subject)
    }

    /// `getIssuerX500Principal ().getName ()`.
    pub fn issuer_name(&self) -> String {
        rfc2253(self.issuer)
    }

    /// `getSerialNumber ().toString (10)`.
    pub fn serial_decimal(&self) -> String {
        der::integer_decimal(self.serial)
    }

    /// `getSigAlgName ()`: the Java name, or the OID where Java has none.
    pub fn signature_algorithm_name(&self) -> String {
        SIGNATURE_ALGORITHMS.iter().find(|a| a.0 == self.signature_oid).map_or(self.signature_oid.clone(), |a| a.1.to_string())
    }

    /// `getPublicKey ().getAlgorithm ()`.
    pub fn key_algorithm(&self) -> String {
        KEY_ALGORITHMS.iter().find(|a| a.0 == self.key_oid).map_or(self.key_oid.clone(), |a| a.1.to_string())
    }

    /// The key size: RSA modulus, DSA prime or EC order bit length; 0 otherwise.
    pub fn key_size_bits(&self) -> u32 {
        match self.key_algorithm().as_str() {
            "RSA" | "RSASSA-PSS" => {
                let Some((seq, _)) = der::read(self.key) else { return 0 };
                seq.children().expect(der::INTEGER).map_or(0, |n| der::integer_bit_length(n.value))
            }
            "EC" => {
                let Some(params) = self.key_params.filter(|p| p.tag == der::OID) else { return 0 };
                let curve = der::oid_string(params.value);
                CURVES.iter().find(|c| c.0 == curve).map_or(0, |c| c.1)
            }
            "DSA" => self
                .key_params
                .filter(|p| p.tag == der::SEQUENCE)
                .and_then(|p| p.children().expect(der::INTEGER))
                .map_or(0, |p| der::integer_bit_length(p.value)),
            _ => 0,
        }
    }

    pub fn extension(&self, oid: &str) -> Option<&Extension<'a>> {
        self.extensions.iter().find(|e| e.oid == oid)
    }

    /// Whether a critical extension is one the PKIX validator does not process.
    pub fn has_unhandled_critical_extension(&self) -> bool {
        self.extensions.iter().any(|e| e.critical && !HANDLED_CRITICAL.contains(&e.oid.as_str()))
    }

    /// `CRLDistributionPointsExtension`: the distribution points; `None` where there is no such extension or it does
    /// not decode.
    pub fn distribution_points(&self) -> Option<Vec<DistributionPoint>> {
        let (seq, _) = der::read(self.extension(OID_CRL_DISTRIBUTION_POINTS)?.value)?;
        let mut out = Vec::new();
        let mut points = seq.children();
        while let Some(point) = points.next() {
            let mut p = DistributionPoint::default();
            let mut fields = point.children();
            while let Some(field) = fields.next() {
                match field.context()? {
                    0 => (p.full_name, p.relative_name) = distribution_point_name(&field)?,
                    1 => p.reasons = Some(reasons(field.value)),
                    2 => p.crl_issuer = Some(general_names(&field)),
                    _ => return None,
                }
            }
            out.push(p);
        }
        Some(out)
    }

    pub fn public_key(&self) -> PublicKey<'a> {
        PublicKey { params: self.key_params, key: self.key }
    }

    /// The key usage bit; `None` where the certificate has no key usage.
    pub fn key_usage(&self, bit: usize) -> Option<bool> {
        let (bits, _) = der::read(self.extension(OID_KEY_USAGE)?.value)?;
        Some(bit_flag(bits.value, bit))
    }

    /// `getBasicConstraints () != -1`.
    pub fn is_ca(&self) -> bool {
        self.extension(OID_BASIC_CONSTRAINTS)
            .and_then(|e| der::read(e.value))
            .and_then(|(seq, _)| seq.children().optional(der::BOOLEAN))
            .is_some_and(|b| b.value.first().is_some_and(|&v| v != 0))
    }

    pub fn subject_key_id(&self) -> Option<&'a [u8]> {
        der::read(self.extension(OID_SUBJECT_KEY_ID)?.value).map(|(id, _)| id.value)
    }

    pub fn authority_key_id(&self) -> Option<&'a [u8]> {
        key_id(self.extension(OID_AUTHORITY_KEY_ID)?.value)
    }

    /// The OCSP responder URIs of the authority information access.
    pub fn ocsp_urls(&self) -> Vec<String> {
        let mut out = Vec::new();
        let Some(ext) = self.extension(OID_AUTHORITY_INFO_ACCESS) else { return out };
        let Some((seq, _)) = der::read(ext.value) else { return out };
        let mut items = seq.children();
        while let Some(item) = items.next() {
            let mut f = item.children();
            let Some(method) = f.expect(der::OID) else { continue };
            if der::oid_string(method.value) == OID_OCSP {
                if let Some(loc) = f.next().filter(|l| l.tag == 0x86) {
                    out.push(String::from_utf8_lossy(loc.value).into_owned());
                }
            }
        }
        out
    }

    /// Whether the extended key usage lists this purpose.
    pub fn has_extended_key_usage(&self, oid: &str) -> bool {
        let Some(ext) = self.extension(OID_EXT_KEY_USAGE) else { return false };
        let Some((seq, _)) = der::read(ext.value) else { return false };
        let mut items = seq.children();
        while let Some(item) = items.next() {
            if item.tag == der::OID && der::oid_string(item.value) == oid {
                return true;
            }
        }
        false
    }

    /// Whether this certificate's signature verifies with the issuer's key.
    pub fn is_signed_by(&self, issuer: &PublicKey) -> bool {
        verify_signature(&self.signature_oid, self.signature_params, issuer, self.tbs, self.signature)
    }
}

fn algorithm<'a>(tlv: &Tlv<'a>) -> Option<(String, Option<&'a [u8]>)> {
    let mut r = tlv.children();
    let oid = der::oid_string(r.expect(der::OID)?.value);
    let params = r.next().filter(|p| p.tag != der::NULL).map(|p| p.raw);
    Some((oid, params))
}

/// Verifies a signature made with an X.509 signature algorithm.
pub fn verify_signature(signature_oid: &str, params: Option<&[u8]>, signer: &PublicKey, message: &[u8], signature: &[u8]) -> bool {
    use super::rsa::{self, Hash};
    use ring::signature as s;
    let small_rsa = der::read(signer.key).and_then(|(seq, _)| seq.children().optional(der::INTEGER)).is_some_and(|n| der::integer_bit_length(n.value) < 2048);
    match signature_oid {
        "1.2.840.113549.1.1.14" => return rsa::verify_pkcs1(signer.key, Hash::Sha224, message, signature),
        "1.2.840.113549.1.1.12" if small_rsa => return rsa::verify_pkcs1(signer.key, Hash::Sha384, message, signature),
        _ => {}
    }
    let alg: &dyn s::VerificationAlgorithm = match signature_oid {
        "1.2.840.113549.1.1.5" => &s::RSA_PKCS1_1024_8192_SHA1_FOR_LEGACY_USE_ONLY,
        "1.2.840.113549.1.1.11" => &s::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
        "1.2.840.113549.1.1.12" => &s::RSA_PKCS1_2048_8192_SHA384,
        "1.2.840.113549.1.1.13" => &s::RSA_PKCS1_1024_8192_SHA512_FOR_LEGACY_USE_ONLY,
        "1.2.840.113549.1.1.10" => match pss_hash(params) {
            Some("2.16.840.1.101.3.4.2.1") => &s::RSA_PSS_2048_8192_SHA256,
            Some("2.16.840.1.101.3.4.2.2") => &s::RSA_PSS_2048_8192_SHA384,
            Some("2.16.840.1.101.3.4.2.3") => &s::RSA_PSS_2048_8192_SHA512,
            _ => return false,
        },
        "1.2.840.10045.4.3.2" | "1.2.840.10045.4.3.3" => {
            let curve = signer.params.filter(|p| p.tag == der::OID).map(|p| der::oid_string(p.value));
            match (curve.as_deref(), signature_oid) {
                (Some("1.2.840.10045.3.1.7"), "1.2.840.10045.4.3.2") => &s::ECDSA_P256_SHA256_ASN1,
                (Some("1.2.840.10045.3.1.7"), _) => &s::ECDSA_P256_SHA384_ASN1,
                (Some("1.3.132.0.34"), "1.2.840.10045.4.3.2") => &s::ECDSA_P384_SHA256_ASN1,
                (Some("1.3.132.0.34"), _) => &s::ECDSA_P384_SHA384_ASN1,
                _ => return false,
            }
        }
        "1.3.101.112" => &s::ED25519,
        _ => return false,
    };
    s::UnparsedPublicKey::new(alg, signer.key).verify(message, signature).is_ok()
}

/// The hash OID of RSASSA-PSS parameters, where the MGF1 hash and the salt length match it.
fn pss_hash(params: Option<&[u8]>) -> Option<&'static str> {
    let (seq, _) = der::read(params?)?;
    let mut hash = "1.3.14.3.2.26".to_string();
    let mut salt = 20u64;
    let mut mgf_hash = "1.3.14.3.2.26".to_string();
    let mut fields = seq.children();
    while let Some(f) = fields.next() {
        let inner = f.children().next()?;
        match f.context()? {
            0 => hash = der::oid_string(inner.children().expect(der::OID)?.value),
            1 => {
                let mut m = inner.children();
                m.expect(der::OID)?;
                mgf_hash = der::oid_string(m.expect(der::SEQUENCE)?.children().expect(der::OID)?.value);
            }
            2 => salt = inner.value.iter().fold(0u64, |a, &b| (a << 8) | b as u64),
            _ => {}
        }
    }
    let (name, len) = match hash.as_str() {
        "2.16.840.1.101.3.4.2.1" => ("2.16.840.1.101.3.4.2.1", 32),
        "2.16.840.1.101.3.4.2.2" => ("2.16.840.1.101.3.4.2.2", 48),
        "2.16.840.1.101.3.4.2.3" => ("2.16.840.1.101.3.4.2.3", 64),
        _ => return None,
    };
    (mgf_hash == hash && salt == len).then_some(name)
}

/// `X500Principal.getName ()` (RFC 2253) of a DER Name.
pub fn rfc2253(name: &[u8]) -> String {
    let Some((seq, _)) = der::read(name) else { return String::new() };
    let mut rdns = Vec::new();
    let mut r = seq.children();
    while let Some(rdn) = r.next() {
        let mut avas = Vec::new();
        let mut a = rdn.children();
        while let Some(ava) = a.next() {
            let mut f = ava.children();
            let (Some(oid), Some(value)) = (f.expect(der::OID), f.next()) else { continue };
            avas.push(ava_rfc2253(&der::oid_string(oid.value), &value));
        }
        rdns.push(avas.join("+"));
    }
    rdns.reverse();
    rdns.join(",")
}

fn ava_rfc2253(oid: &str, value: &Tlv) -> String {
    let keyword = RFC2253_KEYWORDS.iter().find(|k| k.0 == oid).map(|k| k.1);
    let Some(keyword) = keyword else {
        return format!("{oid}=#{}", hex(value.raw));
    };
    let Some(text) = der_string(value) else {
        return format!("{keyword}=#{}", hex(value.raw));
    };
    const ESCAPEES: &str = ",=+<>#;\"\\";
    let mut escaped = String::new();
    for c in text.chars() {
        if ESCAPEES.contains(c) {
            escaped.push('\\');
            escaped.push(c);
        } else if c == '\0' {
            escaped.push_str("\\00");
        } else {
            escaped.push(c);
        }
    }
    let chars: Vec<char> = escaped.chars().collect();
    let lead = chars.iter().position(|&c| c != ' ' && c != '\r').unwrap_or(chars.len());
    let trail = chars.iter().rposition(|&c| c != ' ' && c != '\r');
    let mut out = format!("{keyword}=");
    for (i, &c) in chars.iter().enumerate() {
        if i < lead || trail.is_none_or(|t| i > t) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// The text of a directory string, for the string types `DerValue.isDerString` accepts.
fn der_string(value: &Tlv) -> Option<String> {
    match value.tag {
        0x13 | 0x16 | 0x1B => Some(value.value.iter().map(|&b| b as char).collect()),
        0x14 => Some(value.value.iter().map(|&b| b as char).collect()),
        0x0C => String::from_utf8(value.value.to_vec()).ok(),
        0x1E => {
            let units: Vec<u16> = value.value.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
            String::from_utf16(&units).ok()
        }
        _ => None,
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The canonical form `X500Principal.equals` compares: RFC 2253, lower case, with runs of spaces
/// in values collapsed.
pub fn canonical_name(name: &[u8]) -> String {
    let text = rfc2253(name).to_lowercase();
    let mut out = String::new();
    let mut last_space = false;
    for c in text.chars() {
        if c == ' ' {
            if !last_space {
                out.push(c);
            }
            last_space = true;
        } else {
            out.push(c);
            last_space = false;
        }
    }
    out
}

pub fn same_name(a: &[u8], b: &[u8]) -> bool {
    a == b || canonical_name(a) == canonical_name(b)
}

/// The bit of a BIT STRING's content.
fn bit_flag(value: &[u8], bit: usize) -> bool {
    value.get(1 + bit / 8).is_some_and(|b| b & (0x80 >> (bit % 8)) != 0)
}

fn reasons(value: &[u8]) -> Reasons {
    std::array::from_fn(|i| bit_flag(value, i))
}

/// The key identifier of an AuthorityKeyIdentifier.
fn key_id(extension: &[u8]) -> Option<&[u8]> {
    der::read(extension)?.0.children().optional(0x80).map(|id| id.value)
}

fn general_names<'a>(names: &Tlv<'a>) -> Vec<GeneralName> {
    let mut out = Vec::new();
    let mut list = names.children();
    while let Some(name) = list.next() {
        out.push(match name.tag {
            0xA4 => GeneralName::Directory(canonical_name(name.value)),
            0x86 => GeneralName::Uri(String::from_utf8_lossy(name.value).trim().to_string()),
            tag => GeneralName::Other(tag, name.value.to_vec()),
        });
    }
    out
}

/// A `DistributionPointName`: the full name, or the one relative to the CRL issuer.
#[allow(clippy::type_complexity)]
fn distribution_point_name(field: &Tlv) -> Option<(Option<Vec<GeneralName>>, Option<String>)> {
    let name = field.children().next()?;
    match name.context()? {
        0 => Some((Some(general_names(&name)), None)),
        1 => {
            // The RDN as a name of its own, so that it can be put before the issuer's name.
            let rdn = der::write(der::SEQUENCE, &der::write(0x31, name.value));
            Some((None, Some(canonical_name(&rdn))))
        }
        _ => None,
    }
}

/// `DistributionPointFetcher.getFullNames`: the relative name below the issuer. RFC 2253 writes the last RDN first.
pub fn relative_to(issuer: &[u8], rdn: &str) -> Vec<GeneralName> {
    let name = canonical_name(issuer);
    vec![GeneralName::Directory(if name.is_empty() { rdn.to_string() } else { format!("{rdn},{name}") })]
}

impl GeneralName {
    /// `equals`: `URIName` compares as `java.net.URI`, with scheme and host in any case.
    pub fn same(&self, other: &GeneralName) -> bool {
        match (self, other) {
            (GeneralName::Uri(a), GeneralName::Uri(b)) => uri_key(a) == uri_key(b),
            _ => self == other,
        }
    }
}

fn uri_key(uri: &str) -> String {
    let start = uri.find("://").map_or(0, |i| i + 3);
    let end = uri[start..].find(['/', '?', '#']).map_or(uri.len(), |i| start + i);
    uri[..end].to_ascii_lowercase() + &uri[end..]
}

/// One revoked entry of a CRL.
#[derive(Debug, Clone)]
pub struct RevokedEntry<'a> {
    pub serial: &'a [u8],
    pub revoked_at: SystemTime,
    /// Whether it has a critical extension the JDK does not process.
    pub unhandled_critical: bool,
}

/// A parsed CRL.
#[derive(Debug, Clone)]
pub struct Crl<'a> {
    pub tbs: &'a [u8],
    pub signature_oid: String,
    pub signature_params: Option<&'a [u8]>,
    pub signature: &'a [u8],
    pub issuer: &'a [u8],
    pub this_update: SystemTime,
    pub next_update: Option<SystemTime>,
    pub revoked: Vec<RevokedEntry<'a>>,
    pub has_unhandled_critical_extension: bool,
    pub issuing_point: Option<IssuingDistributionPoint>,
    pub authority_key_id: Option<&'a [u8]>,
}

impl<'a> Crl<'a> {
    pub fn parse(bytes: &'a [u8]) -> Option<Crl<'a>> {
        let (crl, _) = der::read(bytes)?;
        let mut outer = crl.children();
        let tbs = outer.expect(der::SEQUENCE)?;
        let alg = outer.expect(der::SEQUENCE)?;
        let signature = der::bit_string(outer.expect(der::BIT_STRING)?.value)?;
        let (signature_oid, signature_params) = algorithm(&alg)?;
        let mut t = tbs.children();
        t.optional(der::INTEGER);
        t.expect(der::SEQUENCE)?;
        let issuer = t.expect(der::SEQUENCE)?.raw;
        let this_update = der::time(&t.next()?)?;
        let mut next_update = None;
        if matches!(t.peek_tag(), Some(der::UTC_TIME | der::GENERALIZED_TIME)) {
            next_update = der::time(&t.next()?);
        }
        let mut revoked = Vec::new();
        let mut unhandled = false;
        if let Some(list) = t.optional(der::SEQUENCE) {
            let mut entries = list.children();
            while let Some(entry) = entries.next() {
                let mut e = entry.children();
                let serial = e.expect(der::INTEGER)?.value;
                let revoked_at = der::time(&e.next()?)?;
                let unhandled_critical = e.optional(der::SEQUENCE).is_some_and(|x| critical_unknown(&x, &["2.5.29.21", "2.5.29.29"]));
                revoked.push(RevokedEntry { serial, revoked_at, unhandled_critical });
            }
        }
        let mut issuing_point = None;
        let mut authority_key_id = None;
        if let Some(seq) = t.optional(0xA0).and_then(|exts| exts.children().expect(der::SEQUENCE)) {
            // DistributionPointFetcher.verifyCRL processes the issuing distribution point only.
            unhandled = critical_unknown(&seq, &[OID_ISSUING_DISTRIBUTION_POINT]);
            let mut list = seq.children();
            while let Some(ext) = list.next() {
                let mut e = ext.children();
                let oid = der::oid_string(e.expect(der::OID)?.value);
                e.optional(der::BOOLEAN);
                let value = e.expect(der::OCTET_STRING)?.value;
                match oid.as_str() {
                    OID_ISSUING_DISTRIBUTION_POINT => issuing_point = Some(IssuingDistributionPoint::parse(value)?),
                    OID_AUTHORITY_KEY_ID => authority_key_id = key_id(value),
                    _ => {}
                }
            }
        }
        Some(Crl {
            tbs: tbs.raw,
            signature_oid,
            signature_params,
            signature,
            issuer,
            this_update,
            next_update,
            revoked,
            has_unhandled_critical_extension: unhandled,
            issuing_point,
            authority_key_id,
        })
    }
}

impl IssuingDistributionPoint {
    fn parse(value: &[u8]) -> Option<IssuingDistributionPoint> {
        let mut p = IssuingDistributionPoint::default();
        let mut fields = der::read(value)?.0.children();
        while let Some(field) = fields.next() {
            let set = field.value.first().is_some_and(|&v| v != 0);
            match field.context()? {
                0 => (p.full_name, p.relative_name) = distribution_point_name(&field)?,
                1 => p.only_user_certs = set,
                2 => p.only_ca_certs = set,
                3 => p.reasons = Some(reasons(field.value)),
                4 => p.indirect = set,
                5 => p.only_attribute_certs = set,
                _ => return None,
            }
        }
        Some(p)
    }
}

fn critical_unknown(seq: &Tlv, known: &[&str]) -> bool {
    let mut list = seq.children();
    while let Some(ext) = list.next() {
        let mut e = ext.children();
        let Some(oid) = e.expect(der::OID) else { continue };
        let critical = e.optional(der::BOOLEAN).is_some_and(|b| b.value.first().is_some_and(|&v| v != 0));
        if critical && !known.contains(&der::oid_string(oid.value).as_str()) {
            return true;
        }
    }
    false
}

/// Decodes PEM blocks of certificates into DER.
pub fn pem_certificates(pem: &str) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    for line in pem.lines() {
        let line = line.trim();
        if line.starts_with("-----BEGIN CERTIFICATE") {
            current = Some(String::new());
        } else if line.starts_with("-----END CERTIFICATE") {
            if let Some(der) = current.take().and_then(|body| base64_decode(&body)) {
                out.push(der);
            }
        } else if let Some(body) = current.as_mut() {
            body.push_str(line);
        }
    }
    out
}

/// Standard Base64, ignoring whitespace; `None` on any other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    let mut acc = 0u32;
    let mut bits = 0;
    let mut padding = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => {
                padding += 1;
                continue;
            }
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        if padding > 0 {
            return None;
        }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    (padding <= 2).then_some(out)
}

pub fn base64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}
