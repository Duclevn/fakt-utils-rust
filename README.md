# fakt-utils-rust

Rust port of [Fakt-utils](https://github.com/Duclevn/Fakt-utils-release): open, validate, edit and convert
e-invoices (Factur-X / ZUGFeRD, CII, UBL, XRechnung, Peppol, France CTC) offline.

Website: [fakt-utils.com](https://fakt-utils.com)

The Rust app carries the Java app's version number with an R in front: **R2.5.2 Alpha 1** follows Java 2.5.2.

> [!WARNING]
> This is an alpha version, meant for testing. For real invoices use the
> [Java version](https://github.com/Duclevn/Fakt-utils-release) and check important results with it.

## Download

| System | R2.5.2 Alpha 1 |
| --- | --- |
| **Windows** x64 | [Rust-fakt-utils-R2.5.2-Alpha1-windows-x64-setup.exe](https://github.com/Duclevn/fakt-utils-rust/releases/download/R2.5.2-Alpha1/Rust-fakt-utils-R2.5.2-Alpha1-windows-x64-setup.exe) |
| **macOS** 12 or newer, Apple Silicon | [Rust-fakt-utils-R2.5.2-Alpha1-macos-arm64.dmg](https://github.com/Duclevn/fakt-utils-rust/releases/download/R2.5.2-Alpha1/Rust-fakt-utils-R2.5.2-Alpha1-macos-arm64.dmg) |
| **Linux** x64, Debian or Ubuntu | [Rust-fakt-utils-R2.5.2-Alpha1-linux-x64.deb](https://github.com/Duclevn/fakt-utils-rust/releases/download/R2.5.2-Alpha1/Rust-fakt-utils-R2.5.2-Alpha1-linux-x64.deb) |

The installers are not signed yet, so Windows and macOS warn before the first start: see
[how to install](docs/INSTALL.md). Other files and versions are on the
[releases page](https://github.com/Duclevn/fakt-utils-rust/releases), and
[packaging/README.md](packaging/README.md#releases) tells how they are made.

## Layout

| Path | What it holds |
| --- | --- |
| `crates/fakt-core` | The app's own logic, ported from `facturx-core`. Depends only on Rust crates and on `port-java-to-rust`. |
| `crates/fakt-cli` | The command line (`inspect`, `extract`, `validate`, `save`, `anonymize`). The desktop app has it built in; `fakt-utils-cli` is the same without a window, for tests and servers. |
| `crates/fakt-slint` | The desktop app (`fakt-utils`), drawn with Slint: the window and the glue, nothing else. |
| `crates/fakt-app` | What that app does without a window: which documents are open, which text a result belongs to, work in the background, findings, reading and writing files. |
| `crates/fakt-pages` | The pages of a PDF without a window: where they lie, which parts are wanted, and the thread that draws them. |
| `crates/fakt-editor` | Its text editor without a window: text, undo, folds, search, keys, what is on screen. |
| `crates/fakt-views` | The texts of the app in five languages, and what its lists, cards and forms say. |
| `packaging/` | The Windows installer, the macOS disk image, the Debian package and the Linux archive. |
| `port-java-to-rust/` | Ports of Philip Helger's Java libraries, one crate each. Only the two EN 16931 converters are in `crates/fakt-core/src/convert`, for they work on its XML tree. `UPSTREAM.toml` records which upstream version each crate matches, `classes.tsv` which Rust file has what a Java class does. |
| `tools/upstream` | Follows new releases of the Java libraries: see [docs/UPSTREAM.md](docs/UPSTREAM.md). |
| `xtask` | Packs the rule sets for `tools/upstream`. |

## Status

`fakt-utils inspect`, `extract`, `validate` and `save` work for XML invoices and hybrid PDFs (Factur-X,
ZUGFeRD, XRechnung). Their JSON is byte-identical to the Java CLI's on 2178 XML files and on all
213 sample PDFs, and `save` gives the same result as the Java app on all 213 PDFs. A validation takes about 50 ms, against about 2 s for the Java
app.

Visualizing an invoice as a PDF has a layout of its own
([invoice-layout.ptpl](crates/fakt-core/data/invoice-layout.ptpl)), which shows every term that the Java app's shows.
With the Java app's layout, the port of phlox and ph-pdf-layout gives the same text, positions and page images as the
Java app on all 2178 + 725 test files. Converting to a Factur-X or ZUGFeRD XRECHNUNG PDF, and anonymizing into a
Factur-X PDF, give the same attached XML and metadata as the Java app on 2903 files.

`fakt-utils anonymize <invoice.pdf|invoice.xml> <copy.xml|copy.pdf>`, which the Java command line does not have,
writes an anonymized copy and names the places in it that are left to check by hand.

The desktop app (`crates/fakt-slint`) opens, shows, edits, validates and saves hybrid PDF and XML invoices on
Windows, macOS and Linux without a web view. The app is built by name, and `packaging/README.md`
tells how its installers are made:

```
cargo build --release -p fakt-slint
target/release/fakt-utils [invoice.pdf|invoice.xml]
```

With a command, such as `validate invoice.xml`, it opens no window and is the [command line](docs/CLI.md).

It draws with the processor, without the graphics driver.

## Licence

Fakt-utils is under the [Apache License 2.0](LICENSE), see also [NOTICE](NOTICE). `vendor/` and
`port-java-to-rust/verapdf` keep licences of their own. Third-party parts that ask to be named:

- Slint is used under its [royalty-free licence
  2.0](https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md), which asks for the
  "Made with Slint" mark in Help > About; whoever passes the app on has to keep it.
- The PDF/A checks are ported from [veraPDF](https://github.com/veraPDF/veraPDF-library) and stay under the Mozilla Public
  License 2.0, see `port-java-to-rust/verapdf`.
- The editor's font is Cascadia Mono (SIL Open Font License 1.1, see `crates/fakt-slint/fonts`).
- PDF pages are drawn by [hayro](https://github.com/LaurenzV/hayro) (Apache-2.0 or MIT). It carries fonts of
  PDFium (BSD-3-Clause and Apache-2.0) for the PDF standard fonts, and Adobe's CMap files (BSD-3-Clause).

## Following the Java libraries

`node tools/upstream/upstream.mjs status` names the libraries of Philip Helger and others that have a newer release, `diff`
shows which Rust files a release touches, `data` makes the rule sets and tables again, and `verify` compares every answer
with the Java app. [docs/UPSTREAM.md](docs/UPSTREAM.md) has the steps.
