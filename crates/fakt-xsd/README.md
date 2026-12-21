# fakt-xsd

XML Schema 1.0 validation in Rust, sized for the schemas e-invoices use: UBL 2.1 (with the CCTS,
XMLDSig and XAdES schemas it imports) and UN/CEFACT CII D16B and D22B. It replaces the JDK's Xerces
validator that phive used, and words its errors the same way, because the Java app showed them.

`SchemaSet::from_sources` takes the schema documents as (name, text); imports are matched by
namespace among them and includes by file name, so the schemas can be embedded in the binary.

## Checked against Xerces (JDK 21)

`examples/xsdcheck.rs` writes the errors per document. On 2026-12-21:

| Schema | Documents | Same verdict | Same error codes | First message identical |
| --- | ---: | ---: | ---: | ---: |
| UBL 2.1 Invoice | 149 invoices | 149 | 149 | |
| UBL 2.1 Invoice | 1,177 test fragments (mostly invalid) | 1,177 | 1,177 | 1,177 |
| CII D16B | 193 invoices | 193 | 193 | |
| CII D16B | 24 test fragments | 24 | 24 | |

uppsala 0.12 and xmloxide 0.6 were tried first: neither read the UBL 2.1 schema set correctly.
