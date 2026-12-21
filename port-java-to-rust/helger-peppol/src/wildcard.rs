//! `PeppolWildcardSelector` of peppol-smp-client: the Peppol Policy 4.4 wildcard match.

use crate::id::{create_document_type, DocumentTypeParts, Identifier};

/// The published document type that a `peppol-doctype-wildcard` identifier selects, if any.
/// `None` also where the searched value is not a generic document type identifier.
pub fn find_match(base: &[Identifier], search: &Identifier) -> Option<Identifier> {
    let exists = |value: &str| -> Option<Identifier> {
        if base.iter().any(|b| b.scheme == search.scheme && b.value == value) {
            create_document_type(&search.scheme, value)
        } else {
            None
        }
    };
    let parts = DocumentTypeParts::extract(&search.value)?;
    let with = |customization: &str| DocumentTypeParts { customization_id: customization.to_string(), ..parts.clone() }.value();
    let mut remaining = parts.customization_id.strip_suffix('*').unwrap_or(&parts.customization_id).to_string();
    if remaining.contains('*') {
        return None;
    }
    if let Some(m) = exists(&with(&remaining)) {
        return Some(m);
    }
    if let Some(m) = exists(&with(&format!("{remaining}*"))) {
        return Some(m);
    }
    while let Some(i) = remaining.rfind('@') {
        remaining.truncate(i);
        if let Some(m) = exists(&with(&format!("{remaining}*"))) {
            return Some(m);
        }
    }
    None
}
