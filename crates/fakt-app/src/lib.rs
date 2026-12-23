//! Fakt-utils without its windows: which documents are open, what is saved, what a validation found and to
//! which text that belongs. A user interface shows [`Session`] and passes on what the user does; it holds no
//! document state of its own.

pub mod background;
pub mod checks;
pub mod document;
pub mod files;
pub mod findings;
pub mod memory;
pub mod session;

pub use checks::Rules;
pub use document::{Check, Document, DocumentId, Showing};
pub use files::NotSaved;
pub use findings::{Finding, Findings};
pub use session::{Arrived, Kind, News, Original, Save, Session, Task, Ticket};
