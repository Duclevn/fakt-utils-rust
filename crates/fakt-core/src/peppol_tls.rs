//! HTTPS to an SMP with the revocation check of `SMPHttpClientSettings`: `HttpClientFactory.createRevocationSSLContext`
//! gives the JDK's PKIX check of the server's certificates the mode `CRL_BEFORE_OCSP` without soft fail, so a server
//! whose certificates' status cannot be found out is refused like one whose certificate is revoked.
//!
//! The certificates are checked after the handshake and before the request goes out.

use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use helger_peppol::smp::der;
use helger_peppol::smp::pkix::{self, RevocationFetcher, TlsAnchor};
use rustls::client::WebPkiServerVerifier;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{CertificateError, ClientConfig, ClientConnection, DigitallySignedStruct, RootCertStore, SignatureScheme, StreamOwned};
use ureq::Error;
use ureq::unversioned::transport::{Buffers, ConnectionDetails, Connector, Either, LazyBuffers, NextTimeout, Transport, TransportAdapter};

/// Wraps an `https` connection in TLS and checks the revocation status of its certificates.
pub struct RevocationTls {
    config: ClientConfig,
    verifier: Arc<WebPkiServerVerifier>,
    anchors: Vec<TlsAnchor>,
    fetcher: Arc<dyn RevocationFetcher>,
}

impl std::fmt::Debug for RevocationTls {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RevocationTls").finish_non_exhaustive()
    }
}

impl RevocationTls {
    /// TLS that trusts these roots; their revocation lists and OCSP answers come over `fetcher`.
    pub fn new(roots: RootCertStore, fetcher: Arc<dyn RevocationFetcher>) -> Result<RevocationTls, String> {
        // A trust anchor keeps the contents of its name and key without their SEQUENCE.
        let anchors = roots
            .roots
            .iter()
            .map(|root| TlsAnchor { name: der::write(der::SEQUENCE, &root.subject), spki: der::write(der::SEQUENCE, &root.subject_public_key_info) })
            .collect();
        let provider = crate::peppol_directory::crypto_provider();
        let verifier = WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider.clone()).build().map_err(|e| e.to_string())?;
        let config = ClientConfig::builder_with_provider(provider)
            .with_protocol_versions(rustls::ALL_VERSIONS)
            .map_err(|e| e.to_string())?
            .with_webpki_verifier(verifier.clone())
            .with_no_client_auth();
        Ok(RevocationTls { config, verifier, anchors, fetcher })
    }

    /// The roots every other HTTPS client of the app trusts.
    pub fn with_web_roots(fetcher: Arc<dyn RevocationFetcher>) -> Result<RevocationTls, String> {
        RevocationTls::new(RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() }, fetcher)
    }

    fn check(&self, connection: &ClientConnection, stapled: &[u8]) -> Result<(), rustls::Error> {
        let refused = || rustls::Error::InvalidCertificate(CertificateError::UnknownRevocationStatus);
        let (end_entity, above) = connection.peer_certificates().and_then(<[_]>::split_first).ok_or_else(refused)?;
        let above: Vec<&[u8]> = above.iter().map(|c| c.as_ref()).collect();
        let good = pkix::check_tls_chain(end_entity, &above, &self.anchors, stapled, SystemTime::now(), self.fetcher.as_ref());
        good.then_some(()).ok_or_else(refused)
    }
}

impl<In: Transport> Connector<In> for RevocationTls {
    type Out = Either<In, TlsTransport>;

    fn connect(&self, details: &ConnectionDetails, chained: Option<In>) -> Result<Option<Self::Out>, Error> {
        let Some(transport) = chained else { return Ok(None) };
        if !details.needs_tls() || transport.is_tls() {
            return Ok(Some(Either::A(transport)));
        }
        let host = details.uri.host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
        let name = ServerName::try_from(host.to_string()).map_err(|_| Error::Tls("invalid host name"))?;

        let stapled = Arc::new(Stapled { inner: self.verifier.clone(), answer: Mutex::default() });
        let mut config = self.config.clone();
        config.dangerous().set_certificate_verifier(stapled.clone());
        let mut conn = ClientConnection::new(Arc::new(config), name)?;
        let boxed: Box<dyn Transport> = Box::new(transport);
        let mut sock = TransportAdapter::new(boxed, details.current_time.clone());
        sock.set_timeout(details.timeout);
        conn.complete_io(&mut sock)?;
        let answer = stapled.answer.lock().map(|a| a.clone()).unwrap_or_default();
        self.check(&conn, &answer)?;

        let buffers = LazyBuffers::new(details.config.input_buffer_size(), details.config.output_buffer_size());
        Ok(Some(Either::B(TlsTransport { buffers, stream: StreamOwned::new(conn, sock) })))
    }
}

/// The usual certificate check, which also keeps the OCSP answer the server sent along.
#[derive(Debug)]
struct Stapled {
    inner: Arc<WebPkiServerVerifier>,
    answer: Mutex<Vec<u8>>,
}

impl ServerCertVerifier for Stapled {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Ok(mut answer) = self.answer.lock() {
            *answer = ocsp_response.to_vec();
        }
        self.inner.verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(&self, message: &[u8], cert: &CertificateDer<'_>, dss: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// A TLS connection as ureq's own rustls transport drives it.
pub struct TlsTransport {
    buffers: LazyBuffers,
    stream: StreamOwned<ClientConnection, TransportAdapter>,
}

impl std::fmt::Debug for TlsTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TlsTransport").finish_non_exhaustive()
    }
}

impl Transport for TlsTransport {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.stream.sock.set_timeout(timeout);
        self.stream.write_all(&self.buffers.output()[..amount])?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        self.stream.sock.set_timeout(timeout);
        let input = self.buffers.input_append_buf();
        let amount = self.stream.read(input)?;
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        self.stream.sock.get_mut().is_open()
    }

    fn is_tls(&self) -> bool {
        true
    }
}
