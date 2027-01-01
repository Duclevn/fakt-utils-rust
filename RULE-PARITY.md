# Validation rules compared with the Java CLI v2.4.9

Checked on 24 December 2026. **Rust agrees with the Java CLI on all 292 XML cases** in the verdict, the detected route, the version, and the set of error and warning codes by layer and severity. Java refuses 220 of them and accepts 72. In this set, **there is no case left that Rust accepts and Java refuses**. A separate comparison of 22 SBDH envelopes also agrees in the verdict and in the codes of each step. One intermediate step has a different state when an envelope holds two invoices.

| Comparison with the Java CLI | Cases | Wrongly accepted by Rust | Wrongly refused by Rust | Same verdict, but another code, severity or route |
|---|---:|---:|---:|---:|
| Before the fixes | 159 | 7 | 0 | 4 |
| The first 159 cases again | 159 | 0 | 0 | 0 |
| Further XML cases | 103 | 0 | 0 | 0 |
| Cases about the XML declaration (added after RC1) | 30 | 0 | 0 | 0 |
| SBDH rule sets run directly | 22 | 0 | 0 | 0 |

The XML cases hold 213 different contents by SHA-256. One content may be tried with several profiles, dates or versions. The set was chosen to find differences. The figures do not estimate how often errors occur in practice.

## The reference and the method

- The reference is `facturx-cli/target/fakt-utils-cli-2.4.9.jar` of `C:\AI\Fakt-utils-release`, tag `v2.4.9`, commit `d310e65ba977e7f18c661b307ba96bad9d04410c`. Rust was checked in the working tree of the branch `slint-views`, including changes not yet committed. The first report used commit `11a4fd169a50bc6880a5d9f73fec9b12261939a6`.
- [The Rust tests](crates/fakt-core/tests/rule_parity_java.rs) and [the further variants](tools/rule-parity/extra.rs) make the inputs. [Probe.java](tools/rule-parity/Probe.java) runs on JDK 25 and calls Java's `FacturxService.validateXml` to make [java.tsv](tools/rule-parity/java.tsv). Rust runs `fakt_core::validate_xml`. The expected results come from Java. Both sides get the same XML bytes, profile, reference date and requested version.
- Each case is compared by whether there are blocking errors, the VESID, the version used, the default when it differs from the chosen version, the France CTC routes, and the set of `layer:severity:code`. `RULES-NOT-RUN` counts too. Technical errors also block, but do not stand in for business findings. The order, repetitions of a code, the English texts, the positions and the full INFO list are not compared.
- [desktop.tsv](tools/rule-parity/desktop.tsv) and [differences.tsv](tools/rule-parity/differences.tsv) still record what the Java desktop app says, for auditing. It lacks versions in `en-retired-clean`, `en-retired-endpoint`, `en-retired`, `fx-retired` and `fr-old`, and so answers `RULE-SET-VERSION-UNAVAILABLE`. Only `en-retired-clean` changes its verdict. Rust goes on running the old versions, as the CLI does. These differences come from packaging and are no reason for Rust to refuse.
- [Parsing.java](tools/rule-parity/Parsing.java) records what Java's XML parser accepts and refuses: 556 small documents in [parsing.tsv](tools/rule-parity/parsing.tsv) and 1,024 names of encodings in [encodings.tsv](tools/rule-parity/encodings.tsv). [xml_parity.rs](crates/fakt-core/tests/xml_parity.rs) holds Rust to them. 11 documents differ on purpose and are listed with their reasons in the test. In no case does Rust accept what Java refuses.

## Errors that were fixed

