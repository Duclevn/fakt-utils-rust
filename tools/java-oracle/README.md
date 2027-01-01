# Comparing with the Java app

`fakt-utils validate` is meant to print exactly what the Java `FacturxCli` prints. These two
tools check that on a corpus of invoices.

1. Build the Java app (`facturx-core` and `facturx-cli` of Fakt-utils-release) and copy its
   runtime dependencies to one folder, for example with
   `./mvnw -pl facturx-cli dependency:copy-dependencies -DoutputDirectory=../javadeps`.
   `ph-jaxb-adapter` must be on the class path too (the release shades it into its jar).
2. Compile `Batch.java` against that class path and run it on the corpus; it writes one JSON
   file per invoice:

   ```sh
   javac -cp "classes:javadeps/*" -d batch Batch.java
   xargs -a files.txt -d '\n' java -cp "batch:classes:javadeps/*" com.facturxutils.cli.Batch java-json
   ```

3. Compare: `tools/java-oracle/compare.py target/release/fakt-utils-cli java-json files.txt`.

Last run (2026-12-21, phive-rules 5.1.3), on 977 whole invoices (EN 16931 test files, Mustang,
XRechnung and ZUGFeRD samples) and 1201 UBL/CII fragments: `validate` and `inspect` gave
byte-identical JSON for all 2178 files. Run `inspect` with `java -Dcmd=inspect ... Batch` and
`compare.py ... inspect`.

PDFs (213 Factur-X / ZUGFeRD samples, same day): `validate` byte-identical for all 213, and for the
139 PDFs the Java app saved.

## Save

`SaveBatch.java` copies each PDF to `<dir>/work`, extracts its XML, saves it back with the Java
CLI's `save` and validates the result; `save_compare.py <binary> <dir> files.txt` does the same with
`fakt-utils` in `<dir>/rwork` and compares.

Last run (2026-12-21, 213 PDFs): the `save` JSON is identical for all 213 (139 saved, 74 refused
with the same message). Validating the saved PDFs gives the same findings; in 21 of them a veraPDF
6.8-4 location names a different object position, because the two writers number objects differently.

## Visualize to PDF

`Oracle.java` (commands `vispdf` and `visast`) and `cargo run --release -p fakt-core --example oracle`
write one PDF, or one dump of the phlox template's tree, per invoice. A fourth column of the list names the language of
the pages (`en`, `fr`, `de`, `es`, `nl`); without it they are English. `cmppdf.py LIST JAVADIR RUSTDIR`
compares the words of each page (text and position, 0.02 pt tolerance, with `pdftotext -bbox`);
`pixcmp.py JAVADIR RUSTDIR DPI` renders both with `pdftoppm` and compares the pixels.

Last run (2026-12-21): 2178 files (1881 PDFs, 297 refusals with the same message) and the 725 newer
2026 samples (720 PDFs): words and page images identical for every PDF (72 dpi; a 150 dpi sample too).

Run of 2026-12-30 with Java 2.5.3, in five languages: see [RULE-PARITY.md](../../RULE-PARITY.md#java-253-on-30-december-2026).
`pdftotext` and `pdftoppm` have to be those of Poppler. The `pdftotext` of Git for Windows is another program and has no `-bbox`.

## Factur-X and ZUGFeRD XRECHNUNG PDFs

Oracle commands `tofx` (`convertToFacturx`), `toxr` (`convertToZugferdXRechnung`) and `anonfx`
(`anonymizeToFacturx`) write the PDF or the error. `cmpfx.py DIR` compares `DIR/java` with
`DIR/rust`: the attached XML byte for byte, the XMP and document information (dates, ids and the
producer name masked), and the words of each page.

Rust's anonymizer has replaced more than Java's since 2026-12-24, so the attached XML of `anonfx` differs.

Last run (2026-12-21) on 2903 files each: all identical (tofx 690 PDFs, anonfx 742, toxr 205; the
rest refused with the same message). Known differences: the PDFs name `fakt-utils <version>` as
producer and creator where Java names Mustang, and in a UBL schema rejection the offending element
is written in the source's own form (Java writes JAXB's DOM copy of it).

## PDF repair before saving again

`SanitizeOracle.java` (compile it in package `com.facturxutils.core`) and
`cargo run --release -p fakt-core --example sanitize` read `IN<TAB>OUT` lines and run
`sanitizePdfForReembedding`. `cmpsan.py JAVADIR RUSTDIR` compares the fonts (with their
descriptors and the embedded font file), /AF, /AcroForm and the embedded file names.
`FAKT_REPAIR_INPUTS=<dir> cargo test -p fakt-core --test pdf_repair` writes the test documents.

Last run (2026-12-21, Linux with Liberation fonts): the 213 sample PDFs and the 5 test documents
are identical, the 5 replaced fonts included.

## veraPDF rules (PDF/A-3)

`cargo run --release -p fakt-core --example vera_corpus -- BASE.pdf OUTDIR` writes about 75 PDFs that
each break some veraPDF rules (annotations, forms, signatures, actions, graphic states, images,
COS limits, file specifications). Validate them with `Batch.java` and compare with
`cmpvera.py <fakt-utils> <java-json-dir> <list>`. veraPDF reports several failed rules of one object
in an order that depends on the Java VM (a hash set of rules), so the same file can list them in a
different order in two Java runs; `cmpvera.py` compares such runs as sets. `Links.java` prints the
links of veraPDF model types (the walk order) and `RuleOrder2.java` the rules per object type.

## SMP client fixtures (Peppol lookup)

`SmpFixtures.java` writes a test PKI, a CRL, OCSP answers and signed SMP answers into
`port-java-to-rust/helger-peppol/tests/fixtures/smp/`, and records in `expected.txt` whether the
JDK's XMLDSig provider (secure validation) accepts each signature. `SmpCertCheck.java` prints the
JDK's view of the certificates and `CertificateHelper.checkCertificate` at three dates into
`cert-checks.txt`; it needs the CRL and OCSP answers served on `http://127.0.0.1:18765/`:

```
javac -cp "javadeps/*" SmpFixtures.java SmpCertCheck.java
java -cp ".:javadeps/*" SmpFixtures $F
python3 crlserver.py $F &      # serves ca.crl, /ocsp-good/..., /ocsp-revoked/...
java -cp ".:javadeps/*" SmpCertCheck $F > $F/cert-checks.txt
```

`SmpCases.java` goes further: about 120 certificates with the CRLs, OCSP answers and stapled answers that tell the
JDK's revocation check from one that is nearly like it, signatures of all RSA kinds with misleading ids, comments and
certificates, and tables of dates and NAPTR rules. It serves its files itself, on the same port, and writes them with
Java's answers (`expected.tsv`) for `tests/smp_cases.rs`. A run takes the time of day as its reference, because the
JDK holds OCSP answers against the clock:

```
java -cp "fakt-utils-cli-2.5.5.jar;bcpkix.jar;bcprov.jar;bcutil.jar" SmpCases.java \
  port-java-to-rust/helger-peppol/tests/fixtures/smp-cases
```
