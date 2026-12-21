# fakt-utils-rust

Rust port of [Fakt-utils](https://github.com/Duclevn/Fakt-utils-release): open, validate, edit and convert
e-invoices (Factur-X / ZUGFeRD, CII, UBL, XRechnung, Peppol, France CTC) offline.

The Rust app carries the Java app's version number with an R in front: this port of Java 2.4.7 is
**Fakt-utils R2.4.7**. Its releases are published in this repository, tagged like `R2.4.7`; About >
Check for updates reads the newest of them.

## Layout

| Path | What it holds |
| --- | --- |
| `crates/fakt-core` | The app's own logic, ported from `facturx-core`. Depends only on Rust crates and on `port-java-to-rust`. |
| `crates/fakt-cli` | The `fakt-utils` command line (`inspect`, `extract`, `validate`, `save`). |
| `crates/fakt-desktop` | The desktop app (Tauri 2): `ui/` holds its window, plain HTML, CSS and JavaScript. |
| `port-java-to-rust/` | Ports of Philip Helger's Java libraries, one crate each. `UPSTREAM.toml` records which upstream version each crate matches. |
| `xtask` | Maintenance commands, such as `cargo xtask helger-status`. |

## Status

`fakt-utils inspect`, `extract`, `validate` and `save` work for XML invoices and hybrid PDFs (Factur-X,
ZUGFeRD, XRechnung). Their JSON is byte-identical to the Java CLI's on 2178 XML files and on all
213 sample PDFs, and `save` gives the same result as the Java app on all 213 PDFs. A validation takes about 50 ms, against about 2 s for the Java
app.

Visualizing an invoice as a PDF (phlox's template, ph-pdf-layout and the Source Sans Pro fonts)
gives the same text, positions and page images as the Java app on all 2178 + 725 test files. Converting
to a Factur-X or ZUGFeRD XRECHNUNG PDF, and anonymizing into a Factur-X PDF, give the same attached XML,
metadata and pages as the Java app on 2903 files.

The desktop app (`crates/fakt-desktop`, Tauri 2) opens, validates, edits and saves invoices with the
same code; its release build is about 11 MB on Linux, as it uses the system's web view.

## Helger update flow

1. `cargo xtask helger-status` compares `port-java-to-rust/UPSTREAM.toml` with the newest releases on Maven Central.
2. Rule-data releases (phive-rules) are re-imported by `cargo xtask helger-sync phive-rules <version>`: the XSD and
   Schematron files are extracted and recompiled; no Rust code changes.
3. Code releases are ported by hand in the matching crate, its version is bumped in `UPSTREAM.toml`, and the
   golden tests (same findings as the Java app on the same samples) must pass before the app picks it up.