| Group | Verified result |
|---|---|
| Prices beyond the limit | `precision` and `price-below` both report `PEPPOL-EN16931-R120`. A price exactly at the limit of 100.02 stays valid, also with many trailing zeros. `quantity-edge` checks a very small fraction in the quantity. |
| Large numbers | `bis-huge` reports R120. `xr-huge` keeps the errors `BR-DE-8` and `BR-DE-9` and the warnings `BR-DE-TMP-32` and R120. `PHIVE-ERROR` no longer takes their place. Numbers of 85 digits were also tried in prices, quantities, line amounts, taxes and totals of UBL and CII. |
| Detection | `profile-nbsp`, `profile-em` and `profile-narrow` are refused with `VESID-NOT-DETERMINED`. ASCII spaces and tabs at the ends are still dropped. |
| Warnings | `iban-nbsp`, `iban-em` and `iban-narrow` now have `DE-R-019` with severity WARNING. XML white space in an IBAN does not cause this warning. |
| XSI attributes | On an element that may not be nil, `true`, `1`, `false`, `0` and wrong values are all refused. Unknown XSI attributes, unrelated types, parent types, undeclared prefixes and URIs with a wrong percent code are refused with `XSD` and `RULES-NOT-RUN`. The right type with spaces around it still passes. Java accepts a `schemaLocation` with a single URI in the case `location-odd`. |
| Dates and versions | `peppol-post` uses 2026.5 as Java does, although the reference date is 22 February 2027. Factur-X and ZUGFeRD change their version by the reference date of 4 January 2027. Dates that do not exist, dates without leading zeros, leap years and an explicit version were checked too. |

**Arithmetic.** [XPath](crates/fakt-xpath/src/decimal.rs) uses integers of any length and a number of decimal places. Reading literals, casting, adding, subtracting, multiplying, comparing and rounding no longer depend on the limits of `rust_decimal` or `i128`. Decimal division follows `Calculator.internalDecimalDivide` of the Saxon 13 in the JAR: at least 18 digits after the decimal point, rounded HALF_DOWN. [XSD](crates/fakt-xsd/src/datatypes.rs) compares decimal limits and enumerated values by their digits, so no fraction is lost on the way through `f64`.

**White space and XSD.** DDD follows Java's `String.trim()`. The paths that use `String.strip()`, such as Flux and the reference date, tell non-breaking spaces apart. Casts and tokenizing in XPath and the regular expressions `\s` and `\S` in XPath and XSD use the four white space characters of XML. The two cases `content-em` and `content-narrow` are refused for Unicode white space in content that may only hold elements. [The validator](crates/fakt-xsd/src/validate.rs) checks the declared type, derivation, abstract types, required attributes even when nil, and the content of elements. [The XSD tests](crates/fakt-xsd/tests/instance.rs) also check the branches that are allowed.

**Choosing the rules.** [registry.rs](crates/fakt-core/src/registry.rs) uses the local date where the choice goes by date, or `FAKT_UTILS_REFERENCE_DATE`, the counterpart of `peppolutils.referenceDate` in Java. A wrong date falls back to today. The newest version in force is chosen, or the oldest if none has started. For `latest-active` alone, PHIVE looks at the real time before the app considers aliases. Peppol's dates are registered at 00:00 UTC. The reference date does not replace this clock. `latest` of EN chooses 1.3.17. XRechnung 3.0 maps to 3.0.2 and may override the severity of findings, such as `BR-CL-23` in `xr-unit`.

**Errors while running.** [Conditions and the selection of a part of the XML](port-java-to-rust/helger-phive/src/ves.rs) pass on errors of parsing, of evaluating XPath and of converting to boolean. Only a condition that is really false makes a step not applicable. [Schematron patterns](port-java-to-rust/helger-phive/src/schematron.rs) pass on errors both step by step and when they compute node sets, and never keep an error as an empty set. Validation uses the DDD result that can report errors. An error in DDD or PHIVE blocks the validation. Cancelling on request still stops without a verdict. [The original tests](crates/fakt-core/tests/rule_parity_engine.rs) and [the further tests](port-java-to-rust/helger-phive/tests/engine_errors.rs) cause such errors on purpose. They do not claim that each of them has occurred with a real invoice.

## SBDH and loading the programs

