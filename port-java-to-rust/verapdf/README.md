# verapdf

Rust port of the PDF/A validation of [veraPDF](https://github.com/veraPDF/veraPDF-library) for PDF/A-3a, 3b, 3u and 4f,
which Kaltblut has check hybrid invoices. veraPDF is offered under the GPL version 3 or later and the Mozilla Public
License version 2 or later; its files used here (`data/`) and what is ported from it stay under the MPL.

`validate(pdf)` gives veraPDF's findings with their codes, places and messages. A PDF is read by a reader of its own
(`cos.rs`), as the rules ask for what lies in the bytes, broken or not. `model.rs` and the modules around it give the
objects veraPDF's model has, `engine.rs` walks them and `expr.rs` evaluates the rules, which are JavaScript.

`data/` is made by `tools/VeraPdf.java`; `node tools/upstream/upstream.mjs data` runs it.

| File | Content |
| --- | --- |
| `rules.tsv` | the rules of the four profiles |
| `model.tsv` | the kinds of objects with their properties and links |
| `xmp.tsv` | the predefined XMP schemas |
| `fonts.tsv` | glyph lists, encodings and the metrics of the standard fonts |
| `cmaps.bin` | the predefined CMaps |

## Compared with Java

`tests/java_parity.rs` holds it against veraPDF's answers for 322 PDFs (`tests/cases.bin`), once as what they say they
are and once as PDF/A-3a. To compare more, such as veraPDF's own [corpus](https://github.com/veraPDF/veraPDF-corpus):

```
java -cp fakt-utils-cli.jar port-java-to-rust/verapdf/tools/PdfA.java [as=3b] FOLDER > java.tsv
cargo run --release -p verapdf --example pdfa -- [as=3b] FOLDER > rust.tsv
```

On 25 December 2026 the 2,906 PDFs of the corpus had the same verdict in both, read as what they are and as 3a, 3b, 3u
and 4f. Known differences:

- The order of the findings of one object: Java's depends on identity hash codes.
- In a place, a font without an object number of its own has one of those hash codes in Java and 0 here.
- An encrypted PDF has the finding 6.1.3-2 only. veraPDF decrypts one without a password and reads on; it is invalid
  either way.
- XMP with an element called `xml:…` is not read, and the PDF then invalid.
- Strange XPath expressions that the JDK takes, such as `a:b:c`, are no XPath here (`xpath1.rs`).
