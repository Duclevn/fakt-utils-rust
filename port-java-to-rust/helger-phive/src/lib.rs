//! Port of phive and ph-schematron: runs XSD and Schematron rule sets and reports findings.
//!
//! Upstream version: see `port-java-to-rust/UPSTREAM.toml`.
//!
//! phive-rules ships each Schematron as an XSLT stylesheet compiled with the ISO skeleton. Instead of
//! a general XSLT processor, [`schematron::CompiledSchematron`] reads that stylesheet into rules and
//! runs them with `fakt-xpath`, producing the same SVRL findings Saxon would.

pub mod schematron;
pub mod ves;

pub use schematron::{CompiledSchematron, FindingKind, SchematronError, SvrlFinding};
pub use ves::{execute, execute_until, ExecutorResult, PhiveError, Validity, VesError};
