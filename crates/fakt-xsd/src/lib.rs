//! XML Schema 1.0 validation, sized for the schemas e-invoices use.
//!
//! The UBL 2.1, UN/CEFACT CII, XMLDSig and XAdES schemas need only part of XML Schema: global and
//! local elements, sequences and choices, simple content with attributes, `xs:any`, and simple types
//! restricted by length, enumeration and pattern facets. This crate implements that part and reports
//! errors in the words of the Java validator (Xerces), which the Java app showed.

mod datatypes;
pub mod dates;
mod model;
pub use java_compat::xml::names;
pub mod regexp;
mod uri;
mod validate;

pub use model::{SchemaError, SchemaSet};
pub use validate::XsdError;

pub const XS: &str = "http://www.w3.org/2001/XMLSchema";
pub const XSI: &str = "http://www.w3.org/2001/XMLSchema-instance";