- **314 of 314** entry points load: 67 XSD and 247 XSLT. `BusinessScope.xsd` refers to `ScopeAttributes` before its declaration. Rust keeps group references until all documents are read, then checks for missing groups and cycles.
- **881 of 881** steps in 365 VES agree in the compared fields: 375 XSD and 506 XSLT. Before the fix, 42 steps lost their selection of a part of the document. [DumpRegistry.java](port-java-to-rust/helger-phive-rules/tools/DumpRegistry.java) and [rules_pack.rs](xtask/src/rules_pack.rs) keep the XPath and the namespaces of the selection. All 42 steps, 20 XSD and 22 XSLT, require exactly one element. The step that checks the whole envelope still sees the header and the content. The others use the subtree with its inherited namespaces.
- [envelopes.tsv](tools/rule-parity/envelopes.tsv) comes from the CLI JAR directly, through `ValidationExecutionManager.executeValidation`. Rust calls `helger_phive::execute` with the same VES. There are 22 runs on 12 contents that cover all 10 SBDH VES: Invoice, CreditNote, self-billing and Singapore. 21 runs are refused and one is valid. 17 different codes were seen, among them `BR-CO-16` and the GST rules of Singapore. When the sender and the receiver do not match, Java reports `BR-SBDH-1` and `BR-SBDH-2` for a usual invoice and `BR-SBDH-3` and `BR-SBDH-4` for self-billing. An XSLT function that returns its value with `xsl:value-of` can now turn a text node into a boolean, as in `u:slack`.
- **One intermediate state still differs**, in `double-body`. Java records VALID for the step that checks the whole envelope. Rust records SKIPPED, because two payloads make a parameter that takes one value ambiguous. Both refuse at the XSD of the payload, since the number of elements is not one, and skip the later steps. It has not been shown that the usual DDD route chooses these VES by itself.

## Coverage by violations found

