//! The fakt-utils editor without its windows: which document is open, what is saved, what a validation
//! found and to which text that belongs. A user interface shows [`Session`] and passes on what the user
//! does; it holds no document state of its own.

pub mod document;
pub mod files;
pub mod findings;
pub mod memory;
pub mod session;
pub mod validator;

pub use document::{Check, Document, DocumentId};
pub use findings::{Finding, Findings};
pub use session::Session;
pub use validator::Outcome;
