# Four features compared with Java

First done on 24 December 2026 against Java 2.4.9. Done again on 29 December 2026 against Java 2.5.2, on 30 December 2026
against Java 2.5.3 and on 1 January 2027 against Java 2.5.4 and 2.5.5, with the same result in every part. The figures are those of the runs from 2.5.2 on. These had
more inputs: the rule tests have grown, and the samples have self-billing invoices of all eight countries.

[FeatureProbe.java](tools/feature-parity/FeatureProbe.java) runs the command line JAR of the Java app, built from its source, on JDK 25; the Rust tests and
[audit.mjs](tools/feature-parity/audit.mjs) run this repository on the same files. The figures count runs, and some inputs appear more
than once. They do not estimate how often errors occur in practice.

| Feature | Result |
|---|---|
| Validating PDFs | 109 of 109 agree in the verdict and in the set of codes compared. 19 are accepted, 90 refused. |
| Writing PDFs | Both write the same 20 and refuse the same 7. Both validators accept all 40 PDFs made. |
| Converting | 804 UBL → CII and 774 CII → UBL are the same XML byte for byte. Both refuse the same 234 UBL and 29 CII. Rust reports further losses of data in 45 runs. |
| Anonymizing | 74 copies. Java leaves planted personal data in 15, Rust in 4, and names the places to check in those 4. |

## 1. PDF/A and hybrid invoices

[pdf.tsv](tools/feature-parity/pdf.tsv) lists each case with Java's verdict and the set of `layer:severity:code`. All severities of Kaltblut
count, INFO included, and everything but INFO of the other layers. Repetitions, order, positions and wording are not compared: where Java
reports a missing ToUnicode 100 times, Rust groups it by font and code. The set has 63 VERAPDF and 9 BR-HYBRID codes. No third validator
was asked.

The cases start from a Factur-X made from [a CII sample](tools/feature-parity/base.xml) and a ZUGFeRD XRECHNUNG made from a German UBL.
[feature_parity.rs](crates/fakt-core/tests/feature_parity.rs) and [vera_corpus.rs](crates/fakt-core/examples/vera_corpus.rs) change one part
at a time: XMP that is broken or has another name, version or level; XML that is missing, empty or broken; missing EF, UF, Names or AF, AF
twice, six kinds of AFRelationship; missing fonts or colour profile; an imitated signature, annotations, actions, forms, images, and bytes
after the end. PDFBox made two encrypted files.

- **Rust once accepted a file encrypted with an empty password**, for lopdf opens it and drops the Encrypt key. The PDF/A check now looks at
  the file as it was and reports `VERAPDF-6.1.3-2`. A file that needs a password ends with `PDF-XML`.
- **Rust once accepted a font without ToUnicode.** The character codes really drawn are checked now.
- Java accepts `rel-Invalid` with the warning BR-HYBRID-11, and an XMP level changed from EN 16931 to BASIC. That a file passes does not
  prove that all its fields agree with each other.

Since 25 December 2026 the PDF/A part is a full port of veraPDF, [verapdf](port-java-to-rust/verapdf/README.md); [RULE-PARITY.md](RULE-PARITY.md)
has its figures. Real signatures, their chain of trust and their cryptographic integrity are not checked.

## 2. Writing, making and repairing PDFs

[writes.tsv](tools/feature-parity/writes.tsv) covers the strict save, Factur-X from UBL and CII, ZUGFeRD XRECHNUNG, anonymized PDFs and the
unsigned copy of an imitated signed file, also of files without XMP, XML, AF, EF or OutputIntents. Each side validates its own output and the
other's. Compared are the embedded XML byte for byte, the XMP, the Info strings, and names and AFRelationship in the name tree, except for
times, UUIDs and the name of the program that made the file. Other attachments, all PDF keys, the layout and the bytes of the file are not
compared.

