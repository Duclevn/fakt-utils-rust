//! Fakt-utils without its windows: which documents are open, what is saved, what a validation found and to
//! which text that belongs. A user interface shows [`Session`] and passes on what the user does; it holds no
//! document state of its own.

pub mod background;
pub mod checks;
pub mod document;
pub mod files;
pub mod findings;
pub mod memory;
pub mod peppol;
pub mod session;
pub mod settings;
pub mod system;
pub mod why;

pub use checks::Rules;
pub use document::{Check, Document, DocumentId, Made, Showing};
pub use files::{NotSaved, OnDisk};
pub use findings::{Finding, Findings};
pub use peppol::Lookups;
pub use session::{Arrived, Kind, Lost, News, Original, Save, Session, Task, Ticket};
pub use settings::Settings;
