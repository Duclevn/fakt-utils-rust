//! Writing a converted document as ph-jaxb writes its JAXB objects.
//!
//! JAXB marshals an object's properties in the order of its schema type, whatever order the
//! converter set them in, and ph-jaxb hands JAXB its `SafeXMLStreamWriter`, which indents with two
//! spaces and writes `<a />` for an empty element. [`write`] does both for a tree the converters
//! build in [`crate::dom`]: children are sorted by the schema order tables generated from the XSDs,
//! then written as `SafeXMLStreamWriter` writes them.

use crate::dom::{Element, Node};

/// The schema order of one document type: `(root qname, root type)` and per type its child
/// elements (qname, type) and attributes in order.
pub struct SchemaOrder {
    pub root: (&'static str, &'static str),
    pub types: &'static [(&'static str, &'static [(&'static str, &'static str)], &'static [&'static str])],
}

impl SchemaOrder {
    fn find(&self, type_name: &str) -> Option<&(&'static str, &'static [(&'static str, &'static str)], &'static [&'static str])> {
        self.types.iter().find(|t| t.0 == type_name)
    }
}

/// A child element holding only `value` as text, even when `value` is empty (JAXB writes
/// `<a></a>` for an empty string).
pub fn text_element(ns: &str, qname: &str, value: &str) -> Element {
    let mut e = Element::new(ns, qname);
    e.children.push(Node::Text(value.to_string()));
    e
}

/// The line separator of `ENewLineMode.DEFAULT`: the platform's.
pub const NEWLINE: &str = if cfg!(windows) { "\r\n" } else { "\n" };

struct State {
    text: usize,
    elements: usize,
    after_end_newline: bool,
}

struct Writer<'s> {
    out: String,
    stack: Vec<State>,
    order: &'s SchemaOrder,
}

/// Writes `root` as ph-jaxb's `getAsBytes` with formatted output: an XML declaration, then the
/// element with `namespaces` declared on it in the given order.
pub fn write(root: &Element, namespaces: &[(&str, &str)], order: &SchemaOrder) -> String {
    let mut w = Writer { out: String::new(), stack: Vec::new(), order };
    w.out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    w.out.push_str(NEWLINE);
    w.element(root, Some(order.root.1), namespaces);
    w.out
}

impl Writer<'_> {
    fn indent(&mut self) {
        let level = self.stack.len();
        if level > 0 && self.stack.last().is_some_and(|s| s.text == 0) {
            for _ in 0..level {
                self.out.push_str("  ");
            }
        }
    }

    fn element(&mut self, e: &Element, type_name: Option<&str>, namespaces: &[(&str, &str)]) {
        // writeStartElement
        if let Some(parent) = self.stack.last_mut() {
            parent.elements += 1;
            if parent.text == 0 && !parent.after_end_newline {
                self.out.push_str(NEWLINE);
            }
        }
        self.indent();
        self.out.push('<');
        self.out.push_str(&e.qname());
        for (p, u) in namespaces {
            if p.is_empty() {
                self.out.push_str(" xmlns=\"");
            } else {
                self.out.push_str(" xmlns:");
                self.out.push_str(p);
                self.out.push_str("=\"");
            }
            mask_attr(u, &mut self.out);
            self.out.push('"');
        }
        let info = type_name.and_then(|t| self.order.find(t));
        let mut attrs: Vec<&crate::dom::Attr> = e.attributes.iter().collect();
        if let Some(info) = info {
            attrs.sort_by_key(|a| info.2.iter().position(|n| *n == a.local).unwrap_or(usize::MAX));
        }
        for a in attrs {
            self.out.push(' ');
            self.out.push_str(&a.qname());
            self.out.push_str("=\"");
            mask_attr(&a.value, &mut self.out);
            self.out.push('"');
        }
        self.stack.push(State { text: 0, elements: 0, after_end_newline: false });
        let mut in_start = true;

        // Children in schema order.
        let mut children: Vec<(usize, &Node)> = e
            .children
            .iter()
            .map(|n| {
                let pos = match (n, info) {
                    (Node::Element(c), Some(info)) => info.1.iter().position(|(q, _)| *q == c.qname()).unwrap_or(usize::MAX),
                    _ => 0,
                };
                (pos, n)
            })
            .collect();
        children.sort_by_key(|(p, _)| *p);
        for (_, n) in children {
            match n {
                Node::Element(c) => {
                    if in_start {
                        self.out.push('>');
                        in_start = false;
                    }
                    let child_type = info.and_then(|i| i.1.iter().find(|(q, _)| *q == c.qname()).map(|(_, t)| *t));
                    self.element(c, child_type, &[]);
                }
                Node::Text(t) => {
                    if in_start {
                        self.out.push('>');
                        in_start = false;
                    }
                    self.stack.last_mut().expect("open element").text += 1;
                    mask_text(t, &mut self.out);
                }
                _ => {}
            }
        }

        // writeEndElement
        let state = self.stack.pop().expect("open element");
        if in_start && state.text + state.elements == 0 {
            self.out.push_str(" />");
        } else {
            if in_start {
                self.out.push('>');
            }
            if state.text == 0 {
                self.indent();
            }
            self.out.push_str("</");
            self.out.push_str(&e.qname());
            self.out.push('>');
        }
        if let Some(parent) = self.stack.last_mut()
            && parent.text == 0
        {
            self.out.push_str(NEWLINE);
            parent.after_end_newline = true;
        }
    }
}

fn numeric_reference(c: char, out: &mut String) {
    out.push_str(&format!("&#x{:X};", c as u32));
}

/// `XMLMaskHelper` for XML 1.0 text.
fn mask_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\r' => numeric_reference(c, out),
            c if (0x7f..=0x9f).contains(&(c as u32)) => numeric_reference(c, out),
            c if is_invalid_xml10(c) => {}
            c => out.push(c),
        }
    }
}

/// `XMLMaskHelper` for an XML 1.0 attribute value in double quotes.
fn mask_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => numeric_reference(c, out),
            c if is_invalid_xml10(c) => {}
            c => out.push(c),
        }
    }
}

/// A character XML 1.0 does not allow, which the writer leaves out.
fn is_invalid_xml10(c: char) -> bool {
    let c = c as u32;
    (c < 0x20 && c != 0x9 && c != 0xA && c != 0xD) || c == 0xFFFE || c == 0xFFFF
}
