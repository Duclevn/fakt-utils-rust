//! The XML editor without its drawing: the text and its rows, colours, folds, undo, find, what a key
//! does, and what is on screen. A user interface asks [`View::frame`] what to draw and passes keys,
//! pointer and input method on. Nothing here knows which toolkit draws it.
//!
//! Offsets are bytes in the document's own text, line ends included.

pub mod buffer;
pub mod display;
pub mod keys;
pub mod search;
pub mod view;
pub mod xml;

pub use buffer::{Buffer, Level, LineEnd, Mark, Revision};
pub use keys::{Command, Key, Mods, Motion};
pub use view::{Frame, Ghost, Measure, Metrics, RowView, View};
pub use xml::Kind;
