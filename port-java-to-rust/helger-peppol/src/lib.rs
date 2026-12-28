//! Port of Helger's Peppol identifiers, SMP client and Directory search client.
//!
//! Upstream version: see `port-java-to-rust/UPSTREAM.toml`. The code lists in `codelists.rs` are
//! generated from peppol-id with `tools/Dump.java`.

#[allow(clippy::all)]
#[rustfmt::skip]
pub mod codelists;
pub mod id;
pub mod smp;
pub mod wildcard;

/// `ECodeListItemState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Active,
    Deprecated,
    Removed,
}
