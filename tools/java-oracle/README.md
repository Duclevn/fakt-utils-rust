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

3. Compare: `tools/java-oracle/compare.py target/release/fakt-utils java-json files.txt`.

Last run (2026-12-21, phive-rules 5.1.3), on 977 whole invoices (EN 16931 test files, Mustang,
XRechnung and ZUGFeRD samples) and 1201 UBL/CII fragments: `validate` and `inspect` gave
byte-identical JSON for all 2178 files. Run `inspect` with `java -Dcmd=inspect ... Batch` and
`compare.py ... inspect`.

PDFs (213 Factur-X / ZUGFeRD samples, same day): `validate` byte-identical for 208. The other 5 lack
veraPDF findings that the Rust port does not check yet: VERAPDF-6.2.4.3-2/-4 (DeviceRGB/DeviceGray
without an output intent), 6.2.11.4.1-1 (font not embedded), 6.2.11.4.2-2 (CIDSet), 6.8-4
(associated files) and 6.6.2.1-1 (catalog metadata).

## Save

`SaveBatch.java` copies each PDF to `<dir>/work`, extracts its XML, saves it back with the Java
CLI's `save` and validates the result; `save_compare.py <binary> <dir> files.txt` does the same with
`fakt-utils` in `<dir>/rwork` and compares.

Last run (2026-12-21, 213 PDFs): the `save` JSON is identical for all 213 (139 saved, 74 refused
with the same message). Validating the saved PDFs gives the same findings; in 21 of them a veraPDF
6.8-4 location names a different object position, because the two writers number objects differently.
