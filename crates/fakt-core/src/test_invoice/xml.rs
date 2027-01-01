//! Builds the XML of a test invoice, element by element in the order of its schema (`XmlWriter` of the Java core).

use crate::decimal::Decimal;
use crate::dom::Element;

/// An element in the namespace of its parent, or in none below a root with a prefix, as in FatturaPA.
pub(super) fn group<'e>(parent: &'e mut Element, name: &str) -> &'e mut Element {
    let namespace = if parent.prefix.is_empty() { &*parent.ns } else { "" };
    let element = Element::new(namespace, name);
    parent.append(element)
}

pub(super) fn text<'e>(parent: &'e mut Element, name: &str, value: &str) -> &'e mut Element {
    let element = group(parent, name);
    element.set_text_content(value);
    element
}

pub(super) fn amount(parent: &mut Element, name: &str, value: &Decimal) {
    text(parent, name, &value.to_plain_string());
}
