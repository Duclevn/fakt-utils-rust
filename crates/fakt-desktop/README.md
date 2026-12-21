# fakt-desktop

The Fakt-utils desktop app, built with [Tauri 2](https://tauri.app): a small Rust program over
`fakt-core` and the system's own web view (WebView2 on Windows, WKWebView on macOS, WebKitGTK on
Linux), so the app ships no browser engine of its own.

What it does today:

- open a hybrid PDF (Factur-X, ZUGFeRD, XRechnung) or a CII/UBL XML file, by the Open button,
  drag and drop, or as the first command-line argument ("Open with");
- show the invoice's key facts and every validation finding, most serious first, with the line it
  points to; a click on a finding selects that line in the XML;
- edit the XML (find, format, Tab indents), with the findings checked again when typing pauses;
- save the XML back into the PDF or the XML file, with the same strict checks as the Java app, or
  write it to a new file (Save XML as).

The window itself is plain HTML, CSS and JavaScript in `ui/`, with no build step.

## Build

Linux needs WebKitGTK 4.1 (`libwebkit2gtk-4.1-dev` on Debian and Ubuntu); Windows and macOS need
nothing extra.

```sh
cargo build --release -p fakt-desktop        # target/release/fakt-utils-desktop
cargo install tauri-cli --version "^2"       # once, for installers
cd crates/fakt-desktop && cargo tauri build  # .msi / .dmg / .deb / .AppImage
```
