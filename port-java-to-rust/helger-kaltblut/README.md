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

- of veraPDF's rules on page content: device colour spaces without an output intent
  (6.2.4.3-2/-3/-4), fonts that are not embedded (6.2.11.4.1-1) and the CIDSet of TrueType CID fonts
  (6.2.11.4.2-2), with veraPDF's limit of 100 reported failures a rule.

Not ported yet: the rest of veraPDF's PDF/A-3 profile (glyph presence, ICC profile versions,
annotations, transparency and the like). None of the 213 sample PDFs trips one of them in the
Java app; a PDF that does gets fewer warnings here.

PDFs are read with [lopdf](https://crates.io/crates/lopdf).