[coverage.tsv](tools/rule-parity/coverage.tsv) lists all 365 VES. `validateXml` chooses 30 of them, and 22 of those gave business error codes. The 10 VES run directly above are counted apart, which leaves 325 VES that this comparison does not run on a document. [All 365 were run later](#all-365-rule-sets-on-26-december-2026). The figures below count `validateXml` only.

| Measure | First 159 cases | 262 cases |
|---|---:|---:|
| Different Java error codes over all VES | 129 | 182 |
| Different Java warning codes | 8 | 11 |
| Pairs of VES and error code | 394 | 492 |
| Pairs of VES and warning code | 19 | 23 |
| Error codes of Peppol Invoice 2026.5 | 51 | 101 |
| Error codes of XRechnung UBL Invoice 3.0.2 | 33 | 58 |
| Error codes of EN CII 1.3.17 | 28 | 51 |

Rust found all 492 error pairs and 23 warning pairs with the same severity. The newer cases vary the tax category, price, unit, currency, allowances, charges, payment details and country. For example, `local-DK` triggers `DK-R-014`, and `local-NL` triggers `NL-R-003` and `NL-R-004`. A code belongs to a VES by the path of the XSLT in Java's finding. XSD, technical codes, `invalid` and `valid` are not counted. The number of static IDs in the XSLT is only a hint, as rules are shared, filtered or make their IDs as they run.

## Every file and every step compared

[files.tsv](tools/rule-parity/files.tsv) lists each path, its Maven JAR, its SHA-256 and the result for the CLI, the desktop app, and Rust after unpacking and as text. `=` means the SHA-256 of Maven, `-` is missing, and `= after LF` is equal once the line ends are normalized. [versions.tsv](tools/rule-parity/versions.tsv) has the Maven coordinates and the hashes of four POMs. [registry.tsv](tools/rule-parity/registry.tsv) has each version of a rule set (VES), the order of its steps, its start date, the deprecated flag, stopping on an error, the XSDs it needs, the XPath of its condition, namespaces and overridden severities. The last column has Rust's own data where it differs.

The tool reads `pom.properties` from the CLI JAR, opens the JAR of the same coordinates in the local Maven repository, calls `VesRegistries.create()`, asks each provider for its schema and takes the sources from the grammar pool of Xerces. For XSLT it takes the path that the executor returns and follows static references by `document()` or `doc()` within the JAR. It found no `xsl:include` or `xsl:import` in the chosen stylesheets. It unpacks the 66 Zstandard blocks on its own, cuts them by the offsets and lengths of `generated.rs`, and hashes the bytes. The method cannot prove anything about URIs that are built at run time.

| Chosen resource | Maven and CLI | Rust, equal byte for byte | In the desktop app, and equal | Missing in the desktop app |
|---|---:|---:|---:|---:|
| XSD with imports and includes | 262 | 262 | 158 | 104 |
| Compiled Schematron XSLT | 247 | 247 | 170 | 77 |
| XML code lists | 45 | 45 | 17 | 28 |
| .sch sources run directly | 0 | 0 | 0 | 0 |
| **Total** | **554** | **554** | **345** | **209** |

No VES rule file is only in Rust, missing in Rust or different from the CLI's. All 345 files that the desktop app keeps equal Rust's. 234 of 365 VES have all their main resources by the desktop app's own test. The other 131 lack at least one. This does not mean that all 234 run successfully.

- Five `phive-rules-*` JARs of the same version **5.1.4** contribute: `zugferd` 252 files, `france` 90, `peppol` 83, `en16931` 50 and `xrechnung` 29. The rest are `ph-cii-d16b` and `ph-cii-d22b` 4.1.4 (4 and 8), `ph-ubl21` and `ph-ubl23` 10.3.0 (16 and 12), `ph-sbdh` 6.1.0 (6), and four `ph-xsds-*` JARs 4.1.2 for CCTS, XAdES 1.3.2, XAdES 1.4.1 and XMLDSig (one file each).
- Java uses phive 13.0.3, phive-rules-shared 2.0.0, ph-schematron 11.2.2 and Saxon-HE 13.1. 506 business steps point to XSLT. The two files `iso-schematron-2006.sch` and `iso-schematron-2016.sch` are in `ph-schematron-api` and are not registered invoice rules. The group `outside VES` lists them together with 110 XSDs and one EDIFACT XSLT of the rule packages that are not used. Stylesheets for anonymizing or for display are not counted.
- The two XML files for detection of DDD 1.0.0, `ddd/syntaxes.xml` and `ddd/value-providers.xml`, are equal once CRLF becomes LF. So are the four separate XSDs of `helger-peppol/src/smp/client.rs:240–243`, which are for SMP answers. They are listed apart in the group `SMP` and are not among the 554. Git keeps LF in the index and CRLF in the working tree.
- `xtask/src/rules_pack.rs` makes the Rust tables again from the metadata, works out which XSDs are needed, takes over severities and conditions, and packs the bytes unchanged. `helger-phive-rules/src/lib.rs` drops the BOM and may replace wrong UTF-8 bytes. No text hash of these 554 files changed.

### How a new version is noticed

`node tools/upstream/upstream.mjs status` names the libraries with a newer version. [docs/UPSTREAM.md](docs/UPSTREAM.md) has the steps to take it over and compare with Java again.

## Further comparisons on 25 December 2026

| Comparison with Java | Cases | Different verdicts |
|---|---:|---:|
| Invoices damaged in every way ([mutations.mjs](tools/rule-parity/mutations.mjs)) | 33,522 | 0 |
| Damaged invoices, converted UBL ↔ CII | 22,784 | 0 |
| The pack of test invoices (1,783 XML, 133 PDF) | 1,916 | 0 |
| PDF: the verdict of the whole app | 3,202 | 0 |
| PDFs of the veraPDF corpus, read as 3a, 3b, 3u, 4f and as what they claim to be | 2,906 | 0 |
| PDFs with randomly made XMP | 1,061 | 0 |
| Saving an edited invoice into a PDF: saved or refused | 296 | 0 |
| Peppol lookups on the real network | 8 | 0 |

Java also validated the PDFs that Rust had saved and accepted all of them.

## All 365 rule sets on 26 December 2026

[rulesets.mjs](tools/rule-parity/rulesets.mjs) asks each rule set directly, old versions too, and compares the verdict of every step and all findings with level, code, place and text. Of a schema only the verdict counts. The documents are Helger's 2,687 public test files of phive-rules 5.1.4, the pack of test invoices and the cases above: 3,462 different ones. Each rule set gets up to 40 as they are, chosen so that most pass its schema, and up to 60 that were damaged on purpose.

| Final run (`--seed 3 --broken 60`) | |
|---|---:|
| Runs | 35,161 |
| Valid in Java | 12,391 |
| Past the schema, so that business rules ran | 27,203 |
| Rust accepts what Java refuses | 0 |
| Rust refuses what Java accepts | 0 |
| Both refuse, or both accept, with other findings | 23 |
| Java ends with an exception or a fatal error, and both refuse | 24 |

Every rule set that has business rules did so in at least 27 of its runs. The three `businesscard` sets are a schema only.

Of the 23, 20 are envelopes with two payloads (see `double-body` above), 2 are Java's empty `Transformation warning` and 1 is a French date, both described below. Two runs before this one led to these changes:

- **`or` and `and`.** Where the first operand cannot be computed, as in `cbc:InvoiceTypeCode = 384` for the code `1,5`, Rust now lets the second decide. The standard allows both, and Saxon does so. Before, Rust refused an invoice that Java accepts.
- **A variable that cannot be computed** stays so after a call of an XSLT function. Before, it became empty. No document was found that this changed.

## Java 2.5.0 on 27 December 2026

Java 2.5.0 adds the national rules of the Netherlands, Romania, Croatia and Serbia, and checks other restrictions of EN 16931 against the EN 16931 rules with the warning `EN16931-RULES-ONLY`. The reference is a build of commit `a1b5fc6` of the Java app, which has the same source as the tag `v2.5.0` of the public repository. The published `fakt-utils-2.5.0.jar` (SHA-256 `610e6d908a07ab0a5e7f563626be25400a7f8759081fb1c590f9f5edba37d530`) answered the 548 cases below like the desktop JAR of that build ([desktop.tsv](tools/rule-parity/desktop.tsv)). Both differ from the command line, and from Rust, in the same five cases: the desktop JAR leaves out retired rule sets. The sections above and their figures are about 2.4.9.

| Comparison with Java 2.5.0 | Cases | Different |
|---|---:|---:|
| The whole validation: verdict, route, version and codes ([java.tsv](tools/rule-parity/java.tsv)) | 548 | 0 |
| Rule sets with their steps | 384 with 929 steps | 0 |
| The 19 national rule sets asked directly (`rulesets.mjs --per 60 --broken 120 --seed 7`) | 3,132 | 0 |
| Visualize from XML, words and pixels: 222 test files of phlox, 44 of them for EN 16931:2026, and 40 more; both refuse 12 | 262 | 0 |
| The payment QR code of ZXing 3.6.0, pixels | 100 | 0 |

- 256 of the 548 cases are new. They hold each national format in UBL, as a credit note and in CII, in every version on offer, before and after 22 February 2027, at home, abroad and damaged, and 16 specifications without rules of their own.
- **Versions.** Of a national rule set Java offers those not yet in force, the one in force and the one before it. Rust holds the ones that are on offer on the `day` of `[java-app]` in [UPSTREAM.toml](port-java-to-rust/UPSTREAM.toml), and the tools compare those.
- **Croatia.** Helger publishes no sample invoices for the Croatian rules. They were tried with invoices made for this comparison. Four of those keep every rule, and both programs accept them.

## Java 2.5.1 on 27 December 2026

Java 2.5.1 adds the invoices of the United Arab Emirates, Peppol PINT AE. The reference is a build of commit `99262f9` of the Java app. The tag `v2.5.1` only adds settings of the native Windows app to it.

| Comparison with Java 2.5.1 | Cases | Different |
|---|---:|---:|
| The whole validation: verdict, route, version and codes ([java.tsv](tools/rule-parity/java.tsv)) | 757 | 0 |
| Rule sets with their steps | 392 with 953 steps | 0 |
| The 8 rule sets of PINT AE asked directly (`rulesets.mjs --only pint --per 60 --broken 250 --seed 11`) | 2,452 | 0 |
| Helger's 79 sample invoices of PINT AE by every version, and their anonymized copies: verdict and all findings | 395 | 0 |
| Visualize from XML of these and one more, words and pixels | 80 | 0 |

- Of the 65 samples of the versions on offer, 64 are clean by their own version. `Volume-discount-credit-note.xml` of 2026.5 violates the schema. The 14 others are of version 2026.3, which neither program offers.
- Of the 64, 62 stay clean when they are anonymized. The two named `Exports.xml` then violate `ibr-120`, because the replacement of the buyer's Australian business number does not have its check digits. Java does the same.
- **The authority that registered a party** (`schemeAgencyName`) is replaced in an anonymized copy. Java keeps it. The country of a passport stays, since the rules need it.
- **Days before Java was built.** Java's list of versions goes back to the one in force on the day of the build, so for an earlier day it still takes that one. Rust takes the version of that day. This only matters to tests.

## Java 2.5.2 on 29 December 2026

Java 2.5.2 changes no library and no rule. It offers Peppol BIS Self-Billing test invoices for all eight countries, where only Belgium and France had them. The reference is a build of commit `7952d5c` of the Java app's public repository.

| Comparison with Java 2.5.2 | Cases | Different |
|---|---:|---:|
| The whole validation: verdict, route, version and codes ([java.tsv](tools/rule-parity/java.tsv)) | 757 | 0 |
| The XML of the test invoices: every country, format, type and process, each with three sets of lines and discounts (`testinvall` of [Oracle.java](tools/java-oracle/Oracle.java)), byte for byte | 321 | 0 |

The Rust tests also validate 214 test invoices, each on 3 and 4 January 2027, the last day of the present Factur-X rules and the first of the new ones. None has an error or a warning.

## Java 2.5.3 on 30 December 2026

Java 2.5.3 changes no library and no rule. It draws the invoice pages with a new template, the one that Rust had since R2.5.2 Alpha 2, and in the language of the app. Rust now has Java's template, theme and labels byte for byte. The reference is a build of the tag `v2.5.3`, commit `aab9d49`.

| Comparison with Java 2.5.3 | Cases | Different |
|---|---:|---:|
| Visualize from XML of 1,074 invoices in five languages, each word and its position | 5,370 | 15 |
| The same, page images: 530 of them, the languages in turn | 530 | 0 |
| Factur-X and ZUGFeRD XRECHNUNG PDFs of 185 invoices in five languages: attached XML, metadata, words; both refuse 1,040 | 1,850 | 0 |
| The whole validation: verdict, route, version and codes ([java.tsv](tools/rule-parity/java.tsv)) | 757 | 0 |

- **The 1,074 invoices** are 210 test files of phlox 0.7.0, 104 of PINT AE, 571 collected and generated ones, 8 of this repository's own, and 181 made to hold every code that has a name in phlox: units, currencies, countries, kinds of document, reasons, means of payment and others. Fr, es and nl take their code names from another source than de, so all five languages are compared.
- The 15 are 3 invoices in each language. Two are not well-formed: both programs refuse them, and their XML parsers put the reason in other words. The third has very small quantities, which Java wrote as `1E-7` until 2.5.4. Both refuse 9 more with the same message.
- **Anonymized Factur-X PDFs** are not in the table. Rust replaces more than Java, such as comments and article numbers, as [FEATURE-PARITY.md](FEATURE-PARITY.md) tells.

## Java 2.5.4 on 1 January 2027

Java 2.5.4 adds ebInterface, the Austrian invoice format: the schemas of 4.3, 5.0, 6.0 and 6.1, and 18 rules of its own for what e-Rechnung.gv.at asks for beyond them. No other rule set changes. The reference is a build of the tag `v2.5.4`, commit `62057b6`.

| Comparison with Java 2.5.4 | Cases | Different |
|---|---:|---:|
| The whole validation: verdict, route, version and codes ([java.tsv](tools/rule-parity/java.tsv)) | 864 | 0 |
| Six ebInterface invoices of four versions, broken in every way that `mutations.mjs` knows: the same | 15,006 | 0 |
| A fifth of these, the ebInterface test invoices and the samples of e-Rechnung.gv.at: the JSON of `validate` and `inspect`, byte for byte | 6,082 | 0 |
| The XML of the test invoices, byte for byte | 327 | 0 |
| The errors of the JDK's schema validator, word for word ([schemas.tsv](tools/rule-parity/schemas.tsv)) | 170 | 0 |
| Visualize from XML of 718 invoices in five languages: the tree of the page; both refuse 12 of them | 3,590 | 0 |
| The same, one language each: every word and its position; both refuse 12 | 718 | 0 |

- The five ebInterface samples and the two UBL samples that [e-Rechnung.gv.at](https://www.erechnung.gv.at/erb/en_GB/tec_formats_ebinterface) publishes have no error and no warning in both programs. They are not in this repository, because their terms do not allow it.
- **Words of schema errors.** The first run of the JSON comparison found errors that Rust wrote in other words: kinds of integer, the bounds of numbers, blank values, values with an element in them, and missing attributes that have a namespace. The verdicts were the same. They are Java's words now, in UBL and CII too.
- **Very small quantities** are no difference any more. Java writes `0.0000001` in full, as Rust did.

## Java 2.5.5 on 1 January 2027

Java 2.5.5 adds FatturaPA, the Italian invoice format, and KSeF, the Polish one: five schemas, and the checks that the Sistema di Interscambio and KSeF make in the file itself. It draws ebInterface, FatturaPA and KSeF invoices, and names the rule set in every result. No other rule set changes. The reference is a build of the tag `v2.5.5`, commit `55b3110`.

| Comparison with Java 2.5.5 | Cases | Different |
|---|---:|---:|
| The whole validation: verdict, route, version and codes ([java.tsv](tools/rule-parity/java.tsv)) | 971 | 0 |
| The steps of all 401 rule sets and the files they use ([registry.tsv](tools/rule-parity/registry.tsv)) | 962 | 0 |
| The XML of the test invoices, byte for byte | 339 | 0 |
| The errors of the JDK's schema validator, for most of them word for word ([schemas.tsv](tools/rule-parity/schemas.tsv)) | 755 | 0 |
| FatturaPA and KSeF invoices with a few changed values, most of them still right by the schema: the JSON of `validate` and of `inspect`, byte for byte | 6,000 | 0 |
| The same invoices, one language each: the text of the page from Visualize from XML; both refuse 37 | 3,000 | 0 |
| FatturaPA and KSeF invoices damaged at random: the JSON of `validate` and of `inspect`, byte for byte | 3,056 | 0 |
| The same: the text of the page, the whole ones in five languages | 1,640 | 0 |
| 20 whole FatturaPA and KSeF invoices in five languages, six of them files with several invoices: every word and its position, and the page images | 100 | 0 |
| ebInterface invoices, whole and damaged at random, in five languages: the text of the page; both refuse 10 | 8,070 | 0 |
| CII and UBL invoices damaged at random: the JSON of `validate`, byte for byte | 1,000 | 1 |

- **The 1** is a UBL invoice where Java's rule set stops halfway with an error. Both refuse it.
- **Words and order of schema errors.** The first runs found errors of the schema in another order or in other words: the pattern of a value before its type, the nearest bound, the name of a type without a name, blanks around a value, and a wrong `xsi:nil`. The verdicts were the same. Rust now checks a value in the order of the JDK, in every format.
- **The record of the verdicts** has 107 more cases, for each FatturaPA and KSeF check at least one. In 82 older lines only the name of the ebInterface rule set is new.

## Differences that are intended or known

In some of the 33,522 cases above, Java's own rule set stops halfway with an error. Rust names the rule that is violated, and both refuse. The tool lists them apart as `java gave up`.

Where Java is wrong by the standard, Rust is not made to be wrong too. Of the following, only the first can make Rust accept what Java refuses.

- **Negative zero.** `-0.00` equals `0`: [positive zero and negative zero compare equal](https://www.w3.org/TR/xpath-functions-31/#func-numeric-equal). Saxon does not hold to that when it compares an element with a number. So Java refuses invoices whose sums are right, with `BR-CO-10` or `BR-CO-11` in old CII rule sets. Helger's own `CII-BR-CO-10-RoundingIssue.xml` is refused by EN 16931 CII 1.3 and accepted by 1.3.4, although both have the same rule. A receiver that uses such an old rule set with Saxon may refuse the invoice.
- **Dates in the French rules 1.4.0.04.** Once Saxon has read a variable more than 40 times it may compute it early. A date that is not one then ends the rule set with `Transformation error`, depending on what was validated before. Rust always names the rule, such as `BR-FR-03`. Both refuse. The tool asks a fresh Java again before it counts a difference.
- **`Transformation warning`** in the old XRechnung UBL rules 2.x: Java adds this warning, without an explanation, where the condition of a rule cannot be computed, for example for a payment code that is not a number. Neither applies the rule, and Rust says nothing.
- **An empty date in a conversion.** JAXB in Java drops the rest of the group that holds the empty date. Rust drops only the date.
- **Encrypted PDFs.** Rust reports only `VERAPDF-6.1.3-2`. Java decrypts and reports more errors, or reports `VERAPDF-FLAVOUR`. Both refuse.
- **XMP with an element named `xml:…`** is refused by Rust.
- **Odd XPath expressions** that the JDK accepts, such as `a:b:c`, are not XPath to Rust.
- **Old Norwegian EHF invoices** are not detected by Rust. Java runs the French rules on them by mistake. Both refuse.
- **The order of findings** about the same PDF object depends on random hash codes in Java, so it is not compared.
- **The Peppol network.** Rust refuses signatures or certificates that use indirect CRLs, CRLs signed with another key, SHA-3, DSA, P-521 and ECDSA-SHA224. Java may accept them.
- **The PDF for display** writes numbers and dates in the language of the app. Java always writes them in the English way.

## What is not proven

- There is no proof of equality for every rule, version, combination of inputs or branch of a rule. Loading a program shows only that it can be loaded. The change of versions by the real clock has not been observed in every time zone. After such a change, the recorded reference may have to be made again with the same CLI JAR.
- Rust implements a part of XPath, XSLT and XSD. Not fully verified are the Unicode rules, collations, arithmetic mixed with doubles, dates without a time zone, every form of `anyURI`, `gMonth`, `gMonthDay`, `gDay`, substitution groups and the regular expressions of XML Schema. A function that is not supported causes a blocking error and never makes a rule be skipped. The cost of numbers almost as long as the file limit has not been checked.
- The comparisons above show that both sides answer alike in the cases tried. They do not prove it for every file.

## Running it again

PowerShell, JDK 25, Node 26.13.0 and a filled local Cargo cache. Run one after the other, from the root of the repository, with the Rust toolchain on the path. The tool starts a JVM of its own for each comparison and writes to `target/rule-parity`. Java's paths and messages are in `messages.tsv` there.

```powershell
$env:Path = "$env:JAVA_HOME\bin;$env:Path"
$env:RUST_TEST_THREADS = '1'
node tools/rule-parity/audit.mjs
cargo --offline test -j 1 --workspace --exclude fakt-slint
```

The test `export_inputs` writes the inputs on request; the tool calls it with `--ignored`. Leave out `--record` for a usual comparison.
