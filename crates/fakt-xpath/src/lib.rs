//! A small XPath 2.0 engine over [`roxmltree`].
//!
//! It covers the language and the function library that the compiled Schematron rules of
//! EN 16931, Peppol, XRechnung, ZUGFeRD / Factur-X and France CTC use, and replaces Saxon for them.

pub mod ast;
mod decimal;
pub use decimal::{Decimal, Round};
pub mod eval;
pub mod functions;
pub mod lexer;
pub mod parser;
pub mod value;

pub use ast::Expr;
pub use eval::{Evaluator, Focus, Host, NoHost, ebv};
pub use parser::{Namespaces, parse};
pub use value::{Atomic, Item, Seq, XNode};

pub const XS_NS: &str = "http://www.w3.org/2001/XMLSchema";
pub const FN_NS: &str = "http://www.w3.org/2005/xpath-functions";

#[derive(Debug, Clone, thiserror::Error)]
pub enum XPathError {
    #[error("XPath syntax error: {0}")]
    Syntax(String),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("type error: {0}")]
    Type(String),
    #[error("cast error: {0}")]
    Cast(String),
    #[error("arithmetic error: {0}")]
    Arithmetic(String),
    #[error("dynamic error: {0}")]
    Dynamic(String),
}

/// Parses and evaluates `expr` with `context` as the context node, for tests and simple callers.
pub fn evaluate<'d>(doc: &'d roxmltree::Document<'d>, expr: &str, ns: &Namespaces) -> Result<Seq<'d>, XPathError> {
    let e = parse(expr, ns)?;
    let mut ev = Evaluator::new(doc, &NoHost);
    let root = ev.root;
    ev.eval(&e, &Focus::node(root))
}

#[cfg(test)]
mod tests;
