# helger-kaltblut

Rust port of Philip Helger's [Kaltblut](https://github.com/phax/kaltblut) (Apache License 2.0), the
library the Java app uses to read and check hybrid PDF invoices (Factur-X, ZUGFeRD, XRechnung).

Ported:

- reading the XMP metadata (flavor, profile, version, document file name) and the `/AF` invoice file;
- listing attachments in the order the Java `HashMap` gives them, with the size limits;
- the BR-HYBRID rules of ZUGFeRD 2.3.2 / Factur-X 1.0.7 and of ZUGFeRD 2.6 / Factur-X 1.10 (from
  2027-01-04), the country detection from the embedded XML, and the German BR-FX-DE-03 relaxation;
- the text check of BR-HYBRID-21 (pages without extractable text);

The PDF/A layer is the [verapdf](../verapdf/README.md) crate, which has all of veraPDF's rules for PDF/A-3 and PDF/A-4f.

PDFs are read with [lopdf](https://crates.io/crates/lopdf).
`verapdf` reads the bytes itself.