- **Fixed:** Rust once wrote an unencrypted PDF over one encrypted with an empty password. It refuses now. The seven refusals are invalid XML,
  two font cases, two encrypted files and two signatures, and the input stays as it was byte for byte.
- **The same in Java and Rust:** when the XML in `good.pdf` changes from `INV-2026-0042` to `EDIT-542`, the title in Info and XMP keeps the old
  number, and so do the pages. To change or hide what the pages show, make the PDF anew.

## 3. Converting, and what gets lost

The inputs are 729 UBL and CII files of the rule tests, 46 samples by country and format, [an invoice with all business
terms](crates/fakt-core/tests/data/complete-ubl-invoice.xml) and variants of it: cards, transfers, debits, several references, two currencies,
charges, attachments, Unicode, long numbers. What Java made of 535 of them went back in as input. On top, each leaf and attribute of the broad
sample was changed on its own, 271 times in UBL and 249 times in CII. For refusals the decision is compared, not the message.

- [terms.tsv](tools/feature-parity/terms.tsv), made by [terms.ps1](tools/feature-parity/terms.ps1), shows that all 164 terms from BT-1 to BT-165
  (there is no BT-4 in the mapping) have a value in both syntaxes. Codes beyond them, the additions of 2026 among them, are not counted.
- **Fixed:** 43 runs differed because numbers were kept in an i128. A price such as `100.0200000000000000000000000000000001` became an empty
  value and its element was lost. Numbers have any length now; see [the CII](tools/feature-parity/precise-cii.xml) and [the
  UBL](tools/feature-parity/precise-ubl.xml) that Java makes.
- **Java loses some data without saying so**, such as `schemeAgencyID="AGENCY998"`, a currency that differs from the document's, unknown tax
  codes (made FC) and some type codes of references. [markers.mjs](tools/feature-parity/markers.mjs) follows 370 unique values: Java keeps 315,
  reports 14 as lost and says nothing of 41. [loss.rs](crates/fakt-core/src/convert/loss.rs) keeps Java's list and adds these 41.
  [extra.tsv](tools/feature-parity/extra.tsv) lists the 45 runs with further notes. No value is guessed in place of a lost one.

Two fields that change places, or the same code in another place, could go unnoticed by the marker test. The comparison byte by byte would
show them only where Java is right.

## 4. Anonymizing

[redaction.tsv](tools/feature-parity/redaction.tsv) lists 46 samples, 6 broad invoices in both syntaxes and 22 cases made to leak.

- **Java leaves planted data in 15 copies**: comments and processing instructions, a company's name within a longer description, foreign
  extensions, and addresses, contacts, attributes, the URI of attachments or names of external files.
- [anonymize.rs](crates/fakt-core/src/anonymize.rs) replaces these as well. Afterwards it looks for known values within longer texts, whatever
  their case and spacing. Where some are left, or an element of an unknown namespace is, it makes the copy all the same and names the lines to
  check, without repeating the value. This is on purpose: anonymizing is a best effort, and the user reviews the copy. Java refuses when a
  party's name stands alone elsewhere, and says nothing when it is within a sentence.
- 53 copies equal Java's byte for byte, 2 but for comments, 15 hide more. The 4 that keep planted data equal Java's and come with the note.

**Review a copy before sharing it.** Names of goods, free descriptions, product codes, dates, amounts, countries and their combination can still
tell who is meant. Not every spelling, abbreviation, encoded value, picture or hidden layer is found, and an anonymized invoice need not be
valid under every profile.

## Running it again

From the root of the repository, with JDK 25, Node and the Java app built beside it (or `PARITY_CLI` set to its command line JAR). Releases
of the Java app do not have that JAR. `node tools/upstream/upstream.mjs java` builds it as `target/upstream/java/fakt-utils-cli.jar`:

```shell
node tools/feature-parity/audit.mjs            # or one part of it: pdf, convert, redact
```

It works in `target/feature` and `target/rule-parity`, and changes nothing in the Java app's folder.
