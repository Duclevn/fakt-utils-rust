//! RSA signatures ring does not check but the JDK does: SHA-224, and SHA-384 or PSS with keys under 2048 bits.
//! Only public values go through here, so nothing has to run in constant time.

use num_bigint::BigUint;
use sha2::Digest;

use super::der;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hash {
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    pub fn digest(self, data: &[u8]) -> Vec<u8> {
        match self {
            Hash::Sha224 => sha2::Sha224::digest(data).to_vec(),
            Hash::Sha256 => sha2::Sha256::digest(data).to_vec(),
            Hash::Sha384 => sha2::Sha384::digest(data).to_vec(),
            Hash::Sha512 => sha2::Sha512::digest(data).to_vec(),
        }
    }

    fn oid(self) -> &'static str {
        match self {
            Hash::Sha224 => "2.16.840.1.101.3.4.2.4",
            Hash::Sha256 => "2.16.840.1.101.3.4.2.1",
            Hash::Sha384 => "2.16.840.1.101.3.4.2.2",
            Hash::Sha512 => "2.16.840.1.101.3.4.2.3",
        }
    }
}

/// The signature opened with the public key (a DER RSAPublicKey of 1024 to 8192 bits), as long as the modulus, and
/// the bit length of the modulus.
fn open(key: &[u8], signature: &[u8]) -> Option<(Vec<u8>, usize)> {
    let mut parts = der::read(key)?.0.children();
    let n = BigUint::from_bytes_be(parts.expect(der::INTEGER)?.value);
    let e = BigUint::from_bytes_be(parts.expect(der::INTEGER)?.value);
    let bits = n.bits() as usize;
    let len = bits.div_ceil(8);
    let s = BigUint::from_bytes_be(signature);
    if !(1024..=8192).contains(&bits) || !n.bit(0) || !e.bit(0) || !(2..=64).contains(&e.bits()) || signature.len() != len || s >= n {
        return None;
    }
    let opened = s.modpow(&e, &n).to_bytes_be();
    let mut out = vec![0; len - opened.len()];
    out.extend(opened);
    Some((out, bits))
}

/// EMSA-PKCS1-v1_5: the whole block is built and compared.
pub fn verify_pkcs1(key: &[u8], hash: Hash, message: &[u8], signature: &[u8]) -> bool {
    let Some((opened, _)) = open(key, signature) else { return false };
    let algorithm = der::write(der::SEQUENCE, &[der::write(der::OID, &der::oid_bytes(hash.oid())), der::write(der::NULL, &[])].concat());
    let info = der::write(der::SEQUENCE, &[algorithm, der::write(der::OCTET_STRING, &hash.digest(message))].concat());
    let Some(padding) = opened.len().checked_sub(info.len() + 3).filter(|p| *p >= 8) else { return false };
    let mut expected = vec![0, 1];
    expected.resize(2 + padding, 0xFF);
    expected.push(0);
    expected.extend(info);
    opened == expected
}

/// EMSA-PSS with MGF1 of the same hash and a salt as long as the hash.
pub fn verify_pss(key: &[u8], hash: Hash, message: &[u8], signature: &[u8]) -> bool {
    pss(key, hash, message, signature).is_some()
}

fn pss(key: &[u8], hash: Hash, message: &[u8], signature: &[u8]) -> Option<()> {
    let (opened, bits) = open(key, signature)?;
    let em_bits = bits - 1;
    let em_len = em_bits.div_ceil(8);
    let (lead, em) = opened.split_at(opened.len() - em_len);
    let digest = hash.digest(message);
    let h_len = digest.len();
    let db_len = em_len.checked_sub(h_len + 1)?;
    let zero_len = db_len.checked_sub(h_len + 1)?;
    let unused = 8 * em_len - em_bits;
    let (masked, rest) = em.split_at(db_len);
    let (h, trailer) = rest.split_at(h_len);
    if lead.iter().any(|b| *b != 0) || trailer != [0xBC] || (unused > 0 && masked[0] >> (8 - unused) != 0) {
        return None;
    }
    let mut mask = Vec::new();
    let mut counter = 0u32;
    while mask.len() < db_len {
        mask.extend(hash.digest(&[h, &counter.to_be_bytes()].concat()));
        counter += 1;
    }
    let mut db: Vec<u8> = masked.iter().zip(&mask).map(|(a, b)| a ^ b).collect();
    db[0] &= 0xFF >> unused;
    if db[..zero_len].iter().any(|b| *b != 0) || db[zero_len] != 1 {
        return None;
    }
    (hash.digest(&[&[0u8; 8], &digest[..], &db[zero_len + 1..]].concat()) == h).then_some(())
}
