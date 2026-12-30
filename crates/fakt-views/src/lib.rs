//! Toolkit-independent, synchronous view models for Fakt-utils.
//!
//! Start with [`desktop::invoice_view`]. Reuse its analysis for [`actions::reasons_for`]
//! and pass its Peppol identifiers to [`peppol_view::lookup`] only on user request.
//! Keep file operations, validation and network calls off the UI thread.
//!
//! ```
//! use fakt_views::{Language, actions, desktop::{Selection, invoice_view}};
//!
//! let lang = Language::Fr;
//! let xml = br#"<Invoice xmlns="urn:oasis:names:specification:ubl:schema:xsd:Invoice-2"/>"#;
//! let view = invoice_view(lang, Selection::Standalone(xml))?;
//! let reasons = actions::reasons_for(lang, &view.analysis, false, false);
//! assert!(reasons.ubl_to_cii.is_none());
//! assert!(!view.overview.invoice.is_empty());
//! # Ok::<(), fakt_core::FaktError>(())
//! ```
//!
//! The test invoice page can keep one form and update its view in place.
//!
//! ```
//! use fakt_views::{Language, test_invoice_view::{Form, view}};
//! let mut form = Form::default();
//! let mut page = view(Language::De, &form);
//! form.lines[0].price.clear();
//! page.refresh(Language::De, &form);
//! assert!(!page.can_create());
//! assert!(page.invalid.lines[0].price);
//! ```

pub mod actions;
pub mod change_log;
pub mod christmas;
pub mod code_lists;
pub mod core_messages;
pub mod core_sentences;
pub mod desktop;
pub mod elements;
pub mod findings;
pub mod ghosts;
mod i18n;
pub mod overview;
pub mod peppol_view;
pub mod test_invoice_view;
pub mod validation;
pub mod versions;

pub use i18n::Language;
pub use test_invoice_view::time_of_day;
