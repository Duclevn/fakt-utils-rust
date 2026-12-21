# helger-kaltblut

Rust port of Philip Helger's [Kaltblut](https://github.com/phax/kaltblut) (Apache License 2.0), the
library the Java app uses to read and check hybrid PDF invoices (Factur-X, ZUGFeRD, XRechnung).

Ported:

- reading the XMP metadata (flavor, profile, version, document file name) and the `/AF` invoice file;
- listing attachments in the order the Java `HashMap` gives them, with the size limits;
- the BR-HYBRID rules of ZUGFeRD 2.3.2 / Factur-X 1.0.7 and of ZUGFeRD 2.6 / Factur-X 1.10 (from
  2027-01-04), the country detection from the embedded XML, and the German BR-FX-DE-03 relaxation;
- the text check of BR-HYBRID-21 (pages without extractable text);
- of the veraPDF PDF/A-3 layer: the flavour, the header (6.1.2-1, 6.1.2-2), the trailer ID (6.1.3-1),
  the catalog metadata (6.6.2.1-1), the conformance letter case (6.6.4-3) and associated files
  (6.8-4, with veraPDF's `HashMap` order of indirect objects).

Not ported yet: veraPDF's rules on page content (colour spaces, fonts, CIDSet). The app reports them as warnings, so a PDF with such
findings gets fewer warnings here than in the Java app.

PDFs are read with [lopdf](https://crates.io/crates/lopdf).
