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

`Language::{En, Fr, De, Es, Nl}` selects the output language per call. `messages.tsv` contains the relevant keys from the Java 2.5.1 message bundles in that column order. `messages-app.tsv` holds the further keys that the window uses, from the same bundles. Numbered placeholders are inserted once. Java choice patterns use separate zero, one and many rows. A literal `\n` denotes a line break and `\s` preserves a trailing space. Region and month translations use CLDR locale data. The English country table follows Java's `CountryNames`. Published list values, invoice data, validator diagnostics and the Java changelog keep their original text.

The five v9.8 eDEC files and the EN 16931 path table are bundled locally as JSON. The About version and update links come from the Rust product, while the history in `changelog.txt` follows Java 2.5.1.

## Stage 3 integration

Keep the original `fakt_core::ValidationReport` and the corresponding decoded XML for each run. Use them before converting issues into UI rows. An errors-and-warnings list alone loses the version metadata and informational entries needed for copying.

| Task | Entry point |
| --- | --- |
| Element column | Create one `ghosts::Source::new(xml)` per run. Use `source.column(issue)` for the complete column, including missing terms. Without the XML, use `elements::column(issue)`. `elements::at_path`, `named`, `term` and `Target::of` expose individual lookups, attributes and breadcrumbs. The bundled `en16931-bt-paths.json` comes from Java 2.4.9. |
| Editor | `source.find(issue)` gives the ghost tag, indent, position and optional inclusive parent scope. Lines start at 1. A ghost goes immediately before `line_before`, which can be past the last line. `offset` counts UTF-8 bytes from zero, where Java counts UTF-16 units. `source.lines(lang, groups.actionable.iter().map(\|&i\| &report.issues()[i]))` merges duplicates. |
| Version picker | `versions::Versions::from_report(lang, &report)` gives the caption, options, selected and default indices, relative age and result label. Check `show_picker()`. Pass `request(index)` to the next run only for `Some(version)`. An empty version selects the default in force. |
| Findings | `findings::Groups::new(&report)` provides `filters(lang)` and `visible(Option<ValidationSet>)`. Each group's indices refer to `report.issues()`. Show the filter and group headers when `grouped()` is true. `findings::copy_report(lang, &report, outdated_reason)` always copies the complete report in original order, excluding OK. Pass `None` for a current run. |
| Christmas | Set `christmas::Settings.selected` from the chosen theme. It also enables the Falling snow switch. Use `active()` for the street, hat, holly and lights. Use `motion(window, visible)` per layer, including ancestor visibility. Call `Snow::update` on state changes and on timer ticks only while running. Keep independent `Snow::new(Layer::TopBar)` and `Snow::new(Layer::StartScreen)` instances. Supply local control bounds to `flakes`. `street_layout`, `glint`, `StatusLights` and `Settings::frost` provide the remaining layout and timing rules. |

Snow uses monotonic `Duration` timestamps. Its minimum frame interval is 33,333,334 ns to enforce 30 fps. Java checks 33,000,000 ns. Pausing clears elapsed motion and renders the still pose. Resume uses zero elapsed time for the first frame. The host owns timers, platform preferences, persistence and drawing.

## Core errors

Pass the original `FaktError` to `core_messages::error(lang, &failure)` for a summary or `core_messages::detailed_error(lang, &failure)` for a dialog with the original diagnostic once. English and uncoded failures keep the exact original text. The 92 summaries in [validation-messages.tsv](validation-messages.tsv) come from Java 2.5.1 `messages*.properties` in all five languages.

`FaktError::Facturx(CoreMessage)` carries the original text, optional code and diagnostic arguments. Across a worker boundary, keep `failure.code().map(|c| c.name())`, `failure.params()` in display order and `failure.to_string()` together. For a received code name or `core.` bundle key, use `Code::lookup` with `core_messages::summary` or `detailed`. Java's generic summaries take no arguments. The test invoice form uses the rate argument for a localized discount warning.

Java `UNSPECIFIED` (including signed-PDF save refusals) and unrelated errors have no code. Validation rule IDs such as `XML-MALFORMED` belong to a separate namespace and their messages remain in report text.

The following table lists the required identifiers by Java source. Some codes occur in several operations.

| Source | Codes |
| --- | --- |
| BoundedPdfStream | PDF_LIMIT |
| FacturxConversionSupport | CII_MISSING, CONVERSION_LOSS, CTC_CLEANUP, FACTURX_PROFILE, LINE_REFERENCE, MULTIPLE_REFERENCES, NO_LINES, NOT_CII, NOT_INVOICE, NOT_UBL, OUTPUT_NAME, PINT_TO_CII, SAVE_CII, SAVE_UBL, TO_CII, TO_UBL, UBL_ERRORS, UBL_MISSING, UBL_REJECTED, UBL_SCHEMA, UNSUPPORTED_UBL, XML_LIMIT, XRECHNUNG_PROFILE |
| FacturxPdfContainerSupport | BUILD_PDF, EMBEDDED_MISSING, INSPECT_SIGNATURES, NO_ATTACHMENT, NO_PARENT, OVERWRITE_PDF, PDF_VALIDATION, READ_SIGNED, RECOVERY_FORMAT, RECOVERY_SOURCE, RECOVERY_TARGET, RECOVERY_UNSIGNED, REEXPORT, REMOVE_SIGNATURES, SAVE_UNSIGNED, XML_VALIDATION |
| FacturxPdfInspectionSupport | EMBEDDED_MISSING, EXTRACT_XML, NORMALIZE_ATTACHMENTS, PAGE_COUNT, PAGE_LIMIT, READ_ATTACHMENTS, READ_PDF, REPLACE_PDF |
| FacturxService | ANONYMIZE_UBL, FILE_MISSING, NO_INVOICE, NO_VISUALIZATION, REPLACE_FILE, SAVE_TARGET, SOURCE_LIMIT, VISUALIZATION, XML_LIMIT, XML_REQUIRED, XRECHNUNG_VALIDATION |
| FacturxXmlSupport | INPUT_FORMAT, NO_REPORT, OPEN_INVOICE, OVERWRITE_XML, READ_XML, SAVE_XML, VALIDATOR_REQUIRED, XML_LIMIT, XML_VALIDATION |
| PeppolService | INACTIVE_SCHEME, INVALID_SCHEME, PARTICIPANT_FORMAT, PARTICIPANT_ID, PARTICIPANT_SCHEME |
| TestInvoice | TEST_ADJUSTMENT, TEST_AMOUNT, TEST_DATE, TEST_DESCRIPTION, TEST_DISCOUNT, TEST_FORMAT, TEST_LINES, TEST_NUMBER, TEST_PROCESS, TEST_RATE |
| XmlAnonymizationSupport | ANONYMIZE, ANONYMIZE_FORMAT, ANONYMIZE_READ, ANONYMIZE_RESULT, IDENTITY_RETAINED, RULES_LOAD, RULES_MISSING |
| XmlSupport | CREATE_XML, FORMAT_XML, MALFORMED_XML, NORMALIZE_XML |
| XmlVisualizationSupport | NO_VISUALIZATION, THEME_MISSING, THEME_READ, VISUALIZATION |
