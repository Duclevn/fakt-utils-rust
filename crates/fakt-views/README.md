# fakt-views

This library owns presentation and synchronous desktop actions. The application owns window state, prompts, clipboard access, task scheduling and cancellation. Add `fakt-views = { path = "../fakt-views" }` to the consuming crate. No desktop resources or build scripts are required.

| UI task | Rust entry point |
| --- | --- |
| Open an invoice or display current XML | `desktop::invoice_view(lang, Selection::…)` returns the analysis, overview and Peppol identifiers together. Use `Opened` for the original document, `Edited` for unsaved bytes, `Standalone` for XML alone and `Output` for converted tabs. |
| Reuse an existing core analysis | `overview::overview`, `peppol_view::invoice`, `actions::reasons_for` |
| Look up a participant or search the Directory | `peppol_view::lookup` and `directory_search` block on the network. `lookup_view` and `directory_view` accept existing results offline. A party's `search_name` only prefills the search box. |
| Show the five Peppol lists | `code_lists::load(lang)` returns ordered lists with columns, facets, entries and cross-links. Use `Entry::matches` for word search. |
| Make a sample invoice | `test_invoice_view::Form::default()`, `country_defaults`, `view`, `View::refresh`, `create`. Refresh preserves the previous totals layout while an edit is incomplete. Use the returned validation profile when opening a created invoice. |
| Convert or anonymize | `actions::convert_syntax`, `convert_to_pdf`, `anonymized_copy`. Keep the full `lost` list available alongside the abbreviated warning. |
| Check and save | `validation::validate_invoice`, `check_save`, `format_validation_details`, `rule_options`, `locate_many`. Pass the chosen core save options to `desktop::save_invoice`. Offer `save_unsigned_copy` only after a `FaktError::SignedPdfSave` and user confirmation. |
| Save a visualization | Render with `fakt_core::visualize::visualize_xml_into_pdf` and pass those same bytes to `desktop::save_visualization`. |
| Startup and About | `desktop::initial_file(std::env::args_os().skip(1))`, `desktop::about_info`, `change_log::load`, `desktop::check_for_updates`. The caller supplies its runtime and bundled library list. |

Pass all open paths, including generated tabs and the source, to actions that write a new file. The file chooser must confirm replacement of an explicitly selected existing file. If the library appends an extension and that file exists, it refuses the write. A file that another program put or changed there while the result was being made is not replaced either. `convert_to_pdf_if`, `anonymized_copy_if` and `create_if` ask the caller right before the file gets its name, so that work given up leaves nothing behind.

## Resources

`Language::{En, Fr, De, Es, Nl}` selects the output language per call. `messages.tsv` contains the relevant keys from the Java 2.4.9 message bundles in that column order. `messages-app.tsv` holds the further keys that the window uses, from the same bundles. Numbered placeholders are inserted once. Java choice patterns use separate zero, one and many rows. A literal `\n` denotes a line break and `\s` preserves a trailing space. Region and month translations use CLDR locale data. The English country table follows Java's `CountryNames`. Published list values, invoice data, validator diagnostics and the Java changelog keep their original text.

The five v9.8 eDEC files are bundled locally. JSON is confined to reading those files. The About version and update links come from the Rust product, while the history in `changelog.txt` follows Java 2.4.9.
