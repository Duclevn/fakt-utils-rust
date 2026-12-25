//! The Peppol SMP client of peppol-smp-client 13.4.1: SML lookup over DNS (NAPTR), the SMP's
//! service group and signed service metadata, the XML signature and the signing certificate's
//! trust and revocation checks.

pub mod client;
pub mod der;
pub mod dsig;
pub mod naptr;
pub mod pkix;
mod rsa;
pub mod x509;
