# Checks that need the internet

The Rust port is built in a sandbox that cannot reach the Peppol network, the Peppol Directory or
GitHub. Everything below was written against the Java app's code and its tests with fake servers,
but never run against the real services. Run these checks on a machine with internet access, and
compare with the Java app (Fakt-utils 2.4.7) on the same machine.

Status column: **todo** = not ported yet, **fakes only** = ported and tested with fake servers,
not yet run live.

| # | Feature | Java source | Rust | Status |
|---|---------|-------------|------|--------|
| 1 | Peppol participant lookup (SML DNS + SMP) | `HelgerPeppolNetworkClient`, `TcpFirstNaptrUrlProvider` | `fakt-core/src/peppol_network.rs`, `helger-peppol/src/smp/{naptr,client}.rs` | fakes only |
| 2 | SMP signature and certificate checks | `SMPClientReadOnly` with `setVerifySignature(true)`, Peppol trust stores 2025 | `helger-peppol/src/smp/{dsig,x509,pkix}.rs` | fakes only |
| 3 | Certificate revocation (CRL, then OCSP) | library default of the SMP client | `helger-peppol/src/smp/pkix.rs` | fakes only |
| 4 | Peppol business card | `PeppolBusinessCardReader` | `fakt-core/src/peppol_network.rs` | fakes only |
| 5 | Peppol Directory search | `HelgerPeppolDirectoryClient`, `PeppolDirectoryService` | `fakt-core/src/peppol_directory.rs` | fakes only |
| 6 | Update check (newest release on GitHub) | desktop `worker/UpdateCheck`, `UpdateNotice` | `fakt-core/src/update_check.rs`, desktop About > Check for updates | fakes only |

This file is updated as each row is ported.

What the fakes already prove: the XML signatures of 17 signed SMP answers (inclusive, exclusive and
1.1 canonicalization, RSA, RSA-PSS and ECDSA, changed content and values) get the same verdict as
the JDK; the certificate checks of 6 test certificates at 3 dates (valid, expired, not yet valid,
revoked by CRL, revoked by OCSP, unknown issuer) match `CertificateHelper.checkCertificate`; the DNS
names of participants match `PeppolNaptrURLProvider`. What only the live network can show: the real
SML answers, the real SMPs' TLS, signatures and certificates, real CRL and OCSP responders, and the
Windows name servers.

In the build sandbox itself, the DNS server answers every SML name with NXDOMAIN and the Directory
host is blocked: there both the Java app and the Rust app report `0208:0105477107` as not
registered in Production and Test, the same answer.

## Running the Rust checks on a machine with internet

`docs/LOCAL-AGENT-PROMPT.md` is a ready prompt for an agent on such a machine: it runs the whole
test suite, these live checks, the Java comparison and a smoke test of the R2.4.7 installers.

```
cargo test -p fakt-core --test peppol_network looks_up_live_participants -- --nocapture   # with FAKT_PEPPOL_LIVE=true
cargo test -p fakt-core --test peppol_directory searches_the_live_directory               # with FAKT_PEPPOL_DIRECTORY_LIVE=true
```

The update check has no live test: run the desktop app and choose About > Check for updates. The
Rust app is Fakt-utils R2.4.7 (the Java app's number with an R in front) and reads its own releases
at `https://github.com/Duclevn/fakt-utils-rust/releases/latest`, whose tags must look like `R2.4.8`.
While that repository has no release, or is private, GitHub names no release and the app says
"GitHub did not name the newest release (HTTP status ...)". In the sandbox github.com is blocked, so
the app says "GitHub could not be reached. Check the internet connection and try again." The offline Peppol parts (endpoints in an invoice,
document type, process, compatibility, document type names) need no network and already match the
Java app on 2178 files.

## Hosts the checks contact

- DNS: the system resolver, queried over TCP first, then UDP: NAPTR records under
  `participant.sml.prod.tech.peppol.org.` (Production) and `participant.sml.test.tech.peppol.org.`
  (Test), the zones of `ESML.PEPPOL_PRODUCTION` and `ESML.PEPPOL_TEST` in peppol-commons 13.4.1.
- The SMP host that the NAPTR record names (HTTPS), and its business card at `<smp>/businesscard/<participant>`.
- The CRL and OCSP hosts named inside the SMP's certificates (plain HTTP).
- `https://directory.peppol.eu/` and `https://test-directory.peppol.eu/`.
- `https://github.com/Duclevn/fakt-utils-rust/releases/latest` (update check, redirect only; the Rust app's own releases, tagged like `R2.4.7`).

## How to compare with the Java app

The oracle in `tools/java-oracle/` runs the Java core on a list of inputs and writes one output
file per input. Build the Java app from `Duclevn/Fakt-utils-release` first (see the notes at the top
of `tools/java-oracle/Oracle.java`). On Linux run Java with
`LC_ALL=C.UTF-8 java -Dsun.jnu.encoding=UTF-8 ...`, or it stops at the first non-ASCII path.

For the network rows, add oracle commands that print the same fields for Java and Rust, one line
per field, and diff them:

1. **Lookup** (rows 1-3), for each participant and both environments: status (registered, not
   registered, lookup failed), billing capability, message, SML DNS zone, SMP URL, the published
   document types in order, and per endpoint: document type, process, transport profile, endpoint
   URL, active flag, certificate subject, issuer and validity. Also the SMP signing certificates
   (subject, issuer, serial, validity, key algorithm and size, signature algorithm) and the endpoint
   metadata status of each document type.
2. **Business card** (row 4): names with language, country code, registration date of each entity.
3. **Directory** (row 5): for a few queries, the status, total count, and per match the participant
   ID, names, country and document types; also the HTTP status handling (429 rate limit, 5xx).
4. **Update check** (row 6): the version read from the redirect of the releases page.

Participants to try (taken from the Java tests; check that they are still registered):

- `0208:0105477107`, `0088:7300010000001`, `0225:152857363`, `0225:366392322`
- one ID that is registered in neither network (search the Directory first: `0208:0000000000` turned out to be
  registered on the Test network on 2026-12-22, in the Java app as in this one)
- one invalid ID, such as `0208:bad:value` (must fail before any network call)

## What to look at besides equal output

- A lookup runs Production and Test independently: a failure in one must not hide the other.
- DNS: a technical failure over TCP is retried over UDP; "participant unknown" is an answer and is
  never retried (see `TcpFirstNaptrUrlProviderTest`).
- At most 3 metadata requests at a time, at most 64 document types, billing document types first
  (see `HelgerPeppolNetworkClientTest`).
- Timeouts: connect 5 s, response 10 s per request; one slow document type must not stop the batch.
- The SMP's XML signature must be verified against the Peppol SMP trust store of the environment;
  a lookup with a bad signature must fail, not show unverified data.
- Business card redirects are followed only to the same host over HTTPS; bodies are size-bounded.
- Directory answers that are not a result list, or that answer another page, are a failed search.
- No cache: every lookup and refresh goes to the network again.
- Memory and time: note how long one lookup takes in Java and in Rust.
