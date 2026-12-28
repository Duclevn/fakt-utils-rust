//! Port of Helger's phlox: renders an EN 16931 invoice as a readable PDF.
//!
//! Upstream version: see `port-java-to-rust/UPSTREAM.toml`.
//!
//! The pipeline is phlox's: a reader turns a CII or UBL document into the [`model`]; the
//! [`template`] (Mustache, JMustache semantics) substitutes it into Markdown; the Markdown is laid
//! out into a PDF.

pub mod cii;
#[rustfmt::skip]
pub mod data;
pub mod decimal;
pub mod format;
#[rustfmt::skip]
mod i18n;
pub mod jx;
pub mod model;
pub mod mustache;
pub mod pdf;
pub mod reader;
pub mod registry;
pub mod template;
pub mod ubl;
